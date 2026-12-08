//! Breaks managed font operations on purpose, at every place one can break, and checks what the
//! journal promises about each of them.
//!
//! An operation crosses three kinds of boundary, and each is broken a different way:
//!
//! - **The computer.** Writing a font's file, registering it, having Windows load it, and taking
//!   any of that back all go through [`ManagedEnvironment`]. [`FakeComputer`] stands in for it: a
//!   font folder in a temporary directory, a registry held in memory, and a [`Fault`] it can be
//!   told to meet. A fault either makes the step fail, which the operation hears about, or ends
//!   the process at that step, which it does not. It keeps Windows' rules on every platform the
//!   tests run on, because they are the stricter ones: Linux has no registry and nothing to load,
//!   so an operation that holds up against every one of these steps failing holds up there, where
//!   only the file steps can.
//! - **The ledger.** [`LedgerFault`] puts a trigger in the `SQLite` file that refuses one kind of
//!   write, so opening a journal entry, each commit and each close can be made to fail on their
//!   own.
//! - **The filesystem under the steps that have no seam.** Setting a font aside, putting it back
//!   and deleting it move real files. Those are broken with real obstructions: another program
//!   holding the file open, a file where a folder should be.
//!
//! Deleting a set-aside copy is the one operation with no step on the computer to end the process
//! at. A process can die there in two states, the copy still there or the copy gone, each with the
//! journal entry open, and both are reached through the ledger instead.
//!
//! Nothing here reaches the real font folder or the real registry. That is the reason installing
//! goes through the environment at all: a test that broke a check used to be one bug away from
//! installing a font on the machine running it.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap};
use std::fs::File;
use std::path::{Path, PathBuf};

use crate::font_platform::{
    self, FontPlatformError, PlatformInstallation, ValidatedFontMetadata, staging_path,
};
use crate::managed_installations::LEDGER_FILE_NAME;
use crate::managed_ownership::{
    ManagedEnvironment, ProviderArtifact, PublishedFont, content_hash, registers_the_same_file,
    registration_names,
};

/// The provider the published artifacts of a [`FakeComputer`] belong to.
pub(crate) const PROVIDER: &str = "google-fonts";

/// The revision and the licence the stand-in's manifest states for everything it publishes.
pub(crate) const PUBLISHED_COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";
pub(crate) const PUBLISHED_LICENSE: &str = "OFL-1.1";

/// One thing an operation asks the computer to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Step {
    /// Writing a font's file into the font folder.
    WriteFile,
    /// Writing the registry value that names it.
    WriteRegistry,
    /// Having the operating system start serving it.
    LoadFont,
    /// Taking an installation back.
    RollBack,
    /// Removing a registration, for a removal or for a restore being undone.
    Unregister,
    /// Registering a font again, for a restore or for a removal being undone.
    Register,
}

/// What goes wrong at a [`Step`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Fault {
    /// The operating system refuses the step, and the operation is told so.
    Refused(Step),
    /// The process ends as it reaches the step. Nothing of the step happened.
    EndsBefore(Step),
    /// The process ends with the step done and nothing after it.
    EndsAfter(Step),
    /// The process ends while a font's file is being written: the copy is on the disk under its
    /// temporary name and has not been moved into place.
    EndsWhileWriting,
}

/// What a process that ended leaves behind instead of a result. It unwinds like a panic, which is
/// as close as a test gets: nothing after the step runs, the ledger rolls back whatever had not
/// committed, and what was already on the disk and in the registry stays there.
struct ProcessEnded;

fn end_the_process() -> ! {
    // Not `panic!`, so the hook that prints a panic stays quiet: this is not one.
    std::panic::resume_unwind(Box::new(ProcessEnded))
}

/// Runs `work` the way a process runs it: to the end, or until the computer ends the process.
/// `None` means it ended.
pub(crate) fn until_the_process_ends<T>(work: impl FnOnce() -> T) -> Option<T> {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(work)) {
        Ok(value) => Some(value),
        Err(payload) if payload.is::<ProcessEnded>() => None,
        Err(payload) => std::panic::resume_unwind(payload),
    }
}

fn refusal() -> FontPlatformError {
    FontPlatformError::Io(std::io::Error::other("a test refused this step"))
}

/// A computer a test owns.
///
/// The font folder is a real folder, so the file half of installing and of taking an installation
/// back is the code that ships (`font_platform::write_font_file` and the two halves of a
/// rollback). The registry and the font loader are Windows itself and cannot be borrowed, so those
/// are restated here, rule for rule, from `font_platform`.
pub(crate) struct FakeComputer {
    /// `None` on an account whose font folder Windows cannot name.
    font_directory: Option<PathBuf>,
    registry: RefCell<BTreeMap<String, String>>,
    artifacts: RefCell<HashMap<String, ProviderArtifact>>,
    /// Each fault with how many times its step is still let through first.
    armed: RefCell<Vec<(Fault, usize)>>,
    /// Files another program has open.
    in_use: RefCell<Vec<File>>,
    /// Whether another program opens each font as it is registered.
    opens_registered_fonts: Cell<bool>,
}

impl FakeComputer {
    /// A computer whose per-user font folder is where this platform keeps one, under `profile`.
    /// The folder is not made: nobody has installed a font for this account yet.
    pub(crate) fn in_profile(profile: &Path) -> Self {
        Self {
            font_directory: Some(crate::test_fonts::font_folder_in(profile)),
            registry: RefCell::new(BTreeMap::new()),
            artifacts: RefCell::new(HashMap::new()),
            armed: RefCell::new(Vec::new()),
            in_use: RefCell::new(Vec::new()),
            opens_registered_fonts: Cell::new(false),
        }
    }

    /// A computer that cannot say where this account's fonts go.
    pub(crate) fn without_a_font_folder(profile: &Path) -> Self {
        Self {
            font_directory: None,
            ..Self::in_profile(profile)
        }
    }

    /// Where this account's fonts go.
    pub(crate) fn font_directory(&self) -> &Path {
        self.font_directory
            .as_deref()
            .expect("a computer with a font folder")
    }

    /// Every per-user font registration, by value name.
    pub(crate) fn registry(&self) -> BTreeMap<String, String> {
        self.registry.borrow().clone()
    }

    /// Registers a font the way something other than `FontNest` would have.
    pub(crate) fn register(&self, value_name: &str, path: &Path) {
        self.registry
            .borrow_mut()
            .insert(value_name.to_owned(), path.to_string_lossy().into_owned());
    }

    /// Makes an artifact one the provider's manifest lists, so a removal can prove it.
    pub(crate) fn publish(&self, artifact_id: &str, file_name: &str, bytes: &[u8]) {
        self.artifacts.borrow_mut().insert(
            artifact_id.to_owned(),
            ProviderArtifact {
                file_name: file_name.to_owned(),
                content_hash: content_hash(bytes),
                size_bytes: u64::try_from(bytes.len()).expect("a font that fits"),
            },
        );
    }

    /// Empties the provider's manifest, as for a build that no longer lists these fonts. What is
    /// installed stays installed; only the record of where it came from is gone.
    pub(crate) fn withdraw_published_fonts(&self) {
        self.artifacts.borrow_mut().clear();
    }

    /// Arranges for `fault` to happen once, the `occurrence`th time its step comes up, counting
    /// from zero.
    pub(crate) fn arm(&self, fault: Fault, occurrence: usize) {
        self.armed.borrow_mut().push((fault, occurrence));
    }

