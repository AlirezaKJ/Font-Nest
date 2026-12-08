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
//!
//! A session that is read-only because its ledger is damaged has one way out that does not need
//! a restart: [`ManagedStorage::rebuild_ledger`], when the person asks for it. It puts a rebuilt
//! ledger in place ([`crate::ledger_rebuild`]) and then runs the checks above again, in the same
//! order, so a session never becomes writable by any route but those checks.

use std::fs::{File, OpenOptions};
use std::path::{Path, PathBuf};
use std::sync::{PoisonError, RwLock, RwLockReadGuard};

use crate::dto::{FontOrigin, FontPlatform, ManagedStorageRecovery, ManagedStorageStatus};
use crate::font_origin;
use crate::font_platform::MANAGED_FILE_PREFIX;
use crate::ledger_backup::{self, BackupSchedule};
use crate::ledger_rebuild::{self, RebuildError, RebuildPlan};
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
    /// Where the ledger, the writer lock, the saved copies and the set-aside fonts are.
    app_data_dir: PathBuf,
    /// What startup decided. It is decided again in one case only: a rebuild of a damaged ledger
    /// that the person confirmed, which runs the same checks in the same order.
    session: RwLock<Session>,
    /// The line this session's managed operations wait in.
    operations: OperationQueue,
    /// The saved copies of the ledger this session writes.
    backups: BackupSchedule,
}

/// One answer to whether managed fonts may be changed.
struct Session {
    recovery: Option<ManagedStorageRecovery>,
    /// What startup recovery undid, so the session can report it once rather than let the user
    /// discover fonts they never finished installing.
    report: RecoveryReport,
    /// Whether opening the session changed what the ledger records, so that the saved copies
    /// are behind it: an unfinished operation was settled, or a rebuilt ledger was put in place.
    copy_is_due: bool,
    /// Held open for as long as the session may change managed fonts, which is the lifetime of
    /// the process. Dropping it releases the writer lock, so it lives here rather than in the
    /// function that acquired it.
    _writer_lock: Option<File>,
}

