//! The database between `app` and `edge` (H-19, ADR 0060): which sites have a password, its hash, and the keys that
//! sign the cookie of a visitor; and which texts can be read once (ADR 0074). Nothing else, so whoever takes over `edge` finds no account, session or credential
//! of the app here.
//!
//! - **`app` writes, `edge` reads.** `edge` gets the directory read-only, and reads the file with the group of the directory, which is its own.
//! - **The file is never changed, only replaced.** [`write()`] makes a new one next to it and renames it, so a reader sees the
//!   old or the new state and never waits for a lock, and there is nothing to repair after a crash, also while `app` is down.
//! - **[`find`] opens the file for each question,** so a change counts from the next request on. A file that is missing, damaged or
//!   of another format is an error, and `edge` lets nobody in.
//!
//! - **`app` alone reads all of it** ([`read`]), to find out whether something has to change (ADR 0063).
//!
//! The functions block; `edge` calls them on the thread pool for that.

pub mod marks;
pub mod reports;

use std::fs;
use std::io;
use std::path::Path;

use rusqlite::{Connection, OpenFlags, OptionalExtension, Row, params};
use stuffcloud_core::read_once::{READ_ID_BYTES, ReadId};
use stuffcloud_core::site_pass::{KEY_BYTES, PassKey, PasswordVersion, VERSION_BYTES};

/// The name of the file in its directory. The directory is what a container mounts: a rename replaces the file.
pub const FILE_NAME: &str = "edge.sqlite3";

/// The file on its way in.
const NEW_FILE_NAME: &str = "edge.sqlite3.new";

/// The version of the schema. `edge` reads this one only.
pub const FORMAT: i32 = 4;

const SCHEMA: &str = include_str!("schema.sql");

/// Why the file cannot be written or read. No message names a site.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum EdgeDbError {
    /// An error reported by SQLite.
    #[error("sqlite: {0}")]
    Sqlite(#[from] rusqlite::Error),
    /// The file system failed.
    #[error("file system: {0}")]
    Io(#[from] io::Error),
    /// Another build wrote the file, or it is none of ours.
    #[error("the file has format {0}, this build reads {FORMAT}")]
    Format(i32),
    /// `app` has not written it.
    #[error("there is no file; app writes it at its start")]
    Missing,
    /// This process does not have the group that it needs. The text has the numbers.
    #[error("no permission to read it: {0}")]
    Denied(String),
    /// The directory is for a group that the writer is not in, so it cannot hand the file to it.
    #[error(
        "its directory belongs to the group {0}, and app is not in that group: give app this group as an additional one (docs/EDGE.md)"
    )]
    ForeignGroup(u32),
    /// There is no key, so no cookie can be signed or checked.
    #[error("the file has no key")]
    NoKey,
}

impl EdgeDbError {
    /// Whether something is there that is no such file, or not a whole one. `false`: it could not be read at this moment, and nobody knows what it is.
    #[must_use]
    pub fn is_damaged(&self) -> bool {
        use rusqlite::ErrorCode;
        let Self::Sqlite(error) = self else {
            return false;
        };
        !matches!(
            error.sqlite_error_code(),
            Some(
                ErrorCode::CannotOpen
                    | ErrorCode::DatabaseBusy
                    | ErrorCode::DatabaseLocked
                    | ErrorCode::DiskFull
                    | ErrorCode::OutOfMemory
                    | ErrorCode::PermissionDenied
                    | ErrorCode::ReadOnly
                    | ErrorCode::SystemIoFailure
            )
        )
    }
}

/// Where a request came in. The listener alone says so (ADR 0009).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    /// The LAN listener: every site.
    Lan,
    /// The tunnel listener: public sites. Every other one is unknown.
    Internet,
}

/// The password of a site.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Password {
    /// The Argon2id hash of the password in its NFKC form, as a PHC string.
    pub hash: String,
    /// Which password it is.
    pub version: PasswordVersion,
}

/// A text that can be read once.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Once {
    /// This version, and `app` knows of nobody who has read it. There may be a mark all the same ([`crate::marks`]).
    Unread(ReadId),
    /// Somebody has read it.
    Read,
    /// Nobody knows whether somebody has, so nobody gets it for now. Not even `edge` learns which version it is.
    Unknown,
}

/// A site that `edge` decides about: it has a password, or is a text that can be read once, or both.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProtectedSite {
    /// `<name>.<site base>`, in lower case.
    pub host: String,
    /// Whether the internet gets the site.
    pub public: bool,
    /// Its password, if it has one.
    pub password: Option<Password>,
    /// Set when it is a text that can be read once.
    pub once: Option<Once>,
}

