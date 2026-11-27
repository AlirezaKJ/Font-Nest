//! The customization folder, `<app data>/customize/`, and what `FontNest` makes of it.
//!
//! ```text
//! customize/
//!   themes/<name>.json            a theme with no files of its own
//!   themes/<name>/theme.json      a theme with images/ and fonts/ beside it
//!   layouts/<name>.json
//!   specimens/<name>.json
//!   keys.json
//!   mods/<name>/mod.json, *.js
//!   README.md, fontnest.d.ts, examples/   rewritten by FontNest on every start
//!   <file>.error                          why the last save of <file> didn't apply
//! ```
//!
//! Everything here is a file a person edits by hand, so every read is treated as untrusted:
//! links and reparse points are refused, sizes are capped, and every document is parsed into a
//! typed shape before anything uses it. A document that stops parsing never takes effect. The
//! last version that worked stays in place and the reason is written beside the file, so a save
//! with a typo changes nothing but the `.error` file.
//!
//! Which theme and layout are active, and which mods the person enabled with which capabilities,
//! is `FontNest`'s own state, kept outside this folder in `customization-state.json` so that copying
//! a folder in can never approve anything.

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::customize_assets::{FolderAssets, ThemeImageStore};
use crate::customize_keys::{self, ResolvedKeys};
use crate::customize_layout::{self, ModPlace, ResolvedLayout};
use crate::customize_specimen::{self, SpecimenTemplate};
use crate::customize_theme::{self, ColorToken, ResolvedTheme, ThemeCoverage};
use crate::local_fonts::PreviewStore;
use crate::mod_host::{Capability, ModSummary};
use crate::versioned_document;

pub const STATE_VERSION: u32 = 1;
const STATE_FILE: &str = "customization-state.json";
const HOME_FOLDER: &str = "customize";
pub const MAX_DOCUMENT_BYTES: u64 = 256 * 1024;
const MAX_DOCUMENTS_PER_FOLDER: usize = 100;
const WATCH_QUIET_PERIOD: Duration = Duration::from_millis(200);

/// Files `FontNest` writes into the folder itself, which the watcher must not answer.
const GUIDE_FILES: [(&str, &str); 2] = [
    (
        "README.md",
        include_str!("../resources/customize/README.md"),
    ),
    (
        "fontnest.d.ts",
        include_str!("../resources/customize/fontnest.d.ts"),
    ),
];
const EXAMPLE_FILES: [(&str, &str); 6] = [
    (
        "examples/themes/dusk-gradient.json",
        include_str!("../resources/customize/examples/themes/dusk-gradient.json"),
    ),
    (
        "examples/layouts/mods-on-the-left.json",
        include_str!("../resources/customize/examples/layouts/mods-on-the-left.json"),
    ),
    (
        "examples/keys.json",
        include_str!("../resources/customize/examples/keys.json"),
    ),
    (
        "examples/specimens/headline-proof.json",
        include_str!("../resources/customize/examples/specimens/headline-proof.json"),
    ),
    (
        "examples/mods/family-notes/mod.json",
        include_str!("../resources/customize/examples/mods/family-notes/mod.json"),
    ),
    (
        "examples/mods/family-notes/main.js",
        include_str!("../resources/customize/examples/mods/family-notes/main.js"),
    ),
];

// ----- Reading untrusted files ----------------------------------------------------------------

#[derive(Debug, thiserror::Error)]
pub enum ReadError {
    #[error("could not be read")]
    Io(#[source] io::Error),
    #[error("is larger than the {0} KiB FontNest reads")]
    TooLarge(u64),
    #[error("is a link, and FontNest only reads files that are really in the customization folder")]
    Link,
    #[error("is not a file")]
    NotFile,
    #[error("is not UTF-8 text")]
    NotText,
}

/// Reads at most `limit` bytes from a regular file that is not a link or reparse point.
///
/// # Errors
///
/// Returns why the file was refused.
pub fn read_bounded(path: &Path, limit: u64) -> Result<Vec<u8>, ReadError> {
    let metadata = fs::symlink_metadata(path).map_err(ReadError::Io)?;
    if is_link(&metadata) {
        return Err(ReadError::Link);
    }
    if !metadata.is_file() {
        return Err(ReadError::NotFile);
    }
    if metadata.len() > limit {
        return Err(ReadError::TooLarge(limit / 1024));
    }
    let mut bytes = Vec::with_capacity(usize::try_from(metadata.len()).unwrap_or(0));
    fs::File::open(path)
        .and_then(|file| file.take(limit + 1).read_to_end(&mut bytes))
        .map_err(ReadError::Io)?;
    if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > limit {
        return Err(ReadError::TooLarge(limit / 1024));
    }
    Ok(bytes)
}

/// Reads a JSON or script document.
///
/// # Errors
///
/// Returns why the file was refused.
pub fn read_text(path: &Path, limit: u64) -> Result<String, ReadError> {
    String::from_utf8(read_bounded(path, limit)?).map_err(|_| ReadError::NotText)
}

#[cfg(windows)]
fn is_link(metadata: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    metadata.file_type().is_symlink()
        || metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

#[cfg(not(windows))]
fn is_link(metadata: &fs::Metadata) -> bool {
    metadata.file_type().is_symlink()
}

/// Whether `name` ends in `.extension`, ignoring case.
#[must_use]
pub fn has_extension(name: &str, extension: &str) -> bool {
    Path::new(name)
        .extension()
        .is_some_and(|found| found.eq_ignore_ascii_case(extension))
}

/// A plain directory, not a link to one.
#[must_use]
pub fn is_real_directory(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|metadata| metadata.is_dir() && !is_link(&metadata))
}

/// Entries of `folder` that are not hidden, sorted by name, at most `limit` of them.
#[must_use]
pub fn list_entries(folder: &Path, limit: usize) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut paths: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| !name.starts_with('.') && !has_extension(name, "error"))
        })
        .collect();
    paths.sort();
    paths.truncate(limit);
    paths
}

