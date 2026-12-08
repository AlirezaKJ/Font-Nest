use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, OpenFlags, OptionalExtension, TransactionBehavior, params};

use crate::font_identity::IdentityKey;
use crate::managed_operations::{JournalClaim, JournalClaims, OperationTurn};

/// File name of the managed-installation ledger inside the application data directory.
pub const LEDGER_FILE_NAME: &str = "fontnest.sqlite3";

/// Highest schema version this build understands. It must equal `MIGRATIONS.len()`.
pub const SCHEMA_VERSION: i64 = 5;

/// The journal state of an operation that may still be undone at the next launch.
const OPERATION_OPEN: &str = "open";

/// The journal state of an operation recovery gave up on. It is kept for diagnostics and is
/// never retried, so a path `FontNest` refuses to touch cannot make every launch slower.
const OPERATION_QUARANTINED: &str = "quarantined";

/// How many times a first-sighted identity is moved off a taken ID before the ledger gives up and
/// lets the session fall back to its derived ID. Reaching even the second attempt means two
/// 128-bit digests collided, so this is a backstop rather than a path anything takes.
const IDENTITY_COLLISION_ATTEMPTS: u32 = 4;

/// How long a statement waits for another connection to release the write lock before it
/// reports a busy database.
const BUSY_TIMEOUT: Duration = Duration::from_secs(5);

/// Numbered, forward-only migrations. Entry `n` upgrades a ledger from version `n - 1` to `n`,
/// runs exactly once, and is committed together with the new `user_version`, so an interrupted
/// upgrade leaves the ledger on its previous version instead of half migrated.
///
/// Migration 1 uses `IF NOT EXISTS` because ledgers written before migrations existed already
/// carry these objects at `user_version = 0`; it adopts them without touching their rows. Every
/// later migration must be written strictly, because it can only ever meet a ledger this build
/// created.
const MIGRATIONS: &[&str] = &[
    "
    CREATE TABLE IF NOT EXISTS managed_installations (
        id TEXT PRIMARY KEY NOT NULL,
        provider TEXT NOT NULL,
        family_id TEXT NOT NULL,
        artifact_id TEXT NOT NULL,
        family_name TEXT NOT NULL,
        display_name TEXT NOT NULL,
        source_commit TEXT NOT NULL,
        source_hash TEXT NOT NULL,
        installed_path TEXT NOT NULL,
        registry_value_name TEXT NOT NULL,
        license TEXT NOT NULL,
        license_path TEXT NOT NULL,
        installed_at INTEGER NOT NULL,
        UNIQUE(provider, artifact_id)
    );

    CREATE INDEX IF NOT EXISTS idx_managed_installations_provider_family
        ON managed_installations(provider, family_id);
",
    "
    CREATE TABLE managed_operations (
        id TEXT PRIMARY KEY NOT NULL,
        kind TEXT NOT NULL,
        provider TEXT NOT NULL,
        state TEXT NOT NULL,
        attempts INTEGER NOT NULL DEFAULT 0,
        started_at INTEGER NOT NULL,
        updated_at INTEGER NOT NULL
    );

    CREATE TABLE managed_operation_steps (
        operation_id TEXT NOT NULL REFERENCES managed_operations(id) ON DELETE CASCADE,
        ordinal INTEGER NOT NULL,
        artifact_id TEXT NOT NULL,
        display_name TEXT NOT NULL,
        installed_path TEXT NOT NULL,
        registry_value_name TEXT NOT NULL,
        PRIMARY KEY (operation_id, ordinal)
    );

    CREATE INDEX idx_managed_operations_state ON managed_operations(state);

    ALTER TABLE managed_installations ADD COLUMN operation_id TEXT NOT NULL DEFAULT '';
",
    "
    CREATE TABLE font_identities (
        id TEXT PRIMARY KEY NOT NULL,
        kind TEXT NOT NULL,
        identity_key TEXT NOT NULL,
        first_seen_at INTEGER NOT NULL,
        last_seen_at INTEGER NOT NULL,
        UNIQUE(kind, identity_key)
    );

    CREATE INDEX idx_font_identities_kind_seen ON font_identities(kind, last_seen_at);
",
    "
    ALTER TABLE managed_operation_steps ADD COLUMN quarantine_path TEXT NOT NULL DEFAULT '';
",
    "
    CREATE TABLE quarantined_fonts (
        id TEXT PRIMARY KEY NOT NULL,
        provider TEXT NOT NULL,
        family_id TEXT NOT NULL,
        artifact_id TEXT NOT NULL,
        family_name TEXT NOT NULL,
        display_name TEXT NOT NULL,
        source_hash TEXT NOT NULL,
        installed_path TEXT NOT NULL,
        registry_value_name TEXT NOT NULL,
        quarantine_path TEXT NOT NULL,
        license TEXT NOT NULL,
        license_path TEXT NOT NULL,
        removed_at INTEGER NOT NULL
    );

    CREATE INDEX idx_quarantined_fonts_removed_at ON quarantined_fonts(removed_at);
",
];

/// The tables this build reads and the columns it reads from each, as they stand at
/// [`SCHEMA_VERSION`]. A ledger stamped with that version and missing any of them is not the
/// ledger the stamp says it is, and [`ManagedInstallationRepository::initialize`] refuses it. A
/// migration that adds a table or a column adds it here too; a test compares this against a
/// ledger the migrations just built.
const EXPECTED_SHAPE: &[(&str, &[&str])] = &[
    (
        "managed_installations",
        &[
            "id",
            "provider",
            "family_id",
            "artifact_id",
            "family_name",
            "display_name",
            "source_commit",
            "source_hash",
            "installed_path",
            "registry_value_name",
            "license",
            "license_path",
            "installed_at",
            "operation_id",
        ],
    ),
    (
        "managed_operations",
        &[
            "id",
            "kind",
            "provider",
            "state",
            "attempts",
            "started_at",
            "updated_at",
        ],
    ),
    (
        "managed_operation_steps",
        &[
            "operation_id",
            "ordinal",
            "artifact_id",
            "display_name",
            "installed_path",
            "registry_value_name",
            "quarantine_path",
        ],
    ),
    (
        "font_identities",
        &[
            "id",
            "kind",
            "identity_key",
            "first_seen_at",
            "last_seen_at",
        ],
    ),
    (
        "quarantined_fonts",
        &[
            "id",
            "provider",
            "family_id",
            "artifact_id",
            "family_name",
            "display_name",
            "source_hash",
            "installed_path",
            "registry_value_name",
            "quarantine_path",
            "license",
            "license_path",
            "removed_at",
        ],
    ),
];

/// Why the ledger cannot be worked from. Every variant means the same thing to a session: managed
/// font state is read-only until a launch that finds the ledger sound.
#[derive(Debug, thiserror::Error)]
pub enum LedgerError {
    #[error("the managed-installation ledger's folder or files could not be prepared")]
    Storage(#[from] std::io::Error),
    #[error("the managed-installation ledger could not be opened, read or written")]
    Unavailable(#[source] rusqlite::Error),
    /// A newer `FontNest` wrote this ledger. `FontNest` never downgrades a ledger and never
    /// guesses at a schema it does not know: the file is left exactly as it was found and every
    /// managed operation stays disabled until a build that understands the schema runs again.
    #[error("the ledger is at schema version {found}, but this build supports {supported}")]
    SchemaTooNew { found: i64, supported: i64 },
    /// The file is there and opens, and what it holds is not an intact ledger: the database
    /// structure is broken, a row points at one that is gone, a table or column this build reads
    /// is missing, or a value is not the kind of value its column holds. Nothing in it is acted
    /// on, because a record that is partly wrong is not evidence of anything.
    #[error("the managed-installation ledger is damaged: {0}")]
    Damaged(String),
}

impl From<rusqlite::Error> for LedgerError {
    /// Sorts what `SQLite` reported into a ledger that could not be reached and a ledger that was
    /// reached and is not sound. Trying again can fix the first, and never the second.
    fn from(error: rusqlite::Error) -> Self {
        use rusqlite::ErrorCode;

        let damaged = match &error {
            rusqlite::Error::SqliteFailure(failure, _) => matches!(
                failure.code,
                ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase
            ),
            // A stored value that is not what its column holds: the row was not written by
            // anything that writes this ledger.
            rusqlite::Error::InvalidColumnType(..)
            | rusqlite::Error::FromSqlConversionFailure(..)
            | rusqlite::Error::IntegralValueOutOfRange(..) => true,
            // `rusqlite::Error` is non-exhaustive, and everything else it reports is trouble
            // reaching or using the file rather than trouble with what the file holds.
            _ => false,
        };
        if damaged {
            Self::Damaged(error.to_string())
        } else {
            Self::Unavailable(error)
        }
    }
}

#[derive(Debug, Clone)]
pub struct ManagedInstallationRecord {
    pub id: String,
    pub provider: String,
    pub family_id: String,
    pub artifact_id: String,
    pub family_name: String,
    pub display_name: String,
    pub source_commit: String,
    pub source_hash: String,
    pub installed_path: String,
    pub registry_value_name: String,
    pub license: String,
    pub license_path: String,
    /// The journal operation that placed this font, so a row can always be traced back to the
    /// run that produced it.
    pub operation_id: String,
}

/// Reads one installation row. Both queries select the same columns in the same order, and this
/// is the one place that knows what that order means.
fn read_installation(
    row: &rusqlite::Row<'_>,
) -> Result<ManagedInstallationRecord, rusqlite::Error> {
    Ok(ManagedInstallationRecord {
        id: row.get(0)?,
        provider: row.get(1)?,
        family_id: row.get(2)?,
        artifact_id: row.get(3)?,
        family_name: row.get(4)?,
        display_name: row.get(5)?,
        source_commit: row.get(6)?,
        source_hash: row.get(7)?,
        installed_path: row.get(8)?,
        registry_value_name: row.get(9)?,
        license: row.get(10)?,
        license_path: row.get(11)?,
        operation_id: row.get(12)?,
    })
}

/// A font an uninstall took out of service and set aside.
///
/// A removal moves the file into quarantine rather than deleting it, which is only half a promise
/// while nothing remembers what the file was. This is the other half: everything needed to put it
/// back where it was, under the name it was registered as, without asking the file to explain
/// itself. It is written in the same transaction that stops the ledger claiming the font, so the
/// two facts can never disagree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuarantinedFont {
    pub id: String,
    pub provider: String,
    pub family_id: String,
    pub artifact_id: String,
    pub family_name: String,
    pub display_name: String,
    pub source_hash: String,
    /// Where it was installed, and where a restore puts it back.
    pub installed_path: String,
    pub registry_value_name: String,
    pub quarantine_path: String,
    pub license: String,
    pub license_path: String,
    /// Seconds since the Unix epoch.
    pub removed_at: i64,
}

impl QuarantinedFont {
    /// Which copy this is, as a name the interface can hold.
    ///
    /// A font's own identifier does not say. It stays the same when a font is put back and removed
    /// again, and by then it names a different file: a request made about the first copy would
    /// reach the second. Each copy is kept somewhere no other ever was, so where it is kept is
    /// what tells them apart, digested because the interface is never given a path.
    #[must_use]
    pub fn copy_id(&self) -> String {
        use std::fmt::Write as _;

        use sha2::{Digest, Sha256};

        Sha256::digest(self.quarantine_path.as_bytes())
            .iter()
            .take(COPY_ID_BYTES)
            .fold(COPY_ID_PREFIX.to_owned(), |mut id, byte| {
                let _ = write!(id, "{byte:02x}");
                id
            })
    }
}

/// What every set-aside copy's identifier starts with.
const COPY_ID_PREFIX: &str = "copy:";

/// How much of the digest a copy's identifier carries. As much as a face or family identifier.
const COPY_ID_BYTES: usize = 16;

/// Whether a string has the shape of a set-aside copy's identifier.
#[must_use]
pub fn is_copy_id(value: &str) -> bool {
    value.strip_prefix(COPY_ID_PREFIX).is_some_and(|digest| {
        digest.len() == COPY_ID_BYTES * 2 && digest.bytes().all(|byte| byte.is_ascii_hexdigit())
    })
}

/// Whether a string has the shape of a managed installation's identifier: the source that put the
/// font here, then what that source calls it.
#[must_use]
pub fn is_installation_id(value: &str) -> bool {
    use crate::google_fonts::is_safe_id;

    value
        .split_once(':')
        .is_some_and(|(provider, artifact)| is_safe_id(provider) && is_safe_id(artifact))
}

/// Why the journal would not open an entry.
#[derive(Debug, thiserror::Error)]
pub enum BeginError {
    #[error("the font operation journal could not be written")]
    Storage(#[from] rusqlite::Error),
    /// Nothing was written. An operation that never finished still holds one of these fonts, and
    /// the next launch is going to act on it.
    #[error("an operation that never finished still holds one of these fonts")]
    Unfinished,
}

/// What an interrupted operation was in the middle of doing. Update and repair join these when
/// those operations land.
///
/// The kind is stored as text, so adding one needs no migration. A build that meets a kind it does
/// not know leaves that operation alone rather than undoing it by guesswork.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OperationKind {
    Install,
    Uninstall,
    /// Putting a font that was set aside back into service.
    Restore,
    /// Deleting a font that was set aside, for good.
    Discard,
}

impl OperationKind {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Install => "install",
            Self::Uninstall => "uninstall",
            Self::Restore => "restore",
            Self::Discard => "discard",
        }
    }

    fn parse(value: &str) -> Option<Self> {
        match value {
            "install" => Some(Self::Install),
            "uninstall" => Some(Self::Uninstall),
            "restore" => Some(Self::Restore),
            "discard" => Some(Self::Discard),
            _ => None,
        }
    }
}