/// Bytes in a [`Mark`].
pub const MARK_BYTES: usize = 16;

/// Which file it is: random bytes, new with every write. The main database knows them too, so `app` notices when it is not the
/// one that the file was made from (ADR 0060, decision 5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Mark(pub [u8; MARK_BYTES]);

/// A key with its age.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DatedKey {
    /// The key.
    pub key: PassKey,
    /// When `app` made it (Unix milliseconds).
    pub made_at: i64,
}

/// Everything in the file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Contents {
    /// Which file it is.
    pub mark: Mark,
    /// The sites that `edge` decides about. [`read`] gives them by host.
    pub sites: Vec<ProtectedSite>,
    /// The keys, the one that signs last.
    pub keys: Vec<DatedKey>,
}

/// What `edge` needs to decide about a visitor of a site.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Protection {
    /// Its password, if it has one.
    pub password: Option<Password>,
    /// Set when it is a text that can be read once.
    pub once: Option<Once>,
    /// The key that signs new cookies.
    pub signs: PassKey,
    /// Every key that counts, the signing one included.
    pub keys: Vec<PassKey>,
}

/// Creates the file for the owner alone. The group of `edge` gets it when it is complete ([`share`]).
fn create_private(path: &Path) -> io::Result<fs::File> {
    let mut options = fs::OpenOptions::new();
    let options = options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        let _same = options.mode(0o600);
    }
    options.open(path)
}

/// Lets the group of the directory read the file, whatever the umask: that is the group of `edge` (ADR 0072). It needs no
/// setgid bit, which a named volume loses: whoever owns a file may give it to each group that it is in itself.
fn share(file: &fs::File, directory: &Path) -> Result<(), EdgeDbError> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};
        let group = fs::metadata(directory)?.gid();
        if file.metadata()?.gid() != group {
            std::os::unix::fs::fchown(file, None, Some(group)).map_err(|error| {
                if error.kind() == io::ErrorKind::PermissionDenied {
                    EdgeDbError::ForeignGroup(group)
                } else {
                    EdgeDbError::Io(error)
                }
            })?;
        }
        Ok(file.set_permissions(fs::Permissions::from_mode(0o640))?)
    }
    #[cfg(not(unix))]
    {
        let _nobody_runs_a_server_here = (file, directory);
        Ok(())
    }
}

/// Whether the file has the group of its directory. It has not after an operator gave the directory another one: then `edge` cannot
/// read it until it is written again.
#[must_use]
pub fn has_its_group(directory: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        let group = |path: &Path| fs::metadata(path).map(|found| found.gid()).ok();
        group(directory) == group(&directory.join(FILE_NAME))
    }
    #[cfg(not(unix))]
    {
        let _no_groups = directory;
        true
    }
}

/// The groups and modes that decide who can read the file, for whoever has to set them right.
fn rights(directory: &Path) -> String {
    #[cfg(unix)]
    let of = |path: &Path| {
        use std::os::unix::fs::MetadataExt as _;
        fs::metadata(path).map_or_else(
            |_hidden| "a group that cannot be seen from here".to_owned(),
            |found| {
                format!(
                    "the group {} (mode {:03o})",
                    found.gid(),
                    found.mode() & 0o777
                )
            },
        )
    };
    #[cfg(not(unix))]
    let of = |_path: &Path| "somebody else".to_owned();
    format!(
        "the directory belongs to {}, the file to {}. edge has to run with the group of the directory, and app gives it to the file at its start (docs/EDGE.md)",
        of(directory),
        of(&directory.join(FILE_NAME))
    )
}

/// What SQLite does not say when it cannot open the file: whether it is missing or nobody let us in.
fn why_closed(directory: &Path, path: &Path, error: rusqlite::Error) -> EdgeDbError {
    let looked = fs::symlink_metadata(path).and_then(|found| {
        // Opening anything else could take for ever, or lead elsewhere.
        if found.is_file() {
            fs::File::open(path).map(drop)
        } else {
            Ok(())
        }
    });
    match looked.map_err(|error| error.kind()) {
        Err(io::ErrorKind::NotFound) => EdgeDbError::Missing,
        Err(io::ErrorKind::PermissionDenied) => EdgeDbError::Denied(rights(directory)),
        _ => EdgeDbError::Sqlite(error),
    }
}

/// Makes what happened in the directory outlast a power failure.
///
/// # Errors
///
/// What the file system says.
pub fn settle(directory: &Path) -> io::Result<()> {
    // Windows cannot open a directory like this, and is no platform to run a server on.
    if cfg!(unix) {
        fs::File::open(directory)?.sync_all()
    } else {
        Ok(())
    }
}

