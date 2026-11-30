//! Guards every mutation of managed font state behind two conditions: this process holds the
//! interprocess writer lock, and the managed-installation ledger is at a schema this build
//! understands. When either fails `FontNest` keeps running as a read-only catalogue and inspector,
//! and the commands that install, update, uninstall, repair, or restore fonts refuse to run
//! rather than working from a ledger they cannot trust.
//!
//! The writer lock keeps other processes out. Inside this one, [`ManagedStorage::run_operation`]
//! is the only way to a turn in the [`OperationQueue`], so the operations cannot overlap each
//! other and none of them can start in a session that is read-only.

use std::fs::{File, OpenOptions};
use std::path::Path;

use crate::dto::{ManagedStorageRecovery, ManagedStorageStatus};
use crate::managed_installations::{LedgerError, ManagedInstallationRepository};
use crate::managed_operations::{OperationQueue, OperationTurn};
use crate::managed_recovery::{RecoveryReport, recover_interrupted_operations};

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
    /// Acquires the writer lock and migrates the ledger, falling back to read-only recovery mode
    /// when either step fails.
    pub fn initialize(app_data_dir: &Path) -> Self {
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
            log::error!("The managed-installation ledger could not be prepared: {error}");
            return Self::recovery(match error {
                LedgerError::SchemaTooNew { .. } => ManagedStorageRecovery::SchemaTooNew,
                LedgerError::Storage(_) | LedgerError::Unavailable(_) => {
                    ManagedStorageRecovery::LedgerUnavailable
                }
            });
        }

        // This process holds the writer lock and the ledger is at a schema it understands, so
        // anything the operation journal still holds open belongs to a run that never finished.
        // Undo it before the first command can act on a computer nobody has accounted for.
        Self {
            recovery: None,
            report: recover_interrupted_operations(&repository, app_data_dir),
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
    use super::ManagedStorage;
    use crate::dto::ManagedStorageRecovery;
    use crate::managed_installations::{ManagedInstallationRepository, SCHEMA_VERSION};

    #[test]
    fn a_fresh_application_directory_is_writable() {
        let temp = tempfile::tempdir().expect("a temporary directory");

        let storage = ManagedStorage::initialize(temp.path());

        assert_eq!(storage.recovery_reason(), None);
        assert!(storage.status().writable);
        assert!(storage.ensure_writable().is_ok());
    }

    #[test]
    fn a_forward_schema_ledger_falls_back_to_read_only_recovery() {
        let temp = tempfile::tempdir().expect("a temporary directory");
        let repository = ManagedInstallationRepository::in_app_data_dir(temp.path());
        repository.initialize().expect("the first migration");
        {
            let connection = rusqlite::Connection::open(temp.path().join("fontnest.sqlite3"))
                .expect("the ledger opens");
            connection
                .pragma_update(None, "user_version", SCHEMA_VERSION + 1)
                .expect("a forward schema stamp");
        }

        let storage = ManagedStorage::initialize(temp.path());

        assert_eq!(
            storage.ensure_writable(),
            Err(ManagedStorageRecovery::SchemaTooNew)
        );
        assert!(!storage.status().writable);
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
        let storage = ManagedStorage::initialize(temp.path());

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
        let first = ManagedStorage::initialize(temp.path());
        assert!(first.status().writable);

        let second = ManagedStorage::initialize(temp.path());

        assert_eq!(
            second.ensure_writable(),
            Err(ManagedStorageRecovery::Locked)
        );

        // Releasing the first holder lets the next process back in.
        drop(first);
        assert!(ManagedStorage::initialize(temp.path()).status().writable);
    }
}