/// One font an operation intends to move on this computer. Every field is resolved before the
/// filesystem or the registry is touched and written to the journal first, so an interrupted run
/// can be undone from the record alone rather than from a guess about how far it got.
///
/// An installation reads this as where a font is about to be put; an uninstall reads it as where a
/// font is about to be taken from, and where it is being kept in case that turns out to be wrong.
/// A restore reads it as where a set-aside font is going back to, and a discard as the set-aside
/// file it is about to delete.
#[derive(Debug, Clone)]
pub struct OperationStep {
    pub artifact_id: String,
    pub display_name: String,
    pub installed_path: String,
    pub registry_value_name: String,
    /// Where an uninstall is setting the font aside, or where a restore or a discard finds it.
    /// Empty for an installation, which has nothing to set aside.
    pub quarantine_path: String,
}

/// An operation the journal still holds open: whatever started it neither committed nor discarded
/// it, so the computer may be carrying files and registry values `FontNest` cannot prove it owns.
#[derive(Debug, Clone)]
pub struct InterruptedOperation {
    pub id: String,
    pub kind: OperationKind,
    pub provider: String,
    pub attempts: i64,
    pub steps: Vec<OperationStep>,
}

#[derive(Debug, Clone)]
pub struct ManagedInstallationRepository {
    path: PathBuf,
}

