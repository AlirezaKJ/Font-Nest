//! Takes fonts back off this computer, one proof at a time.
//!
//! Uninstall is the operation with the most to lose. Installing badly leaves a font somewhere it
//! should not be; uninstalling badly takes away a file that was never `FontNest`'s, and there is
//! no undo for that from the user's side. So the order here is deliberate, and every step is
//! either reversible or has already been proven safe:
//!
//! 1. Every artifact the ledger claims is put to [`crate::managed_ownership`], which verifies it
//!    against the computer rather than against the ledger. Anything that cannot be proven is
//!    reported and left completely alone; it never reaches the rest of this module.
//! 2. What survives is written to the operation journal before anything changes, including where
//!    each file is going to be set aside, so a run that dies halfway can be put back from the
//!    record instead of from a guess.
//! 3. The font is taken out of service first: the registration goes, the file stays. A run that
//!    stops here has stopped a font being used without having taken anything away.
//! 4. The file is moved into quarantine rather than deleted. Permanent deletion is never the first
//!    action, so a removal that turns out to be wrong is a move away and a move back.
//! 5. Only then do the ledger rows and the journal entry go, together, in one transaction. Until
//!    that moment the ledger still claims the font, and the next launch restores it.

use std::fs::File;
use std::path::{Path, PathBuf};

use crate::font_platform::{FontPlatformError, is_managed_file_name};
use crate::managed_installations::{
    BeginError, ManagedInstallationRecord, ManagedInstallationRepository, OperationKind,
    OperationStep, QuarantinedFont,
};
use crate::managed_operations::{JournalClaims, OperationTurn};
use crate::managed_ownership::{
    ManagedEnvironment, OwnershipRefusal, ProvenOwnership, UninstallClaim, authorize_uninstall,
    content_hash, registers_the_same_file, registration_names, still_the_proven_file,
};

/// Where uninstalled fonts are kept, inside the application data directory.
///
/// They stay there until the person puts one back or discards it. Reclaiming the space is their
/// decision, not something an uninstall quietly does on their behalf.
pub const QUARANTINE_DIRECTORY: &str = "quarantine";

/// A font this run took out of service and set aside.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemovedFont {
    pub artifact_id: String,
    pub display_name: String,
}

/// A font this run would not touch, and the check that stopped it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefusedFont {
    pub artifact_id: String,
    pub display_name: String,
    pub reason: OwnershipRefusal,
}

/// What a whole uninstall did. A run can succeed and still refuse fonts: the ones it could prove
/// are gone, and the ones it could not are reported untouched rather than silently skipped.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UninstallOutcome {
    pub removed: Vec<RemovedFont>,
    pub refused: Vec<RefusedFont>,
}

#[derive(Debug, thiserror::Error)]
pub enum UninstallError {
    #[error("the managed-installation ledger is unavailable")]
    Ledger,
    #[error("the font could not be taken out of service")]
    Platform,
    #[error("the quarantine directory is unavailable")]
    Quarantine,
    #[error("the font changed while it was being removed")]
    Changed,
}

/// Takes back the installations a provider recorded for one family.
///
/// Passing no artifact IDs means the whole family. Anything named that the ledger does not have a
/// row for is ignored: this only ever acts on what was recorded, and then only on what can be
/// proven. A font an unfinished operation still holds is refused like one that cannot be proven,
/// and the rest of the family goes ahead without it.
///
/// # Errors
///
/// Returns [`UninstallError::Ledger`] when the ledger cannot be read or written, and the platform
/// or quarantine error when a font that was proven could not be taken out of service or set aside.
/// In every failure case the journal entry stays open, so the next launch puts back whatever this
/// run had already taken.
pub fn uninstall_family(
    turn: &OperationTurn,
    repository: &ManagedInstallationRepository,
    app_data_dir: &Path,
    provider: &str,
    family_id: &str,
    artifact_ids: &[String],
    environment: &impl ManagedEnvironment,
) -> Result<UninstallOutcome, UninstallError> {
    let recorded = repository
        .installations(provider, family_id)
        .map_err(|_| UninstallError::Ledger)?;
    let requested = recorded
        .into_iter()
        .filter(|record| artifact_ids.is_empty() || artifact_ids.contains(&record.artifact_id));

    let unfinished = repository
        .unfinished_claims(turn)
        .map_err(|_| UninstallError::Ledger)?;

    let (proven, refused) = authorize_each(requested, &unfinished, environment);
    let mut outcome = UninstallOutcome {
        removed: Vec::with_capacity(proven.len()),
        refused,
    };
    if proven.is_empty() {
        return Ok(outcome);
    }

    let operation_id = new_operation_id("uninstall", family_id);
    let quarantine = app_data_dir
        .join(QUARANTINE_DIRECTORY)
        .join(directory_name(&operation_id));
    std::fs::create_dir_all(&quarantine).map_err(|_| UninstallError::Quarantine)?;

    // Everything this run is about to do, written down before it does any of it.
    let steps = proven
        .iter()
        .map(|(record, proof)| OperationStep {
            artifact_id: record.artifact_id.clone(),
            display_name: proof.display_name.clone(),
            installed_path: recorded_path(environment, proof),
            registry_value_name: proof.registry_value_name.clone(),
            quarantine_path: quarantine_path(&quarantine, proof)
                .to_string_lossy()
                .into_owned(),
        })
        .collect::<Vec<_>>();
    repository
        .begin_operation(
            turn,
            &operation_id,
            OperationKind::Uninstall,
            provider,
            &steps,
        )
        .map_err(|_| UninstallError::Ledger)?;

    let removed_at = seconds_since_epoch();
    let mut installation_ids = Vec::with_capacity(proven.len());
    let mut quarantined = Vec::with_capacity(proven.len());
    for ((record, proof), step) in proven.iter().zip(&steps) {
        if let Err(error) =
            take_out_of_service(environment, proof, Path::new(&step.quarantine_path))
        {
            log::error!(
                "FontNest stopped removing {artifact} and will put back what it had taken: {error}",
                artifact = record.artifact_id,
            );
            return Err(error);
        }
        installation_ids.push(record.id.clone());
        // Where the file went, and everything needed to put it back. A quarantined file nothing
        // remembers is one nobody can offer back, which would make setting it aside a kindness
        // only in principle.
        quarantined.push(QuarantinedFont {
            id: record.id.clone(),
            provider: record.provider.clone(),
            family_id: record.family_id.clone(),
            artifact_id: record.artifact_id.clone(),
            family_name: record.family_name.clone(),
            display_name: proof.display_name.clone(),
            source_hash: record.source_hash.clone(),
            installed_path: step.installed_path.clone(),
            registry_value_name: proof.registry_value_name.clone(),
            quarantine_path: step.quarantine_path.clone(),
            license: record.license.clone(),
            license_path: record.license_path.clone(),
            removed_at,
        });
        outcome.removed.push(RemovedFont {
            artifact_id: record.artifact_id.clone(),
            display_name: proof.display_name.clone(),
        });
    }

    // The ledger stops claiming these fonts, starts offering them back, and the journal entry
    // closes, all together. Until this commits, the fonts are still recorded as installed and the
    // next launch restores them.
    repository
        .commit_uninstall(&operation_id, &installation_ids, &quarantined)
        .map_err(|_| UninstallError::Ledger)?;

    Ok(outcome)
}

/// The path a removal writes down for a proven font. The proof acts on the resolved file; the record
/// is spelled the way an installation's is, so the two can be compared.
fn recorded_path(environment: &impl ManagedEnvironment, proof: &ProvenOwnership) -> String {
    managed_destination(environment, &proof.path)
        .unwrap_or_else(|| proof.path.clone())
        .to_string_lossy()
        .into_owned()
}

/// Puts every installation asked for to the ownership proof, and separates the ones that may be
/// removed from the ones that are left completely alone.
fn authorize_each(
    requested: impl Iterator<Item = ManagedInstallationRecord>,
    unfinished: &JournalClaims,
    environment: &impl ManagedEnvironment,
) -> (
    Vec<(ManagedInstallationRecord, ProvenOwnership)>,
    Vec<RefusedFont>,
) {
    let mut proven = Vec::new();
    let mut refused = Vec::new();
    for record in requested {
        let claim = UninstallClaim {
            provider: &record.provider,
            artifact_id: &record.artifact_id,
            installed_path: &record.installed_path,
            registry_value_name: &record.registry_value_name,
            source_hash: &record.source_hash,
        };
        match authorize_free(&claim, unfinished, environment) {
            Ok(proof) => proven.push((record, proof)),
            Err(reason) => {
                log::warn!(
                    "FontNest will not remove {artifact}: {reason}",
                    artifact = record.artifact_id,
                );
                refused.push(RefusedFont {
                    artifact_id: record.artifact_id,
                    display_name: record.display_name,
                    reason,
                });
            }
        }
    }
    (proven, refused)
}

/// Proves ownership of a font that nothing unfinished is holding.
///
/// What the ledger names is asked about first, because an unfinished removal may already have moved
/// the file: such a font is waiting to be put back, and calling it missing would be wrong. A ledger
/// somebody edited can only bring about a refusal this way. What the file itself proves is asked
/// about after, because that is what a removal would act on.
fn authorize_free(
    claim: &UninstallClaim<'_>,
    unfinished: &JournalClaims,
    environment: &impl ManagedEnvironment,
) -> Result<ProvenOwnership, OwnershipRefusal> {
    if unfinished.hold_font(claim.installed_path, claim.registry_value_name) {
        return Err(OwnershipRefusal::Unfinished);
    }
    let proof = authorize_uninstall(claim, environment)?;
    if unfinished.hold_font(&proof.path.to_string_lossy(), &proof.registry_value_name) {
        return Err(OwnershipRefusal::Unfinished);
    }
    Ok(proof)
}

/// What removing one font by its identifier came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Removal {
    Removed,
    /// The ledger has no installation under that identifier any more, so the request was made
    /// about a font an earlier one had already removed. What was asked for is already the case.
    AlreadyRemoved,
    Refused(RefusedFont),
}

