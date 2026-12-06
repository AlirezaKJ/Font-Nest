//! Saved copies of the managed-installation ledger.
//!
//! The ledger is the only record of which fonts `FontNest` put on this computer. A ledger that
//! is damaged makes the session read-only, and without another copy of what it said there is
//! nothing to rebuild it from but the font folder. So a copy is saved whenever the ledger has
//! changed: after every managed operation, and at a start that had to settle one.
//!
//! A copy is a claim, exactly like the ledger it was taken from. Anyone who can write the
//! application data folder can write one, and a copy that is days old describes a computer that
//! has changed since. Nothing here decides what a copy is worth: [`crate::ledger_rebuild`] reads
//! one back and proves every row in it against the computer before any of it is used.
//!
//! Copies live in `<app data>/ledger-backups/`, named for the session that wrote them and the
//! moment they were written. A session keeps only its newest, and the newest of each of the last
//! few sessions is kept, so the copies on disk are that many different moments rather than one
//! afternoon's work several times over.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::managed_installations::{LedgerError, ManagedInstallationRepository};

/// The folder saved copies are kept in, inside the application data directory.
pub const BACKUP_DIRECTORY: &str = "ledger-backups";

/// How many sessions' copies are kept. Each session keeps one, its newest.
const SESSIONS_KEPT: usize = 4;

/// The largest file that is taken for a saved copy. A ledger holds a row per font and is a few
/// hundred kilobytes at most, so anything near this is not one.
const MAX_COPY_BYTES: u64 = 64 * 1024 * 1024;

/// What a copy is written as before it has passed its checks. It never carries a copy's name, so
/// a write that was cut short cannot be taken for one.
const WRITING_FILE_NAME: &str = ".writing.sqlite3";

const COPY_PREFIX: &str = "ledger-";
const COPY_EXTENSION: &str = ".sqlite3";
const SESSION_DIGITS: usize = 12;
const WRITTEN_DIGITS: usize = 15;

/// Why a copy could not be saved. The ledger is unharmed either way, and the next change tries
/// again.
#[derive(Debug, thiserror::Error)]
pub enum BackupError {
    #[error("the folder saved copies of the ledger are kept in is a file or a link")]
    NotAFolder,
    #[error("the folder saved copies are kept in, or a file in it, could not be reached")]
    Io(#[from] std::io::Error),
    #[error("the ledger could not be copied, or the copy did not pass its checks")]
    Ledger(#[from] LedgerError),
}

/// Which saved copy a file is, read from its name: `ledger-<session>-<written>.sqlite3`, the
/// session in seconds since the Unix epoch and the moment of writing in milliseconds, both padded
/// so that names sort in the order they were written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct CopyName {
    session: u64,
    written: u64,
}

impl CopyName {
    /// Reads a file name, and only one this module writes: anything else in the folder is not a
    /// saved copy and is never read, counted or removed.
    fn parse(file_name: &str) -> Option<Self> {
        let digits = file_name
            .strip_prefix(COPY_PREFIX)?
            .strip_suffix(COPY_EXTENSION)?;
        let (session, written) = digits.split_once('-')?;
        let all_digits = |text: &str| text.bytes().all(|byte| byte.is_ascii_digit());
        if session.len() != SESSION_DIGITS
            || written.len() != WRITTEN_DIGITS
            || !all_digits(session)
            || !all_digits(written)
        {
            return None;
        }
        Some(Self {
            session: session.parse().ok()?,
            written: written.parse().ok()?,
        })
    }

    fn file_name(self) -> String {
        format!(
            "{COPY_PREFIX}{:0SESSION_DIGITS$}-{:0WRITTEN_DIGITS$}{COPY_EXTENSION}",
            self.session, self.written
        )
    }

    /// When the copy was written, in seconds since the Unix epoch.
    #[must_use]
    pub fn saved_at(self) -> i64 {
        i64::try_from(self.written / 1000).unwrap_or(i64::MAX)
    }
}

/// One saved copy on disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedCopy {
    pub name: CopyName,
    pub path: PathBuf,
}

/// The copies one session writes. Every copy it saves carries the session's name, which is what
/// lets a later session tell this one's copies apart and keep only the last.
#[derive(Debug)]
pub struct BackupSchedule {
    session: u64,
}

impl BackupSchedule {
    /// The schedule of a session that starts now.
    #[must_use]
    pub fn starting_now() -> Self {
        Self::of_session(unix_millis() / 1000)
    }

    /// The schedule of the session that started at `session` seconds since the Unix epoch.
    #[must_use]
    pub const fn of_session(session: u64) -> Self {
        Self { session }
    }

