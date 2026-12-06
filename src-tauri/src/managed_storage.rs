//! Guards every mutation of managed font state behind what has to be true before one is safe:
//!
//! 1. this process holds the interprocess writer lock;
//! 2. the managed-installation ledger is intact and at a schema this build understands;
//! 3. the folders managed fonts move between are the folders they are supposed to be;
//! 4. every operation an earlier run left unfinished has been settled, or is still held by its
//!    journal entry, and the ledger did not fail while that was worked out.
//!
//! When any of them fails `FontNest` keeps running as a read-only catalogue and inspector, and the
//! commands that install, update, uninstall, repair, or restore fonts refuse to run rather than
//! working from a ledger or a folder they cannot trust. The checks run in that order and stop at
//! the first that fails, so nothing is migrated in a ledger that is damaged and nothing is moved
//! through a folder that is not what it should be.
//!
//! The writer lock keeps other processes out. Inside this one, [`ManagedStorage::run_operation`]
//! is the only way to a turn in the [`OperationQueue`], so the operations cannot overlap each
//! other and none of them can start in a session that is read-only.

use std::fs::{File, OpenOptions};
use std::path::Path;

use crate::dto::{FontOrigin, ManagedStorageRecovery, ManagedStorageStatus};
use crate::font_origin;
use crate::font_platform::MANAGED_FILE_PREFIX;
use crate::managed_installations::{LedgerError, ManagedInstallationRepository};
use crate::managed_operations::{OperationQueue, OperationTurn};
use crate::managed_ownership::{ManagedEnvironment, SystemEnvironment};
use crate::managed_recovery::{RecoveryReport, recover_interrupted_operations};
use crate::managed_uninstall::QUARANTINE_DIRECTORY;

/// Lock file next to the ledger. Its contents are never read; holding the handle open is the
/// whole signal.
const WRITER_LOCK_FILE_NAME: &str = "fontnest.lock";

/// Windows reports a second exclusive open of the same file with one of these two codes.
#[cfg(windows)]
const SHARING_VIOLATION: i32 = 32;
#[cfg(windows)]
const LOCK_VIOLATION: i32 = 33;

/// Whether this process may mutate managed font state, and why not when it may not.
pub struct ManagedStorage {
    recovery: Option<ManagedStorageRecovery>,
    /// What startup recovery undid, so the session can report it once rather than let the user
    /// discover fonts they never finished installing.
    report: RecoveryReport,
    /// Held open for the lifetime of the process. Dropping it releases the writer lock, so it
    /// lives here rather than in the function that acquired it.
    _writer_lock: Option<File>,
    /// The line this session's managed operations wait in.
    operations: OperationQueue,
}

impl ManagedStorage {
    /// Decides whether this session may change managed fonts on this computer, falling back to
    /// read-only recovery mode at the first check that fails.
    pub fn initialize(app_data_dir: &Path) -> Self {
        Self::initialize_on(app_data_dir, &SystemEnvironment)
    }

    /// [`Self::initialize`] against the computer `environment` stands for, so the checks and the
    /// recovery they lead to can be run on a font folder and a registry a test controls.
    pub fn initialize_on(app_data_dir: &Path, environment: &impl ManagedEnvironment) -> Self {
        if let Err(error) = std::fs::create_dir_all(app_data_dir) {
            log::error!("The managed font directory could not be created: {error}");
            return Self::recovery(ManagedStorageRecovery::LedgerUnavailable);
        }

        let writer_lock = match acquire_writer_lock(&app_data_dir.join(WRITER_LOCK_FILE_NAME)) {
            Ok(lock) => lock,
            Err(reason) => return Self::recovery(reason),
        };

        let repository = ManagedInstallationRepository::in_app_data_dir(app_data_dir);
        if let Err(error) = repository.initialize() {
            log::error!(
                "The managed-installation ledger could not be prepared: {}",
                with_causes(&error)
            );
            return Self::recovery(reason_for(&error));
        }

        // Recovery moves fonts between these folders, so they are checked before it runs. An
        // unfinished operation waits in the journal for a launch that finds them sound.
        if let Err(error) = verify_managed_folders(app_data_dir, environment) {
            log::error!(
                "A folder managed fonts move through cannot be used: {}",
                with_causes(&error)
            );
            return Self::recovery(ManagedStorageRecovery::ManagedFolderUnusable);
        }

        // This process holds the writer lock and the ledger is sound, so anything the operation
        // journal still holds open belongs to a run that never finished. Undo it before the first
        // command can act on a computer nobody has accounted for. If the journal cannot be read,
        // or the ledger fails partway, nobody has accounted for it, and the session stays
        // read-only.
        let report = match recover_interrupted_operations(&repository, app_data_dir, environment) {
            Ok(report) => report,
            Err(error) => {
                log::error!(
                    "Unfinished font operations could not be settled: {}",
                    with_causes(&error)
                );
                return Self::recovery(reason_for(&error));
            }
        };

        Self {
            recovery: None,
            report,
            _writer_lock: Some(writer_lock),
            operations: OperationQueue::default(),
        }
    }