/// A file or folder stem used as an id: letters, digits, spaces, dots, hyphens and underscores.
#[must_use]
pub fn is_document_stem(stem: &str) -> bool {
    let count = stem.chars().count();
    (1..=64).contains(&count)
        && !stem.starts_with(['.', ' '])
        && stem.chars().all(|character| {
            character.is_alphanumeric() || matches!(character, ' ' | '.' | '-' | '_')
        })
}

/// Writes through a temporary file and a rename, so an interrupted write leaves the old file.
///
/// # Errors
///
/// Returns the IO error that stopped the write.
pub fn write_atomically(path: &Path, contents: &[u8]) -> io::Result<()> {
    let temporary = path.with_extension(format!(
        "{}.tmp",
        path.extension()
            .and_then(|extension| extension.to_str())
            .unwrap_or("file")
    ));
    fs::write(&temporary, contents)?;
    fs::rename(&temporary, path)
}

// ----- FontNest's own state --------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct ModApproval {
    pub enabled: bool,
    pub capabilities: Vec<Capability>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CustomizeState {
    pub version: u32,
    pub theme: Option<String>,
    pub layout: Option<String>,
    pub mods: BTreeMap<String, ModApproval>,
}

impl Default for CustomizeState {
    fn default() -> Self {
        Self {
            version: STATE_VERSION,
            theme: None,
            layout: None,
            mods: BTreeMap::new(),
        }
    }
}

fn load_state(app_data: &Path) -> (CustomizeState, bool) {
    let path = app_data.join(STATE_FILE);
    if versioned_document::written_by_newer_build(&path, STATE_VERSION) {
        return (CustomizeState::default(), true);
    }
    let state = read_text(&path, MAX_DOCUMENT_BYTES)
        .ok()
        .and_then(|text| serde_json::from_str::<CustomizeState>(&text).ok())
        .unwrap_or_default();
    (
        CustomizeState {
            version: STATE_VERSION,
            ..state
        },
        false,
    )
}