/// Takes one installation back, named by its identifier.
///
/// Asking twice is not an error. Two requests can be made from one list before either of them has
/// run, and the second finds nothing left to do.
///
/// # Errors
///
/// Returns what [`uninstall_family`] does.
pub fn remove_installation(
    turn: &OperationTurn,
    repository: &ManagedInstallationRepository,
    app_data_dir: &Path,
    id: &str,
    environment: &impl ManagedEnvironment,
) -> Result<Removal, UninstallError> {
    let installed = repository
        .all_installations()
        .map_err(|_| UninstallError::Ledger)?
        .into_iter()
        .find(|record| record.id == id);
    let Some(record) = installed else {
        return Ok(Removal::AlreadyRemoved);
    };

    let outcome = uninstall_family(
        turn,
        repository,
        app_data_dir,
        &record.provider,
        &record.family_id,
        std::slice::from_ref(&record.artifact_id),
        environment,
    )?;
    Ok(outcome
        .refused
        .into_iter()
        .next()
        .map_or(Removal::Removed, Removal::Refused))
}

/// What a request to put one set-aside copy back came to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Restoration {
    Restored,
    /// The font is installed and nothing is set aside, so an earlier request already did this.
    AlreadyRestored,
}

/// Puts back the exact copy somebody asked about.
///
/// # Errors
///
/// Returns [`RestoreRefusal::CopyChanged`] when a different copy of the font is set aside now, and
/// [`RestoreRefusal::Missing`] when none is and the font is not installed either. Otherwise what
/// [`restore_quarantined_font`] returns.
pub fn restore_copy(
    turn: &OperationTurn,
    repository: &ManagedInstallationRepository,
    app_data_dir: &Path,
    id: &str,
    copy_id: &str,
    environment: &impl ManagedEnvironment,
) -> Result<Restoration, RestoreRefusal> {
    let set_aside = repository
        .quarantined_font(id)
        .map_err(|_| RestoreRefusal::Ledger)?;
    match set_aside {
        Some(font) if font.copy_id() == copy_id => {
            restore_quarantined_font(turn, repository, &font, app_data_dir, environment)
                .map(|()| Restoration::Restored)
        }
        Some(_) => Err(RestoreRefusal::CopyChanged),
        None if is_installed(repository, id).map_err(|_| RestoreRefusal::Ledger)? => {
            Ok(Restoration::AlreadyRestored)
        }
        None => Err(RestoreRefusal::Missing),
    }
}

/// What a request to delete one set-aside copy came to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Deletion {
    Deleted {
        freed: u64,
    },
    /// Nothing is set aside and the font is not installed, so an earlier request already did this.
    AlreadyDeleted,
}

/// Deletes the exact copy somebody confirmed, for good.
///
/// Deleting is the one thing that cannot be undone, so it never falls back to whichever copy the
/// font happens to have now. One that was set aside after the person was asked is not the one they
/// agreed to lose.
///
/// # Errors
///
/// Returns [`DiscardRefusal::CopyChanged`] when a different copy of the font is set aside now, and
/// [`DiscardRefusal::PutBack`] when the font is installed again. Otherwise what
/// [`discard_quarantined_font`] returns.
pub fn discard_copy(
    turn: &OperationTurn,
    repository: &ManagedInstallationRepository,
    app_data_dir: &Path,
    id: &str,
    copy_id: &str,
) -> Result<Deletion, DiscardRefusal> {
    let set_aside = repository
        .quarantined_font(id)
        .map_err(|_| DiscardRefusal::Ledger)?;
    match set_aside {
        Some(font) if font.copy_id() == copy_id => {
            discard_quarantined_font(turn, repository, &font, app_data_dir)
                .map(|freed| Deletion::Deleted { freed })
        }
        Some(_) => Err(DiscardRefusal::CopyChanged),
        None if is_installed(repository, id).map_err(|_| DiscardRefusal::Ledger)? => {
            Err(DiscardRefusal::PutBack)
        }
        None => Ok(Deletion::AlreadyDeleted),
    }
}

/// Whether the ledger records an installation under this identifier.
fn is_installed(
    repository: &ManagedInstallationRepository,
    id: &str,
) -> Result<bool, rusqlite::Error> {
    Ok(repository
        .all_installations()?
        .iter()
        .any(|record| record.id == id))
}

/// Why a font a removal set aside could not be put back.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum RestoreRefusal {
    #[error("the quarantined file is no longer there")]
    Missing,
    #[error("the quarantined file no longer holds the bytes FontNest set aside")]
    ContentMismatch,
    #[error("the font is installed again, so there is nothing to put back")]
    AlreadyInstalled,
    #[error("another font is registered under the name this one would go back under")]
    RegistryConflict,
    #[error("a different copy of the font is set aside now")]
    CopyChanged,
    #[error("an operation that never finished still holds the font")]
    Unfinished,
    #[error("the font could not be put back where it was")]
    Platform,
    #[error("the managed installation ledger is unavailable")]
    Ledger,
}

impl From<BeginError> for RestoreRefusal {
    fn from(error: BeginError) -> Self {
        match error {
            BeginError::Unfinished => Self::Unfinished,
            BeginError::Storage(_) => Self::Ledger,
        }
    }
}

/// Puts a font a removal set aside back into service.
///
/// A quarantined file lives in the application's own data directory, which is a place the person
/// can edit, so the bytes are checked before any of this: they have to be the bytes that were set
/// aside. Otherwise a restore would register whatever happens to be sitting at that path under a
/// name `FontNest` chose, which is exactly the thing the uninstall proof exists to prevent in the
/// other direction. Where the file goes is checked too, by the same containment rule a recovery
/// uses: a managed name, directly inside the per-user font directory. And the name it goes back
/// under has to be free: a registration that now names another file belongs to that font.
///
/// Every check that can refuse runs before the journal entry opens, so a refusal leaves nothing
/// for the next launch to clean up. After that the restore is journalled like any other managed
/// operation: a run that dies halfway is set back aside at the next launch, which is what the
/// ledger still says until the restore commits.
///
/// # Errors
///
/// Returns the [`RestoreRefusal`] naming the check that stopped, which is
/// [`RestoreRefusal::Unfinished`] while an operation that failed earlier still holds the font. A
/// refusal leaves the quarantined file exactly where it is, and a failure after the file moved puts
/// it back there.
pub fn restore_quarantined_font(
    turn: &OperationTurn,
    repository: &ManagedInstallationRepository,
    font: &QuarantinedFont,
    app_data_dir: &Path,
    environment: &impl ManagedEnvironment,
) -> Result<(), RestoreRefusal> {
    let step = set_aside_step(font);
    if is_held(turn, repository, OperationKind::Restore, &step)
        .map_err(|_| RestoreRefusal::Ledger)?
    {
        return Err(RestoreRefusal::Unfinished);
    }
    let quarantined = Path::new(&font.quarantine_path);
    let bytes = std::fs::read(quarantined).map_err(|_| RestoreRefusal::Missing)?;
    if !content_hash(&bytes).eq_ignore_ascii_case(&font.source_hash) {
        return Err(RestoreRefusal::ContentMismatch);
    }
    let installed_path = PathBuf::from(&font.installed_path);
    if installed_path.exists() {
        return Err(RestoreRefusal::AlreadyInstalled);
    }
    if !is_managed_destination(environment, &installed_path) {
        return Err(RestoreRefusal::Platform);
    }
    if environment
        .registered_font_path(&font.registry_value_name)
        .is_some_and(|registered| !registration_names(&registered, &installed_path))
    {
        return Err(RestoreRefusal::RegistryConflict);
    }

    let operation_id = new_operation_id("restore", &font.family_id);
    repository.begin_operation(
        turn,
        &operation_id,
        OperationKind::Restore,
        &font.provider,
        std::slice::from_ref(&step),
    )?;

    let outcome = put_back(environment, font).and_then(|installed_path| {
        repository
            .commit_restore(&operation_id, &restored_record(font, &installed_path))
            .map_err(|_| RestoreRefusal::Ledger)
    });
    if outcome.is_err() {
        // Settled now rather than left to the next launch, so the font is not sitting registered
        // in the font folder while the ledger still lists it as set aside. If this cannot finish,
        // the journal entry stays open and recovery finishes it.
        match undo_restore(environment, app_data_dir, &step) {
            Ok(()) => {
                if let Err(error) = repository.discard_operation(&operation_id) {
                    log::warn!("A restore that was set back aside could not close: {error}");
                }
            }
            Err(error) => {
                log::error!("A restore that failed could not be set back aside yet: {error}");
            }
        }
    }
    outcome
}

/// What the journal writes down about a set-aside font before a restore or a discard touches it.
fn set_aside_step(font: &QuarantinedFont) -> OperationStep {
    OperationStep {
        artifact_id: font.artifact_id.clone(),
        display_name: font.display_name.clone(),
        installed_path: font.installed_path.clone(),
        registry_value_name: font.registry_value_name.clone(),
        quarantine_path: font.quarantine_path.clone(),
    }
}

/// Whether an unfinished operation holds what this step would change.
///
/// The journal refuses such an entry anyway. Asking before the other checks is what makes the
/// answer the true one: whatever the unfinished operation left behind fails some of them too, and
/// would be reported as that instead.
fn is_held(
    turn: &OperationTurn,
    repository: &ManagedInstallationRepository,
    kind: OperationKind,
    step: &OperationStep,
) -> Result<bool, rusqlite::Error> {
    Ok(repository.unfinished_claims(turn)?.hold_step(kind, step))
}

/// Moves a checked font back into the font folder and registers it, reporting where it went.
fn put_back(
    environment: &impl ManagedEnvironment,
    font: &QuarantinedFont,
) -> Result<PathBuf, RestoreRefusal> {
    let installed_path =
        return_quarantined_file(environment, &font.installed_path, &font.quarantine_path)
            .map_err(|_| RestoreRefusal::Platform)?;
    if !installed_path.is_file() {
        return Err(RestoreRefusal::Missing);
    }
    environment
        .register_font(&font.registry_value_name, &installed_path)
        .map_err(|error| match error {
            FontPlatformError::RegistryConflict => RestoreRefusal::RegistryConflict,
            _ => RestoreRefusal::Platform,
        })?;
    Ok(installed_path)
}

/// The installation a restored font becomes again.
fn restored_record(font: &QuarantinedFont, installed_path: &Path) -> ManagedInstallationRecord {
    ManagedInstallationRecord {
        id: font.id.clone(),
        provider: font.provider.clone(),
        family_id: font.family_id.clone(),
        artifact_id: font.artifact_id.clone(),
        family_name: font.family_name.clone(),
        display_name: font.display_name.clone(),
        // A restored font was not placed by a provider run, and saying otherwise would invent
        // provenance it does not have.
        source_commit: String::new(),
        source_hash: font.source_hash.clone(),
        installed_path: installed_path.to_string_lossy().into_owned(),
        registry_value_name: font.registry_value_name.clone(),
        license: font.license.clone(),
        license_path: font.license_path.clone(),
        operation_id: String::new(),
    }
}

