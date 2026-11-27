//! Mods: small JavaScript programs in `mods/<name>/` that draw a panel in the window.
//!
//! A mod runs inside Rust, in its own `QuickJS` runtime on one dedicated thread, and has no
//! authority of its own. There is no file, network, process or IPC access in the engine at all.
//! The module loader knows two things: the `fontnest` helpers, and the mod's own `.js` files,
//! which Rust read and size-checked before the runtime started. Each runtime has a memory cap and
//! a stack cap, and an interrupt handler stops any call that runs past its time budget.
//!
//! What a mod can reach is what its `mod.json` asks for and the person approved when enabling
//! it: the catalogue as summaries keyed by opaque ID (never paths or bytes), the selection,
//! navigation, a small store of its own, and a list of commands it may request. Requests are
//! returned to the web view as intents and only from a click handler, and a font-changing
//! command only ever opens the same review the person would open themselves.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use rquickjs::function::Opt;
use rquickjs::loader::{Loader, Resolver};
use rquickjs::module::Declared;
use rquickjs::{Context, Ctx, Exception, Function, Module, Object, Persistent, Runtime, Value};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use ts_rs::TS;

use crate::customize::{self, ModApproval};
use crate::customize_keys::CommandId;
use crate::customize_layout::{ModPlace, is_mod_name};
use crate::customize_theme::{Appearance, TokenSet};
use crate::dto::{FontCatalogue, FontOrigin};
use crate::font_identity::{IdentityKind, is_well_formed};
use crate::mod_view::{self, ActionTable, EventKind, ModNode};

pub const MANIFEST_VERSION: u32 = 1;
const MAX_MANIFEST_BYTES: u64 = 64 * 1024;
const MAX_SCRIPT_BYTES: u64 = 256 * 1024;
const MAX_SCRIPTS_TOTAL: u64 = 1024 * 1024;
const MAX_SCRIPT_FILES: usize = 32;
const MAX_MODS: usize = 32;
const MAX_TREE_JSON: usize = 2 * 1024 * 1024;
const MEMORY_LIMIT: usize = 32 * 1024 * 1024;
const STACK_LIMIT: usize = 1024 * 1024;
const LOAD_BUDGET: Duration = Duration::from_millis(500);
const RENDER_BUDGET: Duration = Duration::from_millis(100);
const EVENT_BUDGET: Duration = Duration::from_millis(250);
const STORAGE_LIMIT: usize = 256 * 1024;
const REPLY_TIMEOUT: Duration = Duration::from_secs(3);
const PRELUDE: &str = include_str!("../resources/customize/fontnest-prelude.js");

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../src/lib/bindings/")]
pub enum Capability {
    #[serde(rename = "catalogue.read")]
    CatalogueRead,
    #[serde(rename = "selection.read")]
    SelectionRead,
    #[serde(rename = "selection.write")]
    SelectionWrite,
    #[serde(rename = "navigate")]
    Navigate,
    #[serde(rename = "storage")]
    Storage,
    #[serde(rename = "request")]
    Request,
}