// ----- What the web view sees -------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/bindings/")]
pub struct CustomizeProblem {
    /// Where the problem is, relative to the customization folder.
    pub file: String,
    pub messages: Vec<String>,
    /// Whether the last version of this file that worked is still in use.
    pub kept_last_good: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/bindings/")]
pub struct ThemeSummary {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    pub builtin: bool,
    pub coverage: ThemeCoverage,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/bindings/")]
pub struct LayoutSummary {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    pub builtin: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/bindings/")]
pub struct CustomizationSnapshot {
    /// Bumped on every reload, so the web view can tell a new snapshot from a repeat.
    pub revision: u32,
    /// False when the folder could not be created; everything shipped still works.
    pub available: bool,
    /// True when a newer `FontNest` owns the state file, so choices this session are not saved.
    pub read_only: bool,
    pub themes: Vec<ThemeSummary>,
    pub active_theme: ResolvedTheme,
    pub layouts: Vec<LayoutSummary>,
    pub active_layout: ResolvedLayout,
    pub keys: ResolvedKeys,
    pub specimens: Vec<SpecimenTemplate>,
    pub mods: Vec<ModSummary>,
    pub problems: Vec<CustomizeProblem>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/bindings/")]
pub struct ActivationRefused {
    pub problems: Vec<String>,
}

// ----- The customizer ---------------------------------------------------------------------------

struct ThemeEntry {
    id: String,
    file: String,
    document_path: PathBuf,
    folder: PathBuf,
    document: Result<customize_theme::ThemeDocument, String>,
}

struct Inner {
    home: Option<PathBuf>,
    state: CustomizeState,
    state_read_only: bool,
    revision: u32,
    themes: Vec<ThemeEntry>,
    layouts: BTreeMap<String, ResolvedLayout>,
    layout_names: Vec<LayoutSummary>,
    keys: ResolvedKeys,
    specimens: Vec<SpecimenTemplate>,
    mods: Vec<ModSummary>,
    problems: Vec<CustomizeProblem>,
    active_theme: ResolvedTheme,
    last_good: HashMap<String, ResolvedTheme>,
    last_good_layouts: HashMap<String, ResolvedLayout>,
    last_good_keys: Option<ResolvedKeys>,
}

/// Everything `FontNest` has made of the customization folder, behind one lock.
pub struct Customizer {
    app_data: PathBuf,
    images: ThemeImageStore,
    previews: PreviewStore,
    inner: Mutex<Inner>,
}

impl Customizer {
    /// Creates the folder if it is missing, writes the guide and examples, and reads everything.
    #[must_use]
    pub fn initialize(app_data: &Path, previews: PreviewStore, images: ThemeImageStore) -> Self {
        let home = prepare_home(&app_data.join(HOME_FOLDER));
        let (state, state_read_only) = load_state(app_data);
        let customizer = Self {
            app_data: app_data.to_owned(),
            images,
            previews,
            inner: Mutex::new(Inner {
                home,
                state,
                state_read_only,
                revision: 0,
                themes: Vec::new(),
                layouts: BTreeMap::new(),
                layout_names: Vec::new(),
                keys: customize_keys::default_keys(),
                specimens: customize_specimen::builtin_templates(),
                mods: Vec::new(),
                problems: Vec::new(),
                active_theme: customize_theme::builtin_theme(),
                last_good: HashMap::new(),
                last_good_layouts: HashMap::new(),
                last_good_keys: None,
            }),
        };
        customizer.reload_documents();
        customizer
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The folder, when it exists.
    #[must_use]
    pub fn home(&self) -> Option<PathBuf> {
        self.lock().home.clone()
    }

    #[must_use]
    pub fn approvals(&self) -> BTreeMap<String, ModApproval> {
        self.lock().state.mods.clone()
    }

    /// Re-reads every document in the folder.
    pub fn reload_documents(&self) {
        let mut inner = self.lock();
        inner.revision = inner.revision.wrapping_add(1);
        inner.problems.clear();
        let Some(home) = inner.home.clone() else {
            return;
        };
        let mut problems = Vec::new();

        inner.themes = read_themes(&home, &mut problems);
        let (layouts, names) = read_layouts(&home, &mut inner.last_good_layouts, &mut problems);
        inner.layouts = layouts;
        inner.layout_names = names;
        inner.specimens = read_specimens(&home, &mut problems);
        inner.keys = read_keys(&home, &mut inner.last_good_keys, &mut problems);
        inner.problems = problems;
        drop(inner);

        self.resolve_active_theme();
        self.write_error_files();
    }

    /// Records what the mod host found, so the shipped layouts can dock enabled mods.
    pub fn set_mods(&self, mods: Vec<ModSummary>) {
        self.lock().mods = mods;
    }

    fn resolve_active_theme(&self) {
        let mut inner = self.lock();
        let wanted = inner.state.theme.clone();
        let theme = match wanted.as_deref() {
            None | Some(customize_theme::BUILTIN_THEME_ID) => Ok(customize_theme::builtin_theme()),
            Some(id) => match inner.themes.iter().find(|entry| entry.id == id) {
                None => Err(None),
                Some(entry) => self
                    .resolve_entry(entry)
                    .map_err(|messages| Some((entry.file.clone(), messages))),
            },
        };
        match theme {
            Ok(theme) => {
                inner.last_good.insert(theme.id.clone(), theme.clone());
                inner.active_theme = theme;
            }
            Err(problem) => {
                let kept = wanted
                    .as_ref()
                    .and_then(|id| inner.last_good.get(id).cloned());
                if let Some((file, messages)) = problem {
                    inner.problems.push(CustomizeProblem {
                        file,
                        messages,
                        kept_last_good: kept.is_some(),
                    });
                }
                inner.active_theme = kept.unwrap_or_else(customize_theme::builtin_theme);
            }
        }
        let keep_images: Vec<String> = handles_in(&inner.active_theme.css);
        self.images.retain(&keep_images);
    }

    fn resolve_entry(&self, entry: &ThemeEntry) -> Result<ResolvedTheme, Vec<String>> {
        let document = entry
            .document
            .as_ref()
            .map_err(|error| vec![error.clone()])?;
        let mut assets = FolderAssets {
            folder: entry.folder.clone(),
            images: &self.images,
            previews: &self.previews,
            used_images: Vec::new(),
            used_fonts: Vec::new(),
        };
        let resolved = customize_theme::resolve(&entry.id, document, &mut assets);
        if resolved.is_ok() {
            self.previews.unpin_except(&assets.used_fonts);
        }
        resolved
    }

    /// Everything the web view needs, as of the last reload.
    #[must_use]
    pub fn snapshot(&self) -> CustomizationSnapshot {
        let inner = self.lock();
        let mut themes = vec![ThemeSummary {
            id: customize_theme::BUILTIN_THEME_ID.to_owned(),
            name: "Quiet Ledger".to_owned(),
            description: Some("The shipped look.".to_owned()),
            builtin: true,
            coverage: ThemeCoverage::Both,
        }];
        themes.extend(inner.themes.iter().filter_map(|entry| {
            entry.document.as_ref().ok().map(|document| ThemeSummary {
                id: entry.id.clone(),
                name: document.name.trim().to_owned(),
                description: document.description.clone(),
                builtin: false,
                coverage: document.appearance,
            })
        }));

        let builtin = customize_layout::builtin_layouts();
        let mut layouts: Vec<LayoutSummary> = builtin
            .iter()
            .map(|layout| LayoutSummary {
                id: layout.id.clone(),
                name: layout.name.clone(),
                description: layout.description.clone(),
                builtin: true,
            })
            .collect();
        layouts.extend(inner.layout_names.iter().cloned());

        let wanted = inner
            .state
            .layout
            .clone()
            .unwrap_or_else(|| customize_layout::BUILTIN_STANDARD_ID.to_owned());
        let docked: Vec<(String, ModPlace)> = inner
            .mods
            .iter()
            .filter(|summary| summary.enabled && summary.place != ModPlace::None)
            .map(|summary| (summary.name.clone(), summary.place))
            .collect();
        let active_layout = builtin
            .iter()
            .find(|layout| layout.id == wanted)
            .map(|layout| customize_layout::with_docked_mods(layout, &docked))
            .or_else(|| inner.layouts.get(&wanted).cloned())
            .unwrap_or_else(|| customize_layout::with_docked_mods(&builtin[0], &docked));

        CustomizationSnapshot {
            revision: inner.revision,
            available: inner.home.is_some(),
            read_only: inner.state_read_only,
            themes,
            active_theme: inner.active_theme.clone(),
            layouts,
            active_layout,
            keys: inner.keys.clone(),
            specimens: inner.specimens.clone(),
            mods: inner.mods.clone(),
            problems: inner
                .problems
                .iter()
                .cloned()
                .chain(inner.mods.iter().filter_map(|summary| {
                    summary.problem.clone().map(|message| CustomizeProblem {
                        file: format!("mods/{}", summary.name),
                        messages: vec![message],
                        kept_last_good: summary.running,
                    })
                }))
                .collect(),
        }
    }

    /// Switches theme. A theme that fails its checks is refused and the current one stays.
    ///
    /// # Errors
    ///
    /// Returns the problems that stopped the switch.
    pub fn set_theme(&self, id: &str) -> Result<(), ActivationRefused> {
        if id != customize_theme::BUILTIN_THEME_ID {
            let inner = self.lock();
            let entry = inner
                .themes
                .iter()
                .find(|entry| entry.id == id)
                .ok_or_else(|| ActivationRefused {
                    problems: vec![
                        "that theme is no longer in the customization folder".to_owned(),
                    ],
                })?;
            let result = self.resolve_entry(entry);
            drop(inner);
            result.map_err(|problems| ActivationRefused { problems })?;
        }
        self.lock().state.theme = (id != customize_theme::BUILTIN_THEME_ID).then(|| id.to_owned());
        self.resolve_active_theme();
        self.save_state();
        Ok(())
    }

    /// Switches layout.
    ///
    /// # Errors
    ///
    /// Refuses a layout that is not available or did not pass its checks.
    pub fn set_layout(&self, id: &str) -> Result<(), ActivationRefused> {
        let known = customize_layout::builtin_layouts()
            .iter()
            .any(|layout| layout.id == id)
            || self.lock().layouts.contains_key(id);
        if !known {
            return Err(ActivationRefused {
                problems: vec!["that layout is not available; check the customization folder for its .error file".to_owned()],
            });
        }
        self.lock().state.layout =
            (id != customize_layout::BUILTIN_STANDARD_ID).then(|| id.to_owned());
        self.save_state();
        Ok(())
    }

    /// Records whether a mod is enabled, and with which capabilities.
    pub fn set_mod_approval(&self, name: &str, approval: Option<ModApproval>) {
        {
            let mut inner = self.lock();
            match approval {
                Some(approval) => {
                    inner.state.mods.insert(name.to_owned(), approval);
                }
                None => {
                    inner.state.mods.remove(name);
                }
            }
        }
        self.save_state();
    }

    /// Puts the shipped theme, layout and keys back. `keys.json` is set aside, not deleted.
    pub fn reset(&self) {
        {
            let mut inner = self.lock();
            inner.state.theme = None;
            inner.state.layout = None;
            if let Some(home) = &inner.home {
                let keys = home.join("keys.json");
                if keys.exists() {
                    let aside = home.join(format!("keys.json.reset-{}", unix_seconds()));
                    if let Err(error) = fs::rename(&keys, &aside) {
                        log::warn!("could not set keys.json aside: {error}");
                    }
                }
            }
            inner.keys = customize_keys::default_keys();
            inner.last_good_keys = None;
        }
        self.save_state();
        self.reload_documents();
    }

    /// Writes an editable copy of a theme into the folder and returns its id.
    ///
    /// # Errors
    ///
    /// Returns why the copy could not be written.
    pub fn duplicate_theme(&self, id: &str) -> Result<String, ActivationRefused> {
        let refuse = |message: &str| ActivationRefused {
            problems: vec![message.to_owned()],
        };
        let inner = self.lock();
        let home = inner
            .home
            .clone()
            .ok_or_else(|| refuse("the customization folder is not available"))?;
        let themes = home.join("themes");
        if id == customize_theme::BUILTIN_THEME_ID {
            let stem = free_stem(&themes, "quiet-ledger-copy", "json");
            let text = starter_theme("Quiet Ledger copy");
            drop(inner);
            write_atomically(&themes.join(format!("{stem}.json")), text.as_bytes())
                .map_err(|_| refuse("the copy could not be written"))?;
            return Ok(format!("user:{stem}"));
        }
        let entry = inner
            .themes
            .iter()
            .find(|entry| entry.id == id)
            .ok_or_else(|| refuse("that theme is no longer in the folder"))?;
        let base = entry.id.trim_start_matches("user:").to_owned();
        let source_is_folder = entry
            .document_path
            .file_name()
            .is_some_and(|name| name == "theme.json");
        let text = read_text(&entry.document_path, MAX_DOCUMENT_BYTES)
            .map_err(|_| refuse("the theme could not be read"))?;
        let source_folder = entry.folder.clone();
        drop(inner);
        let renamed = renamed_copy(&text, &format!("{base} copy"), id)
            .ok_or_else(|| refuse("the theme does not parse, so it cannot be copied"))?;
        if source_is_folder {
            let stem = free_stem(&themes, &format!("{base}-copy"), "");
            let target = themes.join(&stem);
            copy_folder(&source_folder, &target, 2)
                .map_err(|_| refuse("the theme's folder could not be copied"))?;
            write_atomically(&target.join("theme.json"), renamed.as_bytes())
                .map_err(|_| refuse("the copy could not be written"))?;
            Ok(format!("user:{stem}"))
        } else {
            let stem = free_stem(&themes, &format!("{base}-copy"), "json");
            write_atomically(&themes.join(format!("{stem}.json")), renamed.as_bytes())
                .map_err(|_| refuse("the copy could not be written"))?;
            Ok(format!("user:{stem}"))
        }
    }

    /// Writes an editable copy of a layout into the folder and returns its id.
    ///
    /// # Errors
    ///
    /// Returns why the copy could not be written.
    pub fn duplicate_layout(&self, id: &str) -> Result<String, ActivationRefused> {
        let refuse = |message: &str| ActivationRefused {
            problems: vec![message.to_owned()],
        };
        let home = self
            .home()
            .ok_or_else(|| refuse("the customization folder is not available"))?;
        let layouts = home.join("layouts");
        let (base, text) = if let Some(source) = builtin_layout_source(id) {
            (
                id.trim_start_matches("builtin:").to_owned(),
                source.to_owned(),
            )
        } else {
            let stem = id
                .strip_prefix("user:")
                .filter(|stem| is_document_stem(stem))
                .ok_or_else(|| refuse("that layout is not available"))?;
            let text = read_text(&layouts.join(format!("{stem}.json")), MAX_DOCUMENT_BYTES)
                .map_err(|_| refuse("the layout could not be read"))?;
            (stem.to_owned(), text)
        };
        let name = serde_json::from_str::<serde_json::Value>(&text)
            .ok()
            .and_then(|value| {
                value
                    .get("name")
                    .and_then(|name| name.as_str())
                    .map(ToOwned::to_owned)
            })
            .unwrap_or_else(|| base.clone());
        let renamed = renamed_copy(&text, &format!("{name} copy"), id)
            .ok_or_else(|| refuse("the layout does not parse, so it cannot be copied"))?;
        let stem = free_stem(&layouts, &format!("{base}-copy"), "json");
        write_atomically(&layouts.join(format!("{stem}.json")), renamed.as_bytes())
            .map_err(|_| refuse("the copy could not be written"))?;
        Ok(format!("user:{stem}"))
    }

    fn save_state(&self) {
        let inner = self.lock();
        if inner.state_read_only {
            return;
        }
        let path = self.app_data.join(STATE_FILE);
        match serde_json::to_vec_pretty(&inner.state) {
            Ok(bytes) => {
                if let Err(error) = write_atomically(&path, &bytes) {
                    log::warn!("could not save the customization state: {error}");
                }
            }
            Err(error) => log::warn!("could not encode the customization state: {error}"),
        }
    }

    fn write_error_files(&self) {
        let inner = self.lock();
        let Some(home) = &inner.home else { return };
        let mut failing: BTreeMap<PathBuf, String> = BTreeMap::new();
        for problem in &inner.problems {
            if problem.file.starts_with("mods/") {
                continue;
            }
            let path = home.join(&problem.file);
            let mut text = problem.messages.join("\n");
            if problem.kept_last_good {
                text.push_str(
                    "\n\nFontNest is still using the last version of this file that worked.",
                );
            }
            text.push('\n');
            failing.insert(path, text);
        }
        for folder in ["", "themes", "layouts", "specimens"] {
            for entry in list_all_errors(&home.join(folder)) {
                let document = entry.with_extension("");
                if !failing.contains_key(&document) {
                    let _ = fs::remove_file(&entry);
                }
            }
        }
        for (document, text) in failing {
            let error_path = PathBuf::from(format!("{}.error", document.display()));
            let current = fs::read_to_string(&error_path).ok();
            if current.as_deref() != Some(text.as_str()) {
                let _ = fs::write(&error_path, text);
            }
        }
    }
}

fn list_all_errors(folder: &Path) -> Vec<PathBuf> {
    fs::read_dir(folder)
        .map(|entries| {
            entries
                .filter_map(Result::ok)
                .map(|entry| entry.path())
                .filter(|path| {
                    path.extension()
                        .is_some_and(|extension| extension == "error")
                })
                .collect()
        })
        .unwrap_or_default()
}

fn handles_in(css: &str) -> Vec<String> {
    css.split("fontnest-theme")
        .skip(1)
        .filter_map(|rest| {
            rest.split_once('/')
                .map(|(_, after)| after.chars().take(40).collect::<String>())
        })
        .collect()
}

fn prepare_home(root: &Path) -> Option<PathBuf> {
    for folder in ["", "themes", "layouts", "specimens", "mods"] {
        let path = root.join(folder);
        if let Err(error) = fs::create_dir_all(&path) {
            log::warn!("could not create the customization folder: {error}");
            return None;
        }
        if !is_real_directory(&path) {
            log::warn!("the customization folder is a link; customization stays off");
            return None;
        }
    }
    for (relative, contents) in GUIDE_FILES.iter().chain(EXAMPLE_FILES.iter()) {
        let path = root.join(relative);
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if fs::read_to_string(&path).ok().as_deref() != Some(*contents) {
            if let Err(error) = write_atomically(&path, contents.as_bytes()) {
                log::warn!("could not write {relative}: {error}");
            }
        }
    }
    Some(root.to_owned())
}

fn relative_name(home: &Path, path: &Path) -> String {
    path.strip_prefix(home)
        .unwrap_or(path)
        .components()
        .map(|component| component.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("/")
}

fn read_themes(home: &Path, problems: &mut Vec<CustomizeProblem>) -> Vec<ThemeEntry> {
    let folder = home.join("themes");
    let mut entries = Vec::new();
    for path in list_entries(&folder, MAX_DOCUMENTS_PER_FOLDER) {
        let (stem, document_path, theme_folder) = if is_real_directory(&path) {
            let document = path.join("theme.json");
            if !document.exists() {
                continue;
            }
            (
                path.file_name()
                    .and_then(|name| name.to_str())
                    .map(ToOwned::to_owned),
                document,
                path.clone(),
            )
        } else if path
            .extension()
            .is_some_and(|extension| extension == "json")
        {
            (
                path.file_stem()
                    .and_then(|stem| stem.to_str())
                    .map(ToOwned::to_owned),
                path.clone(),
                folder.clone(),
            )
        } else {
            continue;
        };
        let file = relative_name(home, &document_path);
        let Some(stem) = stem.filter(|stem| is_document_stem(stem)) else {
            problems.push(CustomizeProblem {
                file,
                messages: vec!["rename this theme: names use letters, digits, spaces, dots, hyphens and underscores".to_owned()],
                kept_last_good: false,
            });
            continue;
        };
        let document = read_text(&document_path, MAX_DOCUMENT_BYTES)
            .map_err(|error| format!("this file {error}"))
            .and_then(|text| customize_theme::parse_document(&text));
        if let Err(message) = &document {
            problems.push(CustomizeProblem {
                file: file.clone(),
                messages: vec![message.clone()],
                kept_last_good: false,
            });
        }
        entries.push(ThemeEntry {
            id: format!("user:{stem}"),
            file,
            document_path,
            folder: theme_folder,
            document,
        });
    }
    entries
}

fn read_layouts(
    home: &Path,
    last_good: &mut HashMap<String, ResolvedLayout>,
    problems: &mut Vec<CustomizeProblem>,
) -> (BTreeMap<String, ResolvedLayout>, Vec<LayoutSummary>) {
    let mut layouts = BTreeMap::new();
    let mut names = Vec::new();
    for path in list_entries(&home.join("layouts"), MAX_DOCUMENTS_PER_FOLDER) {
        if path.extension().is_none_or(|extension| extension != "json") || is_real_directory(&path)
        {
            continue;
        }
        let file = relative_name(home, &path);
        let Some(stem) = path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .filter(|stem| is_document_stem(stem))
        else {
            problems.push(CustomizeProblem {
                file,
                messages: vec!["rename this layout: names use letters, digits, spaces, dots, hyphens and underscores".to_owned()],
                kept_last_good: false,
            });
            continue;
        };
        let id = format!("user:{stem}");
        let parsed = read_text(&path, MAX_DOCUMENT_BYTES)
            .map_err(|error| vec![format!("this file {error}")])
            .and_then(|text| customize_layout::parse(&id, &text));
        match parsed {
            Ok(layout) => {
                last_good.insert(id.clone(), layout.clone());
                names.push(LayoutSummary {
                    id: id.clone(),
                    name: layout.name.clone(),
                    description: layout.description.clone(),
                    builtin: false,
                });
                layouts.insert(id, layout);
            }
            Err(messages) => {
                let kept = last_good.get(&id).cloned();
                problems.push(CustomizeProblem {
                    file,
                    messages,
                    kept_last_good: kept.is_some(),
                });
                if let Some(layout) = kept {
                    names.push(LayoutSummary {
                        id: id.clone(),
                        name: layout.name.clone(),
                        description: layout.description.clone(),
                        builtin: false,
                    });
                    layouts.insert(id, layout);
                }
            }
        }
    }
    (layouts, names)
}

fn read_specimens(home: &Path, problems: &mut Vec<CustomizeProblem>) -> Vec<SpecimenTemplate> {
    let mut templates = customize_specimen::builtin_templates();
    for path in list_entries(&home.join("specimens"), MAX_DOCUMENTS_PER_FOLDER) {
        if path.extension().is_none_or(|extension| extension != "json") {
            continue;
        }
        let file = relative_name(home, &path);
        let Some(stem) = path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .filter(|stem| is_document_stem(stem))
        else {
            continue;
        };
        let parsed = read_text(&path, MAX_DOCUMENT_BYTES)
            .map_err(|error| vec![format!("this file {error}")])
            .and_then(|text| customize_specimen::parse(&format!("user:{stem}"), &text, false));
        match parsed {
            Ok(template) => templates.push(template),
            Err(messages) => problems.push(CustomizeProblem {
                file,
                messages,
                kept_last_good: false,
            }),
        }
    }
    templates
}

fn read_keys(
    home: &Path,
    last_good: &mut Option<ResolvedKeys>,
    problems: &mut Vec<CustomizeProblem>,
) -> ResolvedKeys {
    let path = home.join("keys.json");
    if !path.exists() {
        *last_good = None;
        return customize_keys::default_keys();
    }
    let parsed = read_text(&path, MAX_DOCUMENT_BYTES)
        .map_err(|error| format!("this file {error}"))
        .and_then(|text| customize_keys::parse(&text));
    match parsed {
        Ok(keys) => {
            if !keys.warnings.is_empty() {
                problems.push(CustomizeProblem {
                    file: "keys.json".to_owned(),
                    messages: keys.warnings.clone(),
                    kept_last_good: false,
                });
            }
            *last_good = Some(keys.clone());
            keys
        }
        Err(message) => {
            problems.push(CustomizeProblem {
                file: "keys.json".to_owned(),
                messages: vec![message],
                kept_last_good: last_good.is_some(),
            });
            last_good
                .clone()
                .unwrap_or_else(customize_keys::default_keys)
        }
    }
}

const STANDARD_LAYOUT_SOURCE: &str = r#"{
	"version": 1,
	"name": "Standard",
	"root": {
		"type": "row",
		"id": "root",
		"children": [
			{ "type": "navigation", "id": "navigation" },
			{ "type": "view", "id": "view", "size": { "weight": 1 } }
		]
	}
}
"#;

const FOCUS_LAYOUT_SOURCE: &str = r#"{
	"version": 1,
	"name": "Focus",
	"root": {
		"type": "row",
		"id": "root",
		"children": [{ "type": "view", "id": "view", "size": { "weight": 1 } }]
	}
}
"#;

fn builtin_layout_source(id: &str) -> Option<&'static str> {
    match id {
        customize_layout::BUILTIN_STANDARD_ID => Some(STANDARD_LAYOUT_SOURCE),
        customize_layout::BUILTIN_FOCUS_ID => Some(FOCUS_LAYOUT_SOURCE),
        _ => None,
    }
}

/// A theme that spells out every shipped token, so editing one means changing a value rather
/// than looking up its name.
fn starter_theme(name: &str) -> String {
    let shipped = customize_theme::shipped_tokens();
    let colors = |set: &customize_theme::TokenSet| {
        ColorToken::ALL
            .iter()
            .map(|token| {
                (
                    token.document_name(),
                    serde_json::Value::String(set.get(*token).css()),
                )
            })
            .collect::<serde_json::Map<_, _>>()
    };
    let document = serde_json::json!({
        "version": customize_theme::THEME_VERSION,
        "name": name,
        "description": "A copy of Quiet Ledger. Change any value; FontNest applies it when you save.",
        "clonedFrom": customize_theme::BUILTIN_THEME_ID,
        "light": { "colors": colors(&shipped.light) },
        "dark": { "colors": colors(&shipped.dark) }
    });
    let mut text = serde_json::to_string_pretty(&document).unwrap_or_default();
    text.push('\n');
    text
}

/// The document with a new name and a `clonedFrom` pointing at its source, or `None` when the
/// source does not parse as JSON.
fn renamed_copy(text: &str, name: &str, source: &str) -> Option<String> {
    let mut value: serde_json::Value = serde_json::from_str(text).ok()?;
    let object = value.as_object_mut()?;
    object.insert(
        "name".to_owned(),
        serde_json::Value::String(name.chars().take(64).collect()),
    );
    object.insert(
        "clonedFrom".to_owned(),
        serde_json::Value::String(source.to_owned()),
    );
    let mut text = serde_json::to_string_pretty(&value).ok()?;
    text.push('\n');
    Some(text)
}

/// `base`, or `base-2`, `base-3` and so on, whichever is not taken yet.
fn free_stem(folder: &Path, base: &str, extension: &str) -> String {
    let base: String = base
        .chars()
        .map(|character| {
            if character.is_alphanumeric() || matches!(character, '-' | '_') {
                character
            } else {
                '-'
            }
        })
        .take(56)
        .collect();
    let taken = |stem: &str| {
        let path = if extension.is_empty() {
            folder.join(stem)
        } else {
            folder.join(format!("{stem}.{extension}"))
        };
        path.exists()
    };
    if !taken(&base) {
        return base;
    }
    (2..1000)
        .map(|number| format!("{base}-{number}"))
        .find(|stem| !taken(stem))
        .unwrap_or_else(|| format!("{base}-{}", unix_seconds()))
}

fn copy_folder(source: &Path, target: &Path, depth: usize) -> io::Result<()> {
    fs::create_dir_all(target)?;
    for path in list_entries(source, 200) {
        let Some(name) = path.file_name() else {
            continue;
        };
        if is_real_directory(&path) {
            if depth > 0 {
                copy_folder(&path, &target.join(name), depth - 1)?;
            }
        } else if let Ok(bytes) = read_bounded(&path, crate::customize_assets::MAX_FONT_BYTES) {
            fs::write(target.join(name), bytes)?;
        }
    }
    Ok(())
}

fn unix_seconds() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or_default()
}

// ----- Watching -------------------------------------------------------------------------------

/// Whether a change at `path` is one the person made, rather than `FontNest`'s own writes.
fn is_watched_change(home: &Path, path: &Path) -> bool {
    let relative = relative_name(home, path);
    if relative.is_empty() {
        return false;
    }
    let name = relative.rsplit('/').next().unwrap_or_default();
    let own_file = GUIDE_FILES.iter().any(|(guide, _)| relative == *guide)
        || relative.starts_with("examples/")
        || has_extension(name, "error")
        || has_extension(name, "tmp")
        || name.starts_with("keys.json.reset-")
        || relative.contains("/.");
    !own_file
}

/// Watches the folder and calls `on_change` once things go quiet after a burst of edits.
/// The returned watcher stops watching when it is dropped.
#[must_use]
pub fn watch(
    home: &Path,
    on_change: impl Fn() + Send + 'static,
) -> Option<notify::RecommendedWatcher> {
    use notify::{RecursiveMode, Watcher};

    let (sender, receiver) = mpsc::sync_channel::<()>(64);
    let watched_home = home.to_owned();
    let mut watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
        let Ok(event) = event else { return };
        if event
            .paths
            .iter()
            .any(|path| is_watched_change(&watched_home, path))
        {
            // A full queue already holds a pending reload; dropping this one loses nothing.
            let _ = sender.try_send(());
        }
    })
    .map_err(|error| log::warn!("could not watch the customization folder: {error}"))
    .ok()?;
    watcher
        .watch(home, RecursiveMode::Recursive)
        .map_err(|error| log::warn!("could not watch the customization folder: {error}"))
        .ok()?;