/// Takes a restore back: out of service, and into the quarantine it came from.
///
/// Recovery runs this for a restore that never committed. The ledger still lists that font as set
/// aside, so setting it back aside is what agrees with the ledger. It is safe to repeat, because
/// recovery cannot know how far the run got: the registration goes only while it names this file,
/// and the file moves only when it is there, under a managed name in the per-user font directory,
/// and the place it goes back to is empty and inside the quarantine.
///
/// # Errors
///
/// Returns [`FontPlatformError::TargetConflict`] when the file or the journal's quarantine path
/// fails those checks, and the platform error when the font cannot be unregistered or moved.
pub fn undo_restore(
    environment: &impl ManagedEnvironment,
    app_data_dir: &Path,
    step: &OperationStep,
) -> Result<(), FontPlatformError> {
    let installed_path = PathBuf::from(&step.installed_path);
    let metadata = match std::fs::symlink_metadata(&installed_path) {
        Ok(metadata) => metadata,
        // The run never got as far as moving the file back, so nothing was registered either.
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(FontPlatformError::Io(error)),
    };
    // A link or a folder at a managed path is not a file `FontNest` put there.
    if !metadata.is_file() || !is_managed_destination(environment, &installed_path) {
        return Err(FontPlatformError::TargetConflict);
    }

    let resolved = std::fs::canonicalize(&installed_path)?;
    if environment
        .registered_font_path(&step.registry_value_name)
        .is_some_and(|registered| registers_the_same_file(&registered, &resolved))
    {
        environment.unregister_font(&step.registry_value_name, &resolved)?;
    }
    set_back_aside(
        &installed_path,
        Path::new(&step.quarantine_path),
        app_data_dir,
    )
}

/// Moves a font from the font folder back to the place in quarantine it was put back from.
///
/// The journal is a file somebody can edit, so where it says the font goes is checked rather than
/// taken: an empty place inside the quarantine folder, and nowhere else.
fn set_back_aside(
    installed_path: &Path,
    quarantine_path: &Path,
    app_data_dir: &Path,
) -> Result<(), FontPlatformError> {
    let root = std::fs::canonicalize(app_data_dir.join(QUARANTINE_DIRECTORY))
        .map_err(|_| FontPlatformError::TargetConflict)?;
    let inside = quarantine_path.file_name().is_some()
        && quarantine_path
            .parent()
            .and_then(|parent| std::fs::canonicalize(parent).ok())
            .is_some_and(|parent| parent.starts_with(&root));
    if !inside || std::fs::symlink_metadata(quarantine_path).is_ok() {
        return Err(FontPlatformError::TargetConflict);
    }

    move_file(installed_path, quarantine_path)?;
    Ok(())
}

/// Moves a file, by renaming it where that works and by copying it where it does not: across
/// volumes, which a redirected application data directory can produce.
///
/// A copy that cannot be finished is taken back. The original is still where it was, so the copy
/// would be a second one, in a place where nothing expects it: a font in the font folder the
/// ledger does not record, or a set-aside file it does not offer back. Either one also stops the
/// move from being tried again, because the place it goes to is no longer empty.
fn move_file(from: &Path, to: &Path) -> std::io::Result<()> {
    if std::fs::rename(from, to).is_ok() {
        return Ok(());
    }
    std::fs::copy(from, to)?;
    std::fs::remove_file(from).inspect_err(|_| {
        let _ = std::fs::remove_file(to);
    })
}

/// Why a font that was set aside could not be discarded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum DiscardRefusal {
    #[error("the quarantined file is not inside the folder FontNest sets fonts aside in")]
    OutsideQuarantine,
    #[error("the quarantined file could not be deleted")]
    Undeletable,
    #[error("a different copy of the font is set aside now")]
    CopyChanged,
    #[error("the font is installed again, so there is no set-aside copy to delete")]
    PutBack,
    #[error("an operation that never finished still holds the set-aside copy")]
    Unfinished,
    #[error("the managed installation ledger is unavailable")]
    Ledger,
}

impl From<BeginError> for DiscardRefusal {
    fn from(error: BeginError) -> Self {
        match error {
            BeginError::Unfinished => Self::Unfinished,
            BeginError::Storage(_) => Self::Ledger,
        }
    }
}

/// Deletes a font that was set aside, for good, and reports the bytes that frees.
///
/// This is the one thing in `FontNest` that does not keep what it takes. Everywhere else a removal
/// is a move and a record, and this is the step that turns that into a deletion, so the path is
/// checked rather than taken: it has to be inside the quarantine folder as the filesystem
/// resolves it, and it must not be a link, because following one would delete something somewhere
/// else entirely.
///
/// The delete is journalled first and the row goes only after the file does, in the same
/// transaction that closes the journal entry. A failed delete leaves a font still listed, and a
/// run that deletes the file and dies before the ledger catches up is settled at the next launch,
/// so nothing is left offering back a file nobody can find.
///
/// # Errors
///
/// Returns the [`DiscardRefusal`] naming the check that stopped. A refusal leaves both the file
/// and the record exactly as they were.
pub fn discard_quarantined_font(
    turn: &OperationTurn,
    repository: &ManagedInstallationRepository,
    font: &QuarantinedFont,
    app_data_dir: &Path,
) -> Result<u64, DiscardRefusal> {
    let step = set_aside_step(font);
    if is_held(turn, repository, OperationKind::Discard, &step)
        .map_err(|_| DiscardRefusal::Ledger)?
    {
        return Err(DiscardRefusal::Unfinished);
    }
    let quarantine_root = std::fs::canonicalize(app_data_dir.join(QUARANTINE_DIRECTORY))
        .map_err(|_| DiscardRefusal::OutsideQuarantine)?;
    let path = Path::new(&font.quarantine_path);

    let metadata =
        std::fs::symlink_metadata(path).map_err(|_| DiscardRefusal::OutsideQuarantine)?;
    if metadata.file_type().is_symlink() || !metadata.is_file() {
        return Err(DiscardRefusal::OutsideQuarantine);
    }
    let resolved = std::fs::canonicalize(path).map_err(|_| DiscardRefusal::OutsideQuarantine)?;
    if !resolved.starts_with(&quarantine_root) {
        return Err(DiscardRefusal::OutsideQuarantine);
    }

    let freed = metadata.len();

    let operation_id = new_operation_id("discard", &font.family_id);
    repository.begin_operation(
        turn,
        &operation_id,
        OperationKind::Discard,
        &font.provider,
        std::slice::from_ref(&step),
    )?;

    if std::fs::remove_file(&resolved).is_err() {
        // Nothing changed, so there is nothing for the next launch to settle.
        if let Err(error) = repository.discard_operation(&operation_id) {
            log::warn!("A discard that deleted nothing could not close: {error}");
        }
        return Err(DiscardRefusal::Undeletable);
    }
    // The per-operation folder has nothing left in it once its font is gone. Removing it only
    // when it is empty means a folder still holding something is never touched.
    if let Some(parent) = resolved.parent()
        && parent != quarantine_root
    {
        let _ = std::fs::remove_dir(parent);
    }

    repository
        .commit_discard(&operation_id, &font.id)
        .map_err(|_| DiscardRefusal::Ledger)?;
    Ok(freed)
}

/// Settles a discard a previous run started and never finished.
///
/// A delete is the one step nothing can take back, so this goes whichever way the file says. Still
/// there means the delete never happened: the font stays set aside and listed, which is what the
/// ledger already says. Gone means the record is forgotten, so nothing offers back a file nobody
/// can find.
///
/// # Errors
///
/// Returns [`SettleDiscardError::Quarantine`] when whether the file is there cannot be told, and
/// [`SettleDiscardError::Ledger`] when the record cannot be forgotten. Either way the journal
/// entry stays open and the next launch asks again.
pub fn finish_interrupted_discard(
    repository: &ManagedInstallationRepository,
    step: &OperationStep,
) -> Result<(), SettleDiscardError> {
    if step.quarantine_path.is_empty() {
        return Ok(());
    }
    match std::fs::symlink_metadata(&step.quarantine_path) {
        Ok(_) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => repository
            .forget_quarantined_at(&step.quarantine_path)
            .map_err(SettleDiscardError::Ledger),
        Err(error) => Err(SettleDiscardError::Quarantine(error)),
    }
}

