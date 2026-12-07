//! Everything `FontNest` remembers between launches, owned by the application rather than by the
//! web view.
//!
//! These settings used to live in the web view's `localStorage`. That store belongs to the
//! browser engine, not to `FontNest`: it carries no version, it has no answer for a document that
//! comes back unreadable, and clearing the web view's data takes it with it. The catalogue ledger
//! next door has all three, and settings are worth the same care, so they are a document this
//! application writes, versions and repairs.
//!
//! What the interface stores inside `session` is deliberately not modelled here. A session is a
//! record of where somebody was in the interface, it changes with the interface, and giving it a
//! second definition in Rust would only mean keeping two copies of the same shape in step. It is
//! carried through as the object it is, and the frontend checks its own fields on the way in.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use ts_rs::TS;

use crate::versioned_document;

/// Sits beside the ledger and the window rectangle in the application data directory.
const PREFERENCES_FILE_NAME: &str = "preferences.json";

/// Bumped when the stored shape changes in a way an older build could not read.
const SCHEMA_VERSION: u32 = 1;

/// A specimen long enough to be a paste accident is not worth carrying between launches.
const MAX_PREVIEW_TEXT: usize = 2_000;

/// More saved previews than anyone pinned by hand, and a bound on what a hand-edited file can
/// make the interface render.
const MAX_PINNED_FAMILIES: usize = 500;

/// Longer than any version `FontNest` has carried or will; `0.1.5`, `1.12.0-beta.3`.
const MAX_RELEASE_LENGTH: usize = 32;

/// Far more than a session needs: it holds a view, a selection, a search, a few filters and some
/// numbers, a few hundred bytes in all.
const MAX_SESSION_BYTES: usize = 16 * 1024;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/bindings/")]
pub enum ThemePreference {
    /// Follow the operating system.
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/bindings/")]
pub enum DensityPreference {
    #[default]
    Comfortable,
    Compact,
}

/// The settings themselves. Every field carries a default, so a document written by an older
/// build, or one somebody trimmed by hand, still loads: the missing parts simply are not set.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[ts(export, export_to = "../../src/lib/bindings/")]
// Each flag is its own on/off setting, stored as a JSON boolean that documents already on disk use.
#[allow(clippy::struct_excessive_bools)]
pub struct Preferences {
    pub theme: ThemePreference,
    pub density: DensityPreference,
    pub focus_outlines: bool,
    pub preview_text: String,
    pub sidebar_collapsed: bool,
    /// Whether the catalogue views' controls panel, on the right, is folded down to its rail.
    pub controls_collapsed: bool,
    /// The saved previews, in the order the navigation shows them. Each is an installed family's
    /// ID or a Discover family's; the interface tells them apart by shape and drops any other.
    pub pinned_family_ids: Vec<String>,
    /// Whether pressing Install on a Discover row, or in the preview of a Discover family,
    /// installs the whole family straight away instead of opening the review first. Off until
    /// the person turns it on in Settings.
    pub quick_install: bool,
    /// The version whose release notes were last shown, so What's new is offered once per update.
    /// `None` until a first launch records the version it started on.
    pub last_seen_release: Option<String>,
    /// Where the interface was: the view, the selection, the filters, the scroll position. Stored
    /// as it arrives and handed back the same way; see the note at the top of this file.
    #[ts(type = "Record<string, unknown> | null")]
    pub session: Option<Map<String, Value>>,
}

impl Preferences {
    /// Trims anything a hand-edited or corrupted document could otherwise make the interface
    /// carry: an enormous specimen, or more saved previews than a person could have pinned.
    fn bounded(mut self) -> Self {
        if self.preview_text.chars().count() > MAX_PREVIEW_TEXT {
            self.preview_text = self.preview_text.chars().take(MAX_PREVIEW_TEXT).collect();
        }
        self.pinned_family_ids.truncate(MAX_PINNED_FAMILIES);
        // A version is compared, never shown or followed, so anything that is not one is
        // forgotten rather than trimmed into something that looks like one.
        if self
            .last_seen_release
            .as_deref()
            .is_some_and(|release| !is_release_version(release))
        {
            self.last_seen_release = None;
        }
        self
    }
}

/// Whether `value` has the shape of a version: digits and letters joined by dots, dashes or a
/// plus, short enough to be one.
fn is_release_version(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= MAX_RELEASE_LENGTH
        && value.starts_with(|first: char| first.is_ascii_digit())
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'+'))
}