    /// Has another program open `path` the way a program that is using a font does: others may
    /// read the file, and nobody may move or delete it.
    #[cfg(windows)]
    pub(crate) fn open_elsewhere(&self, path: &Path) {
        use std::os::windows::fs::OpenOptionsExt;

        const FILE_SHARE_READ: u32 = 1;

        let held = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .open(path)
            .expect("the file opens");
        self.in_use.borrow_mut().push(held);
    }

    /// From now on, has another program open each font the moment it is registered, as one that
    /// lists fonts does.
    #[cfg(windows)]
    pub(crate) fn open_registered_fonts_elsewhere(&self) {
        self.opens_registered_fonts.set(true);
    }

    /// Forgets every fault that has not happened yet, and closes every file another program had
    /// open.
    pub(crate) fn disarm(&self) {
        self.armed.borrow_mut().clear();
        self.in_use.borrow_mut().clear();
        self.opens_registered_fonts.set(false);
    }

    /// Whether `fault` happens now. It happens once.
    fn meets(&self, fault: Fault) -> bool {
        let mut armed = self.armed.borrow_mut();
        let Some(index) = armed.iter().position(|(armed, _)| *armed == fault) else {
            return false;
        };
        if armed[index].1 > 0 {
            armed[index].1 -= 1;
            return false;
        }
        armed.remove(index);
        true
    }

    fn reach(&self, step: Step) -> Result<(), FontPlatformError> {
        if self.meets(Fault::EndsBefore(step)) {
            end_the_process();
        }
        if self.meets(Fault::Refused(step)) {
            return Err(refusal());
        }
        Ok(())
    }

    fn pass(&self, step: Step) {
        if self.meets(Fault::EndsAfter(step)) {
            end_the_process();
        }
    }

    fn is_managed(&self, path: &Path) -> bool {
        self.font_directory
            .as_deref()
            .is_some_and(|directory| font_platform::is_managed_path_in(directory, path))
    }
}

impl ManagedEnvironment for FakeComputer {
    fn user_font_directory(&self) -> Option<PathBuf> {
        self.font_directory.clone()
    }

    fn provider_artifact(&self, provider: &str, artifact_id: &str) -> Option<ProviderArtifact> {
        if provider != PROVIDER {
            return None;
        }
        self.artifacts.borrow().get(artifact_id).cloned()
    }

    fn registered_font_path(&self, value_name: &str) -> Option<String> {
        self.registry.borrow().get(value_name).cloned()
    }

    // The manifest read backwards: whichever published artifact installs under this name. An
    // artifact here is `<family>:<style>`, and the family is named after its identifier.
    fn published_font_named(&self, managed_file_name: &str) -> Option<PublishedFont> {
        self.artifacts
            .borrow()
            .iter()
            .find(|(_, artifact)| {
                font_platform::managed_file_name(&artifact.file_name, &artifact.content_hash)
                    .is_ok_and(|name| name == managed_file_name)
            })
            .map(|(artifact_id, artifact)| {
                let family_id = artifact_id
                    .rsplit_once(':')
                    .map_or(artifact_id.as_str(), |(family, _)| family);
                PublishedFont {
                    provider: PROVIDER.to_owned(),
                    family_id: family_id.to_owned(),
                    family_name: family_id.to_owned(),
                    artifact_id: artifact_id.clone(),
                    source_commit: PUBLISHED_COMMIT.to_owned(),
                    license: PUBLISHED_LICENSE.to_owned(),
                    artifact: artifact.clone(),
                }
            })
    }

    // The rules of `font_platform::unregister_user_font`.
    fn unregister_font(
        &self,
        registry_value_name: &str,
        path: &Path,
    ) -> Result<(), FontPlatformError> {
        self.reach(Step::Unregister)?;
        let existing = self.registered_font_path(registry_value_name);
        match existing {
            Some(existing) if registers_the_same_file(&existing, path) => {
                self.registry.borrow_mut().remove(registry_value_name);
            }
            Some(_) => return Err(FontPlatformError::RegistryConflict),
            None => {}
        }
        self.pass(Step::Unregister);
        Ok(())
    }

    // The rules of `font_platform::register_user_font`.
    fn register_font(
        &self,
        registry_value_name: &str,
        path: &Path,
    ) -> Result<(), FontPlatformError> {
        self.reach(Step::Register)?;
        if self
            .registered_font_path(registry_value_name)
            .is_some_and(|existing| !registration_names(&existing, path))
        {
            return Err(FontPlatformError::RegistryConflict);
        }
        self.register(registry_value_name, path);
        #[cfg(windows)]
        if self.opens_registered_fonts.get() {
            self.open_elsewhere(path);
        }
        self.pass(Step::Register);
        Ok(())
    }

    fn plan_installation(
        &self,
        original_file_name: &str,
        source_hash: &str,
        metadata: &ValidatedFontMetadata,
    ) -> Result<PlatformInstallation, FontPlatformError> {
        let directory = self
            .font_directory
            .as_deref()
            .ok_or(FontPlatformError::UserFontDirectoryUnavailable)?;
        font_platform::plan_installation_in(directory, original_file_name, source_hash, metadata)
    }

    // The file half is `font_platform`'s own. The rest follows
    // `font_platform::install_planned_user_font`, cleanup included.
    fn install_font(
        &self,
        bytes: &[u8],
        plan: &PlatformInstallation,
        operation_id: &str,
    ) -> Result<(), FontPlatformError> {
        let target = &plan.installed_path;

        self.reach(Step::WriteFile)?;
        if self.meets(Fault::EndsWhileWriting) {
            let staged = staging_path(target, operation_id).expect("a path to stage beside");
            std::fs::create_dir_all(self.font_directory()).expect("the font folder");
            std::fs::write(staged, bytes).expect("the staged copy");
            end_the_process();
        }
        font_platform::write_font_file(bytes, target, operation_id)?;
        self.pass(Step::WriteFile);

        if let Err(error) = self.reach(Step::WriteRegistry) {
            let _ = std::fs::remove_file(target);
            return Err(error);
        }
        let target_value = target.to_string_lossy().into_owned();
        if self
            .registered_font_path(&plan.registry_value_name)
            .is_some_and(|existing| !existing.eq_ignore_ascii_case(&target_value))
        {
            let _ = std::fs::remove_file(target);
            return Err(FontPlatformError::RegistryConflict);
        }
        self.register(&plan.registry_value_name, target);
        self.pass(Step::WriteRegistry);

        if self.reach(Step::LoadFont).is_err() {
            self.registry.borrow_mut().remove(&plan.registry_value_name);
            let _ = std::fs::remove_file(target);
            return Err(FontPlatformError::RegistrationFailed);
        }
        self.pass(Step::LoadFont);
        Ok(())
    }

    // The two file halves are `font_platform`'s own. The registration between them goes only
    // while it names this file, as in `font_platform::rollback_user_font`.
    fn roll_back_installation(
        &self,
        installation: &PlatformInstallation,
        operation_id: &str,
    ) -> Result<(), FontPlatformError> {
        self.reach(Step::RollBack)?;
        font_platform::remove_staged_copy(&installation.installed_path, operation_id, |path| {
            self.is_managed(path)
        })?;
        let target_value = installation.installed_path.to_string_lossy().into_owned();
        if self
            .registered_font_path(&installation.registry_value_name)
            .is_some_and(|existing| existing.eq_ignore_ascii_case(&target_value))
        {
            self.registry
                .borrow_mut()
                .remove(&installation.registry_value_name);
        }
        font_platform::remove_installed_file(&installation.installed_path, |path| {
            self.is_managed(path)
        })?;
        self.pass(Step::RollBack);
        Ok(())
    }