/// Removes a file; one that is not there is fine.
fn remove_file(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// Takes the file away, which closes every site with a password. For the same one caller as [`write()`].
///
/// # Errors
///
/// What the file system says. Then the file may be there.
pub fn remove(directory: &Path) -> io::Result<()> {
    remove_file(&directory.join(FILE_NAME))?;
    settle(directory)
}

/// Replaces the file in `directory`. One caller at a time: whoever calls this holds the lock of ADR 0060, decision 4, from before
/// it read what it writes. After an error the old file is still there, with one exception: when only the last step fails, the new one is
/// there already, and a power failure could bring the old one back. [`settle`] is what is missing then.
///
/// # Errors
///
/// [`EdgeDbError::NoKey`] when `contents` has no key, otherwise what the file system or SQLite says.
pub fn write(directory: &Path, contents: &Contents) -> Result<(), EdgeDbError> {
    if contents.keys.is_empty() {
        return Err(EdgeDbError::NoKey);
    }
    // Only the directory may be reached through a link.
    let directory = &directory.canonicalize()?;
    let new = directory.join(NEW_FILE_NAME);
    // Left behind by a writer that was cut off.
    remove_file(&new)?;
    let written = fill(&new, directory, contents)
        .and_then(|()| Ok(fs::rename(&new, directory.join(FILE_NAME))?));
    if written.is_err() {
        // It may be what fills the disk. The next writer removes it too.
        let _gone = fs::remove_file(&new);
    }
    written?;
    Ok(settle(directory)?)
}

/// Opens the new file for SQLite, but no link that somebody put in its place.
fn open_new(new: &Path) -> rusqlite::Result<Connection> {
    Connection::open_with_flags(
        new,
        OpenFlags::SQLITE_OPEN_READ_WRITE
            .union(OpenFlags::SQLITE_OPEN_NO_MUTEX)
            .union(OpenFlags::SQLITE_OPEN_NOFOLLOW),
    )
}

/// Makes the complete file at `new`, for the group of `directory`, and brings it to the disk.
fn fill(new: &Path, directory: &Path, contents: &Contents) -> Result<(), EdgeDbError> {
    let file = create_private(new)?;
    let mut conn = open_new(new)?;
    // Nobody reads this file before it is complete and on the disk, so SQLite needs no journal.
    conn.execute_batch("PRAGMA journal_mode = OFF; PRAGMA synchronous = OFF;")?;
    let tx = conn.transaction()?;
    tx.execute_batch(SCHEMA)?;
    tx.pragma_update(None, "user_version", FORMAT)?;
    for site in &contents.sites {
        let _one = tx.execute(
            "INSERT INTO protected_sites (host, is_public, password_hash, password_version, read_once, read_id, read_unknown)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                site.host,
                site.public,
                site.password.as_ref().map(|password| &password.hash),
                site.password.as_ref().map(|password| password.version.0),
                site.once.is_some(),
                site.once.and_then(|once| match once {
                    Once::Unread(id) => Some(id.to_bytes()),
                    Once::Read | Once::Unknown => None,
                }),
                site.once == Some(Once::Unknown),
            ],
        )?;
    }
    for key in &contents.keys {
        let _one = tx.execute(
            "INSERT INTO pass_keys (key, made_at) VALUES (?1, ?2)",
            params![key.key.as_bytes(), key.made_at],
        )?;
    }
    let _one = tx.execute(
        "INSERT INTO file_mark (mark) VALUES (?1)",
        [contents.mark.0],
    )?;
    tx.commit()?;
    conn.close().map_err(|(_conn, error)| error)?;
    share(&file, directory)?;
    Ok(file.sync_all()?)
}

/// Opens the file, whatever its format.
fn connect(directory: &Path) -> Result<Connection, EdgeDbError> {
    // The directory may be reached through a link, the file may not be one.
    let path = directory.canonicalize()?.join(FILE_NAME);
    let conn = Connection::open_with_flags(
        &path,
        OpenFlags::SQLITE_OPEN_READ_ONLY
            .union(OpenFlags::SQLITE_OPEN_NO_MUTEX)
            .union(OpenFlags::SQLITE_OPEN_NOFOLLOW),
    )
    .map_err(|error| why_closed(directory, &path, error))?;
    conn.execute_batch("PRAGMA trusted_schema = OFF; PRAGMA cell_size_check = ON;")?;
    Ok(conn)
}

/// Opens the file for one question and checks its format.
fn open(directory: &Path) -> Result<Connection, EdgeDbError> {
    let conn = connect(directory)?;
    let format = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    if format == FORMAT {
        Ok(conn)
    } else {
        Err(EdgeDbError::Format(format))
    }
}

