//! Rebuilds the managed-installation ledger when the one on disk is damaged.
//!
//! A damaged ledger makes the session read-only and is never acted on. This is the way out, and
//! it only runs when the person asks for it: it builds a new ledger and moves the damaged one
//! aside, untouched, into `<app data>/ledger-damaged/`.
//!
//! What goes into the new ledger comes from two places, and neither is trusted:
//!
//! - **The newest saved copy that is a sound ledger** ([`crate::ledger_backup`]). Its rows are
//!   claims about a computer that may have changed since, so each one is put to the same proof a
//!   removal demands ([`authorize_uninstall`]) and kept only if it passes now. A set-aside copy
//!   is kept only while the file is still inside the quarantine folder and holds the bytes the
//!   row says.
//! - **The per-user font folder.** A file there that carries a managed name and that no kept row
//!   covers is recorded when the file alone proves what it is ([`authorize_adoption`]).
//!
//! So the saved copy only ever suggests what to check. Every row of a rebuilt ledger was proven
//! against the computer as it is at the moment of the rebuild, and a rebuild with no saved copy
//! at all is the same procedure with nothing suggested.
//!
//! A rebuild changes nothing on the computer except `FontNest`'s own files: no font is moved,
//! registered or unregistered. And it carries no journal over. An entry in a saved copy
//! describes work on a computer that has moved on, and startup recovery would undo it by
//! removing whatever is at the paths it names.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use sha2::{Digest, Sha256};

use crate::font_platform::{self, MANAGED_FILE_PREFIX};
use crate::ledger_backup::{self, CopyName, SavedCopy};
use crate::local_import::imported_record;
use crate::managed_installations::{
    LEDGER_FILE_NAME, LedgerError, ManagedInstallationRecord, ManagedInstallationRepository,
    QuarantinedFont,
};
use crate::managed_ownership::{
    AdoptedFont, ManagedEnvironment, UninstallClaim, authorize_adoption, authorize_uninstall,
    content_hash,
};
use crate::managed_uninstall::QUARANTINE_DIRECTORY;

/// The folder a damaged ledger is moved into, one folder per rebuild.
pub const DAMAGED_DIRECTORY: &str = "ledger-damaged";

/// Where a rebuild reads saved copies and builds the new ledger. Emptied before and after.
const WORK_DIRECTORY: &str = "ledger-rebuild";

/// A rebuilt ledger that is whole and checked and waiting to take the ledger's place. The name is
/// the record that a rebuild was confirmed: a start that finds it finishes the swap.
pub const STAGED_FILE_NAME: &str = "fontnest.sqlite3.rebuilt";

/// What the rebuilt ledger is written as before it has passed its checks.
const STAGING_FILE_NAME: &str = "fontnest.sqlite3.rebuilding";

/// The files `SQLite` keeps beside a ledger. Left beside a new one, the first two would be
/// replayed into it.
const LEDGER_SIDECARS: [&str; 3] = ["-wal", "-shm", "-journal"];

/// The largest set-aside file a rebuild will read to check it. What this platform installs at all.
const MAX_SET_ASIDE_BYTES: u64 = 64 * 1024 * 1024;

const PLAN_ID_PREFIX: &str = "rebuild:";
const PLAN_ID_BYTES: usize = 16;

/// Why a rebuild could not be planned or carried out. The damaged ledger is where it was unless
/// the rebuild finished.
#[derive(Debug, thiserror::Error)]
pub enum RebuildError {
    /// A build that can read these copies can rebuild from them. This one would work from less,
    /// and in time its own copies would push them out.
    #[error("a saved copy of the ledger was written by a newer FontNest")]
    SavedByNewerVersion,
    #[error("this account has no per-user font folder")]
    FontFolderUnknown,
    #[error("a folder the rebuild works in is a file or a link")]
    NotAFolder,
    #[error("what can be rebuilt changed after it was reviewed")]
    PlanChanged,
    #[error("a file the rebuild needs could not be read, written or moved")]
    Io(#[from] std::io::Error),
    #[error("the rebuilt ledger could not be written or did not pass its checks")]
    Ledger(#[from] LedgerError),
}

/// Where the rows of a rebuild were suggested from. Each was proven against the computer either
/// way.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RebuildSource {
    /// A saved copy, written at this many seconds since the Unix epoch.
    SavedCopy { saved_at: i64 },
    /// No saved copy is a sound ledger, so only the font folder was looked at.
    FontFolder,
}

/// What a rebuild would record, worked out without changing anything.
#[derive(Debug, Clone)]
pub struct RebuildPlan {
    pub source: RebuildSource,
    /// Fonts found in the font folder that no row kept from the saved copy covers, and that
    /// prove themselves. The rest of [`Self::installed_count`] the saved copy listed.
    pub adopted: u32,
    /// Fonts the saved copy lists that could not be proven now.
    pub left_out: u32,
    /// Files in the font folder that carry a managed name and could not be proven.
    pub unproven: u32,
    /// Set-aside copies the saved copy lists that are still there.
    pub set_aside_kept: u32,
    /// Set-aside copies the saved copy lists that are gone or changed.
    pub set_aside_left_out: u32,
    installed: Vec<ManagedInstallationRecord>,
    set_aside: Vec<QuarantinedFont>,
    id: String,
}

impl RebuildPlan {
    /// Names exactly this plan: where it came from and every row it would write. The person
    /// confirms a plan by this, so what is carried out is what they were shown.
    #[must_use]
    pub fn id(&self) -> &str {
        &self.id
    }