impl Capability {
    const fn name(self) -> &'static str {
        match self {
            Self::CatalogueRead => "catalogue.read",
            Self::SelectionRead => "selection.read",
            Self::SelectionWrite => "selection.write",
            Self::Navigate => "navigate",
            Self::Storage => "storage",
            Self::Request => "request",
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Manifest {
    pub version: u32,
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub author: Option<String>,
    /// The mod's own release, for people; `FontNest` does not read it.
    #[serde(default)]
    pub release: Option<String>,
    #[serde(default = "default_entry")]
    pub entry: String,
    #[serde(default)]
    pub place: ModPlace,
    #[serde(default)]
    pub capabilities: Vec<Capability>,
    #[serde(default)]
    pub palette: Vec<ModPaletteEntry>,
    #[serde(default, rename = "$schema")]
    #[allow(dead_code)]
    // Accepted so editors can point at a schema; FontNest does not read it.
    pub schema: Option<String>,
}

fn default_entry() -> String {
    "main.js".to_owned()
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, TS)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/bindings/")]
pub struct ModPaletteEntry {
    pub title: String,
    pub action: String,
}

/// Parses and checks a `mod.json`.
///
/// # Errors
///
/// Says what is wrong with it.
pub fn parse_manifest(text: &str) -> Result<Manifest, String> {
    let manifest: Manifest = serde_json::from_str(text).map_err(|error| error.to_string())?;
    if manifest.version != MANIFEST_VERSION {
        return Err(format!(
            "mod.json says version {}, and this FontNest reads version {MANIFEST_VERSION}",
            manifest.version
        ));
    }
    let name = manifest.name.trim();
    if name.is_empty() || name.chars().count() > 64 {
        return Err("`name` must be 1 to 64 characters".to_owned());
    }
    for (field, value, limit) in [
        ("description", &manifest.description, 280),
        ("author", &manifest.author, 64),
        ("release", &manifest.release, 32),
    ] {
        if value
            .as_ref()
            .is_some_and(|value| value.chars().count() > limit)
        {
            return Err(format!("`{field}` is longer than {limit} characters"));
        }
    }
    if !is_script_path(&manifest.entry) {
        return Err("`entry` must name a .js file inside the mod's folder".to_owned());
    }
    if manifest.palette.len() > 16 {
        return Err("a mod can add at most 16 palette entries".to_owned());
    }
    for entry in &manifest.palette {
        if entry.title.trim().is_empty()
            || entry.title.chars().count() > 80
            || entry.action.is_empty()
            || entry.action.chars().count() > 64
        {
            return Err(
                "palette entries need a title of up to 80 characters and an action of up to 64"
                    .to_owned(),
            );
        }
    }
    Ok(manifest)
}

fn is_script_path(path: &str) -> bool {
    let parts: Vec<&str> = path.split('/').collect();
    customize::has_extension(path, "js")
        && parts.len() <= 3
        && parts.iter().all(|part| {
            !part.is_empty()
                && !part.starts_with('.')
                && part.chars().all(|character| {
                    character.is_ascii_alphanumeric() || matches!(character, '-' | '_' | '.')
                })
        })
}

// ----- What crosses to the web view -----------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/bindings/")]
pub struct ModSummary {
    pub name: String,
    pub title: String,
    pub description: Option<String>,
    pub author: Option<String>,
    pub release: Option<String>,
    pub place: ModPlace,
    pub requested: Vec<Capability>,
    pub granted: Vec<Capability>,
    pub enabled: bool,
    /// Whether code is loaded and running, possibly an older version than the files on disk.
    pub running: bool,
    /// The mod asks for capabilities the person has not approved yet.
    pub needs_approval: bool,
    pub problem: Option<String>,
    pub palette: Vec<ModPaletteEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/bindings/")]
pub struct ModContext {
    pub appearance: Appearance,
    pub view: String,
    pub selected_family_id: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/bindings/")]
pub enum ModEventKind {
    Click,
    Change,
    Input,
    Submit,
    Palette,
}

#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/bindings/")]
pub struct ModEvent {
    pub kind: ModEventKind,
    /// The control's id; empty for a palette entry.
    pub node_id: String,
    pub action: String,
    #[ts(type = "string | boolean | null")]
    pub value: Option<serde_json::Value>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(tag = "type", rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/bindings/")]
pub enum ModIntent {
    #[serde(rename_all = "camelCase")]
    Select {
        family_id: String,
    },
    Navigate {
        view: String,
    },
    #[serde(rename_all = "camelCase")]
    Preview {
        family_id: String,
    },
    Request {
        command: CommandId,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/bindings/")]
pub struct ModRender {
    pub name: String,
    pub tree: Option<ModNode>,
    pub warnings: Vec<String>,
    pub problem: Option<String>,
    pub intents: Vec<ModIntent>,
}

impl ModRender {
    fn failed(name: &str, problem: String) -> Self {
        Self {
            name: name.to_owned(),
            tree: None,
            warnings: Vec::new(),
            problem: Some(problem),
            intents: Vec::new(),
        }
    }
}

// ----- The catalogue a mod may read -----------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModFace {
    id: String,
    style_name: String,
    weight: u16,
    style: String,
    origin: FontOrigin,
    variable: bool,
}

/// A family as a mod sees it: names and traits, keyed by opaque ID. No file names, no paths.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModFamily {
    id: String,
    name: String,
    face_count: u32,
    styles: Vec<String>,
    weights: Vec<u16>,
    formats: Vec<String>,
    origins: Vec<FontOrigin>,
    monospaced: bool,
    variable: bool,
    has_conflict: bool,
    faces: Vec<ModFace>,
}

impl ModFamily {
    #[must_use]
    pub fn from_catalogue(catalogue: &FontCatalogue) -> Vec<Self> {
        catalogue
            .families
            .iter()
            .map(|family| Self {
                id: family.id.clone(),
                name: family.name.clone(),
                face_count: family.face_count,
                styles: family.styles.clone(),
                weights: family.weights.clone(),
                formats: family.formats.clone(),
                origins: family.origins.clone(),
                monospaced: family.monospaced,
                variable: family.variable,
                has_conflict: family.has_conflict,
                faces: family
                    .faces
                    .iter()
                    .map(|face| ModFace {
                        id: face.id.clone(),
                        style_name: face.style_name.clone(),
                        weight: face.weight,
                        style: face.style.clone(),
                        origin: face.origin,
                        variable: face.variable,
                    })
                    .collect(),
            })
            .collect()
    }
}

type SharedCatalogue = Arc<RwLock<Arc<Vec<ModFamily>>>>;

#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
struct FamilyQuery {
    query: Option<String>,
    origin: Option<FontOrigin>,
    variable: Option<bool>,
    monospaced: Option<bool>,
    conflicts: Option<bool>,
    limit: Option<usize>,
    offset: Option<usize>,
}

// ----- The host -------------------------------------------------------------------------------

enum Job {
    Reload {
        home: Option<PathBuf>,
        approvals: BTreeMap<String, ModApproval>,
        reply: mpsc::Sender<Vec<ModSummary>>,
    },
    Theme {
        light: TokenSet,
        dark: TokenSet,
    },
    Render {
        name: String,
        context: ModContext,
        reply: mpsc::Sender<ModRender>,
    },
    Event {
        name: String,
        event: ModEvent,
        context: ModContext,
        reply: mpsc::Sender<ModRender>,
    },
}

/// The handle the rest of `FontNest` uses. Cheap to clone; every call goes to the mod thread.
#[derive(Clone)]
pub struct ModHost {
    jobs: SyncSender<Job>,
    catalogue: SharedCatalogue,
}

impl ModHost {
    /// Starts the mod thread. Mod storage lives in `<app data>/mod-data/`.
    #[must_use]
    pub fn start(app_data: &Path, light: TokenSet, dark: TokenSet) -> Self {
        let (jobs, receiver) = mpsc::sync_channel(64);
        let catalogue: SharedCatalogue = Arc::default();
        let shared = Arc::clone(&catalogue);
        let storage_dir = app_data.join("mod-data");
        let spawned = std::thread::Builder::new()
            .name("fontnest-mods".to_owned())
            .spawn(move || Host::new(shared, storage_dir, light, dark).run(&receiver));
        if let Err(error) = spawned {
            log::error!("could not start the mod thread; mods stay off: {error}");
        }
        Self { jobs, catalogue }
    }

    /// Gives mods the catalogue from the latest scan.
    pub fn set_catalogue(&self, catalogue: &FontCatalogue) {
        let families = Arc::new(ModFamily::from_catalogue(catalogue));
        let mut current = self
            .catalogue
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *current = families;
    }

    /// Tells mods the active theme's colors, which contrast warnings are measured against.
    pub fn set_theme(&self, light: TokenSet, dark: TokenSet) {
        let _ = self.jobs.try_send(Job::Theme { light, dark });
    }

    /// Re-reads every mod folder. Blocks until the mod thread answers.
    #[must_use]
    pub fn reload(
        &self,
        home: Option<PathBuf>,
        approvals: BTreeMap<String, ModApproval>,
    ) -> Vec<ModSummary> {
        let (reply, answer) = mpsc::channel();
        if self
            .jobs
            .send(Job::Reload {
                home,
                approvals,
                reply,
            })
            .is_err()
        {
            return Vec::new();
        }
        answer.recv_timeout(REPLY_TIMEOUT * 4).unwrap_or_default()
    }

    /// Renders a mod's panel.
    #[must_use]
    pub fn render(&self, name: &str, context: ModContext) -> ModRender {
        let (reply, answer) = mpsc::channel();
        let job = Job::Render {
            name: name.to_owned(),
            context,
            reply,
        };
        self.ask(name, job, &answer)
    }

    /// Delivers a click, toggle or edit to a mod, then renders it again.
    #[must_use]
    pub fn dispatch(&self, name: &str, event: ModEvent, context: ModContext) -> ModRender {
        let (reply, answer) = mpsc::channel();
        let job = Job::Event {
            name: name.to_owned(),
            event,
            context,
            reply,
        };
        self.ask(name, job, &answer)
    }

    fn ask(&self, name: &str, job: Job, answer: &Receiver<ModRender>) -> ModRender {
        if self.jobs.send(job).is_err() {
            return ModRender::failed(name, "mods are not running".to_owned());
        }
        answer.recv_timeout(REPLY_TIMEOUT).unwrap_or_else(|_| {
            ModRender::failed(name, "the mod did not answer in time".to_owned())
        })
    }
}

struct Host {
    instances: BTreeMap<String, Instance>,
    summaries: BTreeMap<String, ModSummary>,
    catalogue: SharedCatalogue,
    storage_dir: PathBuf,
    light: TokenSet,
    dark: TokenSet,
}

/// One mod's runtime. Field order matters: values kept alive across calls must be dropped
/// before the context and the runtime that own them, and struct fields drop top to bottom.
struct Instance {
    exports: Persistent<Object<'static>>,
    state: Persistent<Object<'static>>,
    context: Context,
    runtime: Runtime,
    digest: String,
    granted: Vec<Capability>,
    palette: Vec<ModPaletteEntry>,
    deadline: Rc<Cell<Option<Instant>>>,
    actions: ActionTable,
    storage: Rc<RefCell<Storage>>,
}

impl Host {
    fn new(
        catalogue: SharedCatalogue,
        storage_dir: PathBuf,
        light: TokenSet,
        dark: TokenSet,
    ) -> Self {
        Self {
            instances: BTreeMap::new(),
            summaries: BTreeMap::new(),
            catalogue,
            storage_dir,
            light,
            dark,
        }
    }

    fn run(mut self, jobs: &Receiver<Job>) {
        while let Ok(job) = jobs.recv() {
            match job {
                Job::Reload {
                    home,
                    approvals,
                    reply,
                } => {
                    self.reload(home.as_deref(), &approvals);
                    let _ = reply.send(self.summaries.values().cloned().collect());
                }
                Job::Theme { light, dark } => {
                    self.light = light;
                    self.dark = dark;
                }
                Job::Render {
                    name,
                    context,
                    reply,
                } => {
                    let _ = reply.send(self.render(&name, &context));
                }
                Job::Event {
                    name,
                    event,
                    context,
                    reply,
                } => {
                    let _ = reply.send(self.event(&name, &event, &context));
                }
            }
        }
    }

    fn reload(&mut self, home: Option<&Path>, approvals: &BTreeMap<String, ModApproval>) {
        let mut seen = Vec::new();
        let folders = home
            .map(|home| customize::list_entries(&home.join("mods"), MAX_MODS))
            .unwrap_or_default();
        for folder in folders {
            if !customize::is_real_directory(&folder) {
                continue;
            }
            let Some(name) = folder
                .file_name()
                .and_then(|name| name.to_str())
                .map(ToOwned::to_owned)
            else {
                continue;
            };
            seen.push(name.clone());
            let summary = self.reload_one(&name, &folder, approvals.get(&name));
            self.summaries.insert(name, summary);
        }
        self.summaries.retain(|name, _| seen.contains(name));
        self.instances.retain(|name, _| seen.contains(name));
    }

    fn reload_one(
        &mut self,
        name: &str,
        folder: &Path,
        approval: Option<&ModApproval>,
    ) -> ModSummary {
        let mut summary = ModSummary {
            name: name.to_owned(),
            title: name.to_owned(),
            description: None,
            author: None,
            release: None,
            place: ModPlace::Right,
            requested: Vec::new(),
            granted: Vec::new(),
            enabled: approval.is_some_and(|approval| approval.enabled),
            running: false,
            needs_approval: false,
            problem: None,
            palette: Vec::new(),
        };
        if !is_mod_name(name) {
            summary.problem = Some(
                "rename this folder: mod folders use lowercase letters, digits and hyphens"
                    .to_owned(),
            );
            self.instances.remove(name);
            return summary;
        }
        let manifest = customize::read_text(&folder.join("mod.json"), MAX_MANIFEST_BYTES)
            .map_err(|error| format!("mod.json {error}"))
            .and_then(|text| parse_manifest(&text));
        let manifest = match manifest {
            Ok(manifest) => manifest,
            Err(problem) => {
                summary.problem = Some(problem);
                summary.running = self.instances.contains_key(name) && summary.enabled;
                if !summary.enabled {
                    self.instances.remove(name);
                }
                return summary;
            }
        };
        manifest.name.trim().clone_into(&mut summary.title);
        summary.description.clone_from(&manifest.description);
        summary.author.clone_from(&manifest.author);
        summary.release.clone_from(&manifest.release);
        summary.place = manifest.place;
        summary.requested = dedup(&manifest.capabilities);
        summary.palette.clone_from(&manifest.palette);
        let approved = approval
            .map(|approval| approval.capabilities.clone())
            .unwrap_or_default();
        summary.granted = summary
            .requested
            .iter()
            .copied()
            .filter(|capability| approved.contains(capability))
            .collect();
        summary.needs_approval = summary.enabled && summary.granted.len() < summary.requested.len();

        if !summary.enabled {
            self.instances.remove(name);
            return summary;
        }
        let sources = match read_sources(folder, &manifest.entry) {
            Ok(sources) => sources,
            Err(problem) => {
                summary.problem = Some(problem);
                summary.running = self.instances.contains_key(name);
                return summary;
            }
        };
        let digest = digest_of(&manifest, &sources, &summary.granted);
        if self
            .instances
            .get(name)
            .is_some_and(|instance| instance.digest == digest)
        {
            summary.running = true;
            if let Some(previous) = self.summaries.get(name) {
                summary.problem.clone_from(&previous.problem);
            }
            return summary;
        }
        let storage = Storage::open(&self.storage_dir, name);
        match Instance::load(
            &manifest,
            &sources,
            digest,
            summary.granted.clone(),
            storage,
        ) {
            Ok(instance) => {
                self.instances.insert(name.to_owned(), instance);
                summary.running = true;
            }
            Err(problem) => {
                // A save that does not load leaves the version that did running.
                summary.running = self.instances.contains_key(name);
                summary.problem = Some(problem);
            }
        }
        summary
    }

    fn render(&mut self, name: &str, context: &ModContext) -> ModRender {
        let catalogue = self.current_catalogue();
        let (light, dark) = (self.light.clone(), self.dark.clone());
        let Some(instance) = self.instances.get_mut(name) else {
            return ModRender::failed(name, "this mod is not enabled".to_owned());
        };
        let rendered = instance.render(name, context, &catalogue, &light, &dark);
        self.note(name, rendered.problem.clone());
        rendered
    }

    fn event(&mut self, name: &str, event: &ModEvent, context: &ModContext) -> ModRender {
        let catalogue = self.current_catalogue();
        let (light, dark) = (self.light.clone(), self.dark.clone());
        let Some(instance) = self.instances.get_mut(name) else {
            return ModRender::failed(name, "this mod is not enabled".to_owned());
        };
        let intents = match instance.handle(event, context, &catalogue) {
            Ok(intents) => intents,
            Err(problem) => {
                self.note(name, Some(problem.clone()));
                return ModRender::failed(name, problem);
            }
        };
        let mut rendered = instance.render(name, context, &catalogue, &light, &dark);
        rendered.intents = intents;
        self.note(name, rendered.problem.clone());
        rendered
    }

    fn note(&mut self, name: &str, problem: Option<String>) {
        if let Some(summary) = self.summaries.get_mut(name) {
            summary.problem = problem;
        }
    }

    fn current_catalogue(&self) -> Arc<Vec<ModFamily>> {
        Arc::clone(
            &self
                .catalogue
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        )
    }
}

fn dedup(capabilities: &[Capability]) -> Vec<Capability> {
    let mut unique = capabilities.to_vec();
    unique.sort();
    unique.dedup();
    unique
}

fn read_sources(folder: &Path, entry: &str) -> Result<HashMap<String, String>, String> {
    let mut sources = HashMap::new();
    let mut total = 0_u64;
    collect_scripts(folder, folder, 0, &mut sources, &mut total)?;
    if !sources.contains_key(entry) {
        return Err(format!("the entry file `{entry}` is missing"));
    }
    Ok(sources)
}

fn collect_scripts(
    root: &Path,
    folder: &Path,
    depth: usize,
    sources: &mut HashMap<String, String>,
    total: &mut u64,
) -> Result<(), String> {
    for path in customize::list_entries(folder, 200) {
        if customize::is_real_directory(&path) {
            if depth < 2 {
                collect_scripts(root, &path, depth + 1, sources, total)?;
            }
            continue;
        }
        let relative = path
            .strip_prefix(root)
            .ok()
            .map(|relative| {
                relative
                    .components()
                    .map(|part| part.as_os_str().to_string_lossy())
                    .collect::<Vec<_>>()
                    .join("/")
            })
            .unwrap_or_default();
        if !is_script_path(&relative) {
            continue;
        }
        if sources.len() >= MAX_SCRIPT_FILES {
            return Err(format!(
                "a mod can have at most {MAX_SCRIPT_FILES} script files"
            ));
        }
        let text = customize::read_text(&path, MAX_SCRIPT_BYTES)
            .map_err(|error| format!("{relative} {error}"))?;
        *total += u64::try_from(text.len()).unwrap_or(u64::MAX);
        if *total > MAX_SCRIPTS_TOTAL {
            return Err("a mod's scripts can be at most 1 MiB together".to_owned());
        }
        sources.insert(relative, text);
    }
    Ok(())
}

fn digest_of(
    manifest: &Manifest,
    sources: &HashMap<String, String>,
    granted: &[Capability],
) -> String {
    let mut hasher = Sha256::new();
    hasher.update(manifest.entry.as_bytes());
    for capability in granted {
        hasher.update(capability.name().as_bytes());
    }
    let mut names: Vec<&String> = sources.keys().collect();
    names.sort();
    for name in names {
        hasher.update(name.as_bytes());
        hasher.update([0]);
        hasher.update(sources[name].as_bytes());
        hasher.update([0]);
    }
    crate::customize_assets::hex(&hasher.finalize())
}

// ----- Module loading -------------------------------------------------------------------------

struct ModResolver {
    names: Vec<String>,
}

impl Resolver for ModResolver {
    fn resolve(&mut self, _ctx: &Ctx<'_>, base: &str, name: &str) -> rquickjs::Result<String> {
        if name == "fontnest" {
            return Ok("fontnest".to_owned());
        }
        if !(name.starts_with("./") || name.starts_with("../")) {
            return Err(rquickjs::Error::new_resolving_message(
                base,
                name,
                "mods can import \"fontnest\" and their own files (\"./file.js\") only",
            ));
        }
        let mut parts: Vec<&str> = base.split('/').collect();
        parts.pop();
        for part in name.split('/') {
            match part {
                "." | "" => {}
                ".." => {
                    if parts.pop().is_none() {
                        return Err(rquickjs::Error::new_resolving_message(
                            base,
                            name,
                            "that path leaves the mod's folder",
                        ));
                    }
                }
                part => parts.push(part),
            }
        }
        let mut resolved = parts.join("/");
        if !customize::has_extension(&resolved, "js") {
            resolved.push_str(".js");
        }
        if self.names.contains(&resolved) {
            Ok(resolved)
        } else {
            Err(rquickjs::Error::new_resolving_message(
                base,
                name,
                "no such file in the mod's folder",
            ))
        }
    }
}

struct ModLoader {
    sources: HashMap<String, String>,
}

impl Loader for ModLoader {
    fn load<'js>(&mut self, ctx: &Ctx<'js>, name: &str) -> rquickjs::Result<Module<'js, Declared>> {
        if name == "fontnest" {
            return Module::declare(ctx.clone(), "fontnest", PRELUDE);
        }
        match self.sources.get(name) {
            Some(source) => Module::declare(ctx.clone(), name, source.clone()),
            None => Err(rquickjs::Error::new_loading(name)),
        }
    }
}

// ----- One mod --------------------------------------------------------------------------------

/// What the functions a mod calls can see during one call.
struct Call {
    context: ModContext,
    catalogue: Arc<Vec<ModFamily>>,
    granted: Vec<Capability>,
    /// Intents are only honored from an event handler, never while rendering.
    in_event: bool,
    intents: Vec<ModIntent>,
}

impl Instance {
    fn load(
        manifest: &Manifest,
        sources: &HashMap<String, String>,
        digest: String,
        granted: Vec<Capability>,
        storage: Storage,
    ) -> Result<Self, String> {
        let runtime = Runtime::new().map_err(|error| format!("could not start: {error}"))?;
        runtime.set_memory_limit(MEMORY_LIMIT);
        runtime.set_max_stack_size(STACK_LIMIT);
        let deadline: Rc<Cell<Option<Instant>>> = Rc::default();
        let watched = Rc::clone(&deadline);
        runtime.set_interrupt_handler(Some(Box::new(move || {
            watched
                .get()
                .is_some_and(|deadline| Instant::now() > deadline)
        })));
        runtime.set_loader(
            ModResolver {
                names: sources.keys().cloned().collect(),
            },
            ModLoader {
                sources: sources.clone(),
            },
        );
        let context =
            Context::full(&runtime).map_err(|error| format!("could not start: {error}"))?;
        let entry = manifest.entry.clone();
        let source = sources.get(&entry).cloned().unwrap_or_default();

        deadline.set(Some(Instant::now() + LOAD_BUDGET));
        let loaded = context.with(
            |ctx| -> Result<(Persistent<Object<'static>>, Persistent<Object<'static>>), String> {
                let declared = Module::declare(ctx.clone(), entry.as_str(), source)
                    .map_err(|error| describe(&ctx, &error))?;
                let (module, promise) = declared.eval().map_err(|error| describe(&ctx, &error))?;
                promise
                    .finish::<()>()
                    .map_err(|error| describe(&ctx, &error))?;
                let namespace = module.namespace().map_err(|error| describe(&ctx, &error))?;
                let exports: Object = namespace.get("default").map_err(|_| {
                    "the entry file needs `export default { render(ctx) { ... } }`".to_owned()
                })?;
                let render: Value = exports
                    .get("render")
                    .map_err(|error| describe(&ctx, &error))?;
                if !render.is_function() {
                    return Err("the default export needs a `render(ctx)` function".to_owned());
                }
                let state = Object::new(ctx.clone()).map_err(|error| describe(&ctx, &error))?;
                Ok((
                    Persistent::save(&ctx, exports),
                    Persistent::save(&ctx, state),
                ))
            },
        );
        deadline.set(None);
        let (exports, state) =
            loaded.map_err(|problem| budget_message(&deadline, problem, LOAD_BUDGET))?;

        let mut instance = Self {
            exports,
            state,
            context,
            runtime,
            digest,
            granted,
            palette: manifest.palette.clone(),
            deadline,
            actions: ActionTable::new(),
            storage: Rc::new(RefCell::new(storage)),
        };
        instance.call_init()?;
        Ok(instance)
    }

    fn call_init(&mut self) -> Result<(), String> {
        let call = Rc::new(RefCell::new(Call {
            context: ModContext {
                appearance: Appearance::Dark,
                view: "library".to_owned(),
                selected_family_id: None,
            },
            catalogue: Arc::default(),
            granted: self.granted.clone(),
            in_event: false,
            intents: Vec::new(),
        }));
        self.deadline.set(Some(Instant::now() + EVENT_BUDGET));
        let result = self.context.with(|ctx| -> Result<(), String> {
            let exports = self
                .exports
                .clone()
                .restore(&ctx)
                .map_err(|error| describe(&ctx, &error))?;
            let init: Value = exports
                .get("init")
                .map_err(|error| describe(&ctx, &error))?;
            let Some(init) = init.as_function() else {
                return Ok(());
            };
            let api = self
                .api(&ctx, &call, true)
                .map_err(|error| describe(&ctx, &error))?;
            init.call::<_, Value>((api,))
                .map_err(|error| describe(&ctx, &error))?;
            Ok(())
        });
        self.deadline.set(None);
        result.map_err(|problem| budget_message(&self.deadline, problem, EVENT_BUDGET))
    }

    fn render(
        &mut self,
        name: &str,
        context: &ModContext,
        catalogue: &Arc<Vec<ModFamily>>,
        light: &TokenSet,
        dark: &TokenSet,
    ) -> ModRender {
        let call = Rc::new(RefCell::new(Call {
            context: context.clone(),
            catalogue: Arc::clone(catalogue),
            granted: self.granted.clone(),
            in_event: false,
            intents: Vec::new(),
        }));
        self.deadline.set(Some(Instant::now() + RENDER_BUDGET));
        let json = self.context.with(|ctx| -> Result<String, String> {
            let exports = self
                .exports
                .clone()
                .restore(&ctx)
                .map_err(|error| describe(&ctx, &error))?;
            let render: Function = exports
                .get("render")
                .map_err(|error| describe(&ctx, &error))?;
            let api = self
                .api(&ctx, &call, false)
                .map_err(|error| describe(&ctx, &error))?;
            let tree: Value = render
                .call((api,))
                .map_err(|error| describe(&ctx, &error))?;
            if tree.is_promise() {
                return Err(
                    "`render` returned a promise; it has to return a node straight away".to_owned(),
                );
            }
            ctx.json_stringify(tree)
                .map_err(|error| describe(&ctx, &error))?
                .ok_or_else(|| "`render` returned nothing".to_owned())?
                .to_string()
                .map_err(|error| describe(&ctx, &error))
        });
        self.deadline.set(None);
        self.runtime.run_gc();
        let json = match json {
            Ok(json) => json,
            Err(problem) => {
                return ModRender::failed(
                    name,
                    budget_message(&self.deadline, problem, RENDER_BUDGET),
                );
            }
        };
        if json.len() > MAX_TREE_JSON {
            return ModRender::failed(
                name,
                "`render` returned a panel larger than FontNest draws".to_owned(),
            );
        }
        let value: serde_json::Value = match serde_json::from_str(&json) {
            Ok(value) => value,
            Err(error) => {
                return ModRender::failed(
                    name,
                    format!("`render` returned something that is not a panel: {error}"),
                );
            }
        };
        match mod_view::check(&value, context.appearance, light, dark) {
            Ok(checked) => {
                self.actions = checked.actions;
                ModRender {
                    name: name.to_owned(),
                    tree: Some(checked.root),
                    warnings: checked.warnings,
                    problem: None,
                    intents: Vec::new(),
                }
            }
            Err(problem) => ModRender::failed(name, problem),
        }
    }

    fn handle(
        &mut self,
        event: &ModEvent,
        context: &ModContext,
        catalogue: &Arc<Vec<ModFamily>>,
    ) -> Result<Vec<ModIntent>, String> {
        let value = self.check_event(event)?;
        let call = Rc::new(RefCell::new(Call {
            context: context.clone(),
            catalogue: Arc::clone(catalogue),
            granted: self.granted.clone(),
            in_event: true,
            intents: Vec::new(),
        }));
        self.deadline.set(Some(Instant::now() + EVENT_BUDGET));
        let result = self.context.with(|ctx| -> Result<(), String> {
            let exports = self
                .exports
                .clone()
                .restore(&ctx)
                .map_err(|error| describe(&ctx, &error))?;
            let on: Value = exports.get("on").map_err(|error| describe(&ctx, &error))?;
            let Some(on) = on.as_function() else {
                return Err("the mod has controls but no `on(ctx, event)` handler".to_owned());
            };
            let api = self
                .api(&ctx, &call, true)
                .map_err(|error| describe(&ctx, &error))?;
            let payload = serde_json::json!({
                "id": event.node_id,
                "action": event.action,
                "kind": match event.kind {
                    ModEventKind::Click => "click",
                    ModEventKind::Change => "change",
                    ModEventKind::Input => "input",
                    ModEventKind::Submit => "submit",
                    ModEventKind::Palette => "palette",
                },
                "value": value,
            });
            let payload = ctx
                .json_parse(payload.to_string())
                .map_err(|error| describe(&ctx, &error))?;
            let returned: Value = on
                .call((api, payload))
                .map_err(|error| describe(&ctx, &error))?;
            if returned.is_promise() {
                return Err("`on` returned a promise; event handlers run to completion".to_owned());
            }
            Ok(())
        });
        self.deadline.set(None);
        result.map_err(|problem| budget_message(&self.deadline, problem, EVENT_BUDGET))?;
        let intents = std::mem::take(&mut call.borrow_mut().intents);
        Ok(intents)
    }

    /// Checks an event against what the last render declared, and returns its value.
    fn check_event(&self, event: &ModEvent) -> Result<serde_json::Value, String> {
        let refuse = || "that control is no longer on the panel".to_owned();
        let kind = match event.kind {
            ModEventKind::Palette => {
                return if self
                    .palette
                    .iter()
                    .any(|entry| entry.action == event.action)
                {
                    Ok(serde_json::Value::Null)
                } else {
                    Err("that palette entry is no longer offered".to_owned())
                };
            }
            ModEventKind::Click => EventKind::Click,
            ModEventKind::Change => EventKind::Change,
            ModEventKind::Input => EventKind::Input,
            ModEventKind::Submit => EventKind::Submit,
        };
        let declared = self
            .actions
            .get(&(event.node_id.clone(), kind))
            .ok_or_else(refuse)?;
        if *declared != event.action {
            return Err(refuse());
        }
        match (kind, &event.value) {
            (EventKind::Click, _) => Ok(serde_json::Value::Null),
            (EventKind::Change, Some(serde_json::Value::Bool(flag))) => {
                Ok(serde_json::Value::Bool(*flag))
            }
            (EventKind::Input | EventKind::Submit, Some(serde_json::Value::String(text)))
                if text.chars().count() <= 2000 =>
            {
                Ok(serde_json::Value::String(text.clone()))
            }
            _ => Err("that event carried a value the control does not produce".to_owned()),
        }
    }

    /// Builds the `ctx` object a mod's functions receive.
    #[allow(clippy::too_many_lines)] // Each capability's functions are listed in one place.
    fn api<'js>(
        &self,
        ctx: &Ctx<'js>,
        call: &Rc<RefCell<Call>>,
        writes_allowed: bool,
    ) -> rquickjs::Result<Object<'js>> {
        let api = Object::new(ctx.clone())?;
        let granted = call.borrow().granted.clone();
        let has = |capability: Capability| granted.contains(&capability);
        let snapshot = call.borrow().context.clone();

        api.set("state", self.state.clone().restore(ctx)?)?;
        api.set("appearance", snapshot.appearance.css_name())?;
        api.set("view", snapshot.view.as_str())?;

        let catalogue = Object::new(ctx.clone())?;
        if has(Capability::CatalogueRead) {
            let state = Rc::clone(call);
            catalogue.set(
                "families",
                Function::new(
                    ctx.clone(),
                    move |ctx: Ctx<'js>,
                          options: Opt<Value<'js>>|
                          -> rquickjs::Result<Value<'js>> {
                        let query: FamilyQuery = match options
                            .0
                            .filter(|value| !value.is_undefined() && !value.is_null())
                        {
                            None => FamilyQuery::default(),
                            Some(options) => {
                                let text = ctx
                                    .json_stringify(options)?
                                    .map(|text| text.to_string())
                                    .transpose()?
                                    .unwrap_or_default();
                                serde_json::from_str(&text).map_err(|error| {
                                    Exception::throw_type(
                                        &ctx,
                                        &format!("catalogue.families: {error}"),
                                    )
                                })?
                            }
                        };
                        let call = state.borrow();
                        let families = filter_families(&call.catalogue, &query);
                        to_js(&ctx, &families)
                    },
                )?,
            )?;
            let state = Rc::clone(call);
            catalogue.set(
                "family",
                Function::new(
                    ctx.clone(),
                    move |ctx: Ctx<'js>, id: String| -> rquickjs::Result<Value<'js>> {
                        let call = state.borrow();
                        let family = call.catalogue.iter().find(|family| family.id == id);
                        to_js(&ctx, &family)
                    },
                )?,
            )?;
            let state = Rc::clone(call);
            catalogue.set(
                "stats",
                Function::new(ctx.clone(), move |ctx: Ctx<'js>| -> rquickjs::Result<Value<'js>> {
                    let call = state.borrow();
                    let faces: u32 = call.catalogue.iter().map(|family| family.face_count).sum();
                    let conflicts = call.catalogue.iter().filter(|family| family.has_conflict).count();
                    to_js(&ctx, &serde_json::json!({ "families": call.catalogue.len(), "faces": faces, "conflicts": conflicts }))
                })?,
            )?;
        } else {
            for name in ["families", "family", "stats"] {
                catalogue.set(name, missing(ctx, Capability::CatalogueRead)?)?;
            }
        }
        api.set("catalogue", catalogue)?;

        let selection = Object::new(ctx.clone())?;
        if has(Capability::SelectionRead) {
            let state = Rc::clone(call);
            selection.set(
                "family",
                Function::new(
                    ctx.clone(),
                    move |ctx: Ctx<'js>| -> rquickjs::Result<Value<'js>> {
                        let call = state.borrow();
                        let selected = call.context.selected_family_id.as_deref();
                        let family = selected
                            .and_then(|id| call.catalogue.iter().find(|family| family.id == id));
                        to_js(&ctx, &family)
                    },
                )?,
            )?;
        } else {
            selection.set("family", missing(ctx, Capability::SelectionRead)?)?;
        }
        api.set("selection", selection)?;

        let intent = |capability: Capability,
                      make: fn(&str) -> Option<ModIntent>,
                      what: &'static str|
         -> rquickjs::Result<Function<'js>> {
            if !has(capability) {
                return missing(ctx, capability);
            }
            let state = Rc::clone(call);
            Function::new(
                ctx.clone(),
                move |ctx: Ctx<'js>, argument: String| -> rquickjs::Result<()> {
                    let mut call = state.borrow_mut();
                    if !call.in_event {
                        return Err(Exception::throw_message(
                            &ctx,
                            &format!(
                                "{what} can only be called from `on`, when the person did something"
                            ),
                        ));
                    }
                    let intent = make(&argument).ok_or_else(|| {
                        Exception::throw_type(
                            &ctx,
                            &format!("{what}: `{argument}` is not accepted"),
                        )
                    })?;
                    if call.intents.len() < 8 {
                        call.intents.push(intent);
                    }
                    Ok(())
                },
            )
        };
        api.set(
            "select",
            intent(
                Capability::SelectionWrite,
                |id| {
                    is_well_formed(IdentityKind::Family, id).then(|| ModIntent::Select {
                        family_id: id.to_owned(),
                    })
                },
                "select",
            )?,
        )?;
        api.set(
            "navigate",
            intent(
                Capability::Navigate,
                |view| {
                    is_view(view).then(|| ModIntent::Navigate {
                        view: view.to_owned(),
                    })
                },
                "navigate",
            )?,
        )?;
        api.set(
            "preview",
            intent(
                Capability::Navigate,
                |id| {
                    is_well_formed(IdentityKind::Family, id).then(|| ModIntent::Preview {
                        family_id: id.to_owned(),
                    })
                },
                "preview",
            )?,
        )?;
        api.set(
            "request",
            intent(
                Capability::Request,
                |name| {
                    CommandId::parse(name)
                        .filter(|command| command.requestable_by_mods())
                        .map(|command| ModIntent::Request { command })
                },
                "request",
            )?,
        )?;