impl ManagedInstallationRepository {
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }

    /// The ledger that belongs to an application data directory.
    pub fn in_app_data_dir(app_data_dir: &Path) -> Self {
        Self::new(app_data_dir.join(LEDGER_FILE_NAME))
    }

    /// Brings the ledger up to [`SCHEMA_VERSION`], creating it when it does not exist yet, and
    /// verifies that what is there is an intact ledger.
    ///
    /// The file is checked before anything is migrated, so a damaged ledger is never built on,
    /// and its shape is checked afterwards, so a ledger stamped with a version it does not
    /// actually have is caught here rather than by whichever operation first reads the part that
    /// is missing.
    ///
    /// # Errors
    ///
    /// Returns [`LedgerError::SchemaTooNew`] when the file was written by a newer `FontNest`,
    /// [`LedgerError::Damaged`] when it is not an intact ledger, and the underlying I/O or
    /// `SQLite` error when it cannot be opened or migrated. In every failure case the caller must
    /// treat managed font state as read-only.
    pub fn initialize(&self) -> Result<(), LedgerError> {
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent)?;
        }

        let mut connection = self.open()?;
        let version = schema_version(&connection)?;
        if version > SCHEMA_VERSION {
            return Err(LedgerError::SchemaTooNew {
                found: version,
                supported: SCHEMA_VERSION,
            });
        }
        verify_structure(&connection)?;

        for (target, migration) in (1_i64..).zip(MIGRATIONS.iter()) {
            if target <= version {
                continue;
            }
            let transaction = connection.transaction()?;
            transaction.execute_batch(migration)?;
            transaction.pragma_update(None, "user_version", target)?;
            transaction.commit()?;
        }

        verify_shape(&connection)
    }

    /// Writes a whole copy of the ledger to `destination`, which must not exist yet, checks it,
    /// and has the disk hold it before returning.
    ///
    /// `SQLite` builds the copy from one consistent read of the ledger (`VACUUM INTO`), so it is
    /// never half of a change, and it is one file with no write-ahead log beside it. The copy is
    /// then checked the way a ledger is checked at startup ([`Self::verify_copy`]) and flushed, so
    /// a caller that goes on to give the file a name others read is naming a copy that is whole.
    ///
    /// # Errors
    ///
    /// Returns the [`LedgerError`] when the ledger cannot be read, the copy cannot be written, or
    /// the copy does not pass. Whatever was written is still at `destination`; it is the caller's
    /// to remove.
    pub fn write_copy(&self, destination: &Path) -> Result<(), LedgerError> {
        let target = destination.to_str().ok_or_else(|| {
            LedgerError::Storage(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "the path of the copy is not valid Unicode",
            ))
        })?;
        self.open()?.execute("VACUUM INTO ?1", params![target])?;
        Self::verify_copy(destination)?;
        std::fs::OpenOptions::new()
            .write(true)
            .open(destination)?
            .sync_all()?;
        Ok(())
    }

    /// Checks that the file at `path` is an intact ledger at exactly this build's schema, without
    /// changing it: the file is opened read-only and nothing is migrated.
    ///
    /// This is the check a copy has to pass at the moment it is made. A copy that is read back
    /// later goes through [`Self::initialize`] instead, in a copy of its own, because by then it
    /// may be at an older schema.
    ///
    /// # Errors
    ///
    /// Returns [`LedgerError::SchemaTooNew`] or [`LedgerError::Damaged`] when the file is not that,
    /// and the `SQLite` error when it cannot be read.
    pub fn verify_copy(path: &Path) -> Result<(), LedgerError> {
        let connection = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        let version = schema_version(&connection)?;
        if version > SCHEMA_VERSION {
            return Err(LedgerError::SchemaTooNew {
                found: version,
                supported: SCHEMA_VERSION,
            });
        }
        if version < SCHEMA_VERSION {
            return Err(LedgerError::Damaged(format!(
                "the copy is at schema version {version}, not {SCHEMA_VERSION}"
            )));
        }
        verify_structure(&connection)?;
        verify_shape(&connection)
    }

    /// Fills a ledger that was only just made with what a rebuild could prove: the fonts that are
    /// installed, and the ones still set aside. One transaction, so a rebuilt ledger holds all of
    /// it or is not a rebuilt ledger.
    ///
    /// Nothing is written to the journal. A rebuilt ledger starts with none: an entry carried over
    /// from an earlier record would have the next launch undo work on a computer that has moved
    /// on since.
    ///
    /// # Errors
    ///
    /// Returns the `SQLite` error when the ledger cannot be written, which includes two fonts
    /// that claim one identifier.
    pub fn record_rebuilt(
        &self,
        installed: &[ManagedInstallationRecord],
        set_aside: &[QuarantinedFont],
    ) -> Result<(), rusqlite::Error> {
        let mut connection = self.open()?;
        let transaction = connection.transaction()?;
        insert_records(&transaction, installed)?;
        insert_set_aside(&transaction, set_aside)?;
        transaction.commit()
    }

    pub fn installed_artifact_ids(
        &self,
        provider: &str,
        family_id: &str,
    ) -> Result<Vec<String>, rusqlite::Error> {
        let connection = self.open()?;
        let mut statement = connection.prepare(
            "SELECT artifact_id
             FROM managed_installations
             WHERE provider = ?1 AND family_id = ?2
             ORDER BY artifact_id",
        )?;
        let rows = statement.query_map(params![provider, family_id], |row| row.get(0))?;
        rows.collect()
    }

    /// Every set of bytes this provider has installed, by content digest.
    ///
    /// An import asks this before it copies anything, so a font already on the computer is
    /// reported as already installed rather than installed a second time under a second name.
    ///
    /// # Errors
    ///
    /// Returns the `SQLite` error when the ledger cannot be read.
    pub fn installed_source_hashes(
        &self,
        provider: &str,
    ) -> Result<HashSet<String>, rusqlite::Error> {
        let connection = self.open()?;
        let mut statement = connection
            .prepare("SELECT source_hash FROM managed_installations WHERE provider = ?1")?;
        let rows = statement.query_map(params![provider], |row| row.get::<_, String>(0))?;
        rows.collect()
    }

    pub fn installed_family_ids(&self, provider: &str) -> Result<HashSet<String>, rusqlite::Error> {
        let connection = self.open()?;
        let mut statement = connection.prepare(
            "SELECT DISTINCT family_id
             FROM managed_installations
             WHERE provider = ?1",
        )?;
        let rows = statement.query_map(params![provider], |row| row.get(0))?;
        rows.collect()
    }

    /// Every installation a provider recorded for one family, oldest row order first.
    ///
    /// These rows are claims rather than proof. Uninstall reads them to know which artifacts to
    /// ask about and then verifies each one against the computer before anything is removed.
    ///
    /// # Errors
    ///
    /// Returns the `SQLite` error when the ledger cannot be read.
    pub fn installations(
        &self,
        provider: &str,
        family_id: &str,
    ) -> Result<Vec<ManagedInstallationRecord>, rusqlite::Error> {
        let connection = self.open()?;
        let mut statement = connection.prepare(
            "SELECT id, provider, family_id, artifact_id, family_name, display_name,
                    source_commit, source_hash, installed_path, registry_value_name,
                    license, license_path, operation_id
             FROM managed_installations
             WHERE provider = ?1 AND family_id = ?2
             ORDER BY artifact_id",
        )?;
        let rows = statement.query_map(params![provider, family_id], read_installation)?;
        rows.collect()
    }

    /// Every font `FontNest` currently has installed, whatever put it there.
    ///
    /// # Errors
    ///
    /// Returns the `SQLite` error when the ledger cannot be read.
    pub fn all_installations(&self) -> Result<Vec<ManagedInstallationRecord>, rusqlite::Error> {
        let connection = self.open()?;
        let mut statement = connection.prepare(
            "SELECT id, provider, family_id, artifact_id, family_name, display_name,
                    source_commit, source_hash, installed_path, registry_value_name,
                    license, license_path, operation_id
             FROM managed_installations
             ORDER BY family_name, display_name",
        )?;
        let rows = statement.query_map([], read_installation)?;
        rows.collect()
    }

    /// Every font a removal set aside and has not yet been asked to put back.
    ///
    /// # Errors
    ///
    /// Returns the `SQLite` error when the ledger cannot be read.
    pub fn quarantined_fonts(&self) -> Result<Vec<QuarantinedFont>, rusqlite::Error> {
        let connection = self.open()?;
        let mut statement = connection.prepare(
            "SELECT id, provider, family_id, artifact_id, family_name, display_name, source_hash,
                    installed_path, registry_value_name, quarantine_path, license, license_path,
                    removed_at
             FROM quarantined_fonts
             ORDER BY removed_at DESC",
        )?;
        let rows = statement.query_map([], |row| {
            Ok(QuarantinedFont {
                id: row.get(0)?,
                provider: row.get(1)?,
                family_id: row.get(2)?,
                artifact_id: row.get(3)?,
                family_name: row.get(4)?,
                display_name: row.get(5)?,
                source_hash: row.get(6)?,
                installed_path: row.get(7)?,
                registry_value_name: row.get(8)?,
                quarantine_path: row.get(9)?,
                license: row.get(10)?,
                license_path: row.get(11)?,
                removed_at: row.get(12)?,
            })
        })?;
        rows.collect()
    }

    /// One quarantined font, by the installation identifier it had.
    ///
    /// # Errors
    ///
    /// Returns the `SQLite` error when the ledger cannot be read.
    pub fn quarantined_font(&self, id: &str) -> Result<Option<QuarantinedFont>, rusqlite::Error> {
        Ok(self
            .quarantined_fonts()?
            .into_iter()
            .find(|font| font.id == id))
    }

    /// Forgets a font that was set aside, after its file has been deleted, and closes the discard's
    /// journal entry in the same transaction.
    ///
    /// # Errors
    ///
    /// Returns the `SQLite` error when the ledger cannot be written. The journal entry stays open,
    /// so the next launch sees the file is gone and forgets the record then.
    pub fn commit_discard(
        &self,
        operation_id: &str,
        quarantined_id: &str,
    ) -> Result<(), rusqlite::Error> {
        let mut connection = self.open()?;
        let transaction = connection.transaction()?;
        transaction.execute(
            "DELETE FROM quarantined_fonts WHERE id = ?1",
            params![quarantined_id],
        )?;
        transaction.execute(
            "DELETE FROM managed_operations WHERE id = ?1",
            params![operation_id],
        )?;
        transaction.commit()
    }

    /// Forgets whichever set-aside font was kept at this path. Recovery uses it to finish a discard
    /// that deleted the file and died before it could say so.
    ///
    /// # Errors
    ///
    /// Returns the `SQLite` error when the ledger cannot be written.
    pub fn forget_quarantined_at(&self, quarantine_path: &str) -> Result<(), rusqlite::Error> {
        self.open()?
            .execute(
                "DELETE FROM quarantined_fonts WHERE quarantine_path = ?1",
                params![quarantine_path],
            )
            .map(|_| ())
    }

    /// Puts a quarantined font back into the ledger as an installation and closes the restore's
    /// journal entry, all in one transaction.
    ///
    /// The row moves rather than being copied: a font cannot be both set aside and installed, and
    /// a restore that recorded one without clearing the other would offer it back forever.
    ///
    /// # Errors
    ///
    /// Returns the `SQLite` error when the ledger cannot be written. The journal entry stays open,
    /// so the next launch sets the font aside again, which is what the ledger still says.
    pub fn commit_restore(
        &self,
        operation_id: &str,
        record: &ManagedInstallationRecord,
    ) -> Result<(), rusqlite::Error> {
        let mut connection = self.open()?;
        let transaction = connection.transaction()?;
        insert_records(&transaction, std::slice::from_ref(record))?;
        transaction.execute(
            "DELETE FROM quarantined_fonts WHERE id = ?1",
            params![record.id],
        )?;
        transaction.execute(
            "DELETE FROM managed_operations WHERE id = ?1",
            params![operation_id],
        )?;
        transaction.commit()
    }

    /// Forgets the installations an uninstall took back and closes its journal entry in the same
    /// transaction.
    ///
    /// The two belong together for the same reason they do on the way in: while the entry is open
    /// the ledger still claims the font, and recovery can put it back. Once the rows are gone the
    /// claim is gone, so both facts have to change at the same moment or neither does.
    ///
    /// # Errors
    ///
    /// Returns the `SQLite` error when the ledger cannot be written. The journal entry stays open,
    /// so the next launch restores what the uninstall had already taken away.
    pub fn commit_uninstall(
        &self,
        id: &str,
        installation_ids: &[String],
        quarantined: &[QuarantinedFont],
    ) -> Result<(), rusqlite::Error> {
        let mut connection = self.open()?;
        let transaction = connection.transaction()?;
        {
            let mut statement =
                transaction.prepare("DELETE FROM managed_installations WHERE id = ?1")?;
            for installation_id in installation_ids {
                statement.execute(params![installation_id])?;
            }
        }
        // The font stops being claimed and starts being recoverable at the same moment. A
        // quarantined file nothing remembers is a file nobody can put back.
        insert_set_aside(&transaction, quarantined)?;
        transaction.execute("DELETE FROM managed_operations WHERE id = ?1", params![id])?;
        transaction.commit()
    }

    /// Writes down everything an operation is about to do, before it does any of it.
    ///
    /// The rows this commits are the only reason an interrupted run can be cleaned up: the paths
    /// and registry values are resolved up front rather than discovered as the work proceeds, so
    /// recovery never has to guess where a half-finished install left its files.
    ///
    /// The turn is what lets a caller in: whatever the steps were decided from is still true, because
    /// no other operation can have changed it since. What the turn cannot rule out is an operation
    /// that failed earlier and is still open, so the entry is refused while one of those holds
    /// anything it names. The check and the entry are one transaction.
    ///
    /// # Errors
    ///
    /// Returns [`BeginError::Unfinished`] when an open operation holds one of these fonts, and
    /// [`BeginError::Storage`] when the journal cannot be written. The caller must abandon the
    /// operation rather than proceed, because nothing would be able to undo it.
    pub fn begin_operation(
        &self,
        _turn: &OperationTurn,
        id: &str,
        kind: OperationKind,
        provider: &str,
        steps: &[OperationStep],
    ) -> Result<(), BeginError> {
        let mut connection = self.open()?;
        let transaction = connection.transaction()?;
        let claims = open_claims(&transaction)?;
        if steps.iter().any(|step| claims.hold_step(kind, step)) {
            return Err(BeginError::Unfinished);
        }
        let now = unix_seconds();

        transaction.execute(
            "INSERT INTO managed_operations (
                id, kind, provider, state, attempts, started_at, updated_at
             ) VALUES (?1, ?2, ?3, ?4, 0, ?5, ?5)",
            params![id, kind.as_str(), provider, OPERATION_OPEN, now],
        )?;
        {
            let mut statement = transaction.prepare(
                "INSERT INTO managed_operation_steps (
                    operation_id, ordinal, artifact_id, display_name,
                    installed_path, registry_value_name, quarantine_path
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            )?;
            for (ordinal, step) in (0_i64..).zip(steps) {
                statement.execute(params![
                    id,
                    ordinal,
                    step.artifact_id,
                    step.display_name,
                    step.installed_path,
                    step.registry_value_name,
                    step.quarantine_path,
                ])?;
            }
        }

        transaction.commit()?;
        Ok(())
    }

    /// What the operations still open in the journal hold, for a caller that would rather leave
    /// those fonts out than have the whole entry refused.
    ///
    /// Asked for with the turn held, so the answer stays true until the caller opens its entry.
    ///
    /// # Errors
    ///
    /// Returns the `SQLite` error when the journal cannot be read.
    pub fn unfinished_claims(
        &self,
        _turn: &OperationTurn,
    ) -> Result<JournalClaims, rusqlite::Error> {
        open_claims(&self.open()?)
    }

    /// Records what an operation installed and closes its journal entry in the same transaction.
    ///
    /// The two must not be separable. `FontNest` may only claim ownership of a font it can prove
    /// it placed, so the ledger rows and the disappearance of the intent record either both
    /// survive a crash or neither does.
    ///
    /// # Errors
    ///
    /// Returns the `SQLite` error when the ledger cannot be written. The journal entry stays open,
    /// so the next launch undoes the installation instead of leaving fonts nothing owns.
    pub fn commit_operation(
        &self,
        id: &str,
        records: &[ManagedInstallationRecord],
    ) -> Result<(), rusqlite::Error> {
        let mut connection = self.open()?;
        let transaction = connection.transaction()?;
        insert_records(&transaction, records)?;
        transaction.execute("DELETE FROM managed_operations WHERE id = ?1", params![id])?;
        transaction.commit()
    }

    /// Drops an operation that was undone while the process was still alive, so the next launch
    /// does not try to undo it again.
    ///
    /// # Errors
    ///
    /// Returns the `SQLite` error when the journal entry cannot be removed.
    pub fn discard_operation(&self, id: &str) -> Result<(), rusqlite::Error> {
        self.open()?
            .execute("DELETE FROM managed_operations WHERE id = ?1", params![id])
            .map(|_| ())
    }

    /// Every operation still held open, oldest first, with the steps needed to undo it.
    ///
    /// # Errors
    ///
    /// Returns the `SQLite` error when the journal cannot be read.
    pub fn interrupted_operations(&self) -> Result<Vec<InterruptedOperation>, rusqlite::Error> {
        let connection = self.open()?;
        let mut operations = Vec::new();
        {
            let mut statement = connection.prepare(
                "SELECT id, kind, provider, attempts
                 FROM managed_operations
                 WHERE state = ?1
                 ORDER BY started_at, id",
            )?;
            let rows = statement.query_map(params![OPERATION_OPEN], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, i64>(3)?,
                ))
            })?;
            for row in rows {
                let (id, kind, provider, attempts) = row?;
                // A kind this build does not understand is left alone rather than undone by
                // guesswork; it is counted as unrecovered so it stays visible.
                let Some(kind) = OperationKind::parse(&kind) else {
                    log::error!("The font operation journal holds an unknown operation: {kind}");
                    continue;
                };
                operations.push(InterruptedOperation {
                    id,
                    kind,
                    provider,
                    attempts,
                    steps: Vec::new(),
                });
            }
        }

        let mut statement = connection.prepare(
            "SELECT artifact_id, display_name, installed_path, registry_value_name, quarantine_path
             FROM managed_operation_steps
             WHERE operation_id = ?1
             ORDER BY ordinal",
        )?;
        for operation in &mut operations {
            let rows = statement.query_map(params![operation.id], |row| {
                Ok(OperationStep {
                    artifact_id: row.get(0)?,
                    display_name: row.get(1)?,
                    installed_path: row.get(2)?,
                    registry_value_name: row.get(3)?,
                    quarantine_path: row.get(4)?,
                })
            })?;
            operation.steps = rows.collect::<Result<Vec<_>, _>>()?;
        }

        Ok(operations)
    }

    /// Counts one failed recovery pass and reports how many have now failed.
    ///
    /// # Errors
    ///
    /// Returns the `SQLite` error when the attempt cannot be recorded.
    pub fn record_failed_recovery(&self, id: &str) -> Result<i64, rusqlite::Error> {
        let connection = self.open()?;
        connection.execute(
            "UPDATE managed_operations
             SET attempts = attempts + 1, updated_at = ?2
             WHERE id = ?1",
            params![id, unix_seconds()],
        )?;
        connection.query_row(
            "SELECT attempts FROM managed_operations WHERE id = ?1",
            params![id],
            |row| row.get(0),
        )
    }

    /// Stops retrying an operation recovery cannot finish, keeping the record for diagnostics.
    ///
    /// # Errors
    ///
    /// Returns the `SQLite` error when the operation cannot be marked.
    pub fn quarantine_operation(&self, id: &str) -> Result<(), rusqlite::Error> {
        self.open()?
            .execute(
                "UPDATE managed_operations SET state = ?2, updated_at = ?3 WHERE id = ?1",
                params![id, OPERATION_QUARANTINED, unix_seconds()],
            )
            .map(|_| ())
    }

    /// How many operations recovery has given up on.
    ///
    /// # Errors
    ///
    /// Returns the `SQLite` error when the journal cannot be read.
    pub fn quarantined_operation_count(&self) -> Result<i64, rusqlite::Error> {
        self.open()?.query_row(
            "SELECT COUNT(*) FROM managed_operations WHERE state = ?1",
            params![OPERATION_QUARANTINED],
            |row| row.get(0),
        )
    }

    /// Whether the ledger already proves `FontNest` owns the font at this path.
    ///
    /// Recovery asks before it deletes anything: a committed installation is never collateral
    /// damage of an unrelated journal entry.
    ///
    /// # Errors
    ///
    /// Returns the `SQLite` error when the ledger cannot be read. The caller must treat that as
    /// "possibly owned" and leave the file alone.
    pub fn is_recorded_installation(&self, installed_path: &str) -> Result<bool, rusqlite::Error> {
        // Compared the way the ownership proof compares paths rather than as plain strings.
        // Windows writes the same path two ways, and this answer decides whether recovery leaves
        // a font alone or takes it away: a row that failed to match because of a prefix would
        // delete a font somebody owns.
        let connection = self.open()?;
        let mut statement =
            connection.prepare("SELECT installed_path FROM managed_installations")?;
        let mut rows = statement.query([])?;
        while let Some(row) = rows.next()? {
            let recorded: String = row.get(0)?;
            if crate::managed_ownership::names_the_same_path(&recorded, installed_path) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Gives every scanned family and face the ID the ledger already knows it by, and records the
    /// ones it is seeing for the first time.
    ///
    /// A first sighting is stored under the ID its identity key derives, so the ledger and a
    /// session that cannot reach the ledger agree. What the ledger adds is durability: once a row
    /// exists, that ID stays with the identity key even if the derivation later changes, which is
    /// what a rename or an explicit family merge will need.
    ///
    /// A derived ID that is already taken by a different key is a real digest collision. It is
    /// logged and the newcomer is moved onto a disambiguated ID rather than allowed to shadow the
    /// row that got there first.
    ///
    /// # Errors
    ///
    /// Returns the `SQLite` error when the ledger cannot be read or written. The caller falls back
    /// to derived IDs for the session, which are the same IDs in every case except a rename the
    /// ledger had already recorded.
    pub fn resolve_font_identities(
        &self,
        keys: &[IdentityKey],
    ) -> Result<HashMap<String, String>, rusqlite::Error> {
        let mut resolved = HashMap::with_capacity(keys.len());
        if keys.is_empty() {
            return Ok(resolved);
        }

        let mut connection = self.open()?;
        let transaction = connection.transaction()?;
        let now = unix_seconds();
        {
            let mut lookup = transaction
                .prepare("SELECT id FROM font_identities WHERE kind = ?1 AND identity_key = ?2")?;
            let mut touch = transaction
                .prepare("UPDATE font_identities SET last_seen_at = ?2 WHERE id = ?1")?;
            let mut claim = transaction.prepare(
                "INSERT INTO font_identities (id, kind, identity_key, first_seen_at, last_seen_at)
                 VALUES (?1, ?2, ?3, ?4, ?4)
                 ON CONFLICT(id) DO NOTHING",
            )?;

            for key in keys {
                if resolved.contains_key(key.key()) {
                    continue;
                }
                let kind = key.kind().as_str();
                let existing: Option<String> = lookup
                    .query_row(params![kind, key.key()], |row| row.get(0))
                    .optional()?;
                if let Some(id) = existing {
                    touch.execute(params![id, now])?;
                    resolved.insert(key.key().to_owned(), id);
                    continue;
                }

                let mut candidate = key.clone();
                for attempt in 1..=IDENTITY_COLLISION_ATTEMPTS {
                    let inserted =
                        claim.execute(params![candidate.derived_id(), kind, key.key(), now])?;
                    if inserted == 1 {
                        resolved.insert(key.key().to_owned(), candidate.into_derived_id());
                        break;
                    }
                    log::error!(
                        "Two different {kind} identities derive the ID {}. The newer one is being moved off it.",
                        candidate.derived_id()
                    );
                    candidate = key.disambiguated(attempt);
                }
            }
        }
        transaction.commit()?;

        Ok(resolved)
    }

    /// Opens a connection with the pragmas every ledger connection needs. They are set outside a
    /// transaction on purpose: `SQLite` ignores a `foreign_keys` change inside one, and the
    /// journal mode is a property of the file rather than of a statement. `synchronous = FULL`
    /// costs an fsync per commit and buys the thing the journal exists for: an intent record that
    /// is really on the disk before the filesystem and the registry are touched.
    ///
    /// Every transaction on the ledger writes, so every one takes the write lock at `BEGIN`
    /// (`IMMEDIATE`). `SQLite`'s default asks for it at the first write instead, and a
    /// transaction that has already read is refused outright when another connection holds the
    /// lock: the busy timeout waits for a lock, but never for a read to become a write, because
    /// the other writer may have changed what was read. Asking at `BEGIN` puts the wait where
    /// the timeout covers it. A scan's identity lookup reads before it writes, and used to fail
    /// whenever an install's commit or a second scan had the ledger when it reached its first
    /// write.
    fn open(&self) -> Result<Connection, rusqlite::Error> {
        let mut connection = Connection::open(&self.path)?;
        connection.set_transaction_behavior(TransactionBehavior::Immediate);
        connection.busy_timeout(BUSY_TIMEOUT)?;
        connection.execute_batch(
            "
            PRAGMA foreign_keys = ON;
            PRAGMA journal_mode = WAL;
            PRAGMA synchronous = FULL;
            ",
        )?;
        Ok(connection)
    }
}

/// What every open journal entry holds. An entry recovery has given up on is not open: nothing is
/// going to act on it again, so it holds nothing, and a font it names can be managed once more.
fn open_claims(connection: &Connection) -> Result<JournalClaims, rusqlite::Error> {
    let mut statement = connection.prepare(
        "SELECT operations.kind, steps.installed_path, steps.registry_value_name,
                steps.quarantine_path
         FROM managed_operations AS operations
         JOIN managed_operation_steps AS steps ON steps.operation_id = operations.id
         WHERE operations.state = ?1",
    )?;
    let rows = statement.query_map(params![OPERATION_OPEN], |row| {
        Ok(JournalClaim {
            kind: OperationKind::parse(&row.get::<_, String>(0)?),
            installed_path: row.get(1)?,
            registry_value_name: row.get(2)?,
            quarantine_path: row.get(3)?,
        })
    })?;
    Ok(JournalClaims::new(rows.collect::<Result<_, _>>()?))
}

fn insert_records(
    transaction: &rusqlite::Transaction<'_>,
    records: &[ManagedInstallationRecord],
) -> Result<(), rusqlite::Error> {
    if records.is_empty() {
        return Ok(());
    }

    let installed_at = unix_seconds();
    let mut statement = transaction.prepare(
        "INSERT INTO managed_installations (
            id, provider, family_id, artifact_id, family_name, display_name,
            source_commit, source_hash, installed_path, registry_value_name,
            license, license_path, installed_at, operation_id
         ) VALUES (
            ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14
         )",
    )?;
    for record in records {
        statement.execute(params![
            record.id,
            record.provider,
            record.family_id,
            record.artifact_id,
            record.family_name,
            record.display_name,
            record.source_commit,
            record.source_hash,
            record.installed_path,
            record.registry_value_name,
            record.license,
            record.license_path,
            installed_at,
            record.operation_id,
        ])?;
    }

    Ok(())
}