    /// How many fonts the rebuilt ledger would list as installed.
    #[must_use]
    pub fn installed_count(&self) -> u32 {
        count(self.installed.len())
    }
}

/// Whether `value` has the shape of a plan's identifier, so a command can refuse anything else
/// before it does any work.
#[must_use]
pub fn is_plan_id(value: &str) -> bool {
    value.strip_prefix(PLAN_ID_PREFIX).is_some_and(|digest| {
        digest.len() == PLAN_ID_BYTES * 2
            && digest
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    })
}

/// Works out what a rebuild would record. Only reads the computer; what it writes is inside its
/// own working folder, which it removes again.
///
/// # Errors
///
/// Returns [`RebuildError::SavedByNewerVersion`] when a saved copy was written by a newer build,
/// [`RebuildError::FontFolderUnknown`] on an account with no per-user font folder, and the I/O
/// error when the working folder or the font folder cannot be used.
pub fn plan(
    app_data_dir: &Path,
    environment: &impl ManagedEnvironment,
) -> Result<RebuildPlan, RebuildError> {
    let font_directory = environment
        .user_font_directory()
        .ok_or(RebuildError::FontFolderUnknown)?;
    let work = WorkFolder::prepare(app_data_dir)?;
    let suggested = read_newest_sound_copy(app_data_dir, &work)?;
    drop(work);

    let (source, claims) = match suggested {
        Some((name, claims)) => (
            RebuildSource::SavedCopy {
                saved_at: name.saved_at(),
            },
            claims,
        ),
        None => (RebuildSource::FontFolder, Claims::default()),
    };

    let mut rows = Rows::default();
    let mut left_out = 0_usize;
    for record in claims.installed {
        let Some(file_name) = still_installed(&record, environment) else {
            left_out += 1;
            continue;
        };
        if rows.take(record) {
            rows.covered.insert(file_name);
        } else {
            left_out += 1;
        }
    }
    let kept = rows.installed.len();

    let mut unproven = 0_usize;
    let operation_id = rebuild_operation_id();
    for file_name in unlisted_managed_files(&font_directory, &rows.covered)? {
        let adopted = match authorize_adoption(&file_name, environment) {
            Ok(font) => rows.take(adopted_record(font, &operation_id)),
            Err(refusal) => {
                // The name is left out of the log: the reason is what a reader needs.
                log::info!(
                    "A font in the font folder that carries FontNest's name was not adopted: {refusal}"
                );
                false
            }
        };
        if !adopted {
            unproven += 1;
        }
    }
    let adopted = rows.installed.len() - kept;

    let listed = claims.set_aside.len();
    let set_aside = claims
        .set_aside
        .into_iter()
        .filter(|font| is_still_set_aside(font, app_data_dir))
        .collect::<Vec<_>>();

    let id = plan_id(source, &rows.installed, &set_aside);
    Ok(RebuildPlan {
        source,
        adopted: count(adopted),
        left_out: count(left_out),
        unproven: count(unproven),
        set_aside_kept: count(set_aside.len()),
        set_aside_left_out: count(listed - set_aside.len()),
        installed: rows.installed,
        set_aside,
        id,
    })
}

/// Builds the ledger `plan` describes and puts it in the damaged ledger's place.
///
/// The new ledger is built from this build's own migrations in a working folder, written out as
/// one checked file, and only then given the name that means a rebuild was confirmed
/// ([`STAGED_FILE_NAME`]). From that point the swap is [`finish_staged`]'s, here or at the next
/// start if this process does not get that far.
///
/// # Errors
///
/// Returns the [`RebuildError`] when the new ledger could not be built or the swap could not be
/// finished. Before the staged name exists, the damaged ledger is untouched. After it does, the
/// next start finishes what is left.
pub fn carry_out(app_data_dir: &Path, plan: &RebuildPlan) -> Result<(), RebuildError> {
    let work = WorkFolder::prepare(app_data_dir)?;
    let building =
        ManagedInstallationRepository::new(work.emptied("building")?.join(LEDGER_FILE_NAME));
    building.initialize()?;
    building
        .record_rebuilt(&plan.installed, &plan.set_aside)
        .map_err(LedgerError::from)?;

    let staging = app_data_dir.join(STAGING_FILE_NAME);
    remove_if_present(&staging)?;
    if let Err(error) = building.write_copy(&staging) {
        let _ = std::fs::remove_file(&staging);
        return Err(RebuildError::Ledger(error));
    }
    drop(work);

    let staged = app_data_dir.join(STAGED_FILE_NAME);
    remove_if_present(&staged)?;
    std::fs::rename(&staging, &staged)?;

    finish_staged(app_data_dir).map(|_| ())
}

/// Puts a rebuilt ledger that is waiting into the ledger's place, moving what is there now aside.
/// Returns whether there was one.
///
/// Startup calls this once it holds the writer lock and before it opens the ledger, so a rebuild
/// the person confirmed and the process did not live to finish is finished then. It is safe to
/// repeat: each step looks at what is there.
///
/// The ledger's write-ahead log and its index are moved first. They belong to the damaged file,
/// and `SQLite` would replay a log it found beside the new one.
///
/// # Errors
///
/// Returns the [`RebuildError`] when the waiting ledger is not a sound one (it is moved aside
/// with the rest, never used) or a file could not be moved. A file that could not be moved
/// leaves the waiting ledger waiting.
pub fn finish_staged(app_data_dir: &Path) -> Result<bool, RebuildError> {
    let staged = app_data_dir.join(STAGED_FILE_NAME);
    let metadata = match std::fs::symlink_metadata(&staged) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(RebuildError::Io(error)),
    };
    // Named for when the rebuilt ledger was written, so a swap that is finished at a later start
    // moves the rest into the folder the first attempt began.
    let written = metadata
        .modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |since| since.as_secs());
    let aside = damaged_folder(app_data_dir, written)?;

    let sound = metadata.is_file()
        && ManagedInstallationRepository::verify_copy(&staged)
            .inspect_err(|error| {
                log::error!(
                    "A rebuilt font ledger that was waiting did not pass its checks: {error}"
                );
            })
            .is_ok();
    if !sound {
        move_aside(&staged, &aside)?;
        return Err(RebuildError::Ledger(LedgerError::Damaged(
            "the rebuilt ledger that was waiting is not a sound ledger".to_owned(),
        )));
    }

    let ledger = app_data_dir.join(LEDGER_FILE_NAME);
    let mut moved = Vec::with_capacity(LEDGER_SIDECARS.len());
    for suffix in LEDGER_SIDECARS {
        let sidecar = beside(&ledger, suffix);
        match move_aside(&sidecar, &aside) {
            Ok(Some(destination)) => moved.push((sidecar, destination)),
            Ok(None) => {}
            Err(error) => {
                put_back(&moved);
                return Err(RebuildError::Io(error));
            }
        }
    }
    if let Err(error) = move_aside(&ledger, &aside) {
        // Another program has the ledger open. Its log goes back beside it, so that what is left
        // is the damaged ledger as it was found, and the rebuilt one goes on waiting.
        put_back(&moved);
        return Err(RebuildError::Io(error));
    }
    std::fs::rename(&staged, &ledger)?;
    // Nothing was in the way on an account whose ledger was missing altogether.
    let _ = std::fs::remove_dir(&aside);
    Ok(true)
}

/// Returns files that were moved aside to where they were, newest move first. A file that will
/// not go back stays where it was moved to: it is kept either way.
fn put_back(moved: &[(PathBuf, PathBuf)]) {
    for (original, destination) in moved.iter().rev() {
        if let Err(error) = std::fs::rename(destination, original) {
            log::error!("A file of the damaged font ledger could not be put back: {error}");
        }
    }
}

/// Removes what a rebuild that was cut short left in its working folder. Startup calls this with
/// the writer lock held.
pub fn clear_working_files(app_data_dir: &Path) {
    let work = app_data_dir.join(WORK_DIRECTORY);
    if is_plain_directory(&work) {
        let _ = std::fs::remove_dir_all(&work);
    }
    let _ = remove_if_present(&app_data_dir.join(STAGING_FILE_NAME));
}

/// What a saved copy says, before any of it has been checked.
#[derive(Debug, Default)]
struct Claims {
    installed: Vec<ManagedInstallationRecord>,
    set_aside: Vec<QuarantinedFont>,
}

/// The rows a rebuilt ledger will hold, and what keeps two of them from claiming one font.
#[derive(Debug, Default)]
struct Rows {
    installed: Vec<ManagedInstallationRecord>,
    ids: HashSet<String>,
    artifacts: HashSet<(String, String)>,
    /// The name of every file a row covers, lowercased: the font folder does not tell case apart.
    covered: HashSet<String>,
}