/// Whether the session the interface sent is small enough to keep.
///
/// The typed settings are trimmed on the way to disk, but the session is stored as the object it
/// arrives as, so its size is checked as a whole: a session this large is not one the interface
/// wrote, and it is refused rather than cut somewhere arbitrary.
#[must_use]
pub fn session_is_within_bounds(preferences: &Preferences) -> bool {
    preferences.session.as_ref().is_none_or(|session| {
        serde_json::to_vec(session).is_ok_and(|bytes| bytes.len() <= MAX_SESSION_BYTES)
    })
}

/// Why the settings on disk could not be used, when that happens.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/bindings/")]
pub enum PreferencesRecovery {
    /// The document could not be parsed. It is kept, under another name, and defaults are used.
    Unreadable,
    /// The document was written by a newer build. It is left exactly as found, and this build
    /// does not write over it, so changes made in this session last until it quits.
    NewerVersion,
}

/// What a load produced: the settings to use, and whether anything had to be recovered from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/bindings/")]
pub struct LoadedPreferences {
    pub preferences: Preferences,
    /// `None` on an ordinary load, including the first launch, when there is simply no document.
    pub recovery: Option<PreferencesRecovery>,
}

/// The stored document. The version rides alongside the settings so a shape from a later build
/// can be recognized rather than misread.
#[derive(Serialize, Deserialize)]
struct StoredPreferences {
    version: u32,
    #[serde(flatten)]
    preferences: Preferences,
}

#[must_use]
pub fn preferences_path(app_data_dir: &Path) -> PathBuf {
    app_data_dir.join(PREFERENCES_FILE_NAME)
}