/// The keys, the one that signs first.
fn keys(conn: &Connection) -> Result<(PassKey, Vec<PassKey>), EdgeDbError> {
    let mut statement = conn.prepare("SELECT key FROM pass_keys ORDER BY id DESC")?;
    let keys = statement
        .query_map([], |row| {
            Ok(PassKey::new(row.get::<_, [u8; KEY_BYTES]>(0)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    match keys.first() {
        Some(signs) => Ok((signs.clone(), keys)),
        None => Err(EdgeDbError::NoKey),
    }
}

/// The password and what can be read once, from the five columns of a site from `first` on.
fn guards(row: &Row<'_>, first: usize) -> rusqlite::Result<(Option<Password>, Option<Once>)> {
    let at = |offset: usize| first.saturating_add(offset);
    let hash: Option<String> = row.get(at(0))?;
    let version: Option<[u8; VERSION_BYTES]> = row.get(at(1))?;
    let once: bool = row.get(at(2))?;
    let id: Option<[u8; READ_ID_BYTES]> = row.get(at(3))?;
    let unknown: bool = row.get(at(4))?;
    let password = hash.zip(version).map(|(hash, version)| Password {
        hash,
        version: PasswordVersion(version),
    });
    let once = once.then(|| match id {
        _ if unknown => Once::Unknown,
        Some(id) => Once::Unread(ReadId::from_bytes(id)),
        None => Once::Read,
    });
    Ok((password, once))
}

/// How the site `host` is protected; `None` when a listener on this `side` does not know it. An internal site on the
/// side of the internet takes the same steps as a name that does not exist.
///
/// # Errors
///
/// When the file cannot be read: then nothing is known, and nobody may pass.
pub fn find(directory: &Path, side: Side, host: &str) -> Result<Option<Protection>, EdgeDbError> {
    let conn = open(directory)?;
    let (signs, keys) = keys(&conn)?;
    let found = conn
        .query_row(
            "SELECT password_hash, password_version, read_once, read_id, read_unknown FROM protected_sites
             WHERE host = ?1 AND (is_public = 1 OR ?2)",
            params![host, side == Side::Lan],
            |row| guards(row, 0),
        )
        .optional()?;
    Ok(found.map(|(password, once)| Protection {
        password,
        once,
        signs,
        keys,
    }))
}

/// The whole file, for `app`: `edge` has no use for the names of all sites.
///
/// # Errors
///
/// The same as those of [`find`].
pub fn read(directory: &Path) -> Result<Contents, EdgeDbError> {
    let conn = open(directory)?;
    let mark = conn.query_row("SELECT mark FROM file_mark", [], |row| row.get(0))?;
    let mut statement = conn.prepare(
        "SELECT host, is_public, password_hash, password_version, read_once, read_id, read_unknown FROM protected_sites ORDER BY host",
    )?;
    let sites = statement
        .query_map([], |row| {
            let (password, once) = guards(row, 2)?;
            Ok(ProtectedSite {
                host: row.get(0)?,
                public: row.get(1)?,
                password,
                once,
            })
        })?
        .collect::<Result<_, _>>()?;
    let mut statement = conn.prepare("SELECT key, made_at FROM pass_keys ORDER BY id")?;
    let keys: Vec<DatedKey> = statement
        .query_map([], |row| {
            Ok(DatedKey {
                key: PassKey::new(row.get(0)?),
                made_at: row.get(1)?,
            })
        })?
        .collect::<Result<_, _>>()?;
    if keys.is_empty() {
        return Err(EdgeDbError::NoKey);
    }
    Ok(Contents {
        mark: Mark(mark),
        sites,
        keys,
    })
}

/// Which file it is, whatever its format: that of an older or newer build says it too, because [`Mark`] is in all of them. `None`: there is no
/// file.
///
/// # Errors
///
/// [`EdgeDbError::Sqlite`] or [`EdgeDbError::Io`] when something is there and does not say it.
pub fn mark_of(directory: &Path) -> Result<Option<Mark>, EdgeDbError> {
    let path = directory.join(FILE_NAME);
    match fs::symlink_metadata(&path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            // The directory itself has to be there.
            let _there = fs::metadata(directory)?;
            return Ok(None);
        }
        found => {
            let _there = found?;
        }
    }
    let conn = connect(directory)?;
    Ok(Some(Mark(conn.query_row(
        "SELECT mark FROM file_mark",
        [],
        |row| row.get(0),
    )?)))
}

/// Whether the file can be used at all.
///
/// # Errors
///
/// The same as those of [`find`].
pub fn check(directory: &Path) -> Result<(), EdgeDbError> {
    find(directory, Side::Internet, "").map(|_nothing| ())
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