    std::thread::Builder::new()
        .name("fontnest-customize-watch".to_owned())
        .spawn(move || {
            while receiver.recv().is_ok() {
                // Editors save in several steps; wait until the folder has been quiet.
                while receiver.recv_timeout(WATCH_QUIET_PERIOD).is_ok() {}
                on_change();
            }
        })
        .map_err(|error| log::warn!("could not start the customization watcher: {error}"))
        .ok()?;
    Some(watcher)
}

/// Keeps the watcher alive for the life of the app.
#[derive(Default)]
pub struct WatcherSlot(pub Mutex<Option<notify::RecommendedWatcher>>);

/// Shared handle the commands use.
pub type SharedCustomizer = Arc<Customizer>;

#[cfg(test)]
mod tests {
    use super::*;

    struct None_;
    impl customize_theme::ThemeAssets for None_ {
        fn image(&mut self, _: &str) -> Result<customize_theme::LoadedImage, String> {
            Err("not in a test".to_owned())
        }
        fn font(&mut self, _: &str) -> Result<customize_theme::LoadedFont, String> {
            Err("not in a test".to_owned())
        }
    }

    fn customizer(root: &Path) -> Customizer {
        Customizer::initialize(root, PreviewStore::default(), ThemeImageStore::default())
    }

    #[test]
    fn the_folder_is_created_with_its_guide_and_examples() {
        let directory = tempfile::tempdir().expect("a temporary directory");
        let customizer = customizer(directory.path());
        let home = customizer.home().expect("the folder exists");
        assert!(home.join("README.md").exists());
        assert!(home.join("fontnest.d.ts").exists());
        assert!(home.join("examples/mods/family-notes/main.js").exists());
        let snapshot = customizer.snapshot();
        assert!(snapshot.available);
        assert_eq!(snapshot.active_theme.id, customize_theme::BUILTIN_THEME_ID);
        assert!(snapshot.problems.is_empty(), "{:?}", snapshot.problems);
    }