impl Rows {
    /// Adds a row unless one already claims this identifier or this artifact, which the ledger
    /// would refuse. Returns whether it was added.
    fn take(&mut self, record: ManagedInstallationRecord) -> bool {
        let artifact = (record.provider.clone(), record.artifact_id.clone());
        if self.ids.contains(&record.id) || self.artifacts.contains(&artifact) {
            return false;
        }
        self.ids.insert(record.id.clone());
        self.artifacts.insert(artifact);
        if let Some(name) = Path::new(&record.installed_path).file_name() {
            self.covered.insert(name.to_string_lossy().to_lowercase());
        }
        self.installed.push(record);
        true
    }
}

/// The working folder, removed again when the work is done however it ends.
struct WorkFolder(PathBuf);

impl WorkFolder {
    fn prepare(app_data_dir: &Path) -> Result<Self, RebuildError> {
        let path = app_data_dir.join(WORK_DIRECTORY);
        match std::fs::symlink_metadata(&path) {
            // Left by a rebuild that was cut short.
            Ok(metadata) if metadata.is_dir() => std::fs::remove_dir_all(&path)?,
            // A link would have the rebuild read and write wherever it leads.
            Ok(_) => return Err(RebuildError::NotAFolder),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(RebuildError::Io(error)),
        }
        std::fs::create_dir(&path)?;
        Ok(Self(path))
    }

    /// An empty folder of this name inside the working folder.
    fn emptied(&self, name: &str) -> std::io::Result<PathBuf> {
        let path = self.0.join(name);
        if path.exists() {
            std::fs::remove_dir_all(&path)?;
        }
        std::fs::create_dir(&path)?;
        Ok(path)
    }
}

impl Drop for WorkFolder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Reads the newest saved copy that is a sound ledger. `None` when there is none.
///
/// A copy is never opened where it is kept: opening a ledger can change the file. Each is copied
/// into the working folder and read there, through the checks and migrations the ledger itself
/// goes through, so a copy from an older build is brought up to this one in the copy.
fn read_newest_sound_copy(
    app_data_dir: &Path,
    work: &WorkFolder,
) -> Result<Option<(CopyName, Claims)>, RebuildError> {
    let mut newest = None;
    for copy in ledger_backup::saved_copies(app_data_dir) {
        match read_copy(&copy, work) {
            Ok(claims) if newest.is_none() => newest = Some((copy.name, claims)),
            Ok(_) => {}
            // Every copy is looked at, not only up to the first sound one, because this is the
            // one answer that stops the rebuild.
            Err(LedgerError::SchemaTooNew { .. }) => return Err(RebuildError::SavedByNewerVersion),
            Err(error) => {
                log::warn!("A saved copy of the font ledger is not a sound ledger: {error}");
            }
        }
    }
    Ok(newest)
}

fn read_copy(copy: &SavedCopy, work: &WorkFolder) -> Result<Claims, LedgerError> {
    let path = work.emptied("reading")?.join(LEDGER_FILE_NAME);
    std::fs::copy(&copy.path, &path)?;
    let repository = ManagedInstallationRepository::new(path);
    repository.initialize()?;
    Ok(Claims {
        installed: repository.all_installations()?,
        set_aside: repository.quarantined_fonts()?,
    })
}

/// Whether the font a row claims is installed as `FontNest` left it, by the proof a removal
/// demands. Returns the name of the file the proof found, lowercased.
fn still_installed(
    record: &ManagedInstallationRecord,
    environment: &impl ManagedEnvironment,
) -> Option<String> {
    let claim = UninstallClaim {
        provider: &record.provider,
        artifact_id: &record.artifact_id,
        installed_path: &record.installed_path,
        registry_value_name: &record.registry_value_name,
        source_hash: &record.source_hash,
    };
    match authorize_uninstall(&claim, environment) {
        Ok(proof) => proof
            .path
            .file_name()
            .map(|name| name.to_string_lossy().to_lowercase()),
        Err(refusal) => {
            log::info!("A font in the saved copy of the ledger was left out: {refusal}");
            None
        }
    }
}

/// The files in the font folder that carry a managed name and that no kept row covers, in a
/// settled order.
fn unlisted_managed_files(
    font_directory: &Path,
    covered: &HashSet<String>,
) -> std::io::Result<Vec<String>> {
    let entries = match std::fs::read_dir(font_directory) {
        Ok(entries) => entries,
        // Nobody has installed a font for this account, so there is nothing to find.
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    let mut names = entries
        .filter_map(Result::ok)
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| name.starts_with(MANAGED_FILE_PREFIX))
        .filter(|name| font_platform::is_managed_file_name(name))
        .filter(|name| !covered.contains(&name.to_lowercase()))
        .collect::<Vec<_>>();
    names.sort_unstable();
    Ok(names)
}

/// The row an adopted font gets: the one an install from its provider writes when the provider's
/// record names the file, and the one an import writes when nothing but the file does.
fn adopted_record(font: AdoptedFont, operation_id: &str) -> ManagedInstallationRecord {
    let AdoptedFont {
        proof,
        family_name,
        published,
        installed_path,
    } = font;
    match published {
        Some(published) => ManagedInstallationRecord {
            id: format!("{}:{}", published.provider, published.artifact_id),
            provider: published.provider,
            family_id: published.family_id,
            artifact_id: published.artifact_id,
            family_name: published.family_name,
            display_name: proof.display_name,
            source_commit: published.source_commit,
            source_hash: proof.content_hash,
            installed_path: installed_path.to_string_lossy().into_owned(),
            registry_value_name: proof.registry_value_name,
            license: published.license,
            // Whether the licence FontNest kept beside the install is still there was not
            // checked, so no path is claimed for it.
            license_path: String::new(),
            operation_id: operation_id.to_owned(),
        },
        None => imported_record(
            &proof.content_hash,
            &family_name,
            &proof.display_name,
            &installed_path,
            &proof.registry_value_name,
            operation_id,
        ),
    }
}

/// Whether a set-aside copy a row lists is still that copy: a plain file inside the quarantine
/// folder as the filesystem resolves it, holding the bytes the row says.
///
/// These are the checks putting a font back and deleting one make again when they are asked, so a
/// row that passes here is not trusted later either. Failing here only means the rebuilt ledger
/// does not offer back a file nobody can find.
fn is_still_set_aside(font: &QuarantinedFont, app_data_dir: &Path) -> bool {
    let Ok(quarantine) = std::fs::canonicalize(app_data_dir.join(QUARANTINE_DIRECTORY)) else {
        return false;
    };
    let path = Path::new(&font.quarantine_path);
    let Ok(metadata) = std::fs::symlink_metadata(path) else {
        return false;
    };
    if !metadata.is_file() || metadata.len() > MAX_SET_ASIDE_BYTES {
        return false;
    }
    let inside =
        std::fs::canonicalize(path).is_ok_and(|resolved| resolved.starts_with(&quarantine));
    inside
        && !font.source_hash.is_empty()
        && std::fs::read(path)
            .is_ok_and(|bytes| content_hash(&bytes).eq_ignore_ascii_case(&font.source_hash))
}