/// Why a discard a previous run started could not be settled.
///
/// The two are kept apart because they mean different things to the launch that hit them. A file
/// that cannot be looked at is trouble with one font. A ledger that cannot be written is trouble
/// with the record everything else is decided from.
#[derive(Debug, thiserror::Error)]
pub enum SettleDiscardError {
    #[error("whether the set-aside file is still there could not be told")]
    Quarantine(#[source] std::io::Error),
    #[error("the record of a deleted font could not be forgotten")]
    Ledger(#[source] rusqlite::Error),
}

/// When a removal happened, for an interface that lists what can still be put back.
fn seconds_since_epoch() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .and_then(|elapsed| i64::try_from(elapsed.as_secs()).ok())
        .unwrap_or_default()
}

/// Puts back a font an interrupted uninstall had already taken.
///
/// Both halves are written to be safe to repeat, because recovery cannot know how far the run that
/// died had got: the file only moves back when the quarantined copy is there and nothing is in its
/// place, and the registration is simply set again.
///
/// # Errors
///
/// Returns [`FontPlatformError::TargetConflict`] when the journal names a path that is not a
/// managed font file in the per-user font directory, and the platform error when the file or the
/// registration cannot be restored.
pub fn restore_uninstalled_font(
    environment: &impl ManagedEnvironment,
    step: &OperationStep,
) -> Result<(), FontPlatformError> {
    let installed_path =
        return_quarantined_file(environment, &step.installed_path, &step.quarantine_path)?;
    if !installed_path.is_file() {
        // Nothing to put back and nothing to register: the run never got as far as moving the
        // file, or something else has removed it since.
        return Ok(());
    }

    environment.register_font(&step.registry_value_name, &installed_path)
}

/// Moves a quarantined font back to where it was installed, and reports that path.
///
/// The journal is a record this process did not write, so the destination is checked before
/// anything moves: it has to be a managed file name directly inside the per-user font directory,
/// which is the same containment an uninstall proved before it took the file away. A file already
/// sitting there is left alone rather than overwritten, because the run may simply have died after
/// putting it back.
fn return_quarantined_file(
    environment: &impl ManagedEnvironment,
    installed_path: &str,
    quarantine_path: &str,
) -> Result<PathBuf, FontPlatformError> {
    let installed_path = managed_destination(environment, Path::new(installed_path))
        .ok_or(FontPlatformError::TargetConflict)?;

    let quarantined = Path::new(quarantine_path);
    if !quarantine_path.is_empty() && quarantined.is_file() && !installed_path.exists() {
        move_file(quarantined, &installed_path)?;
    }
    Ok(installed_path)
}

/// Whether a path is somewhere `FontNest` may put a font back.
fn is_managed_destination(environment: &impl ManagedEnvironment, path: &Path) -> bool {
    managed_destination(environment, path).is_some()
}

/// Where `FontNest` may put a font back: a managed name, directly inside the per-user font
/// directory, with the directory resolved rather than taken as spelled.
///
/// What comes back is spelled the way installation spells it, from the directory the platform
/// names, whichever way the path that was asked about got there. One file can have two spellings (a
/// profile that was moved and left a junction behind, a short name) and everything that checks a
/// recorded path later derives it from the directory. A resolved spelling that went into the ledger
/// would name a file nothing derives, and the font could never be removed again.
fn managed_destination(environment: &impl ManagedEnvironment, path: &Path) -> Option<PathBuf> {
    let name = path.file_name()?.to_str()?;
    if !is_managed_file_name(name) {
        return None;
    }
    let directory = environment.user_font_directory()?;
    // Without both real directories there is nothing safe to compare, and nowhere to write.
    let parent = std::fs::canonicalize(path.parent()?).ok()?;
    let resolved = std::fs::canonicalize(&directory).ok()?;
    (parent == resolved).then(|| directory.join(name))
}

/// Unregisters a proven font and moves it into quarantine.
fn take_out_of_service(
    environment: &impl ManagedEnvironment,
    proof: &ProvenOwnership,
    quarantine_path: &Path,
) -> Result<(), UninstallError> {
    environment
        .unregister_font(&proof.registry_value_name, &proof.path)
        .map_err(|_| UninstallError::Platform)?;
    set_aside(proof, quarantine_path)
}

/// Moves the proven file to `destination`, checking on both sides of the move that it is still the
/// file the proof was issued for.
///
/// Verification and removal are separate moments, and a path can come to mean a different file in
/// between. The filesystem's own record for the file settles it: renaming keeps that record, so a
/// file that arrives at the destination with a different one is not the file that was verified,
/// and it goes straight back where it came from.
fn set_aside(proof: &ProvenOwnership, destination: &Path) -> Result<(), UninstallError> {
    let source = File::open(&proof.path).map_err(|_| UninstallError::Changed)?;
    if !still_the_proven_file(proof, &source) {
        return Err(UninstallError::Changed);
    }

    if std::fs::rename(&proof.path, destination).is_ok() {
        let moved = File::open(destination).map_err(|_| UninstallError::Quarantine)?;
        if !still_the_proven_file(proof, &moved) {
            drop(moved);
            let _ = std::fs::rename(destination, &proof.path);
            return Err(UninstallError::Changed);
        }
        return Ok(());
    }

    // Renaming only fails across volumes, which a redirected application data directory can
    // produce. Copy first, confirm the original is still the proven file, and only then remove it.
    std::fs::copy(&proof.path, destination).map_err(|_| UninstallError::Quarantine)?;
    let still_there = File::open(&proof.path).map_err(|_| UninstallError::Changed)?;
    if !still_the_proven_file(proof, &still_there) {
        let _ = std::fs::remove_file(destination);
        return Err(UninstallError::Changed);
    }
    drop(still_there);
    drop(source);
    if std::fs::remove_file(&proof.path).is_err() {
        // The font is still installed, so the copy is a second one. Nothing would ever offer it
        // back, because the ledger only records a font as set aside once the removal commits.
        let _ = std::fs::remove_file(destination);
        return Err(UninstallError::Platform);
    }
    Ok(())
}

/// Where one font is set aside. The managed file name is already unique per artifact, and the
/// directory is unique per operation, so nothing an uninstall quarantines can overwrite anything
/// an earlier one did.
fn quarantine_path(directory: &Path, proof: &ProvenOwnership) -> PathBuf {
    let name = proof.path.file_name().map_or_else(
        || proof.content_hash.clone(),
        |name| name.to_string_lossy().into_owned(),
    );
    directory.join(name)
}

/// An operation ID as a directory name. The ID reads well in a log and separates its parts with
/// colons, which Windows will not have in a file name, so the name keeps only what is safe.
fn directory_name(operation_id: &str) -> String {
    operation_id
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || matches!(character, '-' | '_') {
                character
            } else {
                '-'
            }
        })
        .collect()
}