    /// Saves a copy of the ledger as it is now, then drops the copies it has made redundant.
    ///
    /// The copy is written under a name no reader looks at, checked the way the ledger itself is
    /// checked at startup, flushed to the disk, and only then given its name. A copy that exists
    /// under a copy's name was whole and sound when it was written.
    ///
    /// # Errors
    ///
    /// Returns the [`BackupError`] when the copy could not be written or did not pass. Nothing is
    /// left behind under a copy's name, and no older copy is removed.
    pub fn save(&self, app_data_dir: &Path) -> Result<SavedCopy, BackupError> {
        let directory = prepare_directory(app_data_dir)?;
        let writing = directory.join(WRITING_FILE_NAME);
        // Left by a write that was cut short. `VACUUM INTO` refuses to write over a file.
        remove_if_present(&writing)?;

        let ledger = ManagedInstallationRepository::in_app_data_dir(app_data_dir);
        if let Err(error) = ledger.write_copy(&writing) {
            let _ = std::fs::remove_file(&writing);
            return Err(BackupError::Ledger(error));
        }

        let mut name = CopyName {
            session: self.session,
            written: unix_millis(),
        };
        // Two copies inside one millisecond still get names in the order they were written.
        while crate::font_platform::is_occupied(&directory.join(name.file_name())) {
            name.written += 1;
        }
        let path = directory.join(name.file_name());
        std::fs::rename(&writing, &path)?;

        prune(&directory);
        Ok(SavedCopy { name, path })
    }
}

/// Every saved copy on disk, newest first.
///
/// Only plain files with a copy's name, of a size a ledger could be, in a folder that is really a
/// folder. A link in place of the folder or of a copy is not followed: it would have a rebuild
/// read whatever it leads to.
#[must_use]
pub fn saved_copies(app_data_dir: &Path) -> Vec<SavedCopy> {
    let directory = app_data_dir.join(BACKUP_DIRECTORY);
    if !is_plain_directory(&directory) {
        return Vec::new();
    }
    let Ok(entries) = std::fs::read_dir(&directory) else {
        return Vec::new();
    };

    let mut copies = entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = CopyName::parse(entry.file_name().to_str()?)?;
            let path = entry.path();
            let metadata = std::fs::symlink_metadata(&path).ok()?;
            (metadata.is_file() && metadata.len() <= MAX_COPY_BYTES)
                .then_some(SavedCopy { name, path })
        })
        .collect::<Vec<_>>();
    copies.sort_by_key(|copy| std::cmp::Reverse(copy.name));
    copies
}

/// Makes the folder copies are kept in, and refuses one that is not a plain folder.
fn prepare_directory(app_data_dir: &Path) -> Result<PathBuf, BackupError> {
    let directory = app_data_dir.join(BACKUP_DIRECTORY);
    match std::fs::create_dir(&directory) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(error) => return Err(BackupError::Io(error)),
    }
    if !is_plain_directory(&directory) {
        return Err(BackupError::NotAFolder);
    }
    Ok(directory)
}

/// Whether `path` is a folder itself, rather than a link to one.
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

/// Removes the copies a newer one has made redundant: all but the newest of each session, and
/// every copy of a session older than the last [`SESSIONS_KEPT`].
///
/// A copy that will not go is left for the next save. Nothing but a saved copy is ever removed.
fn prune(directory: &Path) {
    let Some(app_data_dir) = directory.parent() else {
        return;
    };
    let mut kept_sessions = Vec::with_capacity(SESSIONS_KEPT);
    // Newest first, so the first copy met for a session is the one that session keeps.
    for copy in saved_copies(app_data_dir) {
        let session = copy.name.session;
        let is_newest_of_its_session = !kept_sessions.contains(&session);
        if is_newest_of_its_session && kept_sessions.len() < SESSIONS_KEPT {
            kept_sessions.push(session);
            continue;
        }
        if let Err(error) = std::fs::remove_file(&copy.path) {
            log::warn!("An old saved copy of the font ledger could not be removed: {error}");
        }
    }
}