    fn announce_font_change(&self) {}
}

/// Makes `link` a second way of reaching the folder `target`: a junction, like the one a moved
/// profile leaves behind.
#[cfg(windows)]
pub(crate) fn junction(target: &Path, link: &Path) {
    let made = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(link)
        .arg(target)
        .output()
        .expect("the command ran");
    assert!(made.status.success(), "the junction was not made: {made:?}");
}

/// Makes `link` a second way of reaching the folder `target`: a symbolic link, which is what a
/// home folder kept on another disk has in its place.
#[cfg(unix)]
pub(crate) fn junction(target: &Path, link: &Path) {
    std::os::unix::fs::symlink(target, link).expect("the link is made");
}

/// One kind of write the ledger refuses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LedgerFault {
    /// Opening a journal entry.
    OpenEntry,
    /// Recording an installation, when an install or a restore commits.
    RecordInstallation,
    /// Forgetting an installation, when a removal commits.
    ForgetInstallation,
    /// Recording a set-aside copy, when a removal commits.
    RecordSetAside,
    /// Forgetting a set-aside copy, when a restore or a discard commits or is settled later.
    ForgetSetAside,
    /// Closing a journal entry. Every commit closes one, and so does every undo.
    CloseEntry,
    /// Changing a journal entry: counting a failed attempt, or giving up on it.
    UpdateEntry,
}

impl LedgerFault {
    const fn refuses(self) -> (&'static str, &'static str) {
        match self {
            Self::OpenEntry => ("open_entry", "INSERT ON managed_operations"),
            Self::RecordInstallation => ("record_installation", "INSERT ON managed_installations"),
            Self::ForgetInstallation => ("forget_installation", "DELETE ON managed_installations"),
            Self::RecordSetAside => ("record_set_aside", "INSERT ON quarantined_fonts"),
            Self::ForgetSetAside => ("forget_set_aside", "DELETE ON quarantined_fonts"),
            Self::CloseEntry => ("close_entry", "DELETE ON managed_operations"),
            Self::UpdateEntry => ("update_entry", "UPDATE ON managed_operations"),
        }
    }
}

/// What every trigger this module adds is named after, so they can all be found again.
const TRIGGER_PREFIX: &str = "injected_";

fn ledger(app_data_dir: &Path) -> rusqlite::Connection {
    rusqlite::Connection::open(app_data_dir.join(LEDGER_FILE_NAME)).expect("the ledger opens")
}

/// Makes the ledger in `app_data_dir` refuse one kind of write until [`mend_ledger`].
pub(crate) fn break_ledger(app_data_dir: &Path, fault: LedgerFault) {
    let (name, write) = fault.refuses();
    ledger(app_data_dir)
        .execute_batch(&format!(
            "CREATE TRIGGER {TRIGGER_PREFIX}{name} BEFORE {write}
             BEGIN SELECT RAISE(ABORT, 'a test refused this write'); END;"
        ))
        .expect("the trigger");
}

/// Takes back everything [`break_ledger`] did.
pub(crate) fn mend_ledger(app_data_dir: &Path) {
    let connection = ledger(app_data_dir);
    let triggers = connection
        .prepare("SELECT name FROM sqlite_master WHERE type = 'trigger'")
        .expect("the schema reads")
        .query_map([], |row| row.get::<_, String>(0))
        .expect("the triggers")
        .collect::<Result<Vec<_>, _>>()
        .expect("their names");
    for trigger in triggers
        .iter()
        .filter(|name| name.starts_with(TRIGGER_PREFIX))
    {
        connection
            .execute_batch(&format!("DROP TRIGGER {trigger}"))
            .expect("the trigger goes");
    }
}

/// Every managed operation, run into every fault it can meet.
///
/// The fonts are two the operating system ships, so the suite skips itself on a machine that has
/// fewer.
pub(crate) mod suite {
    use std::cell::RefCell;
    use std::collections::{BTreeMap, BTreeSet};
    use std::path::{Path, PathBuf};

    use super::{
        FakeComputer, Fault, LedgerFault, PROVIDER, Step, break_ledger, ledger, mend_ledger,
        until_the_process_ends,
    };
    use crate::dto::ManagedStorageRecovery;
    use crate::font_platform::validate_font;
    use crate::google_fonts::{self, PreparedInstall};
    use crate::local_import::{ImportBatch, ImportVerdict, LOCAL_PROVIDER};
    use crate::managed_installations::ManagedInstallationRepository;
    use crate::managed_operations::OperationTurn;
    use crate::managed_ownership::{ManagedEnvironment, content_hash, names_the_same_path};
    use crate::managed_storage::ManagedStorage;
    use crate::managed_uninstall::{self, QUARANTINE_DIRECTORY};

    const FAMILY: &str = "gf:test";

    /// The two fonts every case works with: what the provider calls each, and the file it
    /// publishes it as. Two fonts from this computer stand in for their bytes.
    const FONTS: [(&str, &str); 2] = [
        ("gf:test:regular", "Test-Regular.ttf"),
        ("gf:test:bold", "Test-Bold.ttf"),
    ];