        let storage = Object::new(ctx.clone())?;
        if has(Capability::Storage) {
            let store = Rc::clone(&self.storage);
            storage.set(
                "get",
                Function::new(
                    ctx.clone(),
                    move |ctx: Ctx<'js>, key: String| -> rquickjs::Result<Value<'js>> {
                        let value = store
                            .borrow()
                            .values
                            .get(&key)
                            .cloned()
                            .unwrap_or(serde_json::Value::Null);
                        to_js(&ctx, &value)
                    },
                )?,
            )?;
            let store = Rc::clone(&self.storage);
            storage.set(
                "keys",
                Function::new(
                    ctx.clone(),
                    move |ctx: Ctx<'js>| -> rquickjs::Result<Value<'js>> {
                        let keys: Vec<String> = store.borrow().values.keys().cloned().collect();
                        to_js(&ctx, &keys)
                    },
                )?,
            )?;
            let store = Rc::clone(&self.storage);
            storage.set(
                "set",
                Function::new(
                    ctx.clone(),
                    move |ctx: Ctx<'js>, key: String, value: Value<'js>| -> rquickjs::Result<()> {
                        if !writes_allowed {
                            return Err(Exception::throw_message(
                                &ctx,
                                "storage.set can only be called from `init` or `on`",
                            ));
                        }
                        let text = ctx
                            .json_stringify(value)?
                            .map(|text| text.to_string())
                            .transpose()?;
                        let value = match text {
                            Some(text) => {
                                serde_json::from_str(&text).unwrap_or(serde_json::Value::Null)
                            }
                            None => serde_json::Value::Null,
                        };
                        store
                            .borrow_mut()
                            .set(&key, value)
                            .map_err(|problem| Exception::throw_message(&ctx, &problem))
                    },
                )?,
            )?;
            let store = Rc::clone(&self.storage);
            storage.set(
                "remove",
                Function::new(
                    ctx.clone(),
                    move |ctx: Ctx<'js>, key: String| -> rquickjs::Result<()> {
                        if !writes_allowed {
                            return Err(Exception::throw_message(
                                &ctx,
                                "storage.remove can only be called from `init` or `on`",
                            ));
                        }
                        store
                            .borrow_mut()
                            .set(&key, serde_json::Value::Null)
                            .map_err(|problem| Exception::throw_message(&ctx, &problem))
                    },
                )?,
            )?;
        } else {
            for name in ["get", "keys", "set", "remove"] {
                storage.set(name, missing(ctx, Capability::Storage)?)?;
            }
        }
        api.set("storage", storage)?;
        Ok(api)
    }
}