    #[test]
    fn every_shipped_example_parses() {
        for (relative, text) in EXAMPLE_FILES {
            match relative {
                r if r.contains("/themes/") => {
                    let document = customize_theme::parse_document(text).expect(relative);
                    customize_theme::resolve("user:x", &document, &mut None_).expect(relative);
                }
                r if r.contains("/layouts/") => {
                    customize_layout::parse("user:x", text).expect(relative);
                }
                r if r.contains("/specimens/") => {
                    customize_specimen::parse("user:x", text, false).expect(relative);
                }
                r if r.ends_with("keys.json") => {
                    let keys = customize_keys::parse(text).expect(relative);
                    assert!(keys.warnings.is_empty(), "{:?}", keys.warnings);
                }
                r if r.ends_with("mod.json") => {
                    crate::mod_host::parse_manifest(text).expect(relative);
                }
                _ => {}
            }
        }
    }

    #[test]
    fn a_broken_theme_never_applies_and_says_why() {
        let directory = tempfile::tempdir().expect("a temporary directory");
        let customizer = customizer(directory.path());
        let home = customizer.home().expect("the folder exists");
        let theme = home.join("themes/mine.json");
        fs::write(
            &theme,
            r##"{ "version": 1, "name": "Mine", "dark": { "colors": { "accent": "#7aa7d8" } } }"##,
        )
        .expect("written");
        customizer.reload_documents();
        customizer
            .set_theme("user:mine")
            .expect("a valid theme applies");
        assert!(
            customizer
                .snapshot()
                .active_theme
                .css
                .contains("--color-accent: #7aa7d8;")
        );

        fs::write(
            &theme,
            r#"{ "version": 1, "name": "Mine", "dark": { "colours": {} } }"#,
        )
        .expect("written");
        customizer.reload_documents();
        let snapshot = customizer.snapshot();
        assert!(
            snapshot.active_theme.css.contains("#7aa7d8"),
            "the last good version stays"
        );
        assert!(
            snapshot
                .problems
                .iter()
                .any(|problem| problem.file == "themes/mine.json")
        );
        let error =
            fs::read_to_string(home.join("themes/mine.json.error")).expect("an .error file");
        assert!(error.contains("colours"));

        fs::write(
            &theme,
            r##"{ "version": 1, "name": "Mine", "dark": { "colors": { "accent": "#8ab0e0" } } }"##,
        )
        .expect("written");
        customizer.reload_documents();
        assert!(
            !home.join("themes/mine.json.error").exists(),
            "a fixed file loses its .error"
        );
    }