    fn recovery(reason: ManagedStorageRecovery) -> Self {
        Self {
            recovery: Some(reason),
            report: RecoveryReport::default(),
            _writer_lock: None,
            operations: OperationQueue::default(),
        }
    }

    pub const fn status(&self) -> ManagedStorageStatus {
        ManagedStorageStatus {
            writable: self.recovery.is_none(),
            reason: self.recovery,
            recovered_operations: self.report.recovered,
            quarantined_operations: self.report.quarantined,
        }
    }

    pub const fn recovery_reason(&self) -> Option<ManagedStorageRecovery> {
        self.recovery
    }

    /// # Errors
    ///
    /// Returns the recovery reason when managed font state must not be mutated.
    pub const fn ensure_writable(&self) -> Result<(), ManagedStorageRecovery> {
        match self.recovery {
            Some(reason) => Err(reason),
            None => Ok(()),
        }
    }

    /// Runs one managed operation when its turn comes.
    ///
    /// Everything the operation decides has to be decided in here, with the turn held. What was
    /// read before it was waiting may have been changed by whatever it waited for.
    ///
    /// # Errors
    ///
    /// Returns the recovery reason, without waiting, when managed font state must not be mutated.
    ///
    /// # Panics
    ///
    /// Panics on a thread driving async work; see [`OperationQueue::with_turn`].
    pub fn run_operation<T>(
        &self,
        work: impl FnOnce(&OperationTurn) -> T,
    ) -> Result<T, ManagedStorageRecovery> {
        self.ensure_writable()?;
        Ok(self.operations.with_turn(work))
    }

    /// Runs something that must not cut an operation short, once the ones already asked for are
    /// done. Nothing else starts while it runs. It is given no turn, so it cannot change managed
    /// fonts itself, and it works in a read-only session, where there is nothing to wait for.
    ///
    /// # Panics
    ///
    /// Panics on a thread driving async work; see [`OperationQueue::with_turn`].
    pub fn run_between_operations<T>(&self, work: impl FnOnce() -> T) -> T {
        self.operations.with_turn(|_| work())
    }

    /// Whether a managed operation is running now, so somebody waiting can be told why.
    #[must_use]
    pub fn is_operation_running(&self) -> bool {
        self.operations.is_busy()
    }
}

/// The reason a session gives for being read-only when the ledger is what failed.
const fn reason_for(error: &LedgerError) -> ManagedStorageRecovery {
    match error {
        LedgerError::SchemaTooNew { .. } => ManagedStorageRecovery::SchemaTooNew,
        LedgerError::Damaged(_) => ManagedStorageRecovery::LedgerDamaged,
        LedgerError::Storage(_) | LedgerError::Unavailable(_) => {
            ManagedStorageRecovery::LedgerUnavailable
        }
    }
}

/// An error and everything underneath it, for the one place it is logged.
fn with_causes(error: &dyn std::error::Error) -> String {
    let mut message = error.to_string();
    let mut cause = error.source();
    while let Some(error) = cause {
        message.push_str(": ");
        message.push_str(&error.to_string());
        cause = error.source();
    }
    message
}