/// Lists fonts as set aside. A font that is set aside again replaces the row it had: the ledger
/// remembers one copy per font.
fn insert_set_aside(
    transaction: &rusqlite::Transaction<'_>,
    fonts: &[QuarantinedFont],
) -> Result<(), rusqlite::Error> {
    if fonts.is_empty() {
        return Ok(());
    }

    let mut statement = transaction.prepare(
        "INSERT OR REPLACE INTO quarantined_fonts (
            id, provider, family_id, artifact_id, family_name, display_name, source_hash,
            installed_path, registry_value_name, quarantine_path, license, license_path,
            removed_at
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
    )?;
    for font in fonts {
        statement.execute(params![
            font.id,
            font.provider,
            font.family_id,
            font.artifact_id,
            font.family_name,
            font.display_name,
            font.source_hash,
            font.installed_path,
            font.registry_value_name,
            font.quarantine_path,
            font.license,
            font.license_path,
            font.removed_at,
        ])?;
    }

    Ok(())
}

fn unix_seconds() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
        .try_into()
        .unwrap_or(i64::MAX)
}

fn schema_version(connection: &Connection) -> Result<i64, rusqlite::Error> {
    connection.pragma_query_value(None, "user_version", |row| row.get(0))
}

/// Asks `SQLite` whether the file is a sound database, and whether every row that points at
/// another still has one to point at.
///
/// Both only read. The first walks every page and index, which is what notices a file that was
/// cut short or written over; the ledger is small enough for that to cost nothing worth saving.
/// The second matters because the journal's steps hang off their operation: a step with no
/// operation is one no launch would ever read, and a record that can hold those is not one to
/// decide removals from.
fn verify_structure(connection: &Connection) -> Result<(), LedgerError> {
    let findings = connection
        .prepare("PRAGMA integrity_check")?
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    if findings.iter().any(|finding| finding != "ok") {
        return Err(LedgerError::Damaged(
            findings.into_iter().next().unwrap_or_default(),
        ));
    }

    let orphaned = connection
        .prepare("PRAGMA foreign_key_check")?
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    if let Some(table) = orphaned.first() {
        return Err(LedgerError::Damaged(format!(
            "{count} row(s) in {table} point at a row that is gone",
            count = orphaned.len()
        )));
    }
    Ok(())
}