/// Why a damaged ledger could not be rebuilt, or the rebuild not be planned.
#[derive(Debug, thiserror::Error)]
pub enum RebuildRefusal {
    /// A rebuild replaces the ledger. Only a session that is read-only because its ledger is
    /// damaged has one to replace.
    #[error("the ledger is not damaged, so there is nothing to rebuild")]
    NotDamaged,
    #[error("another FontNest process holds the managed font writer lock")]
    Locked,
    #[error("the managed font writer lock could not be taken")]
    LockUnavailable,
    /// The ledger could not be looked at just now, which is not the same as damaged. A rebuild
    /// replaces a ledger, so it waits for one that is known to need it.
    #[error("the ledger could not be read to see whether it is still damaged")]
    LedgerUnreadable(#[source] LedgerError),
    #[error("a folder managed fonts move through cannot be used")]
    FolderUnusable(#[source] ManagedFolderError),
    #[error("the ledger could not be rebuilt")]
    Failed(#[from] RebuildError),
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
        let session = Session::start(app_data_dir, environment);
        // A ledger nothing has copied yet has no copy to be rebuilt from.
        let copy_is_due = session.recovery.is_none()
            && (session.copy_is_due || ledger_backup::saved_copies(app_data_dir).is_empty());

        let storage = Self {
            app_data_dir: app_data_dir.to_path_buf(),
            session: RwLock::new(session),
            operations: OperationQueue::default(),
            backups: BackupSchedule::starting_now(),
        };
        if copy_is_due {
            storage.save_ledger_copy();
        }
        storage
    }

    /// A session that is read-only for `reason`, with no computer behind it.
    #[cfg(test)]
    fn recovery(reason: ManagedStorageRecovery) -> Self {
        Self {
            app_data_dir: PathBuf::new(),
            session: RwLock::new(Session::read_only(reason)),
            operations: OperationQueue::default(),
            backups: BackupSchedule::starting_now(),
        }
    }

    /// The answer as it stands. A thread that panicked while holding it changed nothing: the
    /// answer is replaced whole or not at all.
    fn session(&self) -> RwLockReadGuard<'_, Session> {
        self.session.read().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn status(&self) -> ManagedStorageStatus {
        let session = self.session();
        ManagedStorageStatus {
            writable: session.recovery.is_none(),
            reason: session.recovery,
            platform: FontPlatform::current(),
            recovered_operations: session.report.recovered,
            quarantined_operations: session.report.quarantined,
        }
    }

    pub fn recovery_reason(&self) -> Option<ManagedStorageRecovery> {
        self.session().recovery
    }

    /// # Errors
    ///
    /// Returns the recovery reason when managed font state must not be mutated.
    pub fn ensure_writable(&self) -> Result<(), ManagedStorageRecovery> {
        match self.recovery_reason() {
            Some(reason) => Err(reason),
            None => Ok(()),
        }
    }

    /// Runs one managed operation when its turn comes, and saves a copy of the ledger behind it.
    ///
    /// Everything the operation decides has to be decided in here, with the turn held. What was
    /// read before it was waiting may have been changed by whatever it waited for.
    ///
    /// The copy is saved with the turn still held, so copies are written in the order the
    /// operations ran. An operation that does not come back, because the process ended, saves
    /// none: the next start settles it and saves one then.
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
        Ok(self.operations.with_turn(|turn| {
            let outcome = work(turn);
            self.save_ledger_copy();
            outcome
        }))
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

    /// Works out what rebuilding the damaged ledger would record, and rebuilds nothing. If the
    /// ledger has become sound since this session started, the session is opened on it.
    ///
    /// # Errors
    ///
    /// Returns the [`RebuildRefusal`]: the session is not one whose ledger is damaged, another
    /// `FontNest` is running, a folder fonts move through cannot be used, or the plan could not be
    /// worked out.
    ///
    /// # Panics
    ///
    /// Panics on a thread driving async work; see [`OperationQueue::with_turn`].
    pub fn rebuild_plan(
        &self,
        environment: &impl ManagedEnvironment,
    ) -> Result<RebuildPlan, RebuildRefusal> {
        self.operations
            .with_turn(|_| {
                let _writer_lock = self.begin_rebuild(environment)?;
                self.plan_rebuild(environment)
            })
            .inspect_err(log_refusal)
    }

    /// Rebuilds the damaged ledger as the plan named `plan_id` describes, then decides again
    /// whether this session may change managed fonts, by the checks startup makes and in their
    /// order. Returns the plan that was carried out.
    ///
    /// The plan is worked out again here and has to be the one that was confirmed. The fonts on
    /// a computer can change between a review and a press, and what is recorded is what was
    /// shown.
    ///
    /// # Errors
    ///
    /// Returns the [`RebuildRefusal`], which is [`RebuildError::PlanChanged`] inside
    /// [`RebuildRefusal::Failed`] when the plan is no longer the one confirmed. Unless the
    /// rebuild finished, the session is as read-only as it was.
    ///
    /// # Panics
    ///
    /// Panics on a thread driving async work; see [`OperationQueue::with_turn`].
    pub fn rebuild_ledger(
        &self,
        plan_id: &str,
        environment: &impl ManagedEnvironment,
    ) -> Result<RebuildPlan, RebuildRefusal> {
        self.operations
            .with_turn(|_| {
                let writer_lock = self.begin_rebuild(environment)?;
                let plan = self.plan_rebuild(environment)?;
                if plan.id() != plan_id {
                    return Err(RebuildRefusal::Failed(RebuildError::PlanChanged));
                }
                ledger_rebuild::carry_out(&self.app_data_dir, &plan)?;
                self.open_again(environment, writer_lock);
                Ok(plan)
            })
            .inspect_err(log_refusal)
    }

    /// Takes the writer lock for a rebuild and makes sure there is still a damaged ledger to
    /// replace.
    ///
    /// A session whose ledger is damaged does not hold the lock, so a second `FontNest` may have
    /// been running since this one started, and may have rebuilt the ledger already. What this
    /// session decided at its start is therefore asked again, of the ledger as it is now. One
    /// that has become sound is not rebuilt over: the session is opened on it instead.
    fn begin_rebuild(&self, environment: &impl ManagedEnvironment) -> Result<File, RebuildRefusal> {
        if self.recovery_reason() != Some(ManagedStorageRecovery::LedgerDamaged) {
            return Err(RebuildRefusal::NotDamaged);
        }
        let writer_lock = acquire_writer_lock(&self.app_data_dir.join(WRITER_LOCK_FILE_NAME))
            .map_err(|reason| {
                if reason == ManagedStorageRecovery::Locked {
                    RebuildRefusal::Locked
                } else {
                    RebuildRefusal::LockUnavailable
                }
            })?;

        match ManagedInstallationRepository::in_app_data_dir(&self.app_data_dir).initialize() {
            Err(LedgerError::Damaged(_)) => Ok(writer_lock),
            Err(error) => Err(RebuildRefusal::LedgerUnreadable(error)),
            Ok(()) => {
                self.open_again(environment, writer_lock);
                Err(RebuildRefusal::NotDamaged)
            }
        }
    }

    /// Decides again whether this session may change managed fonts, with the writer lock held,
    /// by the checks startup makes and in their order.
    fn open_again(&self, environment: &impl ManagedEnvironment, writer_lock: File) {
        let session = Session::open(&self.app_data_dir, environment, writer_lock);
        let writable = session.recovery.is_none();
        *self.session.write().unwrap_or_else(PoisonError::into_inner) = session;
        if writable {
            self.save_ledger_copy();
        }
    }

    fn plan_rebuild(
        &self,
        environment: &impl ManagedEnvironment,
    ) -> Result<RebuildPlan, RebuildRefusal> {
        // A rebuild reads the font folder and the quarantine to decide what the ledger will
        // claim, so they are held to what startup holds them to.
        verify_managed_folders(&self.app_data_dir, environment)
            .map_err(RebuildRefusal::FolderUnusable)?;
        Ok(ledger_rebuild::plan(&self.app_data_dir, environment)?)
    }

    /// Saves a copy of the ledger as it is now. A copy that cannot be saved costs nothing but
    /// the copy: the ledger is unharmed and the next change tries again.
    fn save_ledger_copy(&self) {
        if let Err(error) = self.backups.save(&self.app_data_dir) {
            log::warn!(
                "A copy of the font ledger could not be saved: {}",
                with_causes(&error)
            );
        }
    }
}

impl Session {
    /// The checks a process makes once, when it starts.
    fn start(app_data_dir: &Path, environment: &impl ManagedEnvironment) -> Self {
        if let Err(error) = std::fs::create_dir_all(app_data_dir) {
            log::error!("The managed font directory could not be created: {error}");
            return Self::read_only(ManagedStorageRecovery::LedgerUnavailable);
        }

        match acquire_writer_lock(&app_data_dir.join(WRITER_LOCK_FILE_NAME)) {
            Ok(writer_lock) => Self::open(app_data_dir, environment, writer_lock),
            Err(reason) => Self::read_only(reason),
        }
    }

    /// Everything that has to hold before managed fonts may be changed, checked in order with the
    /// writer lock already held. Startup runs this, and so does a rebuild of the ledger once the
    /// new ledger is in place.
    fn open(app_data_dir: &Path, environment: &impl ManagedEnvironment, writer_lock: File) -> Self {
        // A rebuild the person confirmed and an earlier run did not live to finish. It goes
        // before the ledger is opened: opening it is what would settle which file is the ledger.
        ledger_rebuild::clear_working_files(app_data_dir);
        let rebuilt = ledger_rebuild::finish_staged(app_data_dir).unwrap_or_else(|error| {
            // The ledger is opened as it stands either way. If it is still the damaged one, the
            // checks below say so.
            log::error!(
                "A rebuild of the font ledger could not be finished: {}",
                with_causes(&error)
            );
            false
        });

        let repository = ManagedInstallationRepository::in_app_data_dir(app_data_dir);
        if let Err(error) = repository.initialize() {
            log::error!(
                "The managed-installation ledger could not be prepared: {}",
                with_causes(&error)
            );
            return Self::read_only(reason_for(&error));
        }

        // Recovery moves fonts between these folders, so they are checked before it runs. An
        // unfinished operation waits in the journal for a launch that finds them sound.
        if let Err(error) = verify_managed_folders(app_data_dir, environment) {
            log::error!(
                "A folder managed fonts move through cannot be used: {}",
                with_causes(&error)
            );
            return Self::read_only(ManagedStorageRecovery::ManagedFolderUnusable);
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
                return Self::read_only(reason_for(&error));
            }
        };

        Self {
            recovery: None,
            copy_is_due: rebuilt || report.recovered > 0,
            report,
            _writer_lock: Some(writer_lock),
        }
    }

    /// A session that may not change managed fonts. It holds no lock: it has nothing to protect,
    /// and holding one would keep out a `FontNest` that could.
    fn read_only(reason: ManagedStorageRecovery) -> Self {
        Self {
            recovery: Some(reason),
            report: RecoveryReport::default(),
            copy_is_due: false,
            _writer_lock: None,
        }
    }
}

/// Writes down why a rebuild was refused, once, with everything underneath it.
fn log_refusal(refusal: &RebuildRefusal) {
    match refusal {
        // Not failures: the person is told, and there is nothing to look into.
        RebuildRefusal::NotDamaged | RebuildRefusal::Failed(RebuildError::PlanChanged) => {
            log::info!("The font ledger was not rebuilt: {refusal}");
        }
        // Logged where the lock was refused.
        RebuildRefusal::Locked | RebuildRefusal::LockUnavailable => {}
        RebuildRefusal::LedgerUnreadable(_)
        | RebuildRefusal::FolderUnusable(_)
        | RebuildRefusal::Failed(_) => {
            log::error!(
                "The font ledger could not be rebuilt: {}",
                with_causes(refusal)
            );
        }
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
pub enum ManagedFolderError {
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
        return if cfg!(any(windows, target_os = "linux")) {
            Err(ManagedFolderError::FontFolderUnknown)
        } else {
            Ok(())
        };
    };
    let resolved = match std::fs::symlink_metadata(&directory) {
        Ok(_) => {
            // A link that leads nowhere fails here, which is the answer for one.
            let resolved = std::fs::canonicalize(&directory)?;
            if !resolved.is_dir() {
                return Err(ManagedFolderError::FontFolderNotAFolder);
            }
            resolved
        }
        // Nobody has installed a font for this account yet, and the first install makes the
        // folder. Where it will be made is already decided by the folders above it.
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            where_it_would_be_made(&directory)?
        }
        Err(error) => return Err(ManagedFolderError::Io(error)),
    };
    // The question removal asks of every font, asked of a font that would be written here.
    let would_be_installed = resolved.join(format!("{MANAGED_FILE_PREFIX}font.ttf"));
    if font_origin::classify(&would_be_installed, "") != FontOrigin::UserInstalled {
        return Err(ManagedFolderError::FontFolderElsewhere);
    }
    Ok(())
}

/// Where a folder that does not exist yet would be, once the first install has made it.
///
/// The nearest folder above it that exists is resolved, and the names that are still to be made
/// are put back under it. A link anywhere on the way there is followed now, the way the install
/// that makes the folder will follow it, so a font folder that leads somewhere removal would never
/// take a font from is refused before the first font is written, not after.
fn where_it_would_be_made(directory: &Path) -> Result<PathBuf, ManagedFolderError> {
    let mut to_be_made = Vec::new();
    let mut above = directory;
    loop {
        match std::fs::symlink_metadata(above) {
            Ok(_) => break,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(ManagedFolderError::Io(error)),
        }
        // A folder is always under something that exists. A path that runs out first names no
        // place at all.
        let (Some(name), Some(parent)) = (above.file_name(), above.parent()) else {
            return Err(ManagedFolderError::FontFolderUnknown);
        };
        to_be_made.push(name);
        above = parent;
    }
    let resolved = std::fs::canonicalize(above)?;
    if !resolved.is_dir() {
        return Err(ManagedFolderError::FontFolderNotAFolder);
    }
    Ok(to_be_made
        .into_iter()
        .rev()
        .fold(resolved, |path, name| path.join(name)))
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

/// Takes the interprocess writer lock on Linux: an exclusive `flock` on the lock file, asked for
/// without waiting.
///
/// The lock belongs to this open of the file, not to the file or the process, so a second
/// `FontNest` that opens the same file is refused, and so is a second session in this process.
/// The kernel drops it when the handle closes, which a crash does too, so a lock file left behind
/// never keeps the next launch out. Rust opens files close-on-exec, so the programs `FontNest`
/// starts (`fc-cache`, the file manager) do not inherit the handle and cannot hold the lock past
/// it.
///
/// It is advisory, which is all it needs to be: the only other writer is another `FontNest`, and
/// that one asks. A filesystem that cannot lock at all leaves the session read-only.
#[cfg(target_os = "linux")]
fn acquire_writer_lock(path: &Path) -> Result<File, ManagedStorageRecovery> {
    use rustix::fs::{FlockOperation, flock};
    use rustix::io::Errno;

    let file = OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .open(path)
        .map_err(|error| {
            log::error!("The managed font writer lock could not be taken: {error}");
            ManagedStorageRecovery::LedgerUnavailable
        })?;
    match flock(&file, FlockOperation::NonBlockingLockExclusive) {
        Ok(()) => Ok(file),
        Err(Errno::WOULDBLOCK) => {
            log::error!("Another FontNest process holds the managed font writer lock.");
            Err(ManagedStorageRecovery::Locked)
        }
        Err(error) => {
            log::error!("The managed font writer lock could not be taken: {error}");
            Err(ManagedStorageRecovery::LedgerUnavailable)
        }
    }
}

/// Placeholder for the platforms that cannot manage fonts. Creating the file proves the directory
/// is writable but claims nothing about other processes; a real lock lands with the platform
/// adapter that first lets a build change fonts there, as it did for Linux.
#[cfg(not(any(windows, target_os = "linux")))]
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

    use super::{ManagedStorage, RebuildRefusal};
    use crate::dto::ManagedStorageRecovery;
    use crate::ledger_backup;
    use crate::ledger_rebuild::{DAMAGED_DIRECTORY, RebuildSource};
    use crate::managed_faults::{FakeComputer, junction};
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

    // The first install makes the font folder, and makes it wherever the folders above it lead.
    // A link among those decides where the fonts would go before there is a font folder to look
    // at, so it is followed before the first font is written and not found out after.
    #[test]
    fn a_font_folder_not_made_yet_that_would_be_made_somewhere_else_makes_the_session_read_only() {
        let temp = tempfile::tempdir().expect("a temporary directory");
        let computer = FakeComputer::in_profile(temp.path());
        let above = computer.font_directory().parent().expect("a parent");
        std::fs::create_dir_all(above.parent().expect("a parent")).expect("the way there");
        let elsewhere = temp.path().join("elsewhere");
        std::fs::create_dir(&elsewhere).expect("somewhere else");
        junction(&elsewhere, above);

        let storage = ManagedStorage::initialize_on(temp.path(), &computer);

        read_only_because(&storage, ManagedStorageRecovery::ManagedFolderUnusable);
        assert!(!computer.font_directory().exists(), "and nothing was made");
    }

    #[test]
    fn a_font_folder_not_made_yet_under_folders_that_are_not_there_either_is_fine() {
        let temp = tempfile::tempdir().expect("a temporary directory");
        let computer = FakeComputer::in_profile(&temp.path().join("nobody").join("yet"));

        let storage = ManagedStorage::initialize_on(temp.path(), &computer);

        assert!(storage.status().writable);
    }

    // A profile that was moved leaves a junction where it used to be, and a home folder kept on
    // another disk leaves a symbolic link. The font folder is then reached by a second spelling,
    // and is still this account's font folder.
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

    #[cfg(any(windows, target_os = "linux"))]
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

    #[cfg(any(windows, target_os = "linux"))]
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

    #[test]
    fn a_first_start_saves_a_copy_of_the_ledger_and_a_quiet_start_saves_no_other() {
        let temp = tempfile::tempdir().expect("a temporary directory");

        drop(launch(temp.path()));
        let first = ledger_backup::saved_copies(temp.path());
        drop(launch(temp.path()));

        assert_eq!(first.len(), 1, "a ledger nothing had copied yet");
        assert_eq!(
            ledger_backup::saved_copies(temp.path()),
            first,
            "nothing changed, so there was nothing new to copy"
        );
    }

    #[test]
    fn a_read_only_session_saves_no_copy() {
        let temp = tempfile::tempdir().expect("a temporary directory");
        std::fs::write(temp.path().join(LEDGER_FILE_NAME), vec![b'x'; 4096]).expect("the file");

        let storage = launch(temp.path());

        read_only_because(&storage, ManagedStorageRecovery::LedgerDamaged);
        assert_eq!(ledger_backup::saved_copies(temp.path()), Vec::new());
    }

    #[test]
    fn a_session_whose_ledger_is_sound_has_nothing_to_rebuild() {
        let temp = tempfile::tempdir().expect("a temporary directory");
        let computer = FakeComputer::in_profile(temp.path());
        let storage = ManagedStorage::initialize_on(temp.path(), &computer);

        let plan = storage.rebuild_plan(&computer);
        let rebuild = storage.rebuild_ledger("rebuild:00000000000000000000000000000000", &computer);

        assert!(matches!(plan, Err(RebuildRefusal::NotDamaged)), "{plan:?}");
        assert!(
            matches!(rebuild, Err(RebuildRefusal::NotDamaged)),
            "{rebuild:?}"
        );
        assert!(storage.status().writable);
        assert!(!temp.path().join(DAMAGED_DIRECTORY).exists());
    }

    // A rebuild is the way out of one thing. A session that is read-only for any other reason
    // has a ledger nobody has shown to be damaged, and it is not replaced.
    #[test]
    fn a_session_that_is_read_only_for_another_reason_has_nothing_to_rebuild() {
        let temp = tempfile::tempdir().expect("a temporary directory");
        std::fs::write(temp.path().join(QUARANTINE_DIRECTORY), b"not a folder").expect("the file");
        let computer = FakeComputer::in_profile(temp.path());
        let storage = ManagedStorage::initialize_on(temp.path(), &computer);
        read_only_because(&storage, ManagedStorageRecovery::ManagedFolderUnusable);

        let plan = storage.rebuild_plan(&computer);

        assert!(matches!(plan, Err(RebuildRefusal::NotDamaged)), "{plan:?}");
        read_only_because(&storage, ManagedStorageRecovery::ManagedFolderUnusable);
    }

    // A session whose ledger is damaged holds no lock, so another FontNest can be running beside
    // it. Two of them must not rebuild at once.
    #[cfg(any(windows, target_os = "linux"))]
    #[test]
    fn another_fontnest_keeps_a_rebuild_out() {
        let temp = tempfile::tempdir().expect("a temporary directory");
        let scribble = vec![b'x'; 4096];
        std::fs::write(temp.path().join(LEDGER_FILE_NAME), &scribble).expect("the file");
        let computer = FakeComputer::in_profile(temp.path());
        let storage = ManagedStorage::initialize_on(temp.path(), &computer);
        read_only_because(&storage, ManagedStorageRecovery::LedgerDamaged);
        let other = super::acquire_writer_lock(&temp.path().join(super::WRITER_LOCK_FILE_NAME))
            .expect("another FontNest takes the lock");

        let plan = storage.rebuild_plan(&computer);

        assert!(matches!(plan, Err(RebuildRefusal::Locked)), "{plan:?}");
        assert_eq!(
            std::fs::read(temp.path().join(LEDGER_FILE_NAME)).expect("the file"),
            scribble
        );

        drop(other);
        assert!(storage.rebuild_plan(&computer).is_ok());
    }

    // Working out a plan takes the lock and gives it back. Only a rebuild that went through
    // keeps it, because only then is there a session that may change fonts.
    #[cfg(any(windows, target_os = "linux"))]
    #[test]
    fn a_plan_does_not_keep_the_writer_lock_and_a_rebuild_does() {
        let temp = tempfile::tempdir().expect("a temporary directory");
        std::fs::write(temp.path().join(LEDGER_FILE_NAME), vec![b'x'; 4096]).expect("the file");
        let computer = FakeComputer::in_profile(temp.path());
        let storage = ManagedStorage::initialize_on(temp.path(), &computer);
        let lock = temp.path().join(super::WRITER_LOCK_FILE_NAME);

        let plan = storage.rebuild_plan(&computer).expect("a plan");
        drop(super::acquire_writer_lock(&lock).expect("the lock is free after a plan"));
        storage
            .rebuild_ledger(plan.id(), &computer)
            .expect("the rebuild");

        assert!(storage.status().writable);
        assert_eq!(
            super::acquire_writer_lock(&lock).err(),
            Some(ManagedStorageRecovery::Locked),
            "the session that may change fonts holds the lock"
        );
        assert_eq!(
            launch(temp.path()).recovery_reason(),
            Some(ManagedStorageRecovery::Locked)
        );
    }

    // With no saved copy and an empty font folder there is still a way out: a ledger that lists
    // nothing, which is the truth about that computer.
    #[test]
    fn a_damaged_ledger_with_nothing_to_rebuild_from_is_replaced_by_an_empty_one() {
        let temp = tempfile::tempdir().expect("a temporary directory");
        let scribble = vec![b'x'; 4096];
        std::fs::write(temp.path().join(LEDGER_FILE_NAME), &scribble).expect("the file");
        let computer = FakeComputer::in_profile(temp.path());
        let storage = ManagedStorage::initialize_on(temp.path(), &computer);

        let plan = storage.rebuild_plan(&computer).expect("a plan");
        assert_eq!(plan.source, RebuildSource::FontFolder);
        assert_eq!((plan.installed_count(), plan.set_aside_kept), (0, 0));
        storage
            .rebuild_ledger(plan.id(), &computer)
            .expect("the rebuild");

        assert!(storage.status().writable);
        assert_eq!(storage.run_operation(|_| 7), Ok(7));
        let repository = ManagedInstallationRepository::in_app_data_dir(temp.path());
        assert!(
            repository
                .all_installations()
                .expect("the ledger")
                .is_empty()
        );
        assert_eq!(
            ledger_backup::saved_copies(temp.path()).len(),
            1,
            "and the new ledger has a copy"
        );
    }

    // Somebody may have put a sound ledger back, or another FontNest may have rebuilt it, since
    // this session looked. A ledger that is sound now is opened, not rebuilt over.
    #[test]
    fn a_ledger_that_became_sound_again_is_opened_and_not_rebuilt_over() {
        let temp = tempfile::tempdir().expect("a temporary directory");
        let ledger = temp.path().join(LEDGER_FILE_NAME);
        std::fs::write(&ledger, vec![b'x'; 4096]).expect("the file");
        let computer = FakeComputer::in_profile(temp.path());
        let storage = ManagedStorage::initialize_on(temp.path(), &computer);
        read_only_because(&storage, ManagedStorageRecovery::LedgerDamaged);
        std::fs::remove_file(&ledger).expect("the damaged file is taken away");
        ManagedInstallationRepository::in_app_data_dir(temp.path())
            .initialize()
            .expect("a sound ledger in its place");

        let plan = storage.rebuild_plan(&computer);

        assert!(matches!(plan, Err(RebuildRefusal::NotDamaged)), "{plan:?}");
        assert!(storage.status().writable, "the session was opened on it");
        assert!(!temp.path().join(DAMAGED_DIRECTORY).exists());
    }

    #[test]
    fn every_operation_is_followed_by_a_copy_of_what_it_left() {
        use crate::managed_faults::suite::{Operation, Reported, World};

        let Some(world) = World::new() else {
            return;
        };
        let session = world.launch();
        let at_start = ledger_backup::saved_copies(&world.app_data_dir);

        assert_eq!(world.ask(&session, Operation::Install), Reported::Done);

        let newest = ledger_backup::saved_copies(&world.app_data_dir).remove(0);
        assert!(newest.name > at_start[0].name, "a newer copy");
        let read = tempfile::tempdir().expect("somewhere to read the copy");
        std::fs::copy(&newest.path, read.path().join(LEDGER_FILE_NAME)).expect("a copy");
        let read_back = ManagedInstallationRepository::in_app_data_dir(read.path());
        assert_eq!(
            read_back
                .all_installations()
                .expect("the copy reads")
                .into_iter()
                .map(|record| record.id)
                .collect::<std::collections::BTreeSet<_>>(),
            world.books().installed,
            "the copy holds what the install recorded"
        );
    }
}