fn missing<'js>(ctx: &Ctx<'js>, capability: Capability) -> rquickjs::Result<Function<'js>> {
    let message = format!(
        "this mod has not been given the `{}` capability; add it to mod.json and enable the mod again",
        capability.name()
    );
    Function::new(ctx.clone(), move |ctx: Ctx<'js>| -> rquickjs::Result<()> {
        Err(Exception::throw_message(&ctx, &message))
    })
}

fn to_js<'js, T: Serialize>(ctx: &Ctx<'js>, value: &T) -> rquickjs::Result<Value<'js>> {
    let text = serde_json::to_string(value)
        .map_err(|error| Exception::throw_message(ctx, &error.to_string()))?;
    ctx.json_parse(text)
}

fn is_view(view: &str) -> bool {
    matches!(
        view,
        "library" | "discover" | "duplicates" | "preview" | "settings" | "whatsNew"
    )
}

fn filter_families<'a>(families: &'a [ModFamily], query: &FamilyQuery) -> Vec<&'a ModFamily> {
    let needle = query
        .query
        .as_deref()
        .map(|text| text.trim().to_lowercase())
        .filter(|text| !text.is_empty());
    families
        .iter()
        .filter(|family| {
            needle
                .as_ref()
                .is_none_or(|needle| family.name.to_lowercase().contains(needle.as_str()))
        })
        .filter(|family| {
            query
                .origin
                .is_none_or(|origin| family.origins.contains(&origin))
        })
        .filter(|family| {
            query
                .variable
                .is_none_or(|variable| family.variable == variable)
        })
        .filter(|family| {
            query
                .monospaced
                .is_none_or(|monospaced| family.monospaced == monospaced)
        })
        .filter(|family| {
            query
                .conflicts
                .is_none_or(|conflicts| family.has_conflict == conflicts)
        })
        .skip(query.offset.unwrap_or(0))
        .take(query.limit.unwrap_or(100).min(500))
        .collect()
}