/// Why a folder managed fonts move through cannot be used.
#[derive(Debug, thiserror::Error)]
enum ManagedFolderError {
    #[error("this account has no per-user font folder")]
    FontFolderUnknown,
    #[error("the per-user font folder is not a folder")]
    FontFolderNotAFolder,
    #[error("the per-user font folder leads somewhere that is not a per-user font folder")]
    FontFolderElsewhere,
    #[error("the folder removed fonts are set aside in is a file or a link")]
    QuarantineNotAFolder,
    #[error("the folder could not be looked at or made")]
    Io(#[from] std::io::Error),
}

/// Checks the two folders a managed font is ever written to or taken from, before anything moves
/// through them.
///
/// Every operation checks the file it acts on. This checks the ground under all of them once, so
/// a session whose folders are wrong refuses plainly at the start instead of failing one font at a
/// time.
fn verify_managed_folders(
    app_data_dir: &Path,
    environment: &impl ManagedEnvironment,
) -> Result<(), ManagedFolderError> {
    verify_font_folder(environment)?;
    prepare_quarantine(app_data_dir)
}

/// The per-user font folder has to be somewhere removal would accept a font from.
///
/// Installing writes into whatever this folder resolves to, and removal only ever proves a font
/// that resolves inside a per-user font folder. A folder that has been made to lead somewhere
/// else, the machine's own font folder for one, would take fonts `FontNest` could never show to be
/// its own and so could never take back.
fn verify_font_folder(environment: &impl ManagedEnvironment) -> Result<(), ManagedFolderError> {
    let Some(directory) = environment.user_font_directory() else {
        // A platform FontNest cannot manage fonts on names no folder, and installs nothing there.
        return if cfg!(windows) {
            Err(ManagedFolderError::FontFolderUnknown)
        } else {
            Ok(())
        };
    };
    match std::fs::symlink_metadata(&directory) {
        Ok(_) => {}
        // Nobody has installed a font for this account yet. The first install makes the folder.
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(ManagedFolderError::Io(error)),
    }
    // A link that leads nowhere fails here, which is the answer for one.
    let resolved = std::fs::canonicalize(&directory)?;
    if !resolved.is_dir() {
        return Err(ManagedFolderError::FontFolderNotAFolder);
    }
    // The question removal asks of every font, asked of a font that would be written here.
    let would_be_installed = resolved.join(format!("{MANAGED_FILE_PREFIX}font.ttf"));
    if font_origin::classify(&would_be_installed, "") != FontOrigin::UserInstalled {
        return Err(ManagedFolderError::FontFolderElsewhere);
    }
    Ok(())
}

/// Makes the folder removed fonts are set aside in, and refuses one that is not a plain folder.
///
/// Putting a font back and deleting one both check that the file is inside this folder as the
/// filesystem resolves it. A link here would move that boundary to wherever it leads, so a record
/// somebody edited could reach files that were never set aside.
fn prepare_quarantine(app_data_dir: &Path) -> Result<(), ManagedFolderError> {
    let quarantine = app_data_dir.join(QUARANTINE_DIRECTORY);
    match std::fs::create_dir(&quarantine) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(error) => return Err(ManagedFolderError::Io(error)),
    }
    // Not followed: a link to a folder is not a folder here.
    if !std::fs::symlink_metadata(&quarantine)?.is_dir() {
        return Err(ManagedFolderError::QuarantineNotAFolder);
    }
    Ok(())
}

/// Takes the interprocess writer lock by opening the lock file with no sharing allowed. Windows
/// releases the handle when the process ends, including after a crash, so a stale lock file never
/// keeps the next launch out.
#[cfg(windows)]
fn acquire_writer_lock(path: &Path) -> Result<File, ManagedStorageRecovery> {
    use std::os::windows::fs::OpenOptionsExt;

    OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .share_mode(0)
        .open(path)
        .map_err(|error| {
            let taken = matches!(
                error.raw_os_error(),
                Some(SHARING_VIOLATION | LOCK_VIOLATION)
            );
            if taken {
                log::error!("Another FontNest process holds the managed font writer lock.");
                ManagedStorageRecovery::Locked
            } else {
                log::error!("The managed font writer lock could not be taken: {error}");
                ManagedStorageRecovery::LedgerUnavailable
            }
        })
}