/// An identifier no other operation can be holding: what it does, the family, the moment, and
/// this process.
fn new_operation_id(kind: &str, family_id: &str) -> String {
    use std::time::{SystemTime, UNIX_EPOCH};

    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    format!("{kind}:{family_id}:{now}:{}", std::process::id())
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::path::{Path, PathBuf};

    use super::{
        Deletion, DiscardRefusal, QUARANTINE_DIRECTORY, Removal, Restoration, RestoreRefusal,
        UninstallOutcome, discard_copy, discard_quarantined_font, finish_interrupted_discard,
        remove_installation, restore_copy, restore_quarantined_font, restore_uninstalled_font,
        undo_restore, uninstall_family,
    };
    use crate::font_platform::{
        FontPlatformError, PlatformInstallation, ValidatedFontMetadata, managed_file_name,
        validate_font,
    };
    #[cfg(windows)]
    use crate::managed_faults::junction;
    use crate::managed_installations::{
        ManagedInstallationRecord, ManagedInstallationRepository, OperationKind, OperationStep,
        QuarantinedFont,
    };
    use crate::managed_operations::{OperationQueue, OperationTurn};
    use crate::managed_ownership::{
        ManagedEnvironment, OwnershipRefusal, ProviderArtifact, PublishedFont, content_hash,
    };
    use std::sync::Barrier;

    /// The same stand-in the authorization tests use: a font Windows ships, so the checks run on
    /// real bytes without the repository having to carry a font it would need to license.
    const SYSTEM_FONT: &str = r"C:\Windows\Fonts\arial.ttf";
    const PROVIDER: &str = "google-fonts";
    const FAMILY: &str = "gf:test";
    const ARTIFACT: &str = "gf:test:regular";

    /// A computer a test controls, which also records every registration change asked of it.
    #[derive(Clone)]
    struct FakeEnvironment {
        font_directory: PathBuf,
        artifacts: HashMap<String, ProviderArtifact>,
        registry: RefCell<HashMap<String, String>>,
        unregistered: RefCell<Vec<String>>,
        registered: RefCell<Vec<String>>,
        /// Makes the operating system refuse to register a font, for the failure paths.
        registration_fails: bool,
    }

    impl ManagedEnvironment for FakeEnvironment {
        fn user_font_directory(&self) -> Option<PathBuf> {
            Some(self.font_directory.clone())
        }

        fn provider_artifact(&self, provider: &str, artifact_id: &str) -> Option<ProviderArtifact> {
            if provider != PROVIDER {
                return None;
            }
            self.artifacts.get(artifact_id).cloned()
        }

        fn registered_font_path(&self, value_name: &str) -> Option<String> {
            self.registry.borrow().get(value_name).cloned()
        }

        fn published_font_named(&self, _managed_file_name: &str) -> Option<PublishedFont> {
            unreachable!("a removal starts from a ledger row, never from a file name")
        }

        fn unregister_font(
            &self,
            registry_value_name: &str,
            _path: &Path,
        ) -> Result<(), FontPlatformError> {
            self.registry.borrow_mut().remove(registry_value_name);
            self.unregistered
                .borrow_mut()
                .push(registry_value_name.to_owned());
            Ok(())
        }

        fn register_font(
            &self,
            registry_value_name: &str,
            path: &Path,
        ) -> Result<(), FontPlatformError> {
            if self.registration_fails {
                return Err(FontPlatformError::RegistrationFailed);
            }
            self.registry.borrow_mut().insert(
                registry_value_name.to_owned(),
                path.to_string_lossy().into_owned(),
            );
            self.registered
                .borrow_mut()
                .push(registry_value_name.to_owned());
            Ok(())
        }

        fn plan_installation(
            &self,
            _original_file_name: &str,
            _source_hash: &str,
            _metadata: &ValidatedFontMetadata,
        ) -> Result<PlatformInstallation, FontPlatformError> {
            unreachable!("removing, putting back and deleting never install")
        }

        fn install_font(
            &self,
            _bytes: &[u8],
            _plan: &PlatformInstallation,
            _operation_id: &str,
        ) -> Result<(), FontPlatformError> {
            unreachable!("removing, putting back and deleting never install")
        }

        fn roll_back_installation(
            &self,
            _installation: &PlatformInstallation,
            _operation_id: &str,
        ) -> Result<(), FontPlatformError> {
            unreachable!("removing, putting back and deleting never install")
        }

        fn announce_font_change(&self) {
            unreachable!("only a batch of installs is announced this way")
        }
    }

    struct Installation {
        environment: FakeEnvironment,
        repository: ManagedInstallationRepository,
        app_data_dir: PathBuf,
        path: PathBuf,
        registry_value_name: String,
        bytes: Vec<u8>,
    }

    /// One recorded, installed font: the file in a directory shaped like the per-user font
    /// directory, the registration pointing at it, and a committed ledger row claiming it.
    fn install(root: &Path) -> Option<Installation> {
        let bytes = std::fs::read(SYSTEM_FONT).ok()?; // Not every machine has this font.
        let font = validate_font(&bytes).expect("a system font parses");
        let font_directory = root
            .join("AppData")
            .join("Local")
            .join("Microsoft")
            .join("Windows")
            .join("Fonts");
        std::fs::create_dir_all(&font_directory).expect("the user font directory");
        let app_data_dir = root.join("AppData").join("Roaming").join("FontNest");
        std::fs::create_dir_all(&app_data_dir).expect("the application data directory");

        let hash = content_hash(&bytes);
        let path = font_directory
            .join(managed_file_name("Test-Regular.ttf", &hash).expect("a managed file name"));
        std::fs::write(&path, &bytes).expect("the installed font");
        let registry_value_name = format!("{} (TrueType)", font.full_name);

        let repository = ManagedInstallationRepository::in_app_data_dir(&app_data_dir);
        repository.initialize().expect("the migrations");
        repository
            .commit_operation(
                "install:test",
                &[ManagedInstallationRecord {
                    id: format!("{PROVIDER}:{ARTIFACT}"),
                    provider: PROVIDER.to_owned(),
                    family_id: FAMILY.to_owned(),
                    artifact_id: ARTIFACT.to_owned(),
                    family_name: "Test".to_owned(),
                    display_name: font.full_name.clone(),
                    source_commit: "0123456789abcdef0123456789abcdef01234567".to_owned(),
                    source_hash: hash.clone(),
                    installed_path: path.to_string_lossy().into_owned(),
                    registry_value_name: registry_value_name.clone(),
                    license: "OFL-1.1".to_owned(),
                    license_path: app_data_dir
                        .join("licenses")
                        .join("test.txt")
                        .to_string_lossy()
                        .into_owned(),
                    operation_id: "install:test".to_owned(),
                }],
            )
            .expect("the ledger row");

        let mut artifacts = HashMap::new();
        artifacts.insert(
            ARTIFACT.to_owned(),
            ProviderArtifact {
                file_name: "Test-Regular.ttf".to_owned(),
                content_hash: hash,
                size_bytes: u64::try_from(bytes.len()).expect("a font that fits"),
            },
        );
        let mut registry = HashMap::new();
        registry.insert(
            registry_value_name.clone(),
            path.to_string_lossy().into_owned(),
        );

        Some(Installation {
            environment: FakeEnvironment {
                font_directory,
                artifacts,
                registry: RefCell::new(registry),
                unregistered: RefCell::new(Vec::new()),
                registered: RefCell::new(Vec::new()),
                registration_fails: false,
            },
            repository,
            app_data_dir,
            path,
            registry_value_name,
            bytes,
        })
    }

    /// Sets up one installed font, or leaves the test unrun on a machine without the system font
    /// that stands in for an artifact.
    macro_rules! installed {
        ($temp:ident) => {{
            let $temp = tempfile::tempdir().expect("a temporary directory");
            let Some(installed) = install($temp.path()) else {
                return;
            };
            ($temp, installed)
        }};
    }

    /// The one file now sitting in quarantine.
    fn quarantined(app_data_dir: &Path) -> Option<PathBuf> {
        let mut found = Vec::new();
        for operation in std::fs::read_dir(app_data_dir.join(QUARANTINE_DIRECTORY)).ok()? {
            let operation = operation.ok()?;
            for file in std::fs::read_dir(operation.path()).ok()? {
                found.push(file.ok()?.path());
            }
        }
        found.pop()
    }

    /// Edits the ledger the way somebody with the file open could.
    fn rewrite_installed_path(installed: &Installation, path: &str) {
        let connection =
            rusqlite::Connection::open(installed.app_data_dir.join("fontnest.sqlite3"))
                .expect("the ledger opens");
        connection
            .execute(
                "UPDATE managed_installations SET installed_path = ?1",
                rusqlite::params![path],
            )
            .expect("the tampered row");
    }

    #[test]
    fn a_removed_font_is_set_aside_rather_than_deleted() {
        let (_temp, installed) = installed!(temp);

        let outcome = uninstall_family(
            &OperationTurn::for_test(),
            &installed.repository,
            &installed.app_data_dir,
            PROVIDER,
            FAMILY,
            &[],
            &installed.environment,
        )
        .expect("a proven font is FontNest's to remove");

        assert_eq!(outcome.removed.len(), 1);
        assert!(outcome.refused.is_empty());
        assert!(!installed.path.exists(), "the font leaves the font folder");
        let set_aside = quarantined(&installed.app_data_dir).expect("the quarantined file");
        assert_eq!(
            std::fs::read(&set_aside).expect("the quarantined bytes"),
            installed.bytes,
            "removal keeps the font, so a removal that was wrong can be undone"
        );
        assert_eq!(
            installed.environment.unregistered.borrow().as_slice(),
            std::slice::from_ref(&installed.registry_value_name)
        );
        assert!(
            installed
                .repository
                .installations(PROVIDER, FAMILY)
                .expect("the ledger")
                .is_empty(),
            "the ledger stops claiming a font it no longer has"
        );
        assert!(
            installed
                .repository
                .interrupted_operations()
                .expect("the journal")
                .is_empty(),
            "a committed removal leaves nothing for the next launch to undo"
        );
    }

    #[test]
    fn an_edited_ledger_cannot_take_away_a_file_fontnest_never_installed() {
        let (temp, installed) = installed!(temp);
        let victim = temp.path().join("someone-elses-document.ttf");
        std::fs::write(&victim, &installed.bytes).expect("a file that is not ours");
        // Exactly what somebody with access to the SQLite file would write.
        rewrite_installed_path(&installed, &victim.to_string_lossy());

        let outcome = uninstall_family(
            &OperationTurn::for_test(),
            &installed.repository,
            &installed.app_data_dir,
            PROVIDER,
            FAMILY,
            &[],
            &installed.environment,
        )
        .expect("a refusal is an outcome, not a failure");

        assert!(outcome.removed.is_empty());
        assert_eq!(
            outcome
                .refused
                .iter()
                .map(|font| font.reason)
                .collect::<Vec<_>>(),
            vec![OwnershipRefusal::LedgerPathMismatch]
        );
        assert!(victim.exists(), "the named file is untouched");
        assert!(installed.path.exists(), "and so is the real installation");
        assert!(
            installed.environment.unregistered.borrow().is_empty(),
            "nothing was unregistered either"
        );
        assert!(
            quarantined(&installed.app_data_dir).is_none(),
            "a refused removal never even opens an operation"
        );
    }

    #[test]
    fn a_font_someone_replaced_is_reported_and_left_alone() {
        let (_temp, installed) = installed!(temp);
        let mut replaced = installed.bytes.clone();
        let last = replaced.len() - 1;
        replaced[last] ^= 0xff;
        std::fs::write(&installed.path, &replaced).expect("the replaced font");

        let outcome = uninstall_family(
            &OperationTurn::for_test(),
            &installed.repository,
            &installed.app_data_dir,
            PROVIDER,
            FAMILY,
            &[],
            &installed.environment,
        )
        .expect("a refusal is an outcome, not a failure");

        assert_eq!(
            outcome
                .refused
                .iter()
                .map(|font| font.reason)
                .collect::<Vec<_>>(),
            vec![OwnershipRefusal::ContentMismatch]
        );
        assert!(installed.path.exists());
        assert_eq!(
            installed
                .repository
                .installations(PROVIDER, FAMILY)
                .expect("the ledger")
                .len(),
            1,
            "a font FontNest would not remove is still recorded as installed"
        );
    }

    #[test]
    fn an_artifact_the_request_did_not_name_is_left_installed() {
        let (_temp, installed) = installed!(temp);

        let outcome = uninstall_family(
            &OperationTurn::for_test(),
            &installed.repository,
            &installed.app_data_dir,
            PROVIDER,
            FAMILY,
            &["gf:test:italic".to_owned()],
            &installed.environment,
        )
        .expect("naming another artifact removes nothing");

        assert_eq!(outcome, UninstallOutcome::default());
        assert!(installed.path.exists());
    }

    #[test]
    fn a_removal_interrupted_before_it_committed_is_put_back() {
        let (_temp, installed) = installed!(temp);
        let quarantine = installed.app_data_dir.join(QUARANTINE_DIRECTORY);
        std::fs::create_dir_all(&quarantine).expect("the quarantine directory");
        let set_aside = quarantine.join("FontNest-set-aside.ttf");
        std::fs::rename(&installed.path, &set_aside).expect("the font is taken away");
        installed
            .environment
            .registry
            .borrow_mut()
            .remove(&installed.registry_value_name);
        let step = OperationStep {
            artifact_id: ARTIFACT.to_owned(),
            display_name: "Test Regular".to_owned(),
            installed_path: installed.path.to_string_lossy().into_owned(),
            registry_value_name: installed.registry_value_name.clone(),
            quarantine_path: set_aside.to_string_lossy().into_owned(),
        };

        restore_uninstalled_font(&installed.environment, &step).expect("the font goes back");

        assert!(installed.path.is_file(), "the file is where it was");
        assert_eq!(
            std::fs::read(&installed.path).expect("the restored bytes"),
            installed.bytes
        );
        assert!(!set_aside.exists(), "and it is no longer in quarantine");
        assert_eq!(
            installed.environment.registered.borrow().as_slice(),
            std::slice::from_ref(&installed.registry_value_name),
            "a restored font is registered again"
        );
    }

    #[test]
    fn a_restore_will_not_write_outside_the_font_folder() {
        let (temp, installed) = installed!(temp);
        let elsewhere = temp.path().join("FontNest-elsewhere.ttf");
        let set_aside = installed.app_data_dir.join("FontNest-set-aside.ttf");
        std::fs::write(&set_aside, &installed.bytes).expect("the quarantined font");
        let step = OperationStep {
            artifact_id: ARTIFACT.to_owned(),
            display_name: "Test Regular".to_owned(),
            installed_path: elsewhere.to_string_lossy().into_owned(),
            registry_value_name: installed.registry_value_name.clone(),
            quarantine_path: set_aside.to_string_lossy().into_owned(),
        };

        let error = restore_uninstalled_font(&installed.environment, &step)
            .expect_err("a journal is a record, not permission to write anywhere");

        assert!(matches!(error, FontPlatformError::TargetConflict));
        assert!(!elsewhere.exists());
        assert!(set_aside.exists());
    }

    #[test]
    fn a_restore_does_not_overwrite_a_font_that_is_already_back() {
        let (_temp, installed) = installed!(temp);
        let set_aside = installed.app_data_dir.join("FontNest-set-aside.ttf");
        std::fs::write(&set_aside, b"not the installed font").expect("a stale quarantined file");
        let step = OperationStep {
            artifact_id: ARTIFACT.to_owned(),
            display_name: "Test Regular".to_owned(),
            installed_path: installed.path.to_string_lossy().into_owned(),
            registry_value_name: installed.registry_value_name.clone(),
            quarantine_path: set_aside.to_string_lossy().into_owned(),
        };

        restore_uninstalled_font(&installed.environment, &step)
            .expect("repeating a restore is safe");

        assert_eq!(
            std::fs::read(&installed.path).expect("the font on disk"),
            installed.bytes,
            "the font already in place is the one that stays"
        );
    }

    #[test]
    fn an_interrupted_removal_knows_where_it_put_the_font() {
        let temp = tempfile::tempdir().expect("a temporary directory");
        let repository = ManagedInstallationRepository::in_app_data_dir(temp.path());
        repository.initialize().expect("the migrations");
        let step = OperationStep {
            artifact_id: ARTIFACT.to_owned(),
            display_name: "Test Regular".to_owned(),
            installed_path: r"C:\Fonts\FontNest-abc-Test.ttf".to_owned(),
            registry_value_name: "Test Regular (TrueType)".to_owned(),
            quarantine_path: r"C:\Quarantine\FontNest-abc-Test.ttf".to_owned(),
        };
        repository
            .begin_operation(
                &OperationTurn::for_test(),
                "uninstall:test",
                OperationKind::Uninstall,
                PROVIDER,
                &[step],
            )
            .expect("the journal write");

        let open = repository.interrupted_operations().expect("the journal");

        assert_eq!(open.len(), 1);
        assert_eq!(open[0].kind, OperationKind::Uninstall);
        assert_eq!(
            open[0].steps[0].quarantine_path,
            r"C:\Quarantine\FontNest-abc-Test.ttf"
        );
    }

    // Removal sets a font aside rather than deleting it, which is only a kindness if it can
    // actually be undone. This is the whole round trip: out of service, then back into it.
    #[test]
    fn a_font_set_aside_can_be_put_back() {
        let (_temp, installed) = installed!(temp);
        uninstall_family(
            &OperationTurn::for_test(),
            &installed.repository,
            &installed.app_data_dir,
            PROVIDER,
            FAMILY,
            &[],
            &installed.environment,
        )
        .expect("a proven font is FontNest's to remove");
        assert!(!installed.path.exists(), "the font left the font folder");

        let set_aside = installed
            .repository
            .quarantined_fonts()
            .expect("the quarantine")
            .into_iter()
            .next()
            .expect("the removal recorded what it set aside");

        restore_quarantined_font(
            &OperationTurn::for_test(),
            &installed.repository,
            &set_aside,
            &installed.app_data_dir,
            &installed.environment,
        )
        .expect("a font FontNest set aside is one it can put back");

        assert!(installed.path.exists(), "the file is back where it was");
        assert_eq!(
            std::fs::read(&installed.path).expect("the restored bytes"),
            installed.bytes,
            "and holds what it held before"
        );
        assert_eq!(
            installed.environment.registered.borrow().as_slice(),
            std::slice::from_ref(&installed.registry_value_name),
            "and is registered again under the same name"
        );
        assert_eq!(
            installed
                .repository
                .all_installations()
                .expect("the ledger")
                .len(),
            1,
            "the ledger claims it again"
        );
        assert!(
            installed
                .repository
                .quarantined_fonts()
                .expect("the quarantine")
                .is_empty(),
            "and stops offering it back"
        );
    }

    // The quarantine lives in the application's own data directory, which the person can edit. A
    // restore that did not check would register whatever happens to be sitting there.
    #[test]
    fn a_quarantined_file_somebody_swapped_is_not_put_back() {
        let (_temp, installed) = installed!(temp);
        uninstall_family(
            &OperationTurn::for_test(),
            &installed.repository,
            &installed.app_data_dir,
            PROVIDER,
            FAMILY,
            &[],
            &installed.environment,
        )
        .expect("the removal");

        let set_aside = installed
            .repository
            .quarantined_fonts()
            .expect("the quarantine")
            .into_iter()
            .next()
            .expect("one set aside");
        std::fs::write(
            &set_aside.quarantine_path,
            b"not the font that was taken away",
        )
        .expect("the swap");

        let refusal = restore_quarantined_font(
            &OperationTurn::for_test(),
            &installed.repository,
            &set_aside,
            &installed.app_data_dir,
            &installed.environment,
        )
        .expect_err("bytes that are not the ones set aside are not put back");

        assert_eq!(refusal, RestoreRefusal::ContentMismatch);
        assert!(
            !installed.path.exists(),
            "and nothing reaches the font folder"
        );
        assert_eq!(
            installed
                .repository
                .quarantined_fonts()
                .expect("the quarantine")
                .len(),
            1,
            "the record stays, so the mistake can still be looked at"
        );
    }

    #[test]
    fn a_font_already_installed_again_is_not_put_back_over_itself() {
        let (_temp, installed) = installed!(temp);
        uninstall_family(
            &OperationTurn::for_test(),
            &installed.repository,
            &installed.app_data_dir,
            PROVIDER,
            FAMILY,
            &[],
            &installed.environment,
        )
        .expect("the removal");
        let set_aside = installed
            .repository
            .quarantined_fonts()
            .expect("the quarantine")
            .into_iter()
            .next()
            .expect("one set aside");
        std::fs::write(&installed.path, &installed.bytes).expect("the font is back by other means");

        let refusal = restore_quarantined_font(
            &OperationTurn::for_test(),
            &installed.repository,
            &set_aside,
            &installed.app_data_dir,
            &installed.environment,
        )
        .expect_err("there is nothing to put back");

        assert_eq!(refusal, RestoreRefusal::AlreadyInstalled);
    }

    // A font can lose its registration while its file stays put: Windows' own font settings take
    // it out of service and leave the file behind. FontNest put that file there, so it has to be
    // able to take it back, or the only way out is for somebody to go and delete it by hand.
    #[test]
    fn a_font_that_lost_its_registration_is_still_removed() {
        let (_temp, installed) = installed!(temp);
        installed.environment.registry.borrow_mut().clear();

        let outcome = uninstall_family(
            &OperationTurn::for_test(),
            &installed.repository,
            &installed.app_data_dir,
            PROVIDER,
            FAMILY,
            &[],
            &installed.environment,
        )
        .expect("a file FontNest placed stays FontNest's to take back");

        assert_eq!(outcome.removed.len(), 1);
        assert!(outcome.refused.is_empty());
        assert!(!installed.path.exists(), "the font leaves the font folder");
        assert_eq!(
            std::fs::read(quarantined(&installed.app_data_dir).expect("the quarantined file"))
                .expect("the quarantined bytes"),
            installed.bytes,
            "and is still set aside rather than deleted"
        );
    }

    // The one operation that does not keep what it takes, so the containment it checks is the only
    // thing standing between "reclaim this space" and deleting whatever a path happens to name.
    #[test]
    fn discarding_a_set_aside_font_frees_its_space_and_forgets_it() {
        let (_temp, installed) = installed!(temp);
        uninstall_family(
            &OperationTurn::for_test(),
            &installed.repository,
            &installed.app_data_dir,
            PROVIDER,
            FAMILY,
            &[],
            &installed.environment,
        )
        .expect("the removal");
        let set_aside = installed
            .repository
            .quarantined_fonts()
            .expect("the quarantine")
            .into_iter()
            .next()
            .expect("one set aside");
        let quarantined = PathBuf::from(&set_aside.quarantine_path);

        let freed = discard_quarantined_font(
            &OperationTurn::for_test(),
            &installed.repository,
            &set_aside,
            &installed.app_data_dir,
        )
        .expect("a file FontNest set aside is one it may delete");

        assert_eq!(freed, installed.bytes.len() as u64);
        assert!(!quarantined.exists(), "the file is gone");
        assert!(
            installed
                .repository
                .quarantined_fonts()
                .expect("the quarantine")
                .is_empty(),
            "and is no longer offered back"
        );
        assert!(
            !installed.path.exists(),
            "discarding does not put anything back into the font folder"
        );
    }

    // A record naming something outside the quarantine is a record somebody edited. Deleting what
    // it names would turn reclaiming space into deleting any file the person can write to.
    #[test]
    fn a_record_naming_a_file_outside_the_quarantine_deletes_nothing() {
        let (_temp, installed) = installed!(temp);
        uninstall_family(
            &OperationTurn::for_test(),
            &installed.repository,
            &installed.app_data_dir,
            PROVIDER,
            FAMILY,
            &[],
            &installed.environment,
        )
        .expect("the removal");
        let set_aside = installed
            .repository
            .quarantined_fonts()
            .expect("the quarantine")
            .into_iter()
            .next()
            .expect("one set aside");
        let bystander = installed.app_data_dir.join("not-a-quarantined-font.ttf");
        std::fs::write(&bystander, b"somebody else's file").expect("the bystander");

        let refusal = discard_quarantined_font(
            &OperationTurn::for_test(),
            &installed.repository,
            &QuarantinedFont {
                quarantine_path: bystander.to_string_lossy().into_owned(),
                ..set_aside
            },
            &installed.app_data_dir,
        )
        .expect_err("only files inside the quarantine may be deleted");

        assert_eq!(refusal, DiscardRefusal::OutsideQuarantine);
        assert!(bystander.exists(), "and the file is still there");
        assert_eq!(
            installed
                .repository
                .quarantined_fonts()
                .expect("the quarantine")
                .len(),
            1,
            "and the record stays"
        );
    }

    /// A font already set aside, built from plain bytes. Putting a font back and discarding one
    /// never parse it, so unlike the tests above these run on any machine.
    struct SetAside {
        environment: FakeEnvironment,
        repository: ManagedInstallationRepository,
        app_data_dir: PathBuf,
        font: QuarantinedFont,
        bytes: Vec<u8>,
    }

    fn set_aside(root: &Path) -> SetAside {
        let bytes = b"the bytes FontNest set aside".to_vec();
        let hash = content_hash(&bytes);
        let name = managed_file_name("Test-Regular.ttf", &hash).expect("a managed file name");

        let font_directory = root.join("Fonts");
        std::fs::create_dir_all(&font_directory).expect("the user font directory");
        let app_data_dir = root.join("FontNest");
        let quarantine = app_data_dir
            .join(QUARANTINE_DIRECTORY)
            .join("uninstall-fixture");
        std::fs::create_dir_all(&quarantine).expect("the quarantine");
        let quarantine_path = quarantine.join(&name);
        std::fs::write(&quarantine_path, &bytes).expect("the set-aside file");

        let repository = ManagedInstallationRepository::in_app_data_dir(&app_data_dir);
        repository.initialize().expect("the migrations");
        let font = QuarantinedFont {
            id: format!("{PROVIDER}:{ARTIFACT}"),
            provider: PROVIDER.to_owned(),
            family_id: FAMILY.to_owned(),
            artifact_id: ARTIFACT.to_owned(),
            family_name: "Test".to_owned(),
            display_name: "Test Regular".to_owned(),
            source_hash: hash,
            installed_path: font_directory.join(&name).to_string_lossy().into_owned(),
            registry_value_name: "Test Regular (TrueType)".to_owned(),
            quarantine_path: quarantine_path.to_string_lossy().into_owned(),
            license: "OFL-1.1".to_owned(),
            license_path: String::new(),
            removed_at: 1_790_000_000,
        };
        repository
            .commit_uninstall("uninstall:fixture", &[], std::slice::from_ref(&font))
            .expect("the record of what was set aside");

        SetAside {
            environment: FakeEnvironment {
                font_directory,
                artifacts: HashMap::new(),
                registry: RefCell::new(HashMap::new()),
                unregistered: RefCell::new(Vec::new()),
                registered: RefCell::new(Vec::new()),
                registration_fails: false,
            },
            repository,
            app_data_dir,
            font,
            bytes,
        }
    }

    fn open_operations(repository: &ManagedInstallationRepository) -> usize {
        repository
            .interrupted_operations()
            .expect("the journal")
            .len()
    }

    fn the_step(font: &QuarantinedFont) -> OperationStep {
        OperationStep {
            artifact_id: font.artifact_id.clone(),
            display_name: font.display_name.clone(),
            installed_path: font.installed_path.clone(),
            registry_value_name: font.registry_value_name.clone(),
            quarantine_path: font.quarantine_path.clone(),
        }
    }

    #[test]
    fn putting_a_font_back_closes_the_journal_entry_it_opened() {
        let temp = tempfile::tempdir().expect("a temporary directory");
        let fixture = set_aside(temp.path());

        restore_quarantined_font(
            &OperationTurn::for_test(),
            &fixture.repository,
            &fixture.font,
            &fixture.app_data_dir,
            &fixture.environment,
        )
        .expect("a font FontNest set aside is one it can put back");

        assert_eq!(
            std::fs::read(&fixture.font.installed_path).expect("the file is back"),
            fixture.bytes
        );
        assert_eq!(
            fixture.environment.registered.borrow().as_slice(),
            std::slice::from_ref(&fixture.font.registry_value_name)
        );
        assert_eq!(
            fixture
                .repository
                .all_installations()
                .expect("the ledger")
                .len(),
            1
        );
        assert!(
            fixture
                .repository
                .quarantined_fonts()
                .expect("the quarantine")
                .is_empty()
        );
        assert_eq!(open_operations(&fixture.repository), 0);
    }

    // The registration a font goes back under can have been taken since it was set aside. Writing
    // over it would quietly take the other font out of service.
    #[test]
    fn a_registration_another_font_now_holds_is_not_taken_over() {
        let temp = tempfile::tempdir().expect("a temporary directory");
        let fixture = set_aside(temp.path());
        let other = temp.path().join("Fonts").join("Someone-Else.ttf");
        fixture.environment.registry.borrow_mut().insert(
            fixture.font.registry_value_name.clone(),
            other.to_string_lossy().into_owned(),
        );

        let refusal = restore_quarantined_font(
            &OperationTurn::for_test(),
            &fixture.repository,
            &fixture.font,
            &fixture.app_data_dir,
            &fixture.environment,
        )
        .expect_err("the name belongs to another font");

        assert_eq!(refusal, RestoreRefusal::RegistryConflict);
        assert_eq!(
            fixture
                .environment
                .registry
                .borrow()
                .get(&fixture.font.registry_value_name),
            Some(&other.to_string_lossy().into_owned()),
            "the other font keeps its registration"
        );
        assert!(fixture.environment.registered.borrow().is_empty());
        assert!(
            Path::new(&fixture.font.quarantine_path).exists(),
            "still set aside"
        );
        assert!(!Path::new(&fixture.font.installed_path).exists());
        assert_eq!(
            open_operations(&fixture.repository),
            0,
            "a refusal leaves nothing for the next launch"
        );
    }

    // A stale registration of the font's own path is not another font's, and must not strand it.
    #[test]
    fn a_registration_left_pointing_at_the_fonts_own_path_does_not_block_it() {
        let temp = tempfile::tempdir().expect("a temporary directory");
        let fixture = set_aside(temp.path());
        fixture.environment.registry.borrow_mut().insert(
            fixture.font.registry_value_name.clone(),
            fixture.font.installed_path.clone(),
        );

        restore_quarantined_font(
            &OperationTurn::for_test(),
            &fixture.repository,
            &fixture.font,
            &fixture.app_data_dir,
            &fixture.environment,
        )
        .expect("the name already belongs to this font");

        assert!(Path::new(&fixture.font.installed_path).exists());
    }

    #[test]
    fn a_restore_that_fails_after_moving_the_file_sets_it_back_aside() {
        let temp = tempfile::tempdir().expect("a temporary directory");
        let mut fixture = set_aside(temp.path());
        fixture.environment.registration_fails = true;

        let refusal = restore_quarantined_font(
            &OperationTurn::for_test(),
            &fixture.repository,
            &fixture.font,
            &fixture.app_data_dir,
            &fixture.environment,
        )
        .expect_err("the operating system refused the font");

        assert_eq!(refusal, RestoreRefusal::Platform);
        assert_eq!(
            std::fs::read(&fixture.font.quarantine_path).expect("back in quarantine"),
            fixture.bytes
        );
        assert!(!Path::new(&fixture.font.installed_path).exists());
        assert_eq!(
            fixture
                .repository
                .quarantined_fonts()
                .expect("the quarantine")
                .len(),
            1,
            "and still offered back"
        );
        assert_eq!(open_operations(&fixture.repository), 0);
    }

    // What the next launch does with a restore that died after the file moved and the font was
    // registered, but before the ledger caught up.
    #[test]
    fn an_interrupted_restore_is_set_back_aside_and_can_be_settled_twice() {
        let temp = tempfile::tempdir().expect("a temporary directory");
        let fixture = set_aside(temp.path());
        let step = the_step(&fixture.font);
        std::fs::rename(&fixture.font.quarantine_path, &fixture.font.installed_path)
            .expect("the file had moved back");
        fixture.environment.registry.borrow_mut().insert(
            fixture.font.registry_value_name.clone(),
            std::fs::canonicalize(&fixture.font.installed_path)
                .expect("the restored file")
                .to_string_lossy()
                .into_owned(),
        );

        undo_restore(&fixture.environment, &fixture.app_data_dir, &step)
            .expect("an unfinished restore can be taken back");
        undo_restore(&fixture.environment, &fixture.app_data_dir, &step)
            .expect("and taking it back again changes nothing");

        assert_eq!(
            std::fs::read(&fixture.font.quarantine_path).expect("back in quarantine"),
            fixture.bytes
        );
        assert!(!Path::new(&fixture.font.installed_path).exists());
        assert!(
            fixture.environment.registry.borrow().is_empty(),
            "and unregistered"
        );
    }

    // The journal is a file somebody can edit. Where it says a font goes back to has to be inside
    // the quarantine, or undoing a restore becomes a way to move a font anywhere.
    #[test]
    fn undoing_a_restore_never_moves_a_font_outside_the_quarantine() {
        let temp = tempfile::tempdir().expect("a temporary directory");
        let fixture = set_aside(temp.path());
        std::fs::rename(&fixture.font.quarantine_path, &fixture.font.installed_path)
            .expect("the file had moved back");
        let elsewhere = fixture.app_data_dir.join("not-the-quarantine.ttf");

        let error = undo_restore(
            &fixture.environment,
            &fixture.app_data_dir,
            &OperationStep {
                quarantine_path: elsewhere.to_string_lossy().into_owned(),
                ..the_step(&fixture.font)
            },
        )
        .expect_err("only the quarantine is somewhere to set a font aside");

        assert!(matches!(error, FontPlatformError::TargetConflict));
        assert!(Path::new(&fixture.font.installed_path).exists());
        assert!(!elsewhere.exists());
    }

    #[test]
    fn discarding_closes_the_journal_entry_it_opened() {
        let temp = tempfile::tempdir().expect("a temporary directory");
        let fixture = set_aside(temp.path());

        let freed = discard_quarantined_font(
            &OperationTurn::for_test(),
            &fixture.repository,
            &fixture.font,
            &fixture.app_data_dir,
        )
        .expect("a file FontNest set aside is one it may delete");

        assert_eq!(freed, fixture.bytes.len() as u64);
        assert!(!Path::new(&fixture.font.quarantine_path).exists());
        assert!(
            fixture
                .repository
                .quarantined_fonts()
                .expect("the quarantine")
                .is_empty()
        );
        assert_eq!(open_operations(&fixture.repository), 0);
    }

    // A discard that deleted the file and died before the ledger caught up used to leave a record
    // nothing could act on: put back said missing, discard said outside the quarantine.
    #[test]
    fn an_interrupted_discard_is_settled_by_whether_the_file_is_still_there() {
        let temp = tempfile::tempdir().expect("a temporary directory");
        let fixture = set_aside(temp.path());
        let step = the_step(&fixture.font);

        finish_interrupted_discard(&fixture.repository, &step).expect("the file is still there");
        assert_eq!(
            fixture
                .repository
                .quarantined_fonts()
                .expect("the quarantine")
                .len(),
            1,
            "so the font stays set aside and listed"
        );

        std::fs::remove_file(&fixture.font.quarantine_path).expect("the delete had happened");
        finish_interrupted_discard(&fixture.repository, &step).expect("the file is gone");
        assert!(
            fixture
                .repository
                .quarantined_fonts()
                .expect("the quarantine")
                .is_empty(),
            "so the record goes too"
        );
    }

    fn remove(installed: &Installation) -> Removal {
        remove_installation(
            &OperationTurn::for_test(),
            &installed.repository,
            &installed.app_data_dir,
            &installation_id(),
            &installed.environment,
        )
        .expect("the removal ran")
    }

    fn installation_id() -> String {
        format!("{PROVIDER}:{ARTIFACT}")
    }

    /// The copy of the font that is set aside now.
    fn the_copy(repository: &ManagedInstallationRepository) -> QuarantinedFont {
        repository
            .quarantined_font(&installation_id())
            .expect("the quarantine")
            .expect("a set-aside copy")
    }

    fn put_back(installed: &Installation, copy_id: &str) -> Result<Restoration, RestoreRefusal> {
        restore_copy(
            &OperationTurn::for_test(),
            &installed.repository,
            &installed.app_data_dir,
            &installation_id(),
            copy_id,
            &installed.environment,
        )
    }

    fn delete(installed: &Installation, copy_id: &str) -> Result<Deletion, DiscardRefusal> {
        discard_copy(
            &OperationTurn::for_test(),
            &installed.repository,
            &installed.app_data_dir,
            &installation_id(),
            copy_id,
        )
    }

    /// Leaves an operation open on this font, the way one that failed and could not be settled does.
    fn leave_unfinished(
        repository: &ManagedInstallationRepository,
        kind: OperationKind,
        step: &OperationStep,
    ) {
        repository
            .begin_operation(
                &OperationTurn::for_test(),
                "earlier:operation",
                kind,
                PROVIDER,
                std::slice::from_ref(step),
            )
            .expect("the journal entry");
    }

    #[test]
    fn removing_a_font_twice_is_not_an_error() {
        let (_temp, installed) = installed!(temp);

        assert_eq!(remove(&installed), Removal::Removed);
        assert_eq!(remove(&installed), Removal::AlreadyRemoved);

        assert_eq!(
            installed
                .repository
                .quarantined_fonts()
                .expect("the quarantine")
                .len(),
            1
        );
        assert_eq!(open_operations(&installed.repository), 0);
    }

    // The one this whole arrangement is for. Each thread has a computer of its own to register
    // fonts with, but they share the font folder, the ledger and the queue, like commands do.
    #[test]
    fn one_removal_asked_for_many_times_at_once_happens_once() {
        const REQUESTS: usize = 6;

        let (_temp, installed) = installed!(temp);
        let queue = OperationQueue::default();
        let together = Barrier::new(REQUESTS);

        let removals = std::thread::scope(|scope| {
            let requests = (0..REQUESTS)
                .map(|_| {
                    let environment = installed.environment.clone();
                    let (queue, together) = (&queue, &together);
                    let (repository, app_data_dir) =
                        (&installed.repository, &installed.app_data_dir);
                    scope.spawn(move || {
                        together.wait();
                        queue.with_turn(|turn| {
                            remove_installation(
                                turn,
                                repository,
                                app_data_dir,
                                &installation_id(),
                                &environment,
                            )
                            .expect("the removal ran")
                        })
                    })
                })
                .collect::<Vec<_>>();
            requests
                .into_iter()
                .map(|request| request.join().expect("a request that ended"))
                .collect::<Vec<_>>()
        });

        let count = |wanted: &Removal| removals.iter().filter(|found| *found == wanted).count();
        assert_eq!(count(&Removal::Removed), 1);
        assert_eq!(count(&Removal::AlreadyRemoved), REQUESTS - 1);
        assert_eq!(open_operations(&installed.repository), 0);
        assert_eq!(
            std::fs::read(&the_copy(&installed.repository).quarantine_path)
                .expect("the set-aside file"),
            installed.bytes
        );
    }

    #[test]
    fn putting_a_font_back_twice_is_not_an_error() {
        let (_temp, installed) = installed!(temp);
        remove(&installed);
        let copy = the_copy(&installed.repository).copy_id();

        assert_eq!(put_back(&installed, &copy), Ok(Restoration::Restored));
        assert_eq!(
            put_back(&installed, &copy),
            Ok(Restoration::AlreadyRestored)
        );

        assert!(installed.path.exists());
        assert_eq!(open_operations(&installed.repository), 0);
    }

    // The resolved path used to go into the ledger when a font was put back. Where the font folder
    // is reached through a junction or a short name, that is not the path anything derives, and the
    // font refused to be removed from then on.
    #[cfg(windows)]
    #[test]
    fn a_font_put_back_can_be_removed_again_however_the_font_folder_is_spelled() {
        let temp = tempfile::tempdir().expect("a temporary directory");
        let real = temp.path().join("real");
        std::fs::create_dir(&real).expect("the real profile");
        let spelled = temp.path().join("spelled");
        junction(&real, &spelled);
        let Some(installed) = install(&spelled) else {
            return;
        };

        for round in 1..=2 {
            assert_eq!(remove(&installed), Removal::Removed, "round {round}");
            let copy = the_copy(&installed.repository);
            assert_eq!(Path::new(&copy.installed_path), installed.path);
            assert_eq!(
                put_back(&installed, &copy.copy_id()),
                Ok(Restoration::Restored),
                "round {round}"
            );
            let recorded = installed
                .repository
                .all_installations()
                .expect("the ledger");
            assert_eq!(Path::new(&recorded[0].installed_path), installed.path);
        }
    }

    // A copy an earlier build set aside has the resolved path on its record. Putting it back is
    // where that is set right.
    #[cfg(windows)]
    #[test]
    fn a_copy_recorded_under_its_resolved_path_is_put_back_under_the_usual_one() {
        let temp = tempfile::tempdir().expect("a temporary directory");
        let real = temp.path().join("real");
        std::fs::create_dir(&real).expect("the real profile");
        let spelled = temp.path().join("spelled");
        junction(&real, &spelled);
        let Some(installed) = install(&spelled) else {
            return;
        };
        let resolved = std::fs::canonicalize(&installed.path).expect("the installed font");
        remove(&installed);
        let earlier = QuarantinedFont {
            installed_path: resolved.to_string_lossy().into_owned(),
            ..the_copy(&installed.repository)
        };
        installed
            .repository
            .commit_uninstall("earlier", &[], std::slice::from_ref(&earlier))
            .expect("the record an earlier build wrote");

        assert_eq!(
            put_back(&installed, &earlier.copy_id()),
            Ok(Restoration::Restored)
        );

        assert_eq!(remove(&installed), Removal::Removed);
    }

    #[test]
    fn deleting_a_copy_twice_is_not_an_error() {
        let (_temp, installed) = installed!(temp);
        remove(&installed);
        let copy = the_copy(&installed.repository).copy_id();

        assert_eq!(
            delete(&installed, &copy),
            Ok(Deletion::Deleted {
                freed: u64::try_from(installed.bytes.len()).expect("a font that fits")
            })
        );
        assert_eq!(delete(&installed, &copy), Ok(Deletion::AlreadyDeleted));
    }

    // Deleting is for good. The copy somebody agreed to lose went back into service, and the one
    // set aside since is not theirs to lose by having agreed to that.
    #[test]
    fn a_delete_never_reaches_a_copy_set_aside_after_it_was_asked_for() {
        let (_temp, installed) = installed!(temp);
        remove(&installed);
        let first = the_copy(&installed.repository);
        put_back(&installed, &first.copy_id()).expect("the first copy goes back");
        remove(&installed);
        let second = the_copy(&installed.repository);

        assert_eq!(
            delete(&installed, &first.copy_id()),
            Err(DiscardRefusal::CopyChanged)
        );
        assert_eq!(
            put_back(&installed, &first.copy_id()),
            Err(RestoreRefusal::CopyChanged)
        );

        assert_eq!(
            std::fs::read(&second.quarantine_path).expect("the second copy is untouched"),
            installed.bytes
        );
        assert_eq!(the_copy(&installed.repository), second);
        assert_eq!(open_operations(&installed.repository), 0);
    }

    #[test]
    fn deleting_a_font_that_was_put_back_says_so_and_leaves_it_installed() {
        let (_temp, installed) = installed!(temp);
        remove(&installed);
        let copy = the_copy(&installed.repository).copy_id();
        put_back(&installed, &copy).expect("the font goes back");

        assert_eq!(delete(&installed, &copy), Err(DiscardRefusal::PutBack));

        assert!(installed.path.exists());
    }

    #[test]
    fn putting_back_a_copy_that_was_deleted_says_it_is_gone() {
        let (_temp, installed) = installed!(temp);
        remove(&installed);
        let copy = the_copy(&installed.repository).copy_id();
        delete(&installed, &copy).expect("the copy is deleted");

        assert_eq!(put_back(&installed, &copy), Err(RestoreRefusal::Missing));
    }

    // An earlier removal failed partway and has to wait for the next launch. Until then the font
    // has left the font folder but is not gone, so it is not missing: it is unfinished.
    #[test]
    fn a_font_an_unfinished_removal_holds_is_left_for_the_next_launch() {
        let (_temp, installed) = installed!(temp);
        let aside = installed.app_data_dir.join("set-aside.ttf");
        leave_unfinished(
            &installed.repository,
            OperationKind::Uninstall,
            &OperationStep {
                artifact_id: ARTIFACT.to_owned(),
                display_name: "Test Regular".to_owned(),
                installed_path: installed.path.to_string_lossy().into_owned(),
                registry_value_name: installed.registry_value_name.clone(),
                quarantine_path: aside.to_string_lossy().into_owned(),
            },
        );
        std::fs::rename(&installed.path, &aside).expect("the file had already moved");

        let Removal::Refused(refused) = remove(&installed) else {
            panic!("a font an unfinished operation holds was removed");
        };

        assert_eq!(refused.reason, OwnershipRefusal::Unfinished);
        assert!(aside.exists());
        assert!(installed.environment.unregistered.borrow().is_empty());
        assert_eq!(
            open_operations(&installed.repository),
            1,
            "only the earlier operation, still waiting"
        );
    }

    #[test]
    fn a_copy_an_unfinished_operation_holds_is_neither_put_back_nor_deleted() {
        for kind in [OperationKind::Restore, OperationKind::Discard] {
            let temp = tempfile::tempdir().expect("a temporary directory");
            let fixture = set_aside(temp.path());
            leave_unfinished(&fixture.repository, kind, &the_step(&fixture.font));

            let restored = restore_copy(
                &OperationTurn::for_test(),
                &fixture.repository,
                &fixture.app_data_dir,
                &fixture.font.id,
                &fixture.font.copy_id(),
                &fixture.environment,
            );
            let deleted = discard_copy(
                &OperationTurn::for_test(),
                &fixture.repository,
                &fixture.app_data_dir,
                &fixture.font.id,
                &fixture.font.copy_id(),
            );

            assert_eq!(restored, Err(RestoreRefusal::Unfinished), "{kind:?}");
            assert_eq!(deleted, Err(DiscardRefusal::Unfinished), "{kind:?}");
            assert_eq!(
                std::fs::read(&fixture.font.quarantine_path).expect("still set aside"),
                fixture.bytes
            );
            assert!(!Path::new(&fixture.font.installed_path).exists());
        }
    }
}