/// A readable message for an engine error, with the exception's own message when there is one.
fn describe(ctx: &Ctx<'_>, error: &rquickjs::Error) -> String {
    if error.is_exception() {
        let thrown = ctx.catch();
        if let Some(exception) = thrown.as_exception() {
            let message = exception.message().unwrap_or_default();
            let place = exception.stack().and_then(|stack| {
                stack
                    .lines()
                    .find(|line| line.contains(".js"))
                    .map(|line| line.trim().to_owned())
            });
            return match place {
                Some(place) => format!("{message} ({place})"),
                None => message,
            };
        }
        if let Ok(text) = ctx
            .json_stringify(thrown)
            .map(|text| text.and_then(|text| text.to_string().ok()))
        {
            return format!("threw {}", text.unwrap_or_else(|| "a value".to_owned()));
        }
    }
    match error {
        rquickjs::Error::Allocation => "ran out of the memory a mod may use".to_owned(),
        other => other.to_string(),
    }
}

fn budget_message(
    deadline: &Rc<Cell<Option<Instant>>>,
    problem: String,
    budget: Duration,
) -> String {
    let _ = deadline;
    if problem.contains("interrupted") {
        format!(
            "took longer than the {} ms a mod gets and was stopped",
            budget.as_millis()
        )
    } else {
        problem
    }
}