/// Why the settings could not be written.
#[derive(Debug, thiserror::Error)]
pub enum SaveError {
    /// The document on disk belongs to a newer build, and this one does not write over it.
    #[error("the settings were written by a newer FontNest, so this build leaves them alone")]
    NewerVersion,
    #[error(transparent)]
    Io(#[from] io::Error),
}

/// Reads the settings, repairing rather than refusing.
///
/// A missing document is the first launch and is not a failure. A document that cannot be parsed
/// is moved aside instead of deleted, so somebody can still look at what was in it, and defaults
/// take over. A document from a newer build is left exactly where it is, and [`save`] will not
/// write over it either: that would destroy settings the newer build still expects to find.
#[must_use]
pub fn load(app_data_dir: &Path) -> LoadedPreferences {
    let path = preferences_path(app_data_dir);
    let Ok(contents) = fs::read_to_string(&path) else {
        return LoadedPreferences {
            preferences: Preferences::default(),
            recovery: None,
        };
    };

    // Asked before the document is parsed, because a newer build may have changed the shape into
    // one this build cannot read, and an unreadable document is moved aside.
    if versioned_document::declared_version(&contents)
        .is_some_and(|version| version > SCHEMA_VERSION)
    {
        return LoadedPreferences {
            preferences: Preferences::default(),
            recovery: Some(PreferencesRecovery::NewerVersion),
        };
    }

    match serde_json::from_str::<StoredPreferences>(&contents) {
        // This build's version or an older one. Every field carries a default, so an older shape
        // still reads, and the next save writes it forward at the current version.
        Ok(stored) => LoadedPreferences {
            preferences: stored.preferences.bounded(),
            recovery: None,
        },
        Err(error) => {
            log::warn!("FontNest could not read its settings ({error}); starting from defaults.");
            let kept = path.with_extension("json.unreadable");
            if let Err(error) = fs::rename(&path, &kept) {
                log::warn!("FontNest could not set the unreadable settings aside: {error}");
            }
            LoadedPreferences {
                preferences: Preferences::default(),
                recovery: Some(PreferencesRecovery::Unreadable),
            }
        }
    }
}

/// Writes the settings through a temporary file, so an interrupted write cannot leave a document
/// that the next launch has to recover from.
///
/// # Errors
///
/// Returns [`SaveError::NewerVersion`] without touching anything when the document on disk was
/// written by a newer build, and the underlying I/O error when the directory cannot be created or
/// the document cannot be written or renamed into place.
pub fn save(app_data_dir: &Path, preferences: &Preferences) -> Result<(), SaveError> {
    let path = preferences_path(app_data_dir);
    // Checked here rather than trusted to the interface, so no caller can write over it.
    if versioned_document::written_by_newer_build(&path, SCHEMA_VERSION) {
        return Err(SaveError::NewerVersion);
    }

    fs::create_dir_all(app_data_dir)?;
    let document = serde_json::to_string_pretty(&StoredPreferences {
        version: SCHEMA_VERSION,
        preferences: preferences.clone().bounded(),
    })
    .map_err(io::Error::other)?;

    let temporary = path.with_extension("json.tmp");
    fs::write(&temporary, document)?;
    fs::rename(&temporary, &path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{
        DensityPreference, MAX_PINNED_FAMILIES, MAX_PREVIEW_TEXT, MAX_SESSION_BYTES, Preferences,
        PreferencesRecovery, SCHEMA_VERSION, SaveError, ThemePreference, load, preferences_path,
        save, session_is_within_bounds,
    };
    use serde_json::{Map, Value, json};
    use std::fs;
    use tempfile::tempdir;

    fn a_session() -> Map<String, Value> {
        json!({ "view": "discover", "scrollTop": 240 })
            .as_object()
            .expect("an object")
            .clone()
    }

    fn settings() -> Preferences {
        Preferences {
            theme: ThemePreference::Dark,
            density: DensityPreference::Compact,
            focus_outlines: true,
            preview_text: "Hamburgefonstiv".to_owned(),
            sidebar_collapsed: true,
            controls_collapsed: true,
            pinned_family_ids: vec!["family:0123".to_owned()],
            quick_install: true,
            last_seen_release: Some("0.1.5".to_owned()),
            session: Some(a_session()),
        }
    }

    #[test]
    fn settings_read_back_as_they_were_written() {
        let directory = tempdir().expect("a temporary directory");

        save(directory.path(), &settings()).expect("the settings write");
        let loaded = load(directory.path());

        assert_eq!(loaded.preferences, settings());
        assert_eq!(loaded.recovery, None);
    }

    #[test]
    fn a_first_launch_starts_from_defaults_without_calling_it_a_failure() {
        let directory = tempdir().expect("a temporary directory");

        let loaded = load(directory.path());

        assert_eq!(loaded.preferences, Preferences::default());
        assert_eq!(loaded.recovery, None);
    }

    // The interface owns what a session means, so the store carries it through untouched.
    #[test]
    fn a_session_survives_without_the_store_understanding_it() {
        let directory = tempdir().expect("a temporary directory");
        let exotic = json!({ "view": "discover", "somethingNewer": { "nested": [1, 2, 3] } })
            .as_object()
            .expect("an object")
            .clone();

        save(
            directory.path(),
            &Preferences {
                session: Some(exotic.clone()),
                ..Preferences::default()
            },
        )
        .expect("the settings write");

        assert_eq!(load(directory.path()).preferences.session, Some(exotic));
    }

    #[test]
    fn a_document_missing_fields_fills_them_with_defaults() {
        let directory = tempdir().expect("a temporary directory");
        fs::write(
            preferences_path(directory.path()),
            r#"{"version":1,"theme":"dark"}"#,
        )
        .expect("the fixture writes");

        let loaded = load(directory.path());

        assert_eq!(loaded.preferences.theme, ThemePreference::Dark);
        assert_eq!(loaded.preferences.density, DensityPreference::Comfortable);
        assert_eq!(loaded.preferences.pinned_family_ids, Vec::<String>::new());
        // Settings saved before Quick install existed keep the review in front of every install.
        assert!(!loaded.preferences.quick_install);
        assert_eq!(loaded.recovery, None);
    }

    #[test]
    fn an_unreadable_document_is_set_aside_and_defaults_take_over() {
        let directory = tempdir().expect("a temporary directory");
        let path = preferences_path(directory.path());
        fs::write(&path, r#"{"version":1,"theme":"da"#).expect("the fixture writes");

        let loaded = load(directory.path());

        assert_eq!(loaded.preferences, Preferences::default());
        assert_eq!(loaded.recovery, Some(PreferencesRecovery::Unreadable));
        assert!(!path.exists(), "the unreadable document is moved aside");
        assert!(
            path.with_extension("json.unreadable").exists(),
            "and kept rather than deleted"
        );
    }

    #[test]
    fn a_document_from_a_newer_build_is_left_exactly_as_found() {
        let directory = tempdir().expect("a temporary directory");
        let path = preferences_path(directory.path());
        let document = format!(r#"{{"version":{},"theme":"dark"}}"#, SCHEMA_VERSION + 1);
        fs::write(&path, &document).expect("the fixture writes");

        let loaded = load(directory.path());

        assert_eq!(loaded.preferences, Preferences::default());
        assert_eq!(loaded.recovery, Some(PreferencesRecovery::NewerVersion));
        assert_eq!(
            fs::read_to_string(&path).expect("the document is still there"),
            document
        );
    }

    // Loading left a newer build's settings alone, but the interface saves within moments of
    // starting, and that save used to write this build's defaults over them.
    #[test]
    fn a_save_never_writes_over_a_document_from_a_newer_build() {
        let directory = tempdir().expect("a temporary directory");
        let path = preferences_path(directory.path());
        let document = format!(r#"{{"version":{},"theme":"dark"}}"#, SCHEMA_VERSION + 1);
        fs::write(&path, &document).expect("the fixture writes");

        let refusal = save(directory.path(), &settings()).expect_err("the newer document stays");

        assert!(matches!(refusal, SaveError::NewerVersion));
        assert_eq!(
            fs::read_to_string(&path).expect("the document is still there"),
            document,
            "byte for byte"
        );
        assert!(
            !path.with_extension("json.tmp").exists(),
            "and nothing was half written beside it"
        );
    }

    // A newer build can change the shape, not just the number. This build must still recognize
    // whose document it is instead of calling it unreadable and moving it aside.
    #[test]
    fn a_newer_document_in_a_shape_this_build_cannot_read_is_still_left_alone() {
        let directory = tempdir().expect("a temporary directory");
        let path = preferences_path(directory.path());
        let document = format!(
            r#"{{"version":{},"theme":"sepia","density":{{"rows":3}}}}"#,
            SCHEMA_VERSION + 1
        );
        fs::write(&path, &document).expect("the fixture writes");

        let loaded = load(directory.path());

        assert_eq!(loaded.preferences, Preferences::default());
        assert_eq!(loaded.recovery, Some(PreferencesRecovery::NewerVersion));
        assert_eq!(
            fs::read_to_string(&path).expect("the document is still where it was"),
            document
        );
        assert!(!path.with_extension("json.unreadable").exists());
    }

    // An older stamp is not a newer one. Every field has a default, so it loads, and the next save
    // writes it forward.
    #[test]
    fn a_document_stamped_with_an_older_version_still_loads() {
        let directory = tempdir().expect("a temporary directory");
        fs::write(
            preferences_path(directory.path()),
            r#"{"version":0,"theme":"dark"}"#,
        )
        .expect("the fixture writes");

        let loaded = load(directory.path());

        assert_eq!(loaded.preferences.theme, ThemePreference::Dark);
        assert_eq!(loaded.recovery, None);
        save(directory.path(), &loaded.preferences).expect("the settings write");
        assert!(
            fs::read_to_string(preferences_path(directory.path()))
                .expect("the document")
                .contains(&format!(r#""version": {SCHEMA_VERSION}"#)),
            "at the current version"
        );
    }

    #[test]
    fn an_enormous_specimen_is_cut_to_something_the_interface_can_render() {
        let directory = tempdir().expect("a temporary directory");
        save(
            directory.path(),
            &Preferences {
                preview_text: "n".repeat(MAX_PREVIEW_TEXT + 500),
                pinned_family_ids: vec!["family:0123".to_owned(); MAX_PINNED_FAMILIES + 50],
                ..Preferences::default()
            },
        )
        .expect("the settings write");

        let loaded = load(directory.path());

        assert_eq!(
            loaded.preferences.preview_text.chars().count(),
            MAX_PREVIEW_TEXT
        );
        assert_eq!(
            loaded.preferences.pinned_family_ids.len(),
            MAX_PINNED_FAMILIES
        );
    }

    #[test]
    fn saving_twice_leaves_one_document_and_no_temporary_file() {
        let directory = tempdir().expect("a temporary directory");

        save(directory.path(), &Preferences::default()).expect("the first write");
        save(directory.path(), &settings()).expect("the second write");

        let left = fs::read_dir(directory.path())
            .expect("the directory lists")
            .filter_map(Result::ok)
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect::<Vec<_>>();

        assert_eq!(left, vec!["preferences.json".to_owned()]);
        assert_eq!(load(directory.path()).preferences, settings());
    }

    // Recovering has to leave somewhere to write to, or the next save fails too.
    #[test]
    fn settings_can_be_written_again_after_a_recovery() {
        let directory = tempdir().expect("a temporary directory");
        fs::write(preferences_path(directory.path()), "not json at all").expect("the fixture");

        assert_eq!(
            load(directory.path()).recovery,
            Some(PreferencesRecovery::Unreadable)
        );
        save(directory.path(), &settings()).expect("the settings write");

        assert_eq!(load(directory.path()).preferences, settings());
    }

    #[test]
    fn an_ordinary_session_or_none_is_within_bounds() {
        assert!(session_is_within_bounds(&settings()));
        assert!(session_is_within_bounds(&Preferences::default()));
    }

    // The session is the one part stored as it arrives, so it is the one part a window could use
    // to fill the disk through the settings file.
    #[test]
    fn a_session_too_large_to_be_the_interfaces_is_refused() {
        let mut session = a_session();
        session.insert(
            "padding".to_owned(),
            Value::String("x".repeat(MAX_SESSION_BYTES)),
        );
        let preferences = Preferences {
            session: Some(session),
            ..settings()
        };

        assert!(!session_is_within_bounds(&preferences));
    }

    // The version only decides whether What's new is offered, so a value that is not a version is
    // dropped on the way in, and the interface treats that like a first launch.
    #[test]
    fn a_last_seen_release_that_is_not_a_version_is_forgotten() {
        let directory = tempdir().expect("a temporary directory");
        for bad in ["", "latest", "1.0.0<script>", &"9".repeat(40)] {
            let stored = Preferences {
                last_seen_release: Some(bad.to_owned()),
                ..settings()
            };
            save(directory.path(), &stored).expect("the settings write");

            assert_eq!(
                load(directory.path()).preferences.last_seen_release,
                None,
                "{bad:?} should not survive"
            );
        }

        save(directory.path(), &settings()).expect("the settings write");
        assert_eq!(
            load(directory.path())
                .preferences
                .last_seen_release
                .as_deref(),
            Some("0.1.5")
        );
    }
}