/// Confirms the ledger holds every table and column this build reads. See [`EXPECTED_SHAPE`].
fn verify_shape(connection: &Connection) -> Result<(), LedgerError> {
    let mut statement = connection.prepare("SELECT name FROM pragma_table_info(?1)")?;
    for (table, expected) in EXPECTED_SHAPE {
        let columns = statement
            .query_map(params![table], |row| row.get::<_, String>(0))?
            .collect::<Result<HashSet<_>, _>>()?;
        if columns.is_empty() {
            return Err(LedgerError::Damaged(format!(
                "the {table} table is missing"
            )));
        }
        if let Some(missing) = expected.iter().find(|column| !columns.contains(**column)) {
            return Err(LedgerError::Damaged(format!(
                "the {table} table has no {missing} column"
            )));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{
        BeginError, EXPECTED_SHAPE, InterruptedOperation, LEDGER_FILE_NAME, LedgerError,
        MIGRATIONS, ManagedInstallationRecord, ManagedInstallationRepository, OperationKind,
        OperationStep, QuarantinedFont, SCHEMA_VERSION, is_copy_id, is_installation_id,
        schema_version,
    };
    use crate::font_identity::{FileIdentity, face_identity_key, family_identity_key};
    use crate::managed_operations::OperationTurn;
    use rusqlite::{Connection, TransactionBehavior};
    use std::collections::{BTreeMap, BTreeSet};
    use std::path::Path;
    use std::time::Duration;

    const OPERATION: &str = "google-fonts:gf:inter:1723996800000000000:4242";

    fn sample_record() -> ManagedInstallationRecord {
        ManagedInstallationRecord {
            id: "google-fonts:gf:inter:regular".to_owned(),
            provider: "google-fonts".to_owned(),
            family_id: "gf:inter".to_owned(),
            artifact_id: "gf:inter:regular".to_owned(),
            family_name: "Inter".to_owned(),
            display_name: "Inter Regular".to_owned(),
            source_commit: "0123456789abcdef0123456789abcdef01234567".to_owned(),
            source_hash: "30d74d258442c7c65512eafab474568dd706c430".to_owned(),
            installed_path:
                "C:\\Users\\Akari\\AppData\\Local\\Microsoft\\Windows\\Fonts\\FontNest-Inter.ttf"
                    .to_owned(),
            registry_value_name: "Inter Regular (TrueType)".to_owned(),
            license: "OFL-1.1".to_owned(),
            license_path: "C:\\FontNest\\licenses\\inter-OFL.txt".to_owned(),
            operation_id: OPERATION.to_owned(),
        }
    }

    fn sample_step() -> OperationStep {
        let record = sample_record();
        OperationStep {
            artifact_id: record.artifact_id,
            display_name: record.display_name,
            installed_path: record.installed_path,
            registry_value_name: record.registry_value_name,
            quarantine_path: String::new(),
        }
    }

    fn begin(repository: &ManagedInstallationRepository) {
        repository
            .begin_operation(
                &OperationTurn::for_test(),
                OPERATION,
                OperationKind::Install,
                "google-fonts",
                &[sample_step()],
            )
            .expect("the journal write");
    }

    /// The whole install path in one call: journal the intent, then commit the ledger rows.
    fn install(repository: &ManagedInstallationRepository) {
        begin(repository);
        repository
            .commit_operation(OPERATION, &[sample_record()])
            .expect("the ledger write");
    }

    fn ready_repository(directory: &Path) -> ManagedInstallationRepository {
        let repository = ManagedInstallationRepository::in_app_data_dir(directory);
        repository.initialize().expect("the first migration");
        repository
    }

    fn recorded_version(path: &Path) -> i64 {
        let connection = Connection::open(path).expect("the ledger opens");
        schema_version(&connection).expect("a schema version")
    }

    fn only(operations: &[InterruptedOperation]) -> &InterruptedOperation {
        assert_eq!(operations.len(), 1, "exactly one open operation");
        &operations[0]
    }

    // An operation that failed earlier is still open, and the next launch is going to act on what
    // it names. Nothing new may start on any of it before then.
    #[test]
    fn the_journal_refuses_a_font_an_open_operation_still_holds() {
        let temp = tempfile::tempdir().expect("a temporary directory");
        let repository = ready_repository(temp.path());
        begin(&repository);

        let refused = repository.begin_operation(
            &OperationTurn::for_test(),
            "uninstall:gf:inter:2:4242",
            OperationKind::Uninstall,
            "google-fonts",
            &[sample_step()],
        );

        assert!(matches!(refused, Err(BeginError::Unfinished)));
        let open = repository.interrupted_operations().expect("the journal");
        assert_eq!(only(&open).id, OPERATION, "nothing was written for it");
    }

    #[test]
    fn one_held_font_refuses_the_whole_entry() {
        let temp = tempfile::tempdir().expect("a temporary directory");
        let repository = ready_repository(temp.path());
        begin(&repository);
        let free = OperationStep {
            installed_path: "C:\\Fonts\\FontNest-bbbbbbbbbbbb-Other.ttf".to_owned(),
            registry_value_name: "Other Regular (TrueType)".to_owned(),
            ..sample_step()
        };

        let refused = repository.begin_operation(
            &OperationTurn::for_test(),
            "install:2",
            OperationKind::Install,
            "local",
            &[free, sample_step()],
        );

        assert!(matches!(refused, Err(BeginError::Unfinished)));
        assert_eq!(
            repository
                .interrupted_operations()
                .expect("the journal")
                .len(),
            1
        );
    }

    #[test]
    fn a_font_is_free_again_once_its_operation_is_closed() {
        let temp = tempfile::tempdir().expect("a temporary directory");
        let repository = ready_repository(temp.path());

        begin(&repository);
        repository.discard_operation(OPERATION).expect("undone");
        begin(&repository);
        repository
            .commit_operation(OPERATION, &[sample_record()])
            .expect("the ledger write");
        begin(&repository);

        assert_eq!(
            repository
                .interrupted_operations()
                .expect("the journal")
                .len(),
            1
        );
    }

    // Recovery gave up on it, so nothing is going to act on it again. Holding its fonts as well
    // would leave them unmanageable for good.
    #[test]
    fn an_operation_recovery_gave_up_on_holds_nothing() {
        let temp = tempfile::tempdir().expect("a temporary directory");
        let repository = ready_repository(temp.path());
        begin(&repository);
        repository
            .quarantine_operation(OPERATION)
            .expect("given up");

        let claims = repository
            .unfinished_claims(&OperationTurn::for_test())
            .expect("the journal");

        assert!(!claims.hold_step(OperationKind::Install, &sample_step()));
    }

    #[test]
    fn an_open_operation_of_an_unknown_kind_still_holds_its_fonts() {
        let temp = tempfile::tempdir().expect("a temporary directory");
        let repository = ready_repository(temp.path());
        begin(&repository);
        Connection::open(&repository.path)
            .expect("the ledger opens")
            .execute("UPDATE managed_operations SET kind = 'repair'", [])
            .expect("a kind from a newer build");

        let claims = repository
            .unfinished_claims(&OperationTurn::for_test())
            .expect("the journal");

        assert!(claims.hold_step(OperationKind::Install, &sample_step()));
    }

    #[test]
    fn each_set_aside_copy_of_one_font_has_its_own_name() {
        let first = sample_quarantined();
        let second = QuarantinedFont {
            quarantine_path: "C:\\FontNest\\quarantine\\another\\Inter.ttf".to_owned(),
            ..sample_quarantined()
        };

        assert_eq!(first.id, second.id, "they are copies of one font");
        assert_ne!(first.copy_id(), second.copy_id());
        assert_eq!(first.copy_id(), sample_quarantined().copy_id());
    }

    #[test]
    fn a_copys_name_gives_away_no_path() {
        let id = sample_quarantined().copy_id();

        assert!(is_copy_id(&id), "{id}");
        assert!(!id.to_lowercase().contains("quarantine"));
        assert!(!id.contains('\\') && !id.contains('/'));
    }

    #[test]
    fn only_identifiers_of_the_right_shape_are_looked_up() {
        assert!(is_installation_id("google-fonts:gf:inter:regular"));
        assert!(is_installation_id(
            "local:30d74d258442c7c65512eafab474568dd706c430"
        ));
        assert!(!is_installation_id(""));
        assert!(!is_installation_id("google-fonts"));
        assert!(!is_installation_id("local:"));
        assert!(!is_installation_id("local:C:\\Windows\\Fonts\\arial.ttf"));
        assert!(!is_installation_id(&format!("local:{}", "a".repeat(500))));

        assert!(is_copy_id("copy:0123456789abcdef0123456789abcdef"));
        assert!(!is_copy_id("copy:0123"));
        assert!(!is_copy_id("0123456789abcdef0123456789abcdef"));
        assert!(!is_copy_id("copy:..\\..\\0123456789abcdef0123456789"));
    }

    /// A font meets the ledger under the ID its own identity derives, so a session that cannot
    /// open the ledger names it exactly the same way.
    #[test]
    fn a_first_sighting_is_recorded_under_the_id_it_derives() {
        let temp = tempfile::tempdir().expect("a temporary directory");
        let repository = ManagedInstallationRepository::in_app_data_dir(temp.path());
        repository.initialize().expect("the migrations");
        let key = family_identity_key("Source Serif 4");

        let resolved = repository
            .resolve_font_identities(std::slice::from_ref(&key))
            .expect("the identities resolve");

        assert_eq!(
            resolved.get(key.key()).map(String::as_str),
            Some(key.derived_id())
        );
    }

    /// A scan reads which IDs the ledger already holds and then writes what it saw. Another writer
    /// can have the ledger at that moment (an install committing, or a second scan), and the scan
    /// has to wait its turn. One that gives up records nothing and leaves an error in the log.
    #[test]
    fn a_scan_waits_for_another_writer_instead_of_failing() {
        let temp = tempfile::tempdir().expect("a temporary directory");
        let repository = ready_repository(temp.path());
        let key = family_identity_key("Source Serif 4");

        let mut other = Connection::open(&repository.path).expect("a second connection");
        let held = other
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .expect("the other writer takes the ledger");
        let scan = std::thread::spawn({
            let directory = temp.path().to_path_buf();
            let key = key.clone();
            move || {
                ManagedInstallationRepository::in_app_data_dir(&directory)
                    .resolve_font_identities(std::slice::from_ref(&key))
            }
        });
        // Long enough for the scan to reach the lock, and well inside the time it waits for one.
        std::thread::sleep(Duration::from_millis(250));
        held.commit().expect("the other writer finishes");

        let resolved = scan
            .join()
            .expect("the scan thread finishes")
            .expect("the scan waits for the other writer, then records what it saw");
        assert_eq!(
            resolved.get(key.key()).map(String::as_str),
            Some(key.derived_id())
        );
    }

    /// The point of writing identities down: the second scan gets the same answer as the first,
    /// even for a font whose file has moved since.
    #[test]
    fn a_second_scan_gets_the_same_ids_as_the_first() {
        let temp = tempfile::tempdir().expect("a temporary directory");
        let repository = ManagedInstallationRepository::in_app_data_dir(temp.path());
        repository.initialize().expect("the migrations");
        let keys = vec![
            family_identity_key("Inter"),
            face_identity_key(
                &FileIdentity::Platform {
                    volume: 3,
                    index: 91,
                },
                0,
                "Inter-Regular",
            ),
        ];

        let first = repository
            .resolve_font_identities(&keys)
            .expect("the first scan");
        let second = repository
            .resolve_font_identities(&keys)
            .expect("the second scan");

        assert_eq!(first, second);
        assert_eq!(first.len(), 2);
    }

    /// An ID the ledger has already handed out stays with the identity it was given to. A newer
    /// identity that derives the same ID is moved off it instead of shadowing the first.
    #[test]
    fn a_taken_id_is_never_handed_to_a_second_identity() {
        let temp = tempfile::tempdir().expect("a temporary directory");
        let repository = ManagedInstallationRepository::in_app_data_dir(temp.path());
        repository.initialize().expect("the migrations");
        let first = family_identity_key("Inter");
        let colliding = family_identity_key("Geist");
        {
            // Stand in for a digest collision by claiming the second family's derived ID under an
            // unrelated key, which is the only way this can happen in practice.
            let connection =
                Connection::open(temp.path().join(super::LEDGER_FILE_NAME)).expect("the ledger");
            connection
                .execute(
                    "INSERT INTO font_identities (id, kind, identity_key, first_seen_at, last_seen_at)
                     VALUES (?1, 'family', 'a-key-from-an-older-build', 0, 0)",
                    [colliding.derived_id()],
                )
                .expect("the claim is written");
        }

        let resolved = repository
            .resolve_font_identities(&[first.clone(), colliding.clone()])
            .expect("the identities resolve");

        assert_eq!(
            resolved.get(first.key()).map(String::as_str),
            Some(first.derived_id())
        );
        let moved = resolved.get(colliding.key()).expect("the second family");
        assert_ne!(moved, colliding.derived_id());
        assert_eq!(moved, colliding.disambiguated(1).derived_id());
    }

    /// A family and a face are different kinds of thing, so one key never answers for the other.
    #[test]
    fn identities_of_different_kinds_are_stored_apart() {
        let temp = tempfile::tempdir().expect("a temporary directory");
        let repository = ManagedInstallationRepository::in_app_data_dir(temp.path());
        repository.initialize().expect("the migrations");
        let family = family_identity_key("Inter");
        let face = face_identity_key(&FileIdentity::Embedded, 0, "Inter-Regular");

        let resolved = repository
            .resolve_font_identities(&[family.clone(), face.clone()])
            .expect("the identities resolve");

        assert_ne!(resolved[family.key()], resolved[face.key()]);
    }

    #[test]
    fn schema_version_matches_the_migration_count() {
        assert_eq!(SCHEMA_VERSION, i64::try_from(MIGRATIONS.len()).unwrap());
    }

    #[test]
    fn managed_installations_are_recorded_transactionally() {
        let temp = tempfile::tempdir().expect("a temporary directory");
        let repository = ready_repository(temp.path());

        install(&repository);

        assert_eq!(
            repository
                .installed_artifact_ids("google-fonts", "gf:inter")
                .expect("installed IDs"),
            vec!["gf:inter:regular"]
        );
    }

    #[test]
    fn a_new_ledger_is_stamped_with_the_current_schema_version() {
        let temp = tempfile::tempdir().expect("a temporary directory");
        let path = temp.path().join("fontnest.sqlite3");
        let repository = ManagedInstallationRepository::new(path.clone());

        repository.initialize().expect("the first migration");

        assert_eq!(recorded_version(&path), SCHEMA_VERSION);
    }

    #[test]
    fn initializing_twice_keeps_the_version_and_the_rows() {
        let temp = tempfile::tempdir().expect("a temporary directory");
        let path = temp.path().join("fontnest.sqlite3");
        let repository = ManagedInstallationRepository::new(path.clone());
        repository.initialize().expect("the first migration");
        install(&repository);

        repository.initialize().expect("a repeated migration run");

        assert_eq!(recorded_version(&path), SCHEMA_VERSION);
        assert_eq!(
            repository
                .installed_family_ids("google-fonts")
                .expect("installed families")
                .len(),
            1
        );
    }

    #[test]
    fn a_pre_migration_ledger_is_adopted_without_losing_rows() {
        // Exactly what FontNest 0.1.4 and earlier left behind: the tables exist, but nothing ever
        // stamped `user_version`, so the file still reports schema 0 and carries neither a
        // journal nor the column that names the operation a row came from.
        let temp = tempfile::tempdir().expect("a temporary directory");
        let path = temp.path().join("fontnest.sqlite3");
        {
            let connection = Connection::open(&path).expect("a legacy ledger");
            connection
                .execute_batch(MIGRATIONS[0])
                .expect("the legacy tables");
            connection
                .execute(
                    "INSERT INTO managed_installations (
                        id, provider, family_id, artifact_id, family_name, display_name,
                        source_commit, source_hash, installed_path, registry_value_name,
                        license, license_path, installed_at
                     ) VALUES (
                        'google-fonts:gf:inter:regular', 'google-fonts', 'gf:inter',
                        'gf:inter:regular', 'Inter', 'Inter Regular', '0123', 'abcd',
                        'C:\\Fonts\\FontNest-Inter.ttf', 'Inter Regular (TrueType)',
                        'OFL-1.1', 'C:\\licenses\\inter.txt', 0
                     )",
                    [],
                )
                .expect("a legacy row");
        }
        let repository = ManagedInstallationRepository::new(path.clone());
        assert_eq!(recorded_version(&path), 0);

        repository.initialize().expect("the adoption run");

        assert_eq!(recorded_version(&path), SCHEMA_VERSION);
        assert_eq!(
            repository
                .installed_artifact_ids("google-fonts", "gf:inter")
                .expect("installed IDs"),
            vec!["gf:inter:regular"]
        );
        // Adopting a ledger must not invent work for recovery to undo.
        assert!(
            repository
                .interrupted_operations()
                .expect("the journal")
                .is_empty()
        );
    }

    #[test]
    fn a_forward_schema_is_refused_and_left_untouched() {
        let temp = tempfile::tempdir().expect("a temporary directory");
        let path = temp.path().join("fontnest.sqlite3");
        let repository = ManagedInstallationRepository::new(path.clone());
        repository.initialize().expect("the first migration");
        install(&repository);
        let future = SCHEMA_VERSION + 1;
        {
            let connection = Connection::open(&path).expect("the ledger opens");
            connection
                .pragma_update(None, "user_version", future)
                .expect("a forward schema stamp");
        }

        let error = repository
            .initialize()
            .expect_err("a forward schema is refused");

        assert!(matches!(
            error,
            LedgerError::SchemaTooNew { found, supported }
                if found == future && supported == SCHEMA_VERSION
        ));
        // Refusing must not downgrade the file or drop what the newer build recorded.
        assert_eq!(recorded_version(&path), future);
        assert_eq!(
            repository
                .installed_artifact_ids("google-fonts", "gf:inter")
                .expect("installed IDs"),
            vec!["gf:inter:regular"]
        );
    }

    /// Why a ledger was refused as damaged. Fails the test when it was not.
    fn damage(repository: &ManagedInstallationRepository) -> String {
        match repository.initialize() {
            Err(LedgerError::Damaged(what)) => what,
            other => panic!("the ledger was not refused as damaged: {other:?}"),
        }
    }

    /// Changes the ledger file behind the repository's back, the way nothing in `FontNest` does.
    fn tamper(directory: &Path, sql: &str) {
        let connection =
            Connection::open(directory.join(LEDGER_FILE_NAME)).expect("the ledger opens");
        // Left on, this would stop some of the damage a test is trying to do.
        connection
            .pragma_update(None, "foreign_keys", false)
            .expect("the setting");
        connection.execute_batch(sql).expect("the change");
    }

    // The list of what this build reads is written by hand, so it is held to what the migrations
    // build. A column a migration adds and the list forgets would go unchecked, and one the list
    // invents would refuse every ledger there is.
    #[test]
    fn the_expected_shape_is_exactly_what_the_migrations_build() {
        let temp = tempfile::tempdir().expect("a temporary directory");
        ready_repository(temp.path());
        let connection =
            Connection::open(temp.path().join(LEDGER_FILE_NAME)).expect("the ledger opens");
        let tables = connection
            .prepare(
                "SELECT name FROM sqlite_master
                 WHERE type = 'table' AND name NOT LIKE 'sqlite_%'",
            )
            .expect("the schema")
            .query_map([], |row| row.get::<_, String>(0))
            .expect("the tables")
            .collect::<Result<Vec<_>, _>>()
            .expect("their names");
        let mut columns = connection
            .prepare("SELECT name FROM pragma_table_info(?1)")
            .expect("the columns");
        let built = tables
            .into_iter()
            .map(|table| {
                let names = columns
                    .query_map([&table], |row| row.get::<_, String>(0))
                    .expect("the columns")
                    .collect::<Result<BTreeSet<_>, _>>()
                    .expect("their names");
                (table, names)
            })
            .collect::<BTreeMap<_, _>>();

        let expected = EXPECTED_SHAPE
            .iter()
            .map(|(table, columns)| {
                let names = columns.iter().map(|column| (*column).to_owned()).collect();
                ((*table).to_owned(), names)
            })
            .collect::<BTreeMap<_, BTreeSet<_>>>();

        assert_eq!(built, expected);
    }

    #[test]
    fn a_file_that_is_not_a_ledger_is_damaged_and_left_as_it_was() {
        let temp = tempfile::tempdir().expect("a temporary directory");
        let path = temp.path().join(LEDGER_FILE_NAME);
        let scribble = vec![b'x'; 4096];
        std::fs::write(&path, &scribble).expect("the file");
        let repository = ManagedInstallationRepository::new(path.clone());

        damage(&repository);

        // Whatever it is, it is what somebody would need in order to find out what happened.
        assert_eq!(std::fs::read(&path).expect("the file"), scribble);
    }

    #[test]
    fn a_ledger_with_a_broken_page_is_damaged() {
        let temp = tempfile::tempdir().expect("a temporary directory");
        let repository = ready_repository(temp.path());
        install(&repository);
        let path = temp.path().join(LEDGER_FILE_NAME);
        let mut bytes = std::fs::read(&path).expect("the ledger");
        // The header says how long a page is. The first page holds the schema; the second is the
        // first one a table lives on.
        let page = usize::from(u16::from_be_bytes([bytes[16], bytes[17]]));
        assert!(bytes.len() >= page * 2, "the ledger has a second page");
        bytes[page..page * 2].fill(0xA5);
        std::fs::write(&path, bytes).expect("the broken ledger");

        damage(&repository);
    }

    // The journal's steps belong to an entry. A step with no entry is a font operation nobody can
    // account for, which is the one thing the journal is there to rule out.
    #[test]
    fn a_journal_step_whose_entry_is_gone_is_damaged() {
        let temp = tempfile::tempdir().expect("a temporary directory");
        let repository = ready_repository(temp.path());
        begin(&repository);
        tamper(temp.path(), "DELETE FROM managed_operations");

        let what = damage(&repository);

        assert!(what.contains("managed_operation_steps"), "{what}");
    }

    #[test]
    fn a_ledger_missing_a_table_this_build_reads_is_damaged() {
        let temp = tempfile::tempdir().expect("a temporary directory");
        let repository = ready_repository(temp.path());
        tamper(temp.path(), "DROP TABLE quarantined_fonts");

        let what = damage(&repository);

        assert!(what.contains("quarantined_fonts"), "{what}");
    }

    #[test]
    fn a_ledger_missing_a_column_this_build_reads_is_damaged() {
        let temp = tempfile::tempdir().expect("a temporary directory");
        let repository = ready_repository(temp.path());
        tamper(
            temp.path(),
            "ALTER TABLE managed_operations DROP COLUMN updated_at",
        );

        let what = damage(&repository);

        assert!(what.contains("updated_at"), "{what}");
    }

    #[test]
    fn a_sound_ledger_passes_every_time_it_is_prepared() {
        let temp = tempfile::tempdir().expect("a temporary directory");
        let repository = ready_repository(temp.path());
        install(&repository);
        begin(&repository);

        repository.initialize().expect("a sound ledger");
    }

    // Trouble reaching the ledger passes, and trouble with what it holds does not. They are told
    // apart because only the first is worth trying again.
    #[test]
    fn a_busy_ledger_is_unavailable_and_a_malformed_one_is_damaged() {
        use rusqlite::ffi;

        let reported =
            |code| LedgerError::from(rusqlite::Error::SqliteFailure(ffi::Error::new(code), None));

        assert!(matches!(
            reported(ffi::SQLITE_BUSY),
            LedgerError::Unavailable(_)
        ));
        assert!(matches!(
            reported(ffi::SQLITE_IOERR),
            LedgerError::Unavailable(_)
        ));
        assert!(matches!(
            reported(ffi::SQLITE_CORRUPT),
            LedgerError::Damaged(_)
        ));
        assert!(matches!(
            reported(ffi::SQLITE_NOTADB),
            LedgerError::Damaged(_)
        ));
    }

    #[test]
    fn an_open_operation_carries_everything_needed_to_undo_it() {
        let temp = tempfile::tempdir().expect("a temporary directory");
        let repository = ready_repository(temp.path());

        begin(&repository);

        // This is what the next launch sees after a crash part way through an install.
        let open = repository.interrupted_operations().expect("the journal");
        let operation = only(&open);
        assert_eq!(operation.id, OPERATION);
        assert_eq!(operation.kind, OperationKind::Install);
        assert_eq!(operation.provider, "google-fonts");
        assert_eq!(operation.attempts, 0);
        assert_eq!(operation.steps.len(), 1);
        assert_eq!(
            operation.steps[0].installed_path,
            sample_step().installed_path
        );
        assert_eq!(
            operation.steps[0].registry_value_name,
            sample_step().registry_value_name
        );
    }

    #[test]
    fn committing_records_the_installation_and_closes_the_journal_together() {
        let temp = tempfile::tempdir().expect("a temporary directory");
        let repository = ready_repository(temp.path());

        install(&repository);

        assert!(
            repository
                .interrupted_operations()
                .expect("the journal")
                .is_empty()
        );
        assert!(
            repository
                .is_recorded_installation(&sample_record().installed_path)
                .expect("the ledger lookup")
        );
    }

    #[test]
    fn a_failed_ledger_write_leaves_the_operation_open_for_recovery() {
        let temp = tempfile::tempdir().expect("a temporary directory");
        let repository = ready_repository(temp.path());
        begin(&repository);
        // Two rows with the same primary key, so the insert fails part way through the batch.
        let records = vec![sample_record(), sample_record()];

        repository
            .commit_operation(OPERATION, &records)
            .expect_err("a duplicate installation is refused");

        // Neither half landed, so the next launch still knows to undo the fonts on disk.
        assert!(
            !repository
                .is_recorded_installation(&sample_record().installed_path)
                .expect("the ledger lookup")
        );
        assert_eq!(
            only(&repository.interrupted_operations().expect("the journal")).id,
            OPERATION
        );
    }

    #[test]
    fn discarding_an_operation_removes_it_and_its_steps() {
        let temp = tempfile::tempdir().expect("a temporary directory");
        let repository = ready_repository(temp.path());
        begin(&repository);

        repository
            .discard_operation(OPERATION)
            .expect("the journal delete");

        assert!(
            repository
                .interrupted_operations()
                .expect("the journal")
                .is_empty()
        );
        let connection =
            Connection::open(temp.path().join("fontnest.sqlite3")).expect("the ledger opens");
        let steps: i64 = connection
            .query_row("SELECT COUNT(*) FROM managed_operation_steps", [], |row| {
                row.get(0)
            })
            .expect("a step count");
        assert_eq!(steps, 0, "the cascade removed the steps");
    }

    #[test]
    fn a_quarantined_operation_is_counted_but_never_retried() {
        let temp = tempfile::tempdir().expect("a temporary directory");
        let repository = ready_repository(temp.path());
        begin(&repository);

        assert_eq!(
            repository
                .record_failed_recovery(OPERATION)
                .expect("an attempt count"),
            1
        );
        assert_eq!(
            repository
                .record_failed_recovery(OPERATION)
                .expect("an attempt count"),
            2
        );
        repository
            .quarantine_operation(OPERATION)
            .expect("the quarantine");

        assert!(
            repository
                .interrupted_operations()
                .expect("the journal")
                .is_empty()
        );
        assert_eq!(
            repository
                .quarantined_operation_count()
                .expect("the quarantine count"),
            1
        );
    }

    fn sample_quarantined() -> QuarantinedFont {
        let record = sample_record();
        QuarantinedFont {
            id: record.id,
            provider: record.provider,
            family_id: record.family_id,
            artifact_id: record.artifact_id,
            family_name: record.family_name,
            display_name: record.display_name,
            source_hash: record.source_hash,
            installed_path: record.installed_path,
            registry_value_name: record.registry_value_name,
            quarantine_path:
                r"C:\Users\Akari\AppData\Roaming\com.fontnest.desktop\quarantine\op\Inter.ttf"
                    .to_owned(),
            license: record.license,
            license_path: record.license_path,
            removed_at: 1_790_000_000,
        }
    }

    // A removal sets the file aside rather than deleting it, which is only half a promise while
    // nothing remembers what the file was. The ledger stops claiming the font and starts offering
    // it back in the same transaction.
    #[test]
    fn a_removal_leaves_a_record_of_what_it_set_aside() {
        let directory = tempfile::tempdir().expect("a temporary directory");
        let repository = ready_repository(directory.path());
        repository
            .commit_operation(OPERATION, std::slice::from_ref(&sample_record()))
            .expect("the installation");

        repository
            .commit_uninstall(
                OPERATION,
                &[sample_record().id],
                std::slice::from_ref(&sample_quarantined()),
            )
            .expect("the removal");

        assert!(
            repository
                .all_installations()
                .expect("the ledger")
                .is_empty(),
            "the ledger stops claiming a font it took away"
        );
        assert_eq!(
            repository.quarantined_fonts().expect("the quarantine"),
            vec![sample_quarantined()],
            "and remembers where it put it"
        );
    }

    #[test]
    fn a_font_put_back_stops_being_offered_back() {
        let directory = tempfile::tempdir().expect("a temporary directory");
        let repository = ready_repository(directory.path());
        repository
            .commit_operation(OPERATION, std::slice::from_ref(&sample_record()))
            .expect("the installation");
        repository
            .commit_uninstall(
                OPERATION,
                &[sample_record().id],
                std::slice::from_ref(&sample_quarantined()),
            )
            .expect("the removal");

        let restore = "restore:gf:inter:1";
        repository
            .begin_operation(
                &OperationTurn::for_test(),
                restore,
                OperationKind::Restore,
                "google-fonts",
                std::slice::from_ref(&sample_step()),
            )
            .expect("the journal entry");

        repository
            .commit_restore(restore, &sample_record())
            .expect("the restore");

        assert_eq!(
            repository.all_installations().expect("the ledger").len(),
            1,
            "the font is claimed again"
        );
        assert!(
            repository
                .quarantined_fonts()
                .expect("the quarantine")
                .is_empty(),
            "and is not still waiting to be put back"
        );
        assert!(
            repository
                .interrupted_operations()
                .expect("the journal")
                .is_empty(),
            "and the restore closed its journal entry in the same moment"
        );
    }

    #[test]
    fn a_discard_forgets_the_font_and_closes_its_journal_entry_together() {
        let directory = tempfile::tempdir().expect("a temporary directory");
        let repository = ready_repository(directory.path());
        repository
            .commit_uninstall(OPERATION, &[], std::slice::from_ref(&sample_quarantined()))
            .expect("the removal");
        let discard = "discard:gf:inter:1";
        repository
            .begin_operation(
                &OperationTurn::for_test(),
                discard,
                OperationKind::Discard,
                "google-fonts",
                std::slice::from_ref(&sample_step()),
            )
            .expect("the journal entry");

        repository
            .commit_discard(discard, &sample_quarantined().id)
            .expect("the discard");

        assert!(
            repository
                .quarantined_fonts()
                .expect("the quarantine")
                .is_empty()
        );
        assert!(
            repository
                .interrupted_operations()
                .expect("the journal")
                .is_empty()
        );
    }

    // Recovery only has the journal's record of where the file was kept, so that is what it
    // forgets by.
    #[test]
    fn a_set_aside_font_can_be_forgotten_by_where_it_was_kept() {
        let directory = tempfile::tempdir().expect("a temporary directory");
        let repository = ready_repository(directory.path());
        repository
            .commit_uninstall(OPERATION, &[], std::slice::from_ref(&sample_quarantined()))
            .expect("the removal");

        repository
            .forget_quarantined_at("somewhere else entirely")
            .expect("the ledger");
        assert_eq!(
            repository
                .quarantined_fonts()
                .expect("the quarantine")
                .len(),
            1
        );

        repository
            .forget_quarantined_at(&sample_quarantined().quarantine_path)
            .expect("the ledger");
        assert!(
            repository
                .quarantined_fonts()
                .expect("the quarantine")
                .is_empty()
        );
    }

    // A journal entry has to come back as the kind it was written as, or recovery undoes a
    // restore as if it were something else.
    #[test]
    fn restores_and_discards_come_back_from_the_journal_as_themselves() {
        let directory = tempfile::tempdir().expect("a temporary directory");
        let repository = ready_repository(directory.path());
        for (id, kind) in [
            ("restore:1", OperationKind::Restore),
            ("discard:1", OperationKind::Discard),
        ] {
            repository
                .begin_operation(
                    &OperationTurn::for_test(),
                    id,
                    kind,
                    "google-fonts",
                    std::slice::from_ref(&sample_step()),
                )
                .expect("the journal entry");
        }

        let kinds = repository
            .interrupted_operations()
            .expect("the journal")
            .into_iter()
            .map(|operation| operation.kind)
            .collect::<Vec<_>>();

        assert!(kinds.contains(&OperationKind::Restore));
        assert!(kinds.contains(&OperationKind::Discard));
    }

    #[test]
    fn one_quarantined_font_can_be_found_by_the_identifier_it_had() {
        let directory = tempfile::tempdir().expect("a temporary directory");
        let repository = ready_repository(directory.path());
        repository
            .commit_uninstall(OPERATION, &[], std::slice::from_ref(&sample_quarantined()))
            .expect("the removal");

        assert_eq!(
            repository
                .quarantined_font(&sample_record().id)
                .expect("the lookup"),
            Some(sample_quarantined())
        );
        assert_eq!(
            repository
                .quarantined_font("nothing:like:this")
                .expect("the lookup"),
            None
        );
    }

    // The inventory is everything FontNest put here, not one provider's share of it.
    #[test]
    fn the_inventory_lists_every_source() {
        let directory = tempfile::tempdir().expect("a temporary directory");
        let repository = ready_repository(directory.path());
        let imported = ManagedInstallationRecord {
            id: "local:abc".to_owned(),
            provider: "local".to_owned(),
            family_id: "Cardo".to_owned(),
            artifact_id: "abc".to_owned(),
            family_name: "Cardo".to_owned(),
            display_name: "Cardo Regular".to_owned(),
            ..sample_record()
        };
        repository
            .commit_operation(OPERATION, &[sample_record(), imported])
            .expect("both installations");

        let providers = repository
            .all_installations()
            .expect("the ledger")
            .into_iter()
            .map(|record| record.provider)
            .collect::<Vec<_>>();

        assert_eq!(providers.len(), 2);
        assert!(providers.contains(&"google-fonts".to_owned()));
        assert!(providers.contains(&"local".to_owned()));
    }

    // Recovery asks this before it undoes an interrupted installation, and a false answer takes a
    // font away. Windows writes the same path two ways, and rows written by older builds hold the
    // extended-length one, so comparing as plain strings would delete a font somebody owns.
    #[test]
    fn a_recorded_installation_is_recognized_however_its_path_was_spelled() {
        let temp = tempfile::tempdir().expect("a temporary directory");
        let repository = ready_repository(temp.path());
        let record = sample_record();
        repository
            .commit_operation(OPERATION, std::slice::from_ref(&record))
            .expect("the installation");

        assert!(
            repository
                .is_recorded_installation(&record.installed_path)
                .expect("the lookup"),
            "the path exactly as it was stored"
        );
        // Only Windows has the second spelling. Anywhere else those four characters are part
        // of a different file's name.
        #[cfg(windows)]
        assert!(
            repository
                .is_recorded_installation(&format!(r"\\?\{}", record.installed_path))
                .expect("the lookup"),
            "and the same path spelled the extended-length way"
        );
        assert!(
            !repository
                .is_recorded_installation(r"C:\Windows\Fonts\arial.ttf")
                .expect("the lookup"),
            "but not a file nothing recorded"
        );
    }
}