// ----- Mod storage ------------------------------------------------------------------------------

#[derive(Debug, Default, Serialize, Deserialize)]
struct StorageDocument {
    version: u32,
    values: BTreeMap<String, serde_json::Value>,
}

struct Storage {
    path: Option<PathBuf>,
    values: BTreeMap<String, serde_json::Value>,
}

impl Storage {
    fn open(folder: &Path, name: &str) -> Self {
        let path = folder.join(format!("{name}.json"));
        let values = customize::read_text(&path, u64::try_from(STORAGE_LIMIT).unwrap_or(u64::MAX))
            .ok()
            .and_then(|text| serde_json::from_str::<StorageDocument>(&text).ok())
            .filter(|document| document.version == 1)
            .map(|document| document.values)
            .unwrap_or_default();
        Self {
            path: Some(path),
            values,
        }
    }

    fn set(&mut self, key: &str, value: serde_json::Value) -> Result<(), String> {
        if key.is_empty() || key.chars().count() > 128 {
            return Err("storage keys are 1 to 128 characters".to_owned());
        }
        let previous = if value.is_null() {
            self.values.remove(key)
        } else {
            self.values.insert(key.to_owned(), value)
        };
        let document = StorageDocument {
            version: 1,
            values: std::mem::take(&mut self.values),
        };
        let encoded = serde_json::to_vec(&document).unwrap_or_default();
        self.values = document.values;
        if encoded.len() > STORAGE_LIMIT {
            match previous {
                Some(previous) => self.values.insert(key.to_owned(), previous),
                None => self.values.remove(key),
            };
            return Err(format!(
                "a mod's storage can hold at most {} KiB",
                STORAGE_LIMIT / 1024
            ));
        }
        if let Some(path) = &self.path {
            if let Some(parent) = path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            customize::write_atomically(path, &encoded)
                .map_err(|_| "storage could not be saved".to_owned())?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::customize_theme::shipped_tokens;

    fn host(directory: &Path) -> Host {
        let shipped = shipped_tokens();
        Host::new(
            Arc::default(),
            directory.join("mod-data"),
            shipped.light.clone(),
            shipped.dark.clone(),
        )
    }

    fn install(home: &Path, name: &str, manifest: &str, files: &[(&str, &str)]) {
        let folder = home.join("mods").join(name);
        std::fs::create_dir_all(&folder).expect("a folder");
        std::fs::write(folder.join("mod.json"), manifest).expect("written");
        for (file, text) in files {
            let path = folder.join(file);
            std::fs::create_dir_all(path.parent().expect("a parent")).expect("a folder");
            std::fs::write(path, text).expect("written");
        }
    }

    fn approve(name: &str, capabilities: &[Capability]) -> BTreeMap<String, ModApproval> {
        BTreeMap::from([(
            name.to_owned(),
            ModApproval {
                enabled: true,
                capabilities: capabilities.to_vec(),
            },
        )])
    }

    fn context() -> ModContext {
        ModContext {
            appearance: Appearance::Dark,
            view: "library".to_owned(),
            selected_family_id: None,
        }
    }

    const COUNTER: &str = r"
        import { panel, text, button } from 'fontnest';
        import { label } from './lib/label.js';
        export default {
            init(ctx) { ctx.state.count = ctx.storage.get('count') ?? 0; },
            render(ctx) {
                return panel({ title: 'Counter' },
                    text(label(ctx.state.count)),
                    button({ id: 'add', label: 'Add', onClick: 'add' }));
            },
            on(ctx, event) {
                if (event.action === 'add') {
                    ctx.state.count += 1;
                    ctx.storage.set('count', ctx.state.count);
                    ctx.request('view.discover');
                }
            }
        };
    ";

    #[test]
    fn a_mod_loads_renders_and_handles_a_click() {
        let directory = tempfile::tempdir().expect("a temporary directory");
        install(
            directory.path(),
            "counter",
            r#"{ "version": 1, "name": "Counter", "capabilities": ["storage", "request"] }"#,
            &[
                ("main.js", COUNTER),
                (
                    "lib/label.js",
                    "export const label = (n) => `Clicked ${n} times`;",
                ),
            ],
        );
        let mut host = host(directory.path());
        host.reload(
            Some(directory.path()),
            &approve("counter", &[Capability::Storage, Capability::Request]),
        );
        let summary = &host.summaries["counter"];
        assert!(summary.running, "{summary:?}");

        let first = host.render("counter", &context());
        assert!(first.problem.is_none(), "{first:?}");
        let event = ModEvent {
            kind: ModEventKind::Click,
            node_id: "add".to_owned(),
            action: "add".to_owned(),
            value: None,
        };
        let after = host.event("counter", &event, &context());
        assert!(after.problem.is_none(), "{after:?}");
        assert_eq!(
            after.intents,
            vec![ModIntent::Request {
                command: CommandId::ViewDiscover
            }]
        );
        let tree = serde_json::to_string(&after.tree).expect("serializes");
        assert!(tree.contains("Clicked 1 times"), "{tree}");

        // Storage outlives the runtime.
        let mut host = self::host(directory.path());
        host.reload(
            Some(directory.path()),
            &approve("counter", &[Capability::Storage, Capability::Request]),
        );
        let again =
            serde_json::to_string(&host.render("counter", &context()).tree).expect("serializes");
        assert!(again.contains("Clicked 1 times"), "{again}");
    }

    #[test]
    fn a_disabled_mod_never_runs() {
        let directory = tempfile::tempdir().expect("a temporary directory");
        install(
            directory.path(),
            "counter",
            r#"{ "version": 1, "name": "Counter" }"#,
            &[("main.js", COUNTER)],
        );
        let mut host = host(directory.path());
        host.reload(Some(directory.path()), &BTreeMap::new());
        assert!(!host.summaries["counter"].running);
        assert!(host.render("counter", &context()).problem.is_some());
    }

    #[test]
    fn capabilities_not_granted_are_not_there() {
        let directory = tempfile::tempdir().expect("a temporary directory");
        install(
            directory.path(),
            "reader",
            r#"{ "version": 1, "name": "Reader", "capabilities": ["catalogue.read"] }"#,
            &[(
                "main.js",
                "export default { render(ctx) { return { type: 'text', text: String(ctx.catalogue.stats().families) }; } };",
            )],
        );
        let mut host = host(directory.path());
        host.reload(Some(directory.path()), &approve("reader", &[]));
        assert!(host.summaries["reader"].needs_approval);
        let rendered = host.render("reader", &context());
        assert!(
            rendered
                .problem
                .as_deref()
                .is_some_and(|problem| problem.contains("`catalogue.read` capability")),
            "{rendered:?}"
        );
    }

    #[test]
    fn a_mod_cannot_reach_beyond_its_own_files() {
        let directory = tempfile::tempdir().expect("a temporary directory");
        for (name, source) in [
            (
                "escape",
                "import x from '../other/main.js'; export default { render() { return 'x'; } };",
            ),
            (
                "bare",
                "import fs from 'fs'; export default { render() { return 'x'; } };",
            ),
        ] {
            install(
                directory.path(),
                name,
                r#"{ "version": 1, "name": "X" }"#,
                &[("main.js", source)],
            );
        }
        let mut host = host(directory.path());
        let mut approvals = approve("escape", &[]);
        approvals.extend(approve("bare", &[]));
        host.reload(Some(directory.path()), &approvals);
        for name in ["escape", "bare"] {
            let summary = &host.summaries[name];
            assert!(!summary.running && summary.problem.is_some(), "{summary:?}");
        }
    }

    #[test]
    fn a_runaway_mod_is_stopped() {
        let directory = tempfile::tempdir().expect("a temporary directory");
        install(
            directory.path(),
            "spin",
            r#"{ "version": 1, "name": "Spin" }"#,
            &[("main.js", "export default { render() { for (;;) {} } };")],
        );
        let mut host = host(directory.path());
        host.reload(Some(directory.path()), &approve("spin", &[]));
        let started = Instant::now();
        let rendered = host.render("spin", &context());
        assert!(started.elapsed() < Duration::from_secs(2));
        assert!(
            rendered
                .problem
                .as_deref()
                .is_some_and(|problem| problem.contains("longer than")),
            "{rendered:?}"
        );
    }

    #[test]
    fn requests_are_refused_while_rendering_and_for_setup_commands() {
        let directory = tempfile::tempdir().expect("a temporary directory");
        install(
            directory.path(),
            "pushy",
            r#"{ "version": 1, "name": "Pushy", "capabilities": ["request"] }"#,
            &[(
                "main.js",
                "export default { render(ctx) { ctx.request('view.discover'); return 'x'; }, on(ctx) { ctx.request('customize.reset'); } };",
            )],
        );
        let mut host = host(directory.path());
        host.reload(
            Some(directory.path()),
            &approve("pushy", &[Capability::Request]),
        );
        let rendered = host.render("pushy", &context());
        assert!(
            rendered
                .problem
                .as_deref()
                .is_some_and(|problem| problem.contains("only be called from `on`")),
            "{rendered:?}"
        );
    }

    fn example_catalogue(family_id: &str) -> crate::dto::FontCatalogue {
        use crate::dto::{FontCatalogue, FontFaceSummary, FontFamilySummary};

        FontCatalogue {
            families: vec![FontFamilySummary {
                id: family_id.to_owned(),
                name: "Example Sans".to_owned(),
                face_count: 1,
                file_count: 1,
                styles: vec!["Regular".to_owned()],
                weights: vec![400],
                formats: vec!["TrueType".to_owned()],
                origins: vec![FontOrigin::UserInstalled],
                monospaced: false,
                variable: false,
                has_conflict: false,
                faces: vec![FontFaceSummary {
                    id: format!("face:{}", "b".repeat(32)),
                    post_script_name: "ExampleSans-Regular".to_owned(),
                    style_name: "Regular".to_owned(),
                    style: "normal".to_owned(),
                    weight: 400,
                    format: "TrueType".to_owned(),
                    origin: FontOrigin::UserInstalled,
                    file_name: "ExampleSans-Regular.ttf".to_owned(),
                    face_index: 0,
                    monospaced: false,
                    variable: false,
                }],
            }],
            family_count: 1,
            face_count: 1,
            conflict_count: 0,
            scan_duration_ms: 1,
        }
    }

    /// The mod `FontNest` ships in `examples/` has to work as written: people copy it first.
    #[test]
    fn the_shipped_example_mod_runs_as_written() {
        let directory = tempfile::tempdir().expect("a temporary directory");
        install(
            directory.path(),
            "family-notes",
            include_str!("../resources/customize/examples/mods/family-notes/mod.json"),
            &[(
                "main.js",
                include_str!("../resources/customize/examples/mods/family-notes/main.js"),
            )],
        );
        let family_id = format!("family:{}", "a".repeat(32));
        let catalogue = example_catalogue(&family_id);
        let mut host = host(directory.path());
        *host.catalogue.write().expect("unlocked") =
            Arc::new(ModFamily::from_catalogue(&catalogue));
        let granted = [
            Capability::SelectionRead,
            Capability::Storage,
            Capability::Navigate,
        ];
        host.reload(Some(directory.path()), &approve("family-notes", &granted));
        assert!(
            host.summaries["family-notes"].running,
            "{:?}",
            host.summaries["family-notes"]
        );

        let nothing_selected = host.render("family-notes", &context());
        assert!(nothing_selected.problem.is_none(), "{nothing_selected:?}");
        let text = serde_json::to_string(&nothing_selected.tree).expect("serializes");
        assert!(text.contains("Select a family in the library"), "{text}");

        let selected = ModContext {
            selected_family_id: Some(family_id.clone()),
            ..context()
        };
        let open = host.render("family-notes", &selected);
        assert!(open.problem.is_none(), "{open:?}");
        assert!(
            serde_json::to_string(&open.tree)
                .expect("serializes")
                .contains("Note on Example Sans")
        );

        let typed = ModEvent {
            kind: ModEventKind::Input,
            node_id: "note".to_owned(),
            action: "type".to_owned(),
            value: Some(serde_json::Value::String("Pairs with a slab".to_owned())),
        };
        assert!(
            host.event("family-notes", &typed, &selected)
                .problem
                .is_none()
        );
        let save = ModEvent {
            kind: ModEventKind::Click,
            node_id: "save".to_owned(),
            action: "save".to_owned(),
            value: None,
        };
        let saved = host.event("family-notes", &save, &selected);
        assert!(saved.problem.is_none(), "{saved:?}");

        // With nothing selected, the saved note is listed and opens the family's preview.
        let listed = host.render("family-notes", &context());
        let text = serde_json::to_string(&listed.tree).expect("serializes");
        assert!(text.contains("Pairs with a slab"), "{text}");
        let open_note = ModEvent {
            kind: ModEventKind::Click,
            node_id: format!("open:{family_id}"),
            action: "open".to_owned(),
            value: None,
        };
        let opened = host.event("family-notes", &open_note, &context());
        assert_eq!(opened.intents, vec![ModIntent::Preview { family_id }]);

        let clear = ModEvent {
            kind: ModEventKind::Palette,
            node_id: String::new(),
            action: "clear".to_owned(),
            value: None,
        };
        assert!(
            host.event("family-notes", &clear, &context())
                .problem
                .is_none()
        );
        let cleared = serde_json::to_string(&host.render("family-notes", &context()).tree)
            .expect("serializes");
        assert!(!cleared.contains("Pairs with a slab"));
    }

    #[test]
    fn events_must_match_what_was_rendered() {
        let directory = tempfile::tempdir().expect("a temporary directory");
        install(
            directory.path(),
            "counter",
            r#"{ "version": 1, "name": "Counter", "capabilities": ["storage", "request"] }"#,
            &[
                ("main.js", COUNTER),
                ("lib/label.js", "export const label = (n) => `${n}`;"),
            ],
        );
        let mut host = host(directory.path());
        host.reload(
            Some(directory.path()),
            &approve("counter", &[Capability::Storage, Capability::Request]),
        );
        let _ = host.render("counter", &context());
        let forged = ModEvent {
            kind: ModEventKind::Click,
            node_id: "add".to_owned(),
            action: "delete-everything".to_owned(),
            value: None,
        };
        assert!(host.event("counter", &forged, &context()).problem.is_some());
    }

    #[test]
    fn a_broken_save_keeps_the_last_version_running() {
        let directory = tempfile::tempdir().expect("a temporary directory");
        install(
            directory.path(),
            "note",
            r#"{ "version": 1, "name": "Note" }"#,
            &[(
                "main.js",
                "export default { render() { return 'first'; } };",
            )],
        );
        let mut host = host(directory.path());
        host.reload(Some(directory.path()), &approve("note", &[]));
        install(
            directory.path(),
            "note",
            r#"{ "version": 1, "name": "Note" }"#,
            &[("main.js", "export default { render() { return 'second' ")],
        );
        host.reload(Some(directory.path()), &approve("note", &[]));
        let summary = &host.summaries["note"];
        assert!(summary.running && summary.problem.is_some(), "{summary:?}");
        let tree =
            serde_json::to_string(&host.render("note", &context()).tree).expect("serializes");
        assert!(tree.contains("first"));
    }
}