    /// The managed operations, each as the request a person makes.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(crate) enum Operation {
        /// Install both fonts of the family from the provider.
        Install,
        /// Import both fonts from files on this computer.
        Import,
        /// Remove the whole installed family.
        Remove,
        /// Put the first font's set-aside copy back.
        PutBack,
        /// Delete the first font's set-aside copy for good.
        Delete,
    }

    /// What a request came to, as the person who made it would see it.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(crate) enum Reported {
        /// Everything asked for is the case.
        Done,
        /// Some of it is not, and the operation said so.
        Failed,
        /// The process ended before it could say anything.
        Ended,
    }

    /// One thing in the way of an operation.
    #[derive(Debug, Clone, Copy)]
    enum Break {
        /// The computer meets the fault the `usize`th time its step comes up, counting from zero.
        Computer(Fault, usize),
        Ledger(LedgerFault),
        /// Another program has an installed font open and will not let it be moved or deleted.
        /// Which font, counting from zero. Only Windows keeps a file another program has open
        /// where it is, so these three are met there and nowhere else.
        #[cfg(windows)]
        FontInUse(usize),
        /// Another program has the first font's set-aside copy open in the same way.
        #[cfg(windows)]
        CopyInUse,
        /// Another program opens the font as soon as it is registered again.
        #[cfg(windows)]
        RestoredFontInUse,
        /// Something replaced the folder removed fonts are set aside in with a file.
        QuarantineIsAFile,
    }

    /// Whether the operation left its journal entry for the next launch.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Entry {
        Closed,
        Open,
    }

    /// What the ledger holds once the next launch has run.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Settles {
        /// What it held before the request: the operation was undone.
        Undone,
        /// What the request asked for: the operation could not be undone, so it was finished.
        Finished,
        /// An import's first font, without its second. The fonts of an import are independent.
        FirstFontOnly,
    }

    /// The installations and set-aside copies the ledger records, by identifier.
    #[derive(Debug, Clone, Default, PartialEq, Eq)]
    pub(crate) struct Books {
        pub(crate) installed: BTreeSet<String>,
        pub(crate) set_aside: BTreeSet<String>,
    }

    /// Everything a managed operation can change, as it stands.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub(crate) struct State {
        books: Books,
        open_entries: i64,
        font_folder: BTreeSet<String>,
        registry: BTreeMap<String, String>,
        quarantine: BTreeSet<PathBuf>,
    }

    pub(crate) struct TestFont {
        pub(crate) artifact_id: &'static str,
        pub(crate) file_name: &'static str,
        pub(crate) bytes: Vec<u8>,
    }

    impl TestFont {
        pub(crate) fn hash(&self) -> String {
            content_hash(&self.bytes)
        }

        /// The identifier the ledger gives this font when the provider installs it.
        pub(crate) fn provider_id(&self) -> String {
            format!("{PROVIDER}:{}", self.artifact_id)
        }

        /// The identifier the ledger gives this font when it is imported from a file.
        pub(crate) fn imported_id(&self) -> String {
            format!("{LOCAL_PROVIDER}:{}", self.hash())
        }
    }

    /// One account on one computer: its folders, its ledger, and the fonts a case works with.
    pub(crate) struct World {
        _profile: tempfile::TempDir,
        pub(crate) app_data_dir: PathBuf,
        pub(crate) computer: FakeComputer,
        pub(crate) repository: ManagedInstallationRepository,
        pub(crate) fonts: Vec<TestFont>,
        /// The files an import is given.
        chosen: Vec<PathBuf>,
        /// The copy a put back or a delete names, from when it was set aside.
        copy_id: RefCell<Option<String>>,
    }

    impl World {
        /// `None` on a machine without the fonts that stand in for a provider's.
        pub(crate) fn new() -> Option<Self> {
            let profile = tempfile::tempdir().expect("a temporary directory");
            let app_data_dir = profile
                .path()
                .join("AppData")
                .join("Roaming")
                .join("FontNest");
            let computer = FakeComputer::in_profile(profile.path());

            let chosen_folder = profile.path().join("Downloads");
            std::fs::create_dir_all(&chosen_folder).expect("the folder fonts are imported from");
            let (first, second) = crate::test_fonts::pair()?;
            let mut fonts = Vec::new();
            let mut chosen = Vec::new();
            for ((artifact_id, file_name), source) in FONTS.into_iter().zip([first, second]) {
                let bytes = source.bytes.clone();
                computer.publish(artifact_id, file_name, &bytes);
                let file = chosen_folder.join(file_name);
                std::fs::write(&file, &bytes).expect("a file to import");
                chosen.push(file);
                fonts.push(TestFont {
                    artifact_id,
                    file_name,
                    bytes,
                });
            }

            Some(Self {
                repository: ManagedInstallationRepository::in_app_data_dir(&app_data_dir),
                _profile: profile,
                app_data_dir,
                computer,
                fonts,
                chosen,
                copy_id: RefCell::new(None),
            })
        }

        /// Starts `FontNest`, which settles whatever the last run left unfinished.
        pub(crate) fn launch(&self) -> ManagedStorage {
            let session = self.launch_as_it_comes();
            assert_eq!(
                session.recovery_reason(),
                None,
                "the session may change managed fonts"
            );
            session
        }

        /// Starts `FontNest` without assuming the session it gets may change anything.
        pub(crate) fn launch_as_it_comes(&self) -> ManagedStorage {
            ManagedStorage::initialize_on(&self.app_data_dir, &self.computer)
        }

        /// Brings the computer to where `operation` starts from.
        pub(crate) fn arrange(&self, operation: Operation) {
            let session = self.launch();
            let earlier: &[Operation] = match operation {
                Operation::Install | Operation::Import => &[],
                Operation::Remove => &[Operation::Install],
                Operation::PutBack | Operation::Delete => &[Operation::Install, Operation::Remove],
            };
            for earlier in earlier {
                assert_eq!(self.ask(&session, *earlier), Reported::Done);
            }
            *self.copy_id.borrow_mut() = self
                .repository
                .quarantined_font(&self.fonts[0].provider_id())
                .expect("the ledger")
                .map(|font| font.copy_id());
        }

        /// Makes the request, and says what came of it.
        pub(crate) fn ask(&self, session: &ManagedStorage, operation: Operation) -> Reported {
            let done = until_the_process_ends(|| {
                session
                    .run_operation(|turn| self.perform(turn, operation))
                    .expect("a session that may change managed fonts")
            });
            match done {
                Some(true) => Reported::Done,
                Some(false) => Reported::Failed,
                None => Reported::Ended,
            }
        }

        /// Runs the operation and reports whether everything asked for is now the case.
        fn perform(&self, turn: &OperationTurn, operation: Operation) -> bool {
            let first = self.fonts[0].provider_id();
            let copy_id = self.copy_id.borrow().clone().unwrap_or_default();
            match operation {
                Operation::Install => google_fonts::complete_install(
                    turn,
                    self.downloaded(),
                    &self.repository,
                    &self.computer,
                )
                .is_ok(),
                Operation::Import => {
                    ImportBatch::prepare(&self.chosen, &self.repository, &self.computer)
                        .and_then(|batch| batch.install(turn, &self.repository, &self.computer))
                        .is_ok_and(|outcomes| {
                            outcomes.iter().all(|outcome| {
                                outcome.installed
                                    || outcome.refusal == Some(ImportVerdict::AlreadyInstalled)
                            })
                        })
                }
                Operation::Remove => managed_uninstall::uninstall_family(
                    turn,
                    &self.repository,
                    &self.app_data_dir,
                    PROVIDER,
                    FAMILY,
                    &[],
                    &self.computer,
                )
                .is_ok_and(|outcome| outcome.refused.is_empty()),
                Operation::PutBack => managed_uninstall::restore_copy(
                    turn,
                    &self.repository,
                    &self.app_data_dir,
                    &first,
                    &copy_id,
                    &self.computer,
                )
                .is_ok(),
                Operation::Delete => managed_uninstall::discard_copy(
                    turn,
                    &self.repository,
                    &self.app_data_dir,
                    &first,
                    &copy_id,
                )
                .is_ok(),
            }
        }

        /// The family, fetched and verified and waiting for its turn.
        fn downloaded(&self) -> PreparedInstall {
            let fonts = self
                .fonts
                .iter()
                .map(|font| (font.artifact_id, font.file_name, font.bytes.as_slice()))
                .collect::<Vec<_>>();
            PreparedInstall::for_test(FAMILY, "Test", &fonts)
        }

        /// What the ledger holds once `operation` has done everything it was asked.
        fn books_after(&self, operation: Operation) -> Books {
            let ids = |fonts: &[&TestFont]| fonts.iter().map(|font| font.provider_id()).collect();
            let (first, second) = (&self.fonts[0], &self.fonts[1]);
            match operation {
                Operation::Install => Books {
                    installed: ids(&[first, second]),
                    set_aside: BTreeSet::new(),
                },
                Operation::Import => Books {
                    installed: self.fonts.iter().map(TestFont::imported_id).collect(),
                    set_aside: BTreeSet::new(),
                },
                Operation::Remove => Books {
                    installed: BTreeSet::new(),
                    set_aside: ids(&[first, second]),
                },
                Operation::PutBack => Books {
                    installed: ids(&[first]),
                    set_aside: ids(&[second]),
                },
                Operation::Delete => Books {
                    installed: BTreeSet::new(),
                    set_aside: ids(&[second]),
                },
            }
        }

        fn put_in_the_way(&self, obstacle: Break) {
            match obstacle {
                Break::Computer(fault, occurrence) => self.computer.arm(fault, occurrence),
                Break::Ledger(fault) => break_ledger(&self.app_data_dir, fault),
                #[cfg(windows)]
                Break::FontInUse(which) => {
                    let installed = self
                        .repository
                        .all_installations()
                        .expect("the ledger")
                        .into_iter()
                        .find(|record| record.id == self.fonts[which].provider_id())
                        .expect("the font is installed");
                    self.computer
                        .open_elsewhere(Path::new(&installed.installed_path));
                }
                #[cfg(windows)]
                Break::CopyInUse => {
                    let copy = self
                        .repository
                        .quarantined_font(&self.fonts[0].provider_id())
                        .expect("the ledger")
                        .expect("the font is set aside");
                    self.computer
                        .open_elsewhere(Path::new(&copy.quarantine_path));
                }
                #[cfg(windows)]
                Break::RestoredFontInUse => self.computer.open_registered_fonts_elsewhere(),
                Break::QuarantineIsAFile => {
                    let quarantine = self.app_data_dir.join(QUARANTINE_DIRECTORY);
                    std::fs::remove_dir(&quarantine).expect("nothing is set aside yet");
                    std::fs::write(&quarantine, b"not a folder").expect("the file in its place");
                }
            }
        }

        /// Clears everything that was put in the way, as time and a restart do.
        fn clear_the_way(&self) {
            self.computer.disarm();
            mend_ledger(&self.app_data_dir);
            let quarantine = self.app_data_dir.join(QUARANTINE_DIRECTORY);
            if quarantine.is_file() {
                std::fs::remove_file(&quarantine).expect("the file goes");
            }
        }

        pub(crate) fn books(&self) -> Books {
            Books {
                installed: self
                    .repository
                    .all_installations()
                    .expect("the ledger")
                    .into_iter()
                    .map(|record| record.id)
                    .collect(),
                set_aside: self
                    .repository
                    .quarantined_fonts()
                    .expect("the ledger")
                    .into_iter()
                    .map(|font| font.id)
                    .collect(),
            }
        }

        /// How many journal entries are waiting for the next launch.
        pub(crate) fn open_entries(&self) -> i64 {
            ledger(&self.app_data_dir)
                .query_row(
                    "SELECT COUNT(*) FROM managed_operations WHERE state = 'open'",
                    [],
                    |row| row.get(0),
                )
                .expect("the journal")
        }

        /// The name of every file in the font folder.
        pub(crate) fn font_folder(&self) -> BTreeSet<String> {
            files_in(self.computer.font_directory())
                .into_iter()
                .filter_map(|path| Some(path.file_name()?.to_string_lossy().into_owned()))
                .collect()
        }

        /// Every file set aside, wherever under the quarantine it is.
        pub(crate) fn quarantine(&self) -> BTreeSet<PathBuf> {
            files_in(&self.app_data_dir.join(QUARANTINE_DIRECTORY))
                .into_iter()
                .flat_map(|operation| files_in(&operation))
                .collect()
        }

        pub(crate) fn state(&self) -> State {
            State {
                books: self.books(),
                open_entries: self.open_entries(),
                font_folder: self.font_folder(),
                registry: self.computer.registry(),
                quarantine: self.quarantine(),
            }
        }

        /// Checks the computer against the ledger, both ways: everything the ledger records is
        /// there as recorded, and nothing is there that the ledger does not record.
        pub(crate) fn assert_settled(&self, when: &str) {
            assert_eq!(self.open_entries(), 0, "{when}: nothing is left unfinished");

            let mut fonts = BTreeSet::new();
            let mut registrations = BTreeMap::new();
            for record in self.repository.all_installations().expect("the ledger") {
                let path = Path::new(&record.installed_path);
                let bytes = std::fs::read(path).unwrap_or_else(|error| {
                    panic!("{when}: {} is recorded as installed: {error}", record.id)
                });
                assert_eq!(
                    content_hash(&bytes),
                    record.source_hash,
                    "{when}: {} holds the bytes that were installed",
                    record.id
                );
                fonts.insert(
                    path.file_name()
                        .expect("a file name")
                        .to_string_lossy()
                        .into_owned(),
                );
                registrations.insert(record.registry_value_name, record.installed_path);
            }
            assert_eq!(
                self.font_folder(),
                fonts,
                "{when}: the font folder holds the fonts the ledger records, and nothing else"
            );
            let registry = self.computer.registry();
            assert_eq!(
                registry.keys().collect::<Vec<_>>(),
                registrations.keys().collect::<Vec<_>>(),
                "{when}: the fonts the ledger records are registered, and nothing else"
            );
            for (name, path) in &registrations {
                assert!(
                    names_the_same_path(&registry[name], path),
                    "{when}: {name} is registered to the file the ledger records"
                );
            }

            let mut copies = BTreeSet::new();
            for font in self.repository.quarantined_fonts().expect("the ledger") {
                let bytes = std::fs::read(&font.quarantine_path).unwrap_or_else(|error| {
                    panic!("{when}: {} is recorded as set aside: {error}", font.id)
                });
                assert_eq!(
                    content_hash(&bytes),
                    font.source_hash,
                    "{when}: the set-aside copy of {} holds the bytes that were removed",
                    font.id
                );
                copies.insert(PathBuf::from(font.quarantine_path));
            }
            assert_eq!(
                self.quarantine(),
                copies,
                "{when}: the quarantine holds the copies the ledger offers back, and nothing else"
            );
        }
    }

    /// The files and folders directly inside `folder`. Nothing, when it is not a folder.
    fn files_in(folder: &Path) -> Vec<PathBuf> {
        std::fs::read_dir(folder)
            .map(|entries| {
                entries
                    .map(|entry| entry.expect("a directory entry").path())
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Runs one operation into what is put in its way, then holds the journal to what it promises.
    ///
    /// 1. The operation reports what happened, and either leaves a journal entry or leaves the
    ///    computer exactly as the ledger describes it. Never neither.
    /// 2. While an entry is open, asking again is refused and changes nothing.
    /// 3. The next launch settles the computer: undone, or finished where undoing is impossible.
    /// 4. The same request made again then goes through, and made once more does nothing.
    /// 5. The launch after that finds nothing to do.
    fn check(
        operation: Operation,
        in_the_way: &[Break],
        reports: Reported,
        entry: Entry,
        settles: Settles,
    ) {
        let Some(world) = World::new() else {
            return; // Not every machine has these fonts.
        };
        world.arrange(operation);
        world.assert_settled("before the request");
        let before = world.books();
        let after = world.books_after(operation);

        // The run that meets the trouble.
        let session = world.launch();
        for obstacle in in_the_way {
            world.put_in_the_way(*obstacle);
        }
        assert_eq!(world.ask(&session, operation), reports);
        match entry {
            Entry::Closed => world.assert_settled("with no journal entry left open"),
            Entry::Open => {
                assert_eq!(
                    world.open_entries(),
                    1,
                    "the entry waits for the next launch"
                );
                if reports == Reported::Failed {
                    let left = world.state();
                    assert_eq!(
                        world.ask(&session, operation),
                        Reported::Failed,
                        "what an unfinished operation holds is not started on again"
                    );
                    assert_eq!(world.state(), left, "and asking changed nothing");
                }
            }
        }
        drop(session);
        world.clear_the_way();

        // The next launch.
        let session = world.launch();
        assert_eq!(
            session.status().recovered_operations,
            u32::from(entry == Entry::Open)
        );
        world.assert_settled("after the next launch");
        let settled = match settles {
            Settles::Undone => before,
            Settles::Finished => after.clone(),
            Settles::FirstFontOnly => Books {
                installed: BTreeSet::from([world.fonts[0].imported_id()]),
                set_aside: BTreeSet::new(),
            },
        };
        assert_eq!(world.books(), settled);

        // The same request, made again.
        assert_eq!(world.ask(&session, operation), Reported::Done);
        world.assert_settled("after asking again");
        assert_eq!(world.books(), after);

        // And once more: a request made twice is not an error, and does nothing the second time.
        let finished = world.state();
        assert_eq!(world.ask(&session, operation), Reported::Done);
        assert_eq!(world.state(), finished);
        drop(session);

        // Nothing is left for the launch after that.
        let session = world.launch();
        assert_eq!(session.status().recovered_operations, 0);
        assert_eq!(world.state(), finished);
    }

    /// One row per boundary: the operation, what is in its way, what it reports, whether its
    /// journal entry is left for the next launch, and what the ledger holds after that launch.
    macro_rules! cases {
        ($($(#[$only:meta])* $name:ident: $operation:ident, [$($obstacle:expr),+] => $reports:ident, $entry:ident, $settles:ident;)+) => {
            $(
                $(#[$only])*
                #[test]
                fn $name() {
                    check(
                        Operation::$operation,
                        &[$($obstacle),+],
                        Reported::$reports,
                        Entry::$entry,
                        Settles::$settles,
                    );
                }
            )+
        };
    }

    use Break::{Computer, Ledger, QuarantineIsAFile};
    #[cfg(windows)]
    use Break::{CopyInUse, FontInUse, RestoredFontInUse};
    use Fault::{EndsAfter, EndsBefore, EndsWhileWriting, Refused};
    use LedgerFault::{
        CloseEntry, ForgetInstallation, ForgetSetAside, OpenEntry, RecordInstallation,
        RecordSetAside,
    };
    use Step::{LoadFont, Register, RollBack, Unregister, WriteFile, WriteRegistry};

    // Installing a family from a provider is all or nothing: a font that will not install takes
    // the ones before it back.
    cases! {
        an_install_the_journal_cannot_open_never_starts:
            Install, [Ledger(OpenEntry)] => Failed, Closed, Undone;
        an_install_whose_first_file_cannot_be_written_leaves_nothing:
            Install, [Computer(Refused(WriteFile), 0)] => Failed, Closed, Undone;
        an_install_whose_second_file_cannot_be_written_takes_back_the_first:
            Install, [Computer(Refused(WriteFile), 1)] => Failed, Closed, Undone;
        an_install_the_registry_refuses_takes_back_its_file_and_the_font_before_it:
            Install, [Computer(Refused(WriteRegistry), 1)] => Failed, Closed, Undone;
        an_install_windows_will_not_load_takes_back_everything_it_wrote:
            Install, [Computer(Refused(LoadFont), 1)] => Failed, Closed, Undone;
        an_install_that_cannot_be_taken_back_is_left_for_the_next_launch:
            Install, [Computer(Refused(LoadFont), 1), Computer(Refused(RollBack), 0)]
                => Failed, Open, Undone;
        an_install_the_ledger_cannot_record_is_taken_back:
            Install, [Ledger(RecordInstallation)] => Failed, Closed, Undone;
        an_install_whose_entry_cannot_be_closed_is_closed_by_the_next_launch:
            Install, [Ledger(CloseEntry)] => Failed, Open, Undone;
        an_install_cut_short_before_it_wrote_anything_is_closed:
            Install, [Computer(EndsBefore(WriteFile), 0)] => Ended, Open, Undone;
        an_install_cut_short_mid_write_loses_the_half_written_copy:
            Install, [Computer(EndsWhileWriting, 1)] => Ended, Open, Undone;
        an_install_cut_short_before_the_registry_loses_its_files:
            Install, [Computer(EndsBefore(WriteRegistry), 1)] => Ended, Open, Undone;
        an_install_cut_short_before_the_font_loads_loses_its_registration:
            Install, [Computer(EndsBefore(LoadFont), 1)] => Ended, Open, Undone;
        an_install_cut_short_before_the_ledger_records_it_is_taken_back:
            Install, [Computer(EndsAfter(LoadFont), 1)] => Ended, Open, Undone;
    }

    // The fonts of an import are independent: one that will not install does not undo the ones
    // that did. Only the whole import failing to be recorded takes them all back.
    cases! {
        an_import_the_journal_cannot_open_never_starts:
            Import, [Ledger(OpenEntry)] => Failed, Closed, Undone;
        an_import_keeps_the_font_before_one_that_cannot_be_written:
            Import, [Computer(Refused(WriteFile), 1)] => Failed, Closed, FirstFontOnly;
        an_import_keeps_the_font_before_one_the_registry_refuses:
            Import, [Computer(Refused(WriteRegistry), 1)] => Failed, Closed, FirstFontOnly;
        an_import_keeps_the_font_before_one_windows_will_not_load:
            Import, [Computer(Refused(LoadFont), 1)] => Failed, Closed, FirstFontOnly;
        an_import_the_ledger_cannot_record_is_taken_back_by_the_next_launch:
            Import, [Ledger(RecordInstallation)] => Failed, Open, Undone;
        an_import_whose_entry_cannot_be_closed_is_taken_back_by_the_next_launch:
            Import, [Ledger(CloseEntry)] => Failed, Open, Undone;
        an_import_cut_short_before_it_wrote_anything_is_closed:
            Import, [Computer(EndsBefore(WriteFile), 0)] => Ended, Open, Undone;
        an_import_cut_short_mid_write_loses_the_half_written_copy:
            Import, [Computer(EndsWhileWriting, 1)] => Ended, Open, Undone;
        an_import_cut_short_before_the_registry_loses_its_files:
            Import, [Computer(EndsBefore(WriteRegistry), 1)] => Ended, Open, Undone;
        an_import_cut_short_before_the_font_loads_loses_its_registration:
            Import, [Computer(EndsBefore(LoadFont), 1)] => Ended, Open, Undone;
        an_import_cut_short_before_the_ledger_records_it_is_taken_back:
            Import, [Computer(EndsAfter(LoadFont), 1)] => Ended, Open, Undone;
    }

    // A removal that stops partway is put back by the next launch, because until it commits the
    // ledger still says the fonts are installed.
    cases! {
        a_removal_the_journal_cannot_open_never_starts:
            Remove, [Ledger(OpenEntry)] => Failed, Closed, Undone;
        a_removal_with_nowhere_to_set_fonts_aside_never_starts:
            Remove, [QuarantineIsAFile] => Failed, Closed, Undone;
        a_removal_whose_first_font_cannot_be_unregistered_is_put_back:
            Remove, [Computer(Refused(Unregister), 0)] => Failed, Open, Undone;
        a_removal_whose_second_font_cannot_be_unregistered_puts_the_first_back:
            Remove, [Computer(Refused(Unregister), 1)] => Failed, Open, Undone;
        #[cfg(windows)]
        a_removal_of_a_font_another_program_has_open_is_put_back:
            Remove, [FontInUse(1)] => Failed, Open, Undone;
        a_removal_the_ledger_cannot_record_is_put_back:
            Remove, [Ledger(RecordSetAside)] => Failed, Open, Undone;
        a_removal_that_cannot_forget_the_installation_is_put_back:
            Remove, [Ledger(ForgetInstallation)] => Failed, Open, Undone;
        a_removal_whose_entry_cannot_be_closed_is_put_back:
            Remove, [Ledger(CloseEntry)] => Failed, Open, Undone;
        a_removal_cut_short_before_it_changed_anything_is_closed:
            Remove, [Computer(EndsBefore(Unregister), 0)] => Ended, Open, Undone;
        a_removal_cut_short_before_the_file_moved_registers_the_font_again:
            Remove, [Computer(EndsAfter(Unregister), 0)] => Ended, Open, Undone;
        a_removal_cut_short_between_fonts_puts_the_first_back:
            Remove, [Computer(EndsBefore(Unregister), 1)] => Ended, Open, Undone;
        a_removal_cut_short_before_the_second_file_moved_puts_both_back:
            Remove, [Computer(EndsAfter(Unregister), 1)] => Ended, Open, Undone;
    }

    // A restore that stops partway is set back aside, at once when it can be and by the next
    // launch when it cannot, because until it commits the ledger still says the font is set aside.
    cases! {
        a_restore_the_journal_cannot_open_never_starts:
            PutBack, [Ledger(OpenEntry)] => Failed, Closed, Undone;
        #[cfg(windows)]
        a_restore_of_a_copy_another_program_has_open_leaves_it_set_aside:
            PutBack, [CopyInUse] => Failed, Closed, Undone;
        a_restore_windows_will_not_register_is_set_back_aside:
            PutBack, [Computer(Refused(Register), 0)] => Failed, Closed, Undone;
        a_restore_the_ledger_cannot_record_is_set_back_aside:
            PutBack, [Ledger(RecordInstallation)] => Failed, Closed, Undone;
        a_restore_that_cannot_clear_the_set_aside_record_is_set_back_aside:
            PutBack, [Ledger(ForgetSetAside)] => Failed, Closed, Undone;
        a_restore_whose_entry_cannot_be_closed_is_closed_by_the_next_launch:
            PutBack, [Ledger(CloseEntry)] => Failed, Open, Undone;
        a_restore_that_cannot_be_set_back_aside_is_left_for_the_next_launch:
            PutBack, [Ledger(RecordInstallation), Computer(Refused(Unregister), 0)]
                => Failed, Open, Undone;
        #[cfg(windows)]
        a_restore_another_program_opened_is_set_back_aside_once_it_lets_go:
            PutBack, [Ledger(RecordInstallation), RestoredFontInUse] => Failed, Open, Undone;
        a_restore_cut_short_before_the_font_was_registered_is_set_back_aside:
            PutBack, [Computer(EndsBefore(Register), 0)] => Ended, Open, Undone;
        a_restore_cut_short_before_the_ledger_records_it_is_set_back_aside:
            PutBack, [Computer(EndsAfter(Register), 0)] => Ended, Open, Undone;
    }

    // A delete is the one step nothing can take back. One that did not delete is undone, and one
    // that did is finished.
    cases! {
        a_delete_the_journal_cannot_open_never_starts:
            Delete, [Ledger(OpenEntry)] => Failed, Closed, Undone;
        #[cfg(windows)]
        a_delete_of_a_copy_another_program_has_open_keeps_it:
            Delete, [CopyInUse] => Failed, Closed, Undone;
        #[cfg(windows)]
        a_delete_that_deleted_nothing_and_cannot_close_keeps_the_copy:
            Delete, [CopyInUse, Ledger(CloseEntry)] => Failed, Open, Undone;
        a_delete_the_ledger_cannot_record_is_finished_by_the_next_launch:
            Delete, [Ledger(ForgetSetAside)] => Failed, Open, Finished;
        a_delete_whose_entry_cannot_be_closed_is_finished_by_the_next_launch:
            Delete, [Ledger(CloseEntry)] => Failed, Open, Finished;
    }

    /// An install that ended with both fonts on the computer and nothing in the ledger.
    fn an_unfinished_install() -> Option<World> {
        let world = World::new()?;
        let session = world.launch();
        world.computer.arm(EndsAfter(LoadFont), 1);
        assert_eq!(world.ask(&session, Operation::Install), Reported::Ended);
        assert_eq!(world.font_folder().len(), 2);
        Some(world)
    }

    /// Puts the first font where an install would put it, registered, with no ledger behind it:
    /// somebody else's doing. Reports the file and the name it is registered under.
    fn a_font_already_there(world: &World) -> (PathBuf, String) {
        let font = &world.fonts[0];
        let plan = world
            .computer
            .plan_installation(
                font.file_name,
                &font.hash(),
                &validate_font(&font.bytes).expect("a real font"),
            )
            .expect("where an install would put it");
        std::fs::create_dir_all(world.computer.font_directory()).expect("the font folder");
        std::fs::write(&plan.installed_path, &font.bytes).expect("the font already there");
        world
            .computer
            .register(&plan.registry_value_name, &plan.installed_path);
        (plan.installed_path, plan.registry_value_name)
    }

    fn assert_still_there(world: &World, (file, registered_as): &(PathBuf, String)) {
        assert_eq!(
            std::fs::read(file).expect("the font is still there"),
            world.fonts[0].bytes
        );
        assert!(
            world
                .computer
                .registered_font_path(registered_as)
                .is_some_and(|path| names_the_same_path(&path, &file.to_string_lossy())),
            "and still registered"
        );
    }

    // An install journals where each font will go before it writes anything, and the next launch
    // removes what is at those paths. So a font that is already there has to stop the install
    // before the journal names it: it is not this install's, and not `FontNest`'s to remove.
    #[test]
    fn a_font_already_in_the_folder_is_never_taken_by_an_install_that_stops() {
        let Some(world) = World::new() else {
            return;
        };
        let already_there = a_font_already_there(&world);

        // Anything the install got as far as journalling would be left for the next launch.
        let session = world.launch();
        world.computer.arm(EndsBefore(WriteFile), 0);
        break_ledger(&world.app_data_dir, CloseEntry);
        assert_eq!(world.ask(&session, Operation::Install), Reported::Failed);
        assert_eq!(world.open_entries(), 0, "the journal never named the font");
        drop(session);
        world.clear_the_way();

        let session = world.launch();

        assert_eq!(session.status().recovered_operations, 0);
        assert_still_there(&world, &already_there);
        assert_eq!(world.books(), Books::default());
    }

    // An import leaves that font out and goes on with the rest, so the entry it leaves behind
    // when it stops names only what it was going to write.
    #[test]
    fn a_font_already_in_the_folder_is_never_taken_by_an_import_that_stops() {
        let Some(world) = World::new() else {
            return;
        };
        let already_there = a_font_already_there(&world);

        let session = world.launch();
        break_ledger(&world.app_data_dir, RecordInstallation);
        assert_eq!(world.ask(&session, Operation::Import), Reported::Failed);
        assert_eq!(world.open_entries(), 1, "the second font is left to undo");
        assert_eq!(world.font_folder().len(), 2);
        drop(session);
        world.clear_the_way();

        let session = world.launch();

        assert_eq!(session.status().recovered_operations, 1);
        assert_still_there(&world, &already_there);
        assert_eq!(
            world.font_folder().len(),
            1,
            "the second font was taken back"
        );
        assert_eq!(world.books(), Books::default());
    }

    #[test]
    fn a_launch_that_cannot_take_an_install_back_tries_again_and_then_gives_up() {
        let Some(world) = an_unfinished_install() else {
            return;
        };

        for attempt in 1..=3 {
            world.computer.arm(Refused(RollBack), 0);
            let session = world.launch();
            let status = session.status();
            assert_eq!(status.recovered_operations, 0, "attempt {attempt}");
            assert_eq!(
                status.quarantined_operations,
                u32::from(attempt == 3),
                "attempt {attempt}"
            );
            assert_eq!(
                world.font_folder().len(),
                2,
                "the fonts stay where they are"
            );
        }
        assert_eq!(world.open_entries(), 0, "an entry given up on is not open");

        // Later launches leave it alone, and keep saying that it is there.
        world.computer.disarm();
        let session = world.launch();
        assert_eq!(session.status().recovered_operations, 0);
        assert_eq!(session.status().quarantined_operations, 1);
        assert_eq!(world.font_folder().len(), 2);

        // What it left behind is not installed over.
        assert_eq!(world.ask(&session, Operation::Install), Reported::Failed);
        assert_eq!(world.open_entries(), 0);
        assert_eq!(world.font_folder().len(), 2);
        assert_eq!(world.books(), Books::default());
    }

    #[test]
    fn a_launch_cut_short_while_undoing_is_finished_by_the_next_one() {
        let Some(world) = an_unfinished_install() else {
            return;
        };

        world.computer.arm(EndsAfter(RollBack), 0);
        let cut_short = until_the_process_ends(|| world.launch());
        assert!(cut_short.is_none(), "the launch ended partway");
        assert_eq!(world.font_folder().len(), 1, "one font was taken back");
        assert_eq!(world.open_entries(), 1);

        let session = world.launch();

        assert_eq!(session.status().recovered_operations, 1);
        world.assert_settled("after the launch that finished it");
        assert_eq!(world.books(), Books::default());
    }

    #[test]
    fn a_launch_that_cannot_close_what_it_undid_is_read_only_until_one_can() {
        let Some(world) = an_unfinished_install() else {
            return;
        };

        break_ledger(&world.app_data_dir, CloseEntry);
        let session = world.launch_as_it_comes();
        assert_eq!(
            session.recovery_reason(),
            Some(ManagedStorageRecovery::LedgerUnavailable)
        );
        assert_eq!(world.open_entries(), 1);
        assert!(
            session.run_operation(|_| ()).is_err(),
            "a session that could not settle the journal changes nothing"
        );
        drop(session);

        mend_ledger(&world.app_data_dir);
        let session = world.launch();
        assert_eq!(session.status().recovered_operations, 1);
        world.assert_settled("once the ledger could be written");
    }

    #[test]
    fn a_launch_that_cannot_count_a_failed_attempt_is_read_only() {
        let Some(world) = an_unfinished_install() else {
            return;
        };

        world.computer.arm(Refused(RollBack), 0);
        break_ledger(&world.app_data_dir, LedgerFault::UpdateEntry);
        let session = world.launch_as_it_comes();

        assert_eq!(
            session.recovery_reason(),
            Some(ManagedStorageRecovery::LedgerUnavailable)
        );
        assert_eq!(world.font_folder().len(), 2);
        assert_eq!(world.open_entries(), 1);
    }

    #[test]
    fn a_journal_that_cannot_be_read_makes_the_session_read_only_and_touches_nothing() {
        let Some(world) = an_unfinished_install() else {
            return;
        };
        // An entry no build of FontNest could have written: the count of attempts is not a number.
        ledger(&world.app_data_dir)
            .execute("UPDATE managed_operations SET attempts = 'many'", [])
            .expect("the edit");
        let before = world.state();

        let session = world.launch_as_it_comes();

        assert_eq!(
            session.recovery_reason(),
            Some(ManagedStorageRecovery::LedgerDamaged)
        );
        assert!(!session.status().writable);
        assert_eq!(
            world.state(),
            before,
            "nothing is undone from a journal that cannot be read"
        );
    }

    // Undoing moves fonts through the font folder and the quarantine, so it waits for a launch
    // that finds both sound.
    #[test]
    fn nothing_is_undone_while_a_folder_fonts_move_through_is_unusable() {
        let Some(world) = an_unfinished_install() else {
            return;
        };
        world.put_in_the_way(QuarantineIsAFile);
        let before = world.state();

        let session = world.launch_as_it_comes();

        assert_eq!(
            session.recovery_reason(),
            Some(ManagedStorageRecovery::ManagedFolderUnusable)
        );
        assert_eq!(world.state(), before);
        drop(session);

        world.clear_the_way();
        let session = world.launch();
        assert_eq!(session.status().recovered_operations, 1);
        world.assert_settled("once the folder was sound");
    }

    #[test]
    fn a_removal_that_cannot_be_put_back_at_one_launch_is_put_back_at_the_next() {
        let Some(world) = World::new() else {
            return;
        };
        world.arrange(Operation::Remove);
        let session = world.launch();
        break_ledger(&world.app_data_dir, RecordSetAside);
        assert_eq!(world.ask(&session, Operation::Remove), Reported::Failed);
        drop(session);
        world.clear_the_way();

        // Windows will not register the first font again.
        world.computer.arm(Refused(Register), 0);
        let session = world.launch();
        assert_eq!(session.status().recovered_operations, 0);
        assert_eq!(world.open_entries(), 1, "the removal still holds its fonts");
        assert_eq!(world.ask(&session, Operation::Remove), Reported::Failed);
        drop(session);

        let session = world.launch();
        assert_eq!(session.status().recovered_operations, 1);
        world.assert_settled("once both fonts could be registered");
        assert_eq!(world.books(), world.books_after(Operation::Install));
    }

    #[test]
    fn a_restore_that_cannot_be_set_back_aside_at_one_launch_is_at_the_next() {
        let Some(world) = World::new() else {
            return;
        };
        world.arrange(Operation::PutBack);
        let before = world.books();
        let session = world.launch();
        world.computer.arm(EndsAfter(Register), 0);
        assert_eq!(world.ask(&session, Operation::PutBack), Reported::Ended);
        drop(session);

        // Windows will not take the font out of service.
        world.computer.arm(Refused(Unregister), 0);
        let session = world.launch();
        assert_eq!(session.status().recovered_operations, 0);
        assert_eq!(world.open_entries(), 1, "the restore still holds its font");
        drop(session);

        let session = world.launch();
        assert_eq!(session.status().recovered_operations, 1);
        world.assert_settled("once the font could be unregistered");
        assert_eq!(world.books(), before);
    }

    #[test]
    fn a_delete_the_ledger_still_cannot_record_at_the_next_launch_keeps_the_session_read_only() {
        let Some(world) = World::new() else {
            return;
        };
        world.arrange(Operation::Delete);
        let session = world.launch();
        break_ledger(&world.app_data_dir, ForgetSetAside);
        assert_eq!(world.ask(&session, Operation::Delete), Reported::Failed);
        drop(session);

        let session = world.launch_as_it_comes();
        assert_eq!(
            session.recovery_reason(),
            Some(ManagedStorageRecovery::LedgerUnavailable)
        );
        drop(session);

        world.clear_the_way();
        let session = world.launch();
        assert_eq!(session.status().recovered_operations, 1);
        world.assert_settled("once the record could be forgotten");
        assert_eq!(world.books(), world.books_after(Operation::Delete));
    }
}