    #[test]
    fn choices_persist_and_a_newer_state_file_is_left_alone() {
        let directory = tempfile::tempdir().expect("a temporary directory");
        {
            let customizer = customizer(directory.path());
            customizer
                .set_layout(customize_layout::BUILTIN_FOCUS_ID)
                .expect("a shipped layout");
        }
        let customizer = customizer(directory.path());
        assert_eq!(
            customizer.snapshot().active_layout.id,
            customize_layout::BUILTIN_FOCUS_ID
        );

        let state = directory.path().join(STATE_FILE);
        fs::write(&state, r#"{ "version": 9, "somethingNew": true }"#).expect("written");
        let customizer = self::customizer(directory.path());
        assert!(customizer.snapshot().read_only);
        customizer
            .set_layout(customize_layout::BUILTIN_STANDARD_ID)
            .expect("still switches");
        assert!(
            fs::read_to_string(&state)
                .expect("present")
                .contains("somethingNew")
        );
    }

    #[test]
    fn duplicating_the_shipped_theme_spells_out_every_token() {
        let directory = tempfile::tempdir().expect("a temporary directory");
        let customizer = customizer(directory.path());
        let id = customizer
            .duplicate_theme(customize_theme::BUILTIN_THEME_ID)
            .expect("copied");
        customizer.reload_documents();
        customizer.set_theme(&id).expect("the copy is valid");
        let again = customizer.duplicate_theme(&id).expect("a copy of the copy");
        assert_ne!(id, again);
        let layout = customizer
            .duplicate_layout(customize_layout::BUILTIN_STANDARD_ID)
            .expect("copied");
        customizer.reload_documents();
        customizer.set_layout(&layout).expect("the copy is valid");
    }

    #[test]
    fn reset_sets_keys_aside_and_restores_the_shipped_look() {
        let directory = tempfile::tempdir().expect("a temporary directory");
        let customizer = customizer(directory.path());
        let home = customizer.home().expect("the folder exists");
        fs::write(
            home.join("keys.json"),
            r#"{ "version": 1, "bindings": { "/": null } }"#,
        )
        .expect("written");
        customizer
            .set_layout(customize_layout::BUILTIN_FOCUS_ID)
            .expect("switched");
        customizer.reload_documents();
        customizer.reset();
        let snapshot = customizer.snapshot();
        assert_eq!(
            snapshot.active_layout.id,
            customize_layout::BUILTIN_STANDARD_ID
        );
        assert!(!home.join("keys.json").exists());
        assert!(
            snapshot
                .keys
                .bindings
                .iter()
                .any(|binding| binding.chord.as_str() == "/")
        );
    }

    #[test]
    fn the_watcher_ignores_what_fontnest_writes_itself() {
        let home = Path::new("/home/customize");
        assert!(is_watched_change(home, &home.join("themes/a.json")));
        assert!(is_watched_change(home, &home.join("mods/notes/main.js")));
        assert!(!is_watched_change(home, &home.join("themes/a.json.error")));
        assert!(!is_watched_change(home, &home.join("README.md")));
        assert!(!is_watched_change(home, &home.join("examples/keys.json")));
        assert!(!is_watched_change(
            home,
            &home.join("layouts/.state/x.json")
        ));
    }

    #[cfg(unix)]
    #[test]
    fn links_are_refused() {
        let directory = tempfile::tempdir().expect("a temporary directory");
        let target = directory.path().join("target.json");
        fs::write(&target, "{}").expect("written");
        let link = directory.path().join("link.json");
        std::os::unix::fs::symlink(&target, &link).expect("linked");
        assert!(matches!(read_bounded(&link, 1024), Err(ReadError::Link)));
    }

    #[test]
    fn oversized_files_are_refused() {
        let directory = tempfile::tempdir().expect("a temporary directory");
        let path = directory.path().join("big.json");
        fs::write(&path, vec![b' '; 2048]).expect("written");
        assert!(matches!(
            read_bounded(&path, 1024),
            Err(ReadError::TooLarge(1))
        ));
    }
}