fn unix_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
        .try_into()
        .unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{
        BACKUP_DIRECTORY, BackupError, BackupSchedule, CopyName, SESSIONS_KEPT, WRITING_FILE_NAME,
        saved_copies,
    };
    use crate::managed_installations::{
        LEDGER_FILE_NAME, LedgerError, ManagedInstallationRecord, ManagedInstallationRepository,
        SCHEMA_VERSION,
    };

    fn a_ledger(app_data_dir: &Path) -> ManagedInstallationRepository {
        let repository = ManagedInstallationRepository::in_app_data_dir(app_data_dir);
        repository.initialize().expect("the migrations");
        repository
    }

    fn a_font(name: &str) -> ManagedInstallationRecord {
        ManagedInstallationRecord {
            id: format!("local:{name}"),
            provider: "local".to_owned(),
            family_id: name.to_owned(),
            artifact_id: name.to_owned(),
            family_name: name.to_owned(),
            display_name: name.to_owned(),
            source_commit: String::new(),
            source_hash: String::new(),
            installed_path: format!("C:\\Fonts\\FontNest-000000000000-{name}.ttf"),
            registry_value_name: format!("{name} (TrueType)"),
            license: String::new(),
            license_path: String::new(),
            operation_id: String::new(),
        }
    }

    fn file_names(directory: &Path) -> Vec<String> {
        let mut names = std::fs::read_dir(directory)
            .expect("the folder")
            .map(|entry| {
                entry
                    .expect("an entry")
                    .file_name()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect::<Vec<_>>();
        names.sort();
        names
    }

    #[test]
    fn a_copy_name_reads_back_what_it_was_written_from() {
        let name = CopyName {
            session: 1_796_500_000,
            written: 1_796_500_123_456,
        };

        assert_eq!(
            name.file_name(),
            "ledger-001796500000-001796500123456.sqlite3"
        );
        assert_eq!(CopyName::parse(&name.file_name()), Some(name));
        assert_eq!(name.saved_at(), 1_796_500_123);
    }

    #[test]
    fn only_a_name_this_module_writes_is_a_copy_name() {
        for other in [
            "ledger-1796500000-1796500123456.sqlite3",
            "ledger-001796500000-001796500123456.sqlite3-wal",
            "ledger-00179650000x-001796500123456.sqlite3",
            "ledger-001796500000.sqlite3",
            "fontnest.sqlite3",
            ".writing.sqlite3",
        ] {
            assert_eq!(CopyName::parse(other), None, "{other}");
        }
    }

    #[test]
    fn a_saved_copy_holds_what_the_ledger_held_and_is_one_file() {
        let temp = tempfile::tempdir().expect("a temporary directory");
        let repository = a_ledger(temp.path());
        repository
            .record_rebuilt(&[a_font("Inter")], &[])
            .expect("a font in the ledger");

        let copy = BackupSchedule::of_session(100)
            .save(temp.path())
            .expect("a saved copy");

        // Read back the way a rebuild reads it: from a copy of the copy.
        let read = tempfile::tempdir().expect("a second directory");
        std::fs::copy(&copy.path, read.path().join(LEDGER_FILE_NAME)).expect("a copy to read");
        let copied = ManagedInstallationRepository::in_app_data_dir(read.path());
        copied.initialize().expect("the copy is a sound ledger");
        let fonts = copied.all_installations().expect("the fonts");
        assert_eq!(fonts.len(), 1);
        assert_eq!(fonts[0].id, "local:Inter");

        // No write-ahead log beside it, and nothing left from writing it.
        assert_eq!(
            file_names(&temp.path().join(BACKUP_DIRECTORY)),
            vec![copy.name.file_name()]
        );
        assert_eq!(saved_copies(temp.path()), vec![copy]);
    }

    #[test]
    fn a_copy_carries_the_schema_version_it_was_taken_at() {
        let temp = tempfile::tempdir().expect("a temporary directory");
        a_ledger(temp.path());

        let copy = BackupSchedule::of_session(100)
            .save(temp.path())
            .expect("a saved copy");

        let version: i64 = rusqlite::Connection::open(&copy.path)
            .expect("the copy opens")
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .expect("a version");
        assert_eq!(version, SCHEMA_VERSION);
    }

    #[test]
    fn a_session_keeps_only_its_newest_copy() {
        let temp = tempfile::tempdir().expect("a temporary directory");
        a_ledger(temp.path());
        let schedule = BackupSchedule::of_session(100);

        schedule.save(temp.path()).expect("the first copy");
        schedule.save(temp.path()).expect("the second copy");
        let newest = schedule.save(temp.path()).expect("the third copy");

        assert_eq!(saved_copies(temp.path()), vec![newest]);
    }

    #[test]
    fn the_newest_copy_of_each_of_the_last_sessions_is_kept() {
        let temp = tempfile::tempdir().expect("a temporary directory");
        a_ledger(temp.path());
        let sessions = u64::try_from(SESSIONS_KEPT).expect("a small number") + 2;

        let mut newest_of_each = Vec::new();
        for session in 1..=sessions {
            let schedule = BackupSchedule::of_session(session);
            schedule.save(temp.path()).expect("an earlier copy");
            newest_of_each.push(schedule.save(temp.path()).expect("the newest copy"));
        }

        let expected = newest_of_each
            .into_iter()
            .rev()
            .take(SESSIONS_KEPT)
            .collect::<Vec<_>>();
        assert_eq!(saved_copies(temp.path()), expected);
    }

    #[test]
    fn a_ledger_that_is_damaged_is_not_saved_and_the_older_copy_stays() {
        let temp = tempfile::tempdir().expect("a temporary directory");
        a_ledger(temp.path());
        let good = BackupSchedule::of_session(100)
            .save(temp.path())
            .expect("a copy of the sound ledger");
        rusqlite::Connection::open(temp.path().join(LEDGER_FILE_NAME))
            .expect("the ledger opens")
            .execute_batch("DROP TABLE quarantined_fonts")
            .expect("the table goes");

        let refused = BackupSchedule::of_session(200).save(temp.path());

        assert!(
            matches!(refused, Err(BackupError::Ledger(LedgerError::Damaged(_)))),
            "{refused:?}"
        );
        assert_eq!(saved_copies(temp.path()), vec![good.clone()]);
        assert_eq!(
            file_names(&temp.path().join(BACKUP_DIRECTORY)),
            vec![good.name.file_name()],
            "nothing is left from the copy that was refused"
        );
    }

    #[test]
    fn a_write_that_was_cut_short_is_not_a_copy_and_does_not_block_the_next() {
        let temp = tempfile::tempdir().expect("a temporary directory");
        a_ledger(temp.path());
        let directory = temp.path().join(BACKUP_DIRECTORY);
        std::fs::create_dir(&directory).expect("the folder");
        std::fs::write(directory.join(WRITING_FILE_NAME), b"half a copy").expect("the leftover");

        assert_eq!(saved_copies(temp.path()), Vec::new());
        let copy = BackupSchedule::of_session(100)
            .save(temp.path())
            .expect("a saved copy");

        assert_eq!(file_names(&directory), vec![copy.name.file_name()]);
    }

    #[test]
    fn what_is_not_a_saved_copy_is_neither_listed_nor_removed() {
        let temp = tempfile::tempdir().expect("a temporary directory");
        a_ledger(temp.path());
        let directory = temp.path().join(BACKUP_DIRECTORY);
        std::fs::create_dir(&directory).expect("the folder");
        std::fs::write(directory.join("notes.txt"), b"mine").expect("somebody's file");
        std::fs::create_dir(directory.join("ledger-000000000001-000000000000001.sqlite3"))
            .expect("a folder with a copy's name");

        for session in 1..=10 {
            BackupSchedule::of_session(session)
                .save(temp.path())
                .expect("a saved copy");
        }

        assert_eq!(saved_copies(temp.path()).len(), SESSIONS_KEPT);
        assert!(directory.join("notes.txt").is_file());
        assert!(
            directory
                .join("ledger-000000000001-000000000000001.sqlite3")
                .is_dir()
        );
    }

    #[test]
    fn a_file_where_the_copies_are_kept_saves_nothing_and_lists_nothing() {
        let temp = tempfile::tempdir().expect("a temporary directory");
        a_ledger(temp.path());
        std::fs::write(temp.path().join(BACKUP_DIRECTORY), b"not a folder").expect("the file");

        let refused = BackupSchedule::of_session(100).save(temp.path());

        assert!(
            matches!(refused, Err(BackupError::NotAFolder)),
            "{refused:?}"
        );
        assert_eq!(saved_copies(temp.path()), Vec::new());
    }

    // A link would have a rebuild read, and a save write, wherever it leads.
    #[cfg(windows)]
    #[test]
    fn a_link_where_the_copies_are_kept_saves_nothing_and_lists_nothing() {
        let temp = tempfile::tempdir().expect("a temporary directory");
        a_ledger(temp.path());
        let elsewhere = temp.path().join("elsewhere");
        std::fs::create_dir(&elsewhere).expect("somewhere else");
        std::fs::write(
            elsewhere.join("ledger-000000000001-000000000000001.sqlite3"),
            b"planted",
        )
        .expect("a planted copy");
        crate::managed_faults::junction(&elsewhere, &temp.path().join(BACKUP_DIRECTORY));

        let refused = BackupSchedule::of_session(100).save(temp.path());

        assert!(
            matches!(refused, Err(BackupError::NotAFolder)),
            "{refused:?}"
        );
        assert_eq!(saved_copies(temp.path()), Vec::new());
        assert_eq!(file_names(&elsewhere).len(), 1, "nothing was written there");
    }
}