/// Digests where a plan came from and every row it would write.
fn plan_id(
    source: RebuildSource,
    installed: &[ManagedInstallationRecord],
    set_aside: &[QuarantinedFont],
) -> String {
    use std::fmt::Write as _;

    let mut hasher = Sha256::new();
    // Each field goes in behind its length, so two fields can never run together into a third.
    let mut field = |text: &str| {
        hasher.update(u64::try_from(text.len()).unwrap_or(u64::MAX).to_le_bytes());
        hasher.update(text.as_bytes());
    };
    match source {
        RebuildSource::SavedCopy { saved_at } => {
            field("saved-copy");
            field(&saved_at.to_string());
        }
        RebuildSource::FontFolder => field("font-folder"),
    }
    field(&installed.len().to_string());
    for record in installed {
        field(&record.id);
        field(&record.installed_path);
        field(&record.source_hash);
        field(&record.registry_value_name);
    }
    field(&set_aside.len().to_string());
    for font in set_aside {
        field(&font.id);
        field(&font.quarantine_path);
        field(&font.source_hash);
    }

    hasher
        .finalize()
        .iter()
        .take(PLAN_ID_BYTES)
        .fold(PLAN_ID_PREFIX.to_owned(), |mut id, byte| {
            let _ = write!(id, "{byte:02x}");
            id
        })
}

/// The run an adopted row is traced back to. Not a journal entry: a rebuild journals nothing.
fn rebuild_operation_id() -> String {
    let now = std::time::SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    format!("ledger-rebuild:{now}:{}", std::process::id())
}

/// Makes the folder one rebuild's damaged files go into, inside [`DAMAGED_DIRECTORY`].
fn damaged_folder(app_data_dir: &Path, written: u64) -> Result<PathBuf, RebuildError> {
    let parent = app_data_dir.join(DAMAGED_DIRECTORY);
    for folder in [&parent, &parent.join(written.to_string())] {
        match std::fs::create_dir(folder) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(RebuildError::Io(error)),
        }
        // A link here would move a file that must be kept to wherever it leads.
        if !is_plain_directory(folder) {
            return Err(RebuildError::NotAFolder);
        }
    }
    Ok(parent.join(written.to_string()))
}

/// Moves `file` into `folder` under its own name, if it is there, and returns where it went. A
/// name already taken there, by an earlier attempt at the same swap, gets a number after it:
/// nothing in that folder is ever written over.
fn move_aside(file: &Path, folder: &Path) -> std::io::Result<Option<PathBuf>> {
    if !font_platform::is_occupied(file) {
        return Ok(None);
    }
    let Some(name) = file.file_name() else {
        return Ok(None);
    };
    let mut destination = folder.join(name);
    let mut attempt = 1_u32;
    while font_platform::is_occupied(&destination) {
        attempt += 1;
        destination = folder.join(format!("{}.{attempt}", name.to_string_lossy()));
    }
    std::fs::rename(file, &destination)?;
    Ok(Some(destination))
}

/// The path of a file `SQLite` keeps beside `ledger`.
fn beside(ledger: &Path, suffix: &str) -> PathBuf {
    let mut name = ledger.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

fn is_plain_directory(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|metadata| metadata.is_dir())
}

