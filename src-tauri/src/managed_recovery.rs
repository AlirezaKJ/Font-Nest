//! Undoes managed font operations that a previous run started and never finished.
//!
//! Installing a font changes the computer before `FontNest` can prove it owns what it changed: the
//! file lands in the user font directory and the registry points at it, and only then can the
//! ledger record the installation. A crash, a power cut, or a killed process in between would
//! leave fonts nothing accounts for, which is exactly the state that makes a later uninstall
//! unsafe.
//!
//! The operation journal closes that window. Every install writes down where each file will go and
//! what its registry value will be called before it touches either, and the ledger rows and the
//! removal of that intent record commit together. So at startup the rule is simple: an intent
//! record that outlived its process describes work `FontNest` cannot prove it finished, and the
//! only safe direction is backwards. Recovery undoes it and leaves the computer as the ledger
//! still describes it.
//!
//! Removing, restoring and discarding go through the same journal. The one exception to going
//! backwards is a discard that already deleted its file: nothing can bring that back, so recovery
//! finishes it instead and forgets the record.

use std::path::{Path, PathBuf};

use crate::font_platform::{FontPlatformError, PlatformInstallation};
use crate::managed_installations::{
    InterruptedOperation, LedgerError, ManagedInstallationRepository, OperationKind, OperationStep,
};
use crate::managed_ownership::ManagedEnvironment;
use crate::managed_uninstall::{
    SettleDiscardError, finish_interrupted_discard, restore_uninstalled_font, undo_restore,
};

/// How many launches may try to undo the same operation before `FontNest` stops retrying it. An
/// operation that fails this often is not going to succeed on the next launch either, and retrying
/// it forever would make every start slower and every log noisier.
const MAX_RECOVERY_ATTEMPTS: i64 = 3;

/// What startup recovery did, so the interface can say it plainly instead of the user finding
/// fonts they did not install.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RecoveryReport {
    /// Interrupted operations undone during this launch.
    pub recovered: u32,
    /// Operations recovery has given up on, including ones from earlier launches. They are still
    /// recorded, and their files are still on the computer.
    pub quarantined: u32,
}