/// Placeholder for the platforms that cannot manage fonts yet. Creating the file proves the
/// directory is writable but claims nothing about other processes; a real advisory lock lands with
/// the macOS and Linux platform adapters, which are the first builds able to mutate font state
/// there.
#[cfg(not(windows))]
fn acquire_writer_lock(path: &Path) -> Result<File, ManagedStorageRecovery> {
    OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .open(path)
        .map_err(|error| {
            log::error!("The managed font writer lock could not be taken: {error}");
            ManagedStorageRecovery::LedgerUnavailable
        })
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::ManagedStorage;
    use crate::dto::ManagedStorageRecovery;
    use crate::managed_faults::FakeComputer;
    #[cfg(windows)]
    use crate::managed_faults::junction;
    use crate::managed_installations::{
        LEDGER_FILE_NAME, ManagedInstallationRepository, SCHEMA_VERSION,
    };
    use crate::managed_uninstall::QUARANTINE_DIRECTORY;

    /// Starts a session whose application data is `root`, on a computer whose font folder is
    /// inside `root` too, so nothing here looks at the machine the test runs on.
    fn launch(root: &Path) -> ManagedStorage {
        ManagedStorage::initialize_on(root, &FakeComputer::in_profile(root))
    }

    fn read_only_because(storage: &ManagedStorage, reason: ManagedStorageRecovery) {
        assert_eq!(storage.ensure_writable(), Err(reason));
        assert!(!storage.status().writable);
        assert_eq!(storage.run_operation(|_| ()), Err(reason));
    }

    #[test]
    fn a_fresh_application_directory_is_writable() {
        let temp = tempfile::tempdir().expect("a temporary directory");

        let storage = launch(temp.path());

        assert_eq!(storage.recovery_reason(), None);
        assert!(storage.status().writable);
        assert!(storage.ensure_writable().is_ok());
        assert!(
            temp.path().join(QUARANTINE_DIRECTORY).is_dir(),
            "the folder removed fonts are set aside in is made up front"
        );
    }

    #[test]
    fn a_forward_schema_ledger_falls_back_to_read_only_recovery() {
        let temp = tempfile::tempdir().expect("a temporary directory");
        let repository = ManagedInstallationRepository::in_app_data_dir(temp.path());
        repository.initialize().expect("the first migration");
        {
            let connection = rusqlite::Connection::open(temp.path().join(LEDGER_FILE_NAME))
                .expect("the ledger opens");
            connection
                .pragma_update(None, "user_version", SCHEMA_VERSION + 1)
                .expect("a forward schema stamp");
        }

        let storage = launch(temp.path());

        read_only_because(&storage, ManagedStorageRecovery::SchemaTooNew);
    }

    #[test]
    fn a_ledger_that_is_not_a_database_makes_the_session_read_only_and_is_kept() {
        let temp = tempfile::tempdir().expect("a temporary directory");
        let ledger = temp.path().join(LEDGER_FILE_NAME);
        let scribble = vec![b'x'; 4096];
        std::fs::write(&ledger, &scribble).expect("the file");

        let storage = launch(temp.path());

        read_only_because(&storage, ManagedStorageRecovery::LedgerDamaged);
        assert_eq!(std::fs::read(&ledger).expect("the file"), scribble);
    }

    #[test]
    fn a_ledger_missing_what_this_build_reads_makes_the_session_read_only() {
        let temp = tempfile::tempdir().expect("a temporary directory");
        ManagedInstallationRepository::in_app_data_dir(temp.path())
            .initialize()
            .expect("the migrations");
        rusqlite::Connection::open(temp.path().join(LEDGER_FILE_NAME))
            .expect("the ledger opens")
            .execute_batch("DROP TABLE managed_operation_steps")
            .expect("the table goes");

        let storage = launch(temp.path());

        read_only_because(&storage, ManagedStorageRecovery::LedgerDamaged);
    }

    #[test]
    fn a_font_folder_with_fonts_in_it_is_fine() {
        let temp = tempfile::tempdir().expect("a temporary directory");
        let computer = FakeComputer::in_profile(temp.path());
        std::fs::create_dir_all(computer.font_directory()).expect("the font folder");

        let storage = ManagedStorage::initialize_on(temp.path(), &computer);

        assert!(storage.status().writable);
    }

    #[test]
    fn a_file_where_the_font_folder_should_be_makes_the_session_read_only() {
        let temp = tempfile::tempdir().expect("a temporary directory");
        let computer = FakeComputer::in_profile(temp.path());
        let font_folder = computer.font_directory();
        std::fs::create_dir_all(font_folder.parent().expect("a parent")).expect("the way there");
        std::fs::write(font_folder, b"not a folder").expect("the file in its place");

        let storage = ManagedStorage::initialize_on(temp.path(), &computer);

        read_only_because(&storage, ManagedStorageRecovery::ManagedFolderUnusable);
    }

    // Installing writes into whatever the font folder leads to, and removing only ever takes a
    // font back out of a per-user font folder. A folder that leads anywhere else would be given
    // fonts that could never be removed again.
    #[cfg(windows)]
    #[test]
    fn a_font_folder_that_leads_somewhere_else_makes_the_session_read_only() {
        let temp = tempfile::tempdir().expect("a temporary directory");
        let computer = FakeComputer::in_profile(temp.path());
        let font_folder = computer.font_directory();
        std::fs::create_dir_all(font_folder.parent().expect("a parent")).expect("the way there");
        let elsewhere = temp.path().join("elsewhere");
        std::fs::create_dir(&elsewhere).expect("somewhere else");
        junction(&elsewhere, font_folder);

        let storage = ManagedStorage::initialize_on(temp.path(), &computer);

        read_only_because(&storage, ManagedStorageRecovery::ManagedFolderUnusable);
    }

    // A profile that was moved leaves a junction where it used to be. The font folder is then
    // reached by a second spelling, and is still this account's font folder.
    #[cfg(windows)]
    #[test]
    fn a_font_folder_reached_through_a_moved_profile_is_fine() {
        let temp = tempfile::tempdir().expect("a temporary directory");
        let real = temp.path().join("real");
        std::fs::create_dir(&real).expect("the real profile");
        let spelled = temp.path().join("spelled");
        junction(&real, &spelled);
        let computer = FakeComputer::in_profile(&spelled);
        std::fs::create_dir_all(computer.font_directory()).expect("the font folder");

        let storage = ManagedStorage::initialize_on(temp.path(), &computer);

        assert!(storage.status().writable);
    }

    #[cfg(windows)]
    #[test]
    fn an_account_whose_font_folder_is_unknown_makes_the_session_read_only() {
        let temp = tempfile::tempdir().expect("a temporary directory");
        let computer = FakeComputer::without_a_font_folder(temp.path());

        let storage = ManagedStorage::initialize_on(temp.path(), &computer);

        read_only_because(&storage, ManagedStorageRecovery::ManagedFolderUnusable);
    }

    #[test]
    fn a_file_where_fonts_are_set_aside_makes_the_session_read_only() {
        let temp = tempfile::tempdir().expect("a temporary directory");
        std::fs::write(temp.path().join(QUARANTINE_DIRECTORY), b"not a folder")
            .expect("the file in its place");

        let storage = launch(temp.path());

        read_only_because(&storage, ManagedStorageRecovery::ManagedFolderUnusable);
    }

    // Putting a font back and deleting one both check that the file is inside this folder. A
    // link here would move that line to wherever the link leads.
    #[cfg(windows)]
    #[test]
    fn a_link_where_fonts_are_set_aside_makes_the_session_read_only() {
        let temp = tempfile::tempdir().expect("a temporary directory");
        let elsewhere = temp.path().join("elsewhere");
        std::fs::create_dir(&elsewhere).expect("somewhere else");
        junction(&elsewhere, &temp.path().join(QUARANTINE_DIRECTORY));

        let storage = launch(temp.path());

        read_only_because(&storage, ManagedStorageRecovery::ManagedFolderUnusable);
    }

    // The window check and the read-only check come first in a command. This is the backstop: an
    // operation that gets this far in a read-only session still goes no further.
    #[test]
    fn a_read_only_session_runs_no_operation() {
        let storage = ManagedStorage::recovery(ManagedStorageRecovery::LedgerUnavailable);
        let mut ran = false;

        let refused = storage.run_operation(|_| ran = true);

        assert_eq!(refused, Err(ManagedStorageRecovery::LedgerUnavailable));
        assert!(!ran);
    }

    #[test]
    fn an_operation_in_a_writable_session_runs_with_the_turn_held() {
        let temp = tempfile::tempdir().expect("a temporary directory");
        let storage = launch(temp.path());

        let running = storage.run_operation(|_| storage.is_operation_running());

        assert_eq!(running, Ok(true));
        assert!(!storage.is_operation_running());
    }

    // An application update ends the process, so it takes its turn behind the operations. It has
    // to work in a read-only session too: updating can be what gets somebody out of one.
    #[test]
    fn work_between_operations_holds_the_turn_even_in_a_read_only_session() {
        let storage = ManagedStorage::recovery(ManagedStorageRecovery::SchemaTooNew);

        assert!(storage.run_between_operations(|| storage.is_operation_running()));
        assert!(!storage.is_operation_running());
    }

    #[cfg(windows)]
    #[test]
    fn a_second_holder_of_the_writer_lock_falls_back_to_read_only_recovery() {
        let temp = tempfile::tempdir().expect("a temporary directory");
        let first = launch(temp.path());
        assert!(first.status().writable);

        let second = launch(temp.path());

        assert_eq!(
            second.ensure_writable(),
            Err(ManagedStorageRecovery::Locked)
        );

        // Releasing the first holder lets the next process back in.
        drop(first);
        assert!(launch(temp.path()).status().writable);
    }
}