fn remove_if_present(path: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

fn count(length: usize) -> u32 {
    u32::try_from(length).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::path::Path;

    use super::{
        DAMAGED_DIRECTORY, LEDGER_SIDECARS, PLAN_ID_PREFIX, RebuildError, STAGED_FILE_NAME,
        finish_staged, is_plan_id,
    };
    use crate::managed_installations::{
        LEDGER_FILE_NAME, LedgerError, ManagedInstallationRepository,
    };

    /// Leaves a sound ledger waiting to take the ledger's place in `app_data_dir`.
    fn stage_a_rebuilt_ledger(app_data_dir: &Path) {
        let elsewhere = tempfile::tempdir().expect("a temporary directory");
        let rebuilt = ManagedInstallationRepository::in_app_data_dir(elsewhere.path());
        rebuilt.initialize().expect("the migrations");
        rebuilt
            .write_copy(&app_data_dir.join(STAGED_FILE_NAME))
            .expect("a rebuilt ledger left waiting");
    }

    /// Every file under the folder damaged ledgers are kept in, by name.
    fn kept_aside(app_data_dir: &Path) -> BTreeMap<String, Vec<u8>> {
        let mut kept = BTreeMap::new();
        let Ok(folders) = std::fs::read_dir(app_data_dir.join(DAMAGED_DIRECTORY)) else {
            return kept;
        };
        for folder in folders {
            for file in std::fs::read_dir(folder.expect("a folder").path()).expect("its files") {
                let file = file.expect("a file");
                kept.insert(
                    file.file_name().to_string_lossy().into_owned(),
                    std::fs::read(file.path()).expect("what it holds"),
                );
            }
        }
        kept
    }

    #[test]
    fn nothing_is_waiting_when_no_rebuild_was_confirmed() {
        let temp = tempfile::tempdir().expect("a temporary directory");
        std::fs::write(temp.path().join(LEDGER_FILE_NAME), b"a ledger").expect("the ledger");

        assert!(!finish_staged(temp.path()).expect("nothing to do"));

        assert_eq!(
            std::fs::read(temp.path().join(LEDGER_FILE_NAME)).expect("the ledger"),
            b"a ledger"
        );
        assert!(!temp.path().join(DAMAGED_DIRECTORY).exists());
    }

    // The log and the index belong to the damaged file. Left beside the new one, the log would
    // be replayed into it.
    #[test]
    fn the_damaged_ledger_and_everything_beside_it_are_moved_aside_as_they_are() {
        let temp = tempfile::tempdir().expect("a temporary directory");
        let mut damaged = BTreeMap::from([(LEDGER_FILE_NAME.to_owned(), vec![b'x'; 4096])]);
        for suffix in LEDGER_SIDECARS {
            damaged.insert(
                format!("{LEDGER_FILE_NAME}{suffix}"),
                format!("what was in {suffix}").into_bytes(),
            );
        }
        for (name, bytes) in &damaged {
            std::fs::write(temp.path().join(name), bytes).expect("a damaged file");
        }
        stage_a_rebuilt_ledger(temp.path());

        assert!(finish_staged(temp.path()).expect("the swap"));

        assert_eq!(kept_aside(temp.path()), damaged);
        for suffix in LEDGER_SIDECARS {
            assert!(
                !temp
                    .path()
                    .join(format!("{LEDGER_FILE_NAME}{suffix}"))
                    .exists(),
                "{suffix} is not left beside the new ledger"
            );
        }
        assert!(!temp.path().join(STAGED_FILE_NAME).exists());
        ManagedInstallationRepository::in_app_data_dir(temp.path())
            .initialize()
            .expect("the ledger in place is the rebuilt one");
    }

    // A swap that stopped after the log was moved is finished from where it stopped, and what it
    // already moved is not written over.
    #[test]
    fn a_swap_can_be_finished_again_from_any_point() {
        let temp = tempfile::tempdir().expect("a temporary directory");
        std::fs::write(temp.path().join(LEDGER_FILE_NAME), b"damaged").expect("the ledger");
        stage_a_rebuilt_ledger(temp.path());

        assert!(finish_staged(temp.path()).expect("the swap"));
        assert!(!finish_staged(temp.path()).expect("nothing left to do"));

        assert_eq!(
            kept_aside(temp.path()),
            BTreeMap::from([(LEDGER_FILE_NAME.to_owned(), b"damaged".to_vec())])
        );
    }

    // Another program reading the ledger keeps it from being moved. The log that was already
    // moved goes back, so what is left is the damaged ledger whole, with the rebuilt one waiting.
    #[cfg(windows)]
    #[test]
    fn a_ledger_that_will_not_move_gets_its_log_back_and_the_swap_waits() {
        use std::os::windows::fs::OpenOptionsExt;

        const FILE_SHARE_READ: u32 = 1;

        let temp = tempfile::tempdir().expect("a temporary directory");
        let damaged = BTreeMap::from([
            (LEDGER_FILE_NAME.to_owned(), b"damaged".to_vec()),
            (format!("{LEDGER_FILE_NAME}-wal"), b"its log".to_vec()),
        ]);
        for (name, bytes) in &damaged {
            std::fs::write(temp.path().join(name), bytes).expect("a damaged file");
        }
        stage_a_rebuilt_ledger(temp.path());
        let in_use = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .open(temp.path().join(LEDGER_FILE_NAME))
            .expect("another program opens the ledger");

        let refused = finish_staged(temp.path());

        assert!(matches!(refused, Err(RebuildError::Io(_))), "{refused:?}");
        for (name, bytes) in &damaged {
            assert_eq!(
                &std::fs::read(temp.path().join(name)).expect("the damaged file"),
                bytes,
                "{name} is where it was"
            );
        }
        assert!(
            temp.path().join(STAGED_FILE_NAME).is_file(),
            "still waiting"
        );
        assert_eq!(kept_aside(temp.path()), BTreeMap::new());

        drop(in_use);
        assert!(finish_staged(temp.path()).expect("the swap"));
        assert_eq!(kept_aside(temp.path()), damaged);
    }

    #[test]
    fn an_account_with_no_ledger_at_all_gets_the_rebuilt_one_and_no_empty_folder() {
        let temp = tempfile::tempdir().expect("a temporary directory");
        stage_a_rebuilt_ledger(temp.path());

        assert!(finish_staged(temp.path()).expect("the swap"));

        assert!(temp.path().join(LEDGER_FILE_NAME).is_file());
        assert_eq!(kept_aside(temp.path()), BTreeMap::new());
    }

    #[test]
    fn a_waiting_file_that_is_not_a_ledger_is_kept_aside_and_the_ledger_is_not_touched() {
        let temp = tempfile::tempdir().expect("a temporary directory");
        std::fs::write(temp.path().join(LEDGER_FILE_NAME), b"damaged").expect("the ledger");
        std::fs::write(temp.path().join(STAGED_FILE_NAME), b"not a ledger").expect("the file");

        let refused = finish_staged(temp.path());

        assert!(
            matches!(refused, Err(RebuildError::Ledger(LedgerError::Damaged(_)))),
            "{refused:?}"
        );
        assert_eq!(
            std::fs::read(temp.path().join(LEDGER_FILE_NAME)).expect("the ledger"),
            b"damaged"
        );
        assert_eq!(
            kept_aside(temp.path()),
            BTreeMap::from([(STAGED_FILE_NAME.to_owned(), b"not a ledger".to_vec())])
        );
    }

    #[test]
    fn only_a_digest_this_module_writes_is_a_plan_id() {
        let digest = "0123456789abcdef0123456789abcdef";
        assert!(is_plan_id(&format!("{PLAN_ID_PREFIX}{digest}")));

        for other in [
            digest.to_owned(),
            format!("{PLAN_ID_PREFIX}{}", &digest[..31]),
            format!("{PLAN_ID_PREFIX}{digest}0"),
            format!("{PLAN_ID_PREFIX}{}", digest.to_uppercase()),
            format!("{PLAN_ID_PREFIX}0123456789abcdef0123456789abcdeg"),
            format!("rebuild{digest}"),
            String::new(),
        ] {
            assert!(!is_plan_id(&other), "{other}");
        }
    }

    /// A damaged ledger, the saved copies and the font folder, on a computer a test controls.
    mod on_a_computer {
        use std::collections::BTreeMap;
        use std::path::Path;

        use super::super::{
            DAMAGED_DIRECTORY, RebuildError, RebuildSource, STAGED_FILE_NAME, STAGING_FILE_NAME,
            WORK_DIRECTORY,
        };
        use crate::dto::ManagedStorageRecovery;
        use crate::ledger_backup::{self, BACKUP_DIRECTORY, BackupSchedule, SavedCopy};
        use crate::managed_faults::suite::{Operation, Reported, World};
        use crate::managed_faults::{Fault, PROVIDER, PUBLISHED_COMMIT, PUBLISHED_LICENSE, Step};
        use crate::managed_installations::{LEDGER_FILE_NAME, SCHEMA_VERSION};
        use crate::managed_storage::{ManagedStorage, RebuildRefusal};

        /// A session number later than any a test's own sessions get, so a copy saved under it is
        /// the newest there is.
        const A_LATER_SESSION: u64 = 999_999_999_999;

        /// A computer on which `operation` and everything it needs first has been done, and the
        /// `FontNest` that did it has been closed. `None` on a machine without the test fonts.
        fn a_world_after(operation: Operation) -> Option<World> {
            let world = World::new()?;
            world.arrange(operation);
            let session = world.launch();
            assert_eq!(world.ask(&session, operation), Reported::Done);
            Some(world)
        }

        /// Replaces the ledger with something that is not one, as a failing disk does. Returns
        /// what the file holds, by name.
        ///
        /// Only the ledger itself: `SQLite` clears away a log it finds beside a file it cannot
        /// read, so what is beside a damaged ledger by the time anybody rebuilds it is not the
        /// test's to say. What a swap does with those files is tested on the swap.
        fn damage_ledger(world: &World) -> BTreeMap<String, Vec<u8>> {
            let files = BTreeMap::from([(LEDGER_FILE_NAME.to_owned(), vec![b'x'; 4096])]);
            for (name, bytes) in &files {
                std::fs::write(world.app_data_dir.join(name), bytes).expect("a damaged file");
            }
            files
        }

        /// Starts `FontNest` on a ledger that is damaged.
        fn a_read_only_session(world: &World) -> ManagedStorage {
            let session = world.launch_as_it_comes();
            assert_eq!(
                session.recovery_reason(),
                Some(ManagedStorageRecovery::LedgerDamaged)
            );
            session
        }

        fn files_in(folder: &Path) -> BTreeMap<String, Vec<u8>> {
            std::fs::read_dir(folder)
                .map(|entries| {
                    entries
                        .map(|entry| {
                            let entry = entry.expect("a directory entry");
                            (
                                entry.file_name().to_string_lossy().into_owned(),
                                std::fs::read(entry.path()).expect("a file"),
                            )
                        })
                        .collect()
                })
                .unwrap_or_default()
        }

        /// What the one rebuild so far moved aside, by file name.
        fn moved_aside(world: &World) -> BTreeMap<String, Vec<u8>> {
            let folders = std::fs::read_dir(world.app_data_dir.join(DAMAGED_DIRECTORY))
                .expect("the folder damaged ledgers are kept in")
                .map(|entry| entry.expect("a directory entry").path())
                .collect::<Vec<_>>();
            assert_eq!(folders.len(), 1, "one rebuild, one folder");
            files_in(&folders[0])
        }

        fn assert_still_in_place(world: &World, damaged: &BTreeMap<String, Vec<u8>>) {
            for (name, bytes) in damaged {
                assert_eq!(
                    &std::fs::read(world.app_data_dir.join(name)).expect("the damaged file"),
                    bytes,
                    "{name} is as it was found"
                );
            }
            assert!(
                !world.app_data_dir.join(DAMAGED_DIRECTORY).exists(),
                "nothing was moved aside"
            );
        }

        fn assert_no_working_files(world: &World) {
            for name in [WORK_DIRECTORY, STAGING_FILE_NAME, STAGED_FILE_NAME] {
                assert!(
                    !world.app_data_dir.join(name).exists(),
                    "{name} is not left behind"
                );
            }
        }

        fn newest_saved_copy(world: &World) -> SavedCopy {
            ledger_backup::saved_copies(&world.app_data_dir)
                .into_iter()
                .next()
                .expect("a saved copy")
        }

        fn forget_saved_copies(world: &World) {
            std::fs::remove_dir_all(world.app_data_dir.join(BACKUP_DIRECTORY))
                .expect("the saved copies go");
        }

        /// What the ledger says about each installed font, less the two things that say how the
        /// row came to be written rather than what the font is.
        fn rows(world: &World) -> Vec<[String; 8]> {
            let mut rows = world
                .repository
                .all_installations()
                .expect("the ledger")
                .into_iter()
                .map(|record| {
                    [
                        record.id,
                        record.provider,
                        record.family_id,
                        record.artifact_id,
                        record.display_name,
                        record.source_hash,
                        record.installed_path,
                        record.registry_value_name,
                    ]
                })
                .collect::<Vec<_>>();
            rows.sort();
            rows
        }

        fn installed_path(world: &World, which: usize) -> std::path::PathBuf {
            let id = world.fonts[which].provider_id();
            world
                .repository
                .all_installations()
                .expect("the ledger")
                .into_iter()
                .find(|record| record.id == id)
                .map(|record| record.installed_path.into())
                .expect("the font is installed")
        }

        #[test]
        fn a_damaged_ledger_is_rebuilt_from_the_saved_copy_and_fonts_can_be_changed_again() {
            let Some(world) = a_world_after(Operation::PutBack) else {
                return;
            };
            let before = world.state();
            let rows_before = rows(&world);
            let damaged = damage_ledger(&world);
            let session = a_read_only_session(&world);

            let plan = session.rebuild_plan(&world.computer).expect("a plan");

            assert!(matches!(plan.source, RebuildSource::SavedCopy { .. }));
            assert_eq!(
                (
                    plan.installed_count(),
                    plan.adopted,
                    plan.left_out,
                    plan.unproven
                ),
                (1, 0, 0, 0)
            );
            assert_eq!((plan.set_aside_kept, plan.set_aside_left_out), (1, 0));
            // Working it out changed nothing.
            assert_eq!(
                session.recovery_reason(),
                Some(ManagedStorageRecovery::LedgerDamaged)
            );
            assert_still_in_place(&world, &damaged);
            assert_no_working_files(&world);

            let carried_out = session
                .rebuild_ledger(plan.id(), &world.computer)
                .expect("the rebuild");

            assert_eq!(carried_out.id(), plan.id());
            assert_eq!(session.recovery_reason(), None);
            // The ledger says what it said, and no font, registration or set-aside copy moved.
            assert_eq!(world.state(), before);
            assert_eq!(rows(&world), rows_before);
            world.assert_settled("after a rebuild");
            assert_eq!(
                moved_aside(&world),
                damaged,
                "the damaged ledger is kept whole"
            );
            assert_no_working_files(&world);

            // The session that was read-only changes fonts again, without a restart.
            assert_eq!(world.ask(&session, Operation::Remove), Reported::Done);
            world.assert_settled("after removing a font the rebuilt ledger lists");
        }

        #[test]
        fn a_rebuild_is_followed_by_a_saved_copy_of_the_rebuilt_ledger() {
            let Some(world) = a_world_after(Operation::Install) else {
                return;
            };
            let earlier = newest_saved_copy(&world);
            damage_ledger(&world);
            let session = a_read_only_session(&world);
            let plan = session.rebuild_plan(&world.computer).expect("a plan");

            session
                .rebuild_ledger(plan.id(), &world.computer)
                .expect("the rebuild");

            let newest = newest_saved_copy(&world);
            assert!(
                newest.name > earlier.name,
                "a copy newer than the one it started from"
            );
        }

        // With no copy to start from, the font folder is all there is. The fonts in it prove
        // themselves, and the rows they get are the rows the installs wrote.
        #[test]
        fn with_no_saved_copy_the_fonts_in_the_font_folder_are_adopted_as_the_providers() {
            let Some(world) = a_world_after(Operation::Install) else {
                return;
            };
            let before = world.state();
            let rows_before = rows(&world);
            forget_saved_copies(&world);
            damage_ledger(&world);
            let session = a_read_only_session(&world);

            let plan = session.rebuild_plan(&world.computer).expect("a plan");
            assert_eq!(plan.source, RebuildSource::FontFolder);
            assert_eq!(
                (
                    plan.installed_count(),
                    plan.adopted,
                    plan.left_out,
                    plan.unproven
                ),
                (2, 2, 0, 0)
            );
            session
                .rebuild_ledger(plan.id(), &world.computer)
                .expect("the rebuild");

            assert_eq!(world.state(), before);
            assert_eq!(rows(&world), rows_before);
            for record in world.repository.all_installations().expect("the ledger") {
                assert_eq!(record.provider, PROVIDER);
                assert_eq!(record.source_commit, PUBLISHED_COMMIT);
                assert_eq!(record.license, PUBLISHED_LICENSE);
                assert!(record.operation_id.starts_with("ledger-rebuild:"));
            }
            world.assert_settled("after adopting what the font folder holds");

            // An adopted font is a managed font: it can be taken back like any other.
            assert_eq!(world.ask(&session, Operation::Remove), Reported::Done);
            world.assert_settled("after removing an adopted family");
        }

        #[test]
        fn a_font_no_provider_published_is_adopted_as_an_import() {
            let Some(world) = a_world_after(Operation::Import) else {
                return;
            };
            let rows_before = rows(&world);
            world.computer.withdraw_published_fonts();
            forget_saved_copies(&world);
            damage_ledger(&world);
            let session = a_read_only_session(&world);

            let plan = session.rebuild_plan(&world.computer).expect("a plan");
            assert_eq!((plan.installed_count(), plan.adopted), (2, 2));
            session
                .rebuild_ledger(plan.id(), &world.computer)
                .expect("the rebuild");

            assert_eq!(rows(&world), rows_before, "the rows an import writes");
            world.assert_settled("after adopting imported fonts");
        }

        #[test]
        fn a_font_the_saved_copy_lists_that_is_gone_is_left_out() {
            let Some(world) = a_world_after(Operation::Install) else {
                return;
            };
            std::fs::remove_file(installed_path(&world, 0)).expect("somebody deleted the font");
            damage_ledger(&world);
            let session = a_read_only_session(&world);

            let plan = session.rebuild_plan(&world.computer).expect("a plan");
            assert_eq!(
                (
                    plan.installed_count(),
                    plan.adopted,
                    plan.left_out,
                    plan.unproven
                ),
                (1, 0, 1, 0)
            );
            session
                .rebuild_ledger(plan.id(), &world.computer)
                .expect("the rebuild");

            assert_eq!(
                world.books().installed,
                [world.fonts[1].provider_id()].into(),
                "only the font that is still there"
            );
        }

        // The row is not believed, and the file does not vouch for itself either: its name
        // states a digest its bytes no longer have.
        #[test]
        fn a_font_somebody_changed_is_neither_kept_nor_adopted() {
            let Some(world) = a_world_after(Operation::Install) else {
                return;
            };
            let changed = installed_path(&world, 0);
            let mut bytes = world.fonts[0].bytes.clone();
            bytes.extend_from_slice(b"not the font FontNest installed");
            std::fs::write(&changed, &bytes).expect("somebody replaced the font");
            damage_ledger(&world);
            let session = a_read_only_session(&world);

            let plan = session.rebuild_plan(&world.computer).expect("a plan");
            assert_eq!(
                (
                    plan.installed_count(),
                    plan.adopted,
                    plan.left_out,
                    plan.unproven
                ),
                (1, 0, 1, 1)
            );
            session
                .rebuild_ledger(plan.id(), &world.computer)
                .expect("the rebuild");

            assert_eq!(
                world.books().installed,
                [world.fonts[1].provider_id()].into()
            );
            assert_eq!(
                std::fs::read(&changed).expect("the file"),
                bytes,
                "and it is left alone"
            );
        }

        // A saved copy is a file anybody who can write the folder can write. A row in it that
        // names a file somewhere else is not followed, and the font that is really installed is
        // found on its own.
        #[test]
        fn a_saved_copy_cannot_point_the_ledger_at_another_file() {
            let Some(world) = a_world_after(Operation::Install) else {
                return;
            };
            let rows_before = rows(&world);
            let elsewhere = world.app_data_dir.join("important.ttf");
            std::fs::write(&elsewhere, &world.fonts[0].bytes).expect("a file that is not ours");
            rusqlite::Connection::open(newest_saved_copy(&world).path)
                .expect("the saved copy opens")
                .execute(
                    "UPDATE managed_installations SET installed_path = ?1 WHERE id = ?2",
                    rusqlite::params![elsewhere.to_string_lossy(), world.fonts[0].provider_id()],
                )
                .expect("the row is edited");
            damage_ledger(&world);
            let session = a_read_only_session(&world);

            let plan = session.rebuild_plan(&world.computer).expect("a plan");
            assert_eq!(
                (
                    plan.installed_count(),
                    plan.adopted,
                    plan.left_out,
                    plan.unproven
                ),
                (2, 1, 1, 0)
            );
            session
                .rebuild_ledger(plan.id(), &world.computer)
                .expect("the rebuild");

            assert_eq!(
                rows(&world),
                rows_before,
                "every row names the installed file"
            );
            world.assert_settled("after a rebuild from an edited copy");
        }

        #[test]
        fn a_set_aside_copy_that_is_gone_or_changed_is_not_offered_back() {
            let Some(world) = a_world_after(Operation::Remove) else {
                return;
            };
            let copies = world.repository.quarantined_fonts().expect("the ledger");
            assert_eq!(copies.len(), 2);
            std::fs::remove_file(&copies[0].quarantine_path).expect("one copy is deleted");
            std::fs::write(&copies[1].quarantine_path, b"not what was set aside")
                .expect("the other is replaced");
            damage_ledger(&world);
            let session = a_read_only_session(&world);

            let plan = session.rebuild_plan(&world.computer).expect("a plan");
            assert_eq!((plan.set_aside_kept, plan.set_aside_left_out), (0, 2));
            session
                .rebuild_ledger(plan.id(), &world.computer)
                .expect("the rebuild");

            assert!(world.books().set_aside.is_empty());
            assert!(
                Path::new(&copies[1].quarantine_path).exists(),
                "a file the ledger no longer lists is still not deleted"
            );
        }

        // Putting a font back and deleting a copy act on the path a row holds, after checking it
        // is inside the quarantine. A rebuilt ledger never holds one that is not.
        #[test]
        fn a_saved_copy_cannot_offer_back_a_file_outside_the_quarantine() {
            let Some(world) = a_world_after(Operation::Remove) else {
                return;
            };
            let elsewhere = world.app_data_dir.join("important.ttf");
            std::fs::write(&elsewhere, &world.fonts[0].bytes).expect("a file that is not ours");
            rusqlite::Connection::open(newest_saved_copy(&world).path)
                .expect("the saved copy opens")
                .execute(
                    "UPDATE quarantined_fonts SET quarantine_path = ?1 WHERE id = ?2",
                    rusqlite::params![elsewhere.to_string_lossy(), world.fonts[0].provider_id()],
                )
                .expect("the row is edited");
            damage_ledger(&world);
            let session = a_read_only_session(&world);

            let plan = session.rebuild_plan(&world.computer).expect("a plan");
            assert_eq!((plan.set_aside_kept, plan.set_aside_left_out), (1, 1));
            session
                .rebuild_ledger(plan.id(), &world.computer)
                .expect("the rebuild");

            assert_eq!(
                world.books().set_aside,
                [world.fonts[1].provider_id()].into()
            );
            assert!(elsewhere.exists());
        }

        // A journal entry in a saved copy describes work on a computer that has moved on. Settling
        // it would remove whatever is at the paths it names. It is not carried over, and the
        // fonts that install did put in place are recorded instead.
        #[test]
        fn the_journal_in_a_saved_copy_is_never_carried_over() {
            let Some(world) = World::new() else {
                return;
            };
            let session = world.launch();
            world.computer.arm(Fault::EndsAfter(Step::WriteFile), 1);
            assert_eq!(world.ask(&session, Operation::Install), Reported::Ended);
            world.computer.disarm();
            assert_eq!(world.open_entries(), 1, "the install is unfinished");
            BackupSchedule::of_session(A_LATER_SESSION)
                .save(&world.app_data_dir)
                .expect("a copy that holds the unfinished entry");
            drop(session);
            let font_folder = world.font_folder();
            let registry = world.computer.registry();
            assert!(!font_folder.is_empty());
            damage_ledger(&world);
            let session = a_read_only_session(&world);

            let plan = session.rebuild_plan(&world.computer).expect("a plan");
            assert!(matches!(plan.source, RebuildSource::SavedCopy { .. }));
            session
                .rebuild_ledger(plan.id(), &world.computer)
                .expect("the rebuild");

            assert_eq!(world.open_entries(), 0);
            assert_eq!(world.font_folder(), font_folder, "nothing was undone");
            assert_eq!(world.computer.registry(), registry);
            assert_eq!(world.books().installed.len(), font_folder.len());

            // And the start after it finds nothing left to settle.
            drop(session);
            let next = world.launch();
            assert_eq!(next.status().recovered_operations, 0);
            assert_eq!(world.font_folder(), font_folder);
        }

        // What is recorded is what was reviewed. Fonts can change between the review and the
        // press, and then the answer is to look again.
        #[test]
        fn a_rebuild_is_refused_when_the_fonts_changed_after_it_was_reviewed() {
            let Some(world) = a_world_after(Operation::Install) else {
                return;
            };
            let gone = installed_path(&world, 0);
            let damaged = damage_ledger(&world);
            let session = a_read_only_session(&world);
            let plan = session.rebuild_plan(&world.computer).expect("a plan");
            std::fs::remove_file(gone).expect("a font goes after the review");

            let refused = session.rebuild_ledger(plan.id(), &world.computer);

            assert!(
                matches!(
                    refused,
                    Err(RebuildRefusal::Failed(RebuildError::PlanChanged))
                ),
                "{refused:?}"
            );
            assert_eq!(
                session.recovery_reason(),
                Some(ManagedStorageRecovery::LedgerDamaged)
            );
            assert_still_in_place(&world, &damaged);
            assert_no_working_files(&world);
        }

        // Copies a newer build wrote hold what this build cannot read. Rebuilding from less, and
        // then saving over them in time, would lose it.
        #[test]
        fn a_saved_copy_from_a_newer_fontnest_stops_the_rebuild() {
            let Some(world) = a_world_after(Operation::Install) else {
                return;
            };
            rusqlite::Connection::open(newest_saved_copy(&world).path)
                .expect("the saved copy opens")
                .pragma_update(None, "user_version", SCHEMA_VERSION + 1)
                .expect("a newer schema stamp");
            let damaged = damage_ledger(&world);
            let session = a_read_only_session(&world);

            let refused = session.rebuild_plan(&world.computer);

            assert!(
                matches!(
                    refused,
                    Err(RebuildRefusal::Failed(RebuildError::SavedByNewerVersion))
                ),
                "{refused:?}"
            );
            assert_still_in_place(&world, &damaged);
            assert_no_working_files(&world);
        }

        #[test]
        fn a_saved_copy_that_is_not_a_sound_ledger_is_passed_over_for_an_older_one() {
            let Some(world) = a_world_after(Operation::Install) else {
                return;
            };
            let sound = newest_saved_copy(&world);
            let newer = BackupSchedule::of_session(A_LATER_SESSION)
                .save(&world.app_data_dir)
                .expect("a newer copy");
            std::fs::write(&newer.path, b"not a ledger").expect("the newer copy is ruined");
            damage_ledger(&world);
            let session = a_read_only_session(&world);

            let plan = session.rebuild_plan(&world.computer).expect("a plan");

            assert_eq!(
                plan.source,
                RebuildSource::SavedCopy {
                    saved_at: sound.name.saved_at()
                }
            );
            assert_eq!((plan.installed_count(), plan.adopted), (2, 0));
        }

        // The rebuilt ledger waits under a name of its own until the damaged one is out of the
        // way. A process that ends in between leaves it waiting, and the next start finishes.
        #[test]
        fn a_rebuild_cut_short_before_the_swap_is_finished_by_the_next_start() {
            let Some(world) = a_world_after(Operation::Install) else {
                return;
            };
            let before = world.state();
            let rebuilt = newest_saved_copy(&world);
            let damaged = damage_ledger(&world);
            std::fs::copy(&rebuilt.path, world.app_data_dir.join(STAGED_FILE_NAME))
                .expect("a rebuilt ledger left waiting");

            let session = world.launch();

            assert_eq!(session.recovery_reason(), None);
            assert_eq!(world.state(), before);
            assert_eq!(moved_aside(&world), damaged);
            assert_no_working_files(&world);
            world.assert_settled("after a start that finished a rebuild");
        }

        #[test]
        fn a_waiting_ledger_that_is_not_sound_is_set_aside_and_never_used() {
            let Some(world) = a_world_after(Operation::Install) else {
                return;
            };
            let damaged = damage_ledger(&world);
            std::fs::write(world.app_data_dir.join(STAGED_FILE_NAME), b"not a ledger")
                .expect("something left under the waiting name");

            let session = a_read_only_session(&world);

            for (name, bytes) in &damaged {
                assert_eq!(
                    &std::fs::read(world.app_data_dir.join(name)).expect("the damaged file"),
                    bytes,
                    "{name} is as it was found"
                );
            }
            assert_eq!(
                moved_aside(&world),
                BTreeMap::from([(STAGED_FILE_NAME.to_owned(), b"not a ledger".to_vec())])
            );
            assert_no_working_files(&world);

            // And the way out is still there.
            let plan = session.rebuild_plan(&world.computer).expect("a plan");
            session
                .rebuild_ledger(plan.id(), &world.computer)
                .expect("the rebuild");
            assert_eq!(session.recovery_reason(), None);
            world.assert_settled("after a rebuild");
        }

        // Another program reading the ledger keeps it from being moved. The rebuild is refused
        // with the damaged ledger whole and where it was, and goes through once it can. Only
        // Windows keeps a file somebody has open where it is.
        #[cfg(windows)]
        #[test]
        fn a_ledger_that_cannot_be_moved_is_left_whole_and_the_rebuild_can_be_asked_for_again() {
            let Some(world) = a_world_after(Operation::Install) else {
                return;
            };
            let before = world.state();
            let damaged = damage_ledger(&world);
            let session = a_read_only_session(&world);
            let plan = session.rebuild_plan(&world.computer).expect("a plan");
            world
                .computer
                .open_elsewhere(&world.app_data_dir.join(LEDGER_FILE_NAME));

            let refused = session.rebuild_ledger(plan.id(), &world.computer);

            assert!(
                matches!(refused, Err(RebuildRefusal::Failed(RebuildError::Io(_)))),
                "{refused:?}"
            );
            assert_eq!(
                session.recovery_reason(),
                Some(ManagedStorageRecovery::LedgerDamaged)
            );
            for (name, bytes) in &damaged {
                assert_eq!(
                    &std::fs::read(world.app_data_dir.join(name)).expect("the damaged file"),
                    bytes,
                    "{name} is back where it was"
                );
            }

            world.computer.disarm();
            let plan = session.rebuild_plan(&world.computer).expect("a plan");
            session
                .rebuild_ledger(plan.id(), &world.computer)
                .expect("the rebuild");
            assert_eq!(session.recovery_reason(), None);
            assert_eq!(world.state(), before);
        }
    }
}