/// Why one step of an interrupted operation could not be settled.
#[derive(Debug, thiserror::Error)]
enum UndoError {
    #[error(transparent)]
    Platform(#[from] FontPlatformError),
    #[error(transparent)]
    Discard(#[from] SettleDiscardError),
}

/// Undoes every operation the journal still holds open, on the computer `environment` stands for.
///
/// Two kinds of trouble come out of this differently. A font that will not go back where it was
/// is trouble with that one operation: its entry stays open, it holds what it names, and the next
/// launch tries again while everything else carries on. A ledger that cannot be read or written
/// is trouble with the record every decision is made from, so recovery stops where it is and says
/// so.
///
/// # Errors
///
/// Returns the [`LedgerError`] when the journal cannot be read, or the ledger fails while an
/// operation is being settled. The caller must keep the session read-only: whatever the journal
/// still holds has not been accounted for.
pub fn recover_interrupted_operations(
    repository: &ManagedInstallationRepository,
    app_data_dir: &Path,
    environment: &impl ManagedEnvironment,
) -> Result<RecoveryReport, LedgerError> {
    recover_with(repository, |operation, step| {
        match operation.kind {
            // The operation ID is what names the copy a crash mid-write left beside the font.
            OperationKind::Install => environment.roll_back_installation(
                &PlatformInstallation {
                    installed_path: PathBuf::from(&step.installed_path),
                    registry_value_name: step.registry_value_name.clone(),
                    display_name: step.display_name.clone(),
                },
                &operation.id,
            )?,
            // An uninstall that never committed still has the font recorded as installed, so
            // putting it back is what agrees with the ledger.
            OperationKind::Uninstall => restore_uninstalled_font(environment, step)?,
            // A restore that never committed still has the font recorded as set aside, so setting
            // it back aside is what agrees with the ledger.
            OperationKind::Restore => undo_restore(environment, app_data_dir, step)?,
            OperationKind::Discard => finish_interrupted_discard(repository, step)?,
        }
        Ok(())
    })
}

fn recover_with<U>(
    repository: &ManagedInstallationRepository,
    undo: U,
) -> Result<RecoveryReport, LedgerError>
where
    U: Fn(&InterruptedOperation, &OperationStep) -> Result<(), UndoError>,
{
    let operations = repository.interrupted_operations()?;

    let mut recovered = 0_u32;
    for operation in &operations {
        log::warn!(
            "Undoing an interrupted {kind:?} of {count} font(s) from {provider}, attempt {attempt} of {MAX_RECOVERY_ATTEMPTS}: {id}",
            kind = operation.kind,
            count = operation.steps.len(),
            provider = operation.provider,
            attempt = operation.attempts + 1,
            id = operation.id,
        );
        if undo_operation(repository, operation, &undo)? {
            recovered = recovered.saturating_add(1);
        } else {
            note_failure(repository, operation)?;
        }
    }

    Ok(RecoveryReport {
        recovered,
        quarantined: u32::try_from(repository.quarantined_operation_count()?).unwrap_or(u32::MAX),
    })
}

/// Returns whether the whole operation was undone. A partly undone operation stays in the journal:
/// the next launch retries the steps that are left rather than forgetting them.
///
/// # Errors
///
/// Returns the [`LedgerError`] when the ledger could not be read or written. The entry stays
/// open, and nothing further is undone on the strength of a ledger that just failed.
fn undo_operation<U>(
    repository: &ManagedInstallationRepository,
    operation: &InterruptedOperation,
    undo: &U,
) -> Result<bool, LedgerError>
where
    U: Fn(&InterruptedOperation, &OperationStep) -> Result<(), UndoError>,
{
    for step in &operation.steps {
        // Only the operations whose undo takes a font out of the font folder have to ask: an
        // installation and a restore. An uninstall that did not commit left the row in place
        // deliberately, and that row is the reason to put the font back rather than a reason to
        // leave it alone. A discard only ever touches the quarantine.
        if matches!(
            operation.kind,
            OperationKind::Install | OperationKind::Restore
        ) {
            // The ledger already proves this font was installed and accounted for, so the intent
            // record is stale rather than describing something to take away. Leaving the file is
            // the whole point of asking: a stale entry must never delete an owned font. A ledger
            // that cannot answer leaves the file alone too, by ending recovery here.
            if repository.is_recorded_installation(&step.installed_path)? {
                log::warn!(
                    "An interrupted operation named an installed font, so it was left in place: {}",
                    step.artifact_id
                );
                continue;
            }
        }

        match undo(operation, step) {
            Ok(()) => {}
            // The file was already gone and its record would not go with it. That is the ledger
            // failing, not this font.
            Err(UndoError::Discard(SettleDiscardError::Ledger(error))) => return Err(error.into()),
            Err(error) => {
                log::error!(
                    "An interrupted {kind:?} of {artifact} could not be undone: {error}",
                    kind = operation.kind,
                    artifact = step.artifact_id,
                );
                return Ok(false);
            }
        }
    }

    // The computer is back the way the ledger describes it. If the entry cannot be closed, that
    // is the ledger failing: the next launch finds the entry, undoes what is already undone, and
    // closes it then.
    repository.discard_operation(&operation.id)?;
    Ok(true)
}

/// Counts an attempt that left an operation open, and stops retrying one that has failed too
/// often.
fn note_failure(
    repository: &ManagedInstallationRepository,
    operation: &InterruptedOperation,
) -> Result<(), LedgerError> {
    let attempts = repository.record_failed_recovery(&operation.id)?;
    if attempts < MAX_RECOVERY_ATTEMPTS {
        return Ok(());
    }
    repository.quarantine_operation(&operation.id)?;
    log::error!(
        "FontNest stopped trying to undo {id} after {attempts} attempts. Its files are still on this computer.",
        id = operation.id,
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::{MAX_RECOVERY_ATTEMPTS, RecoveryReport, UndoError, recover_with};
    use crate::font_platform::FontPlatformError;
    use crate::managed_faults::{LedgerFault, break_ledger, mend_ledger};
    use crate::managed_installations::{
        InterruptedOperation, LedgerError, ManagedInstallationRecord,
        ManagedInstallationRepository, OperationKind, OperationStep,
    };
    use crate::managed_operations::OperationTurn;

    const OPERATION: &str = "google-fonts:gf:inter:1723996800000000000:4242";
    const INSTALLED_PATH: &str = "C:\\Fonts\\FontNest-30d74d258442-Inter-Regular.ttf";

    fn step() -> OperationStep {
        OperationStep {
            artifact_id: "gf:inter:regular".to_owned(),
            display_name: "Inter Regular".to_owned(),
            installed_path: INSTALLED_PATH.to_owned(),
            registry_value_name: "Inter Regular (TrueType)".to_owned(),
            quarantine_path: String::new(),
        }
    }

    fn record() -> ManagedInstallationRecord {
        let step = step();
        ManagedInstallationRecord {
            id: "google-fonts:gf:inter:regular".to_owned(),
            provider: "google-fonts".to_owned(),
            family_id: "gf:inter".to_owned(),
            artifact_id: step.artifact_id.clone(),
            family_name: "Inter".to_owned(),
            display_name: step.display_name.clone(),
            source_commit: "0123456789abcdef0123456789abcdef01234567".to_owned(),
            source_hash: "30d74d258442c7c65512eafab474568dd706c430".to_owned(),
            installed_path: step.installed_path.clone(),
            registry_value_name: step.registry_value_name.clone(),
            license: "OFL-1.1".to_owned(),
            license_path: "C:\\FontNest\\licenses\\inter-OFL.txt".to_owned(),
            operation_id: OPERATION.to_owned(),
        }
    }

    fn interrupted(directory: &std::path::Path) -> ManagedInstallationRepository {
        let repository = ManagedInstallationRepository::in_app_data_dir(directory);
        repository.initialize().expect("the first migration");
        repository
            .begin_operation(
                &OperationTurn::for_test(),
                OPERATION,
                OperationKind::Install,
                "google-fonts",
                &[step()],
            )
            .expect("the journal write");
        repository
    }

    /// Recovery on a ledger that works, which is every case but the ones about one that does not.
    fn recover<U>(repository: &ManagedInstallationRepository, undo: U) -> RecoveryReport
    where
        U: Fn(&InterruptedOperation, &OperationStep) -> Result<(), UndoError>,
    {
        recover_with(repository, undo).expect("the ledger")
    }

    #[test]
    fn an_interrupted_installation_is_undone_and_closed() {
        let temp = tempfile::tempdir().expect("a temporary directory");
        let repository = interrupted(temp.path());
        let undone = RefCell::new(Vec::new());

        let report = recover(&repository, |_, step| {
            undone.borrow_mut().push(step.installed_path.clone());
            Ok(())
        });

        assert_eq!(
            report,
            RecoveryReport {
                recovered: 1,
                quarantined: 0
            }
        );
        assert_eq!(undone.into_inner(), vec![INSTALLED_PATH.to_owned()]);
        assert!(
            repository
                .interrupted_operations()
                .expect("the journal")
                .is_empty(),
            "a recovered operation is not retried at the next launch"
        );
    }

    // Undoing a restore takes a font out of the font folder, so it asks the same question an
    // installation does before it does that.
    #[test]
    fn an_unfinished_restore_never_takes_away_a_font_the_ledger_owns() {
        let temp = tempfile::tempdir().expect("a temporary directory");
        let repository = ManagedInstallationRepository::in_app_data_dir(temp.path());
        repository.initialize().expect("the migrations");
        repository
            .begin_operation(
                &OperationTurn::for_test(),
                "restore:gf:inter:1",
                OperationKind::Restore,
                "google-fonts",
                &[step()],
            )
            .expect("the journal write");
        repository
            .commit_operation("google-fonts:earlier", &[record()])
            .expect("the ledger write");

        let report = recover(&repository, |_, _| {
            panic!("an installed font must not be set aside")
        });

        assert_eq!(report.recovered, 1);
    }

    // Each kind reaches the undo that belongs to it.
    #[test]
    fn restores_and_discards_are_handed_to_recovery_as_themselves() {
        let temp = tempfile::tempdir().expect("a temporary directory");
        let repository = ManagedInstallationRepository::in_app_data_dir(temp.path());
        repository.initialize().expect("the migrations");
        for (id, kind) in [
            ("restore:gf:inter:1", OperationKind::Restore),
            ("discard:gf:inter:2", OperationKind::Discard),
        ] {
            repository
                .begin_operation(
                    &OperationTurn::for_test(),
                    id,
                    kind,
                    "google-fonts",
                    &[step()],
                )
                .expect("the journal write");
        }
        let seen = RefCell::new(Vec::new());

        let report = recover(&repository, |operation, _| {
            seen.borrow_mut().push(operation.kind);
            Ok(())
        });

        assert_eq!(report.recovered, 2);
        let seen = seen.into_inner();
        assert!(seen.contains(&OperationKind::Restore));
        assert!(seen.contains(&OperationKind::Discard));
    }

    #[test]
    fn a_committed_installation_is_never_deleted_by_a_stale_journal_entry() {
        let temp = tempfile::tempdir().expect("a temporary directory");
        let repository = interrupted(temp.path());
        // The same path is already recorded as owned, which is the one case where an open
        // operation must not take a file away.
        repository
            .commit_operation("google-fonts:earlier", &[record()])
            .expect("the ledger write");

        let report = recover(&repository, |_, _| {
            panic!("an installed font must not be rolled back")
        });

        assert_eq!(report.recovered, 1);
        assert!(
            repository
                .interrupted_operations()
                .expect("the journal")
                .is_empty()
        );
    }

    #[test]
    fn an_operation_that_cannot_be_undone_is_retried_then_quarantined() {
        let temp = tempfile::tempdir().expect("a temporary directory");
        let repository = interrupted(temp.path());
        let refuse = |_: &InterruptedOperation, _: &OperationStep| {
            Err(UndoError::Platform(FontPlatformError::TargetConflict))
        };

        for attempt in 1..MAX_RECOVERY_ATTEMPTS {
            let report = recover(&repository, refuse);
            assert_eq!(
                report,
                RecoveryReport {
                    recovered: 0,
                    quarantined: 0
                },
                "attempt {attempt} keeps the operation open for the next launch"
            );
            assert_eq!(
                repository
                    .interrupted_operations()
                    .expect("the journal")
                    .len(),
                1
            );
        }

        let report = recover(&repository, refuse);

        assert_eq!(
            report,
            RecoveryReport {
                recovered: 0,
                quarantined: 1
            }
        );
        assert!(
            repository
                .interrupted_operations()
                .expect("the journal")
                .is_empty(),
            "a quarantined operation is not retried"
        );
        // Later launches keep reporting it, because its files are still on the computer.
        assert_eq!(recover(&repository, refuse).quarantined, 1);
    }

    // A font that will not go back is trouble with one operation. A ledger that will not take the
    // result is trouble with all of them, and recovery says so instead of carrying on.
    #[test]
    fn a_ledger_that_cannot_close_an_undone_operation_stops_recovery() {
        let temp = tempfile::tempdir().expect("a temporary directory");
        let repository = interrupted(temp.path());
        break_ledger(temp.path(), LedgerFault::CloseEntry);

        let stopped = recover_with(&repository, |_, _| Ok(()));

        assert!(matches!(stopped, Err(LedgerError::Unavailable(_))));
        mend_ledger(temp.path());
        assert_eq!(
            repository
                .interrupted_operations()
                .expect("the journal")
                .len(),
            1,
            "the entry is still there for a launch that can close it"
        );
    }

    #[test]
    fn a_ledger_that_cannot_count_a_failed_attempt_stops_recovery() {
        let temp = tempfile::tempdir().expect("a temporary directory");
        let repository = interrupted(temp.path());
        break_ledger(temp.path(), LedgerFault::UpdateEntry);

        let stopped = recover_with(&repository, |_, _| {
            Err(UndoError::Platform(FontPlatformError::TargetConflict))
        });

        assert!(matches!(stopped, Err(LedgerError::Unavailable(_))));
    }

    #[test]
    fn a_journal_that_cannot_be_read_is_damage_and_undoes_nothing() {
        let temp = tempfile::tempdir().expect("a temporary directory");
        let repository = interrupted(temp.path());
        // No build writes this: the count of attempts is always a number.
        rusqlite::Connection::open(
            temp.path()
                .join(crate::managed_installations::LEDGER_FILE_NAME),
        )
        .expect("the ledger")
        .execute("UPDATE managed_operations SET attempts = 'many'", [])
        .expect("the edit");

        let stopped = recover_with(&repository, |_, _| {
            panic!("nothing is undone from a journal that cannot be read")
        });

        assert!(matches!(stopped, Err(LedgerError::Damaged(_))));
    }

    #[test]
    fn nothing_to_recover_reports_nothing() {
        let temp = tempfile::tempdir().expect("a temporary directory");
        let repository = ManagedInstallationRepository::in_app_data_dir(temp.path());
        repository.initialize().expect("the first migration");

        let report = recover(&repository, |_, _| panic!("there is nothing to undo"));

        assert_eq!(report, RecoveryReport::default());
    }
}
