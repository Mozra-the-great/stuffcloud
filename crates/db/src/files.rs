//! Who can read the database files (ADR 0020 addendum, #284).
//!
//! The database holds the TOTP secrets in plain base32 (ADR 0020 decision 4; the secrets of
//! settings are encrypted, see [`secrets`](crate::Database::secrets)), next to the password hashes. SQLite creates its files with mode 0644
//! minus the umask, so on a bind mount every user of the host could read them. On Unix,
//! [`Database::open`](crate::Database::open) therefore
//!
//! - creates the database file with mode 0600 itself when it is missing (the `-wal` and `-shm`
//!   files SQLite makes later take the mode of the database file), and
//! - sets 0600 on the database file and on an existing `-wal` and `-shm` when one of them is
//!   readable by group or others (a file from before this change, or one a backup tool restored).
//!
//! A mode that cannot be changed (a file owned by someone else, a file system without modes such
//! as some network or FAT mounts) stays as it is; [`exposed_files`] lists those so `serve` can
//! warn about them at the start. On other platforms nothing is changed and nothing is reported:
//! the access rights of a file there come from the access control list of its directory, which
//! the operator sets (`docs/SPEC.md`, section 11).

use std::path::{Path, PathBuf};

/// The mode of a database file the application creates or tightens: owner read and write.
#[cfg(unix)]
const PRIVATE_MODE: u32 = 0o600;

/// The permission bits of group and others.
#[cfg(unix)]
const GROUP_AND_OTHERS: u32 = 0o077;

/// A database file that group or others can read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExposedFile {
    /// The file.
    pub path: PathBuf,
    /// Its permission bits (for example `0o644`).
    pub mode: u32,
}

/// The files SQLite keeps for the database at `path`: the file, its write-ahead log and the
/// shared-memory index of the log.
#[cfg(unix)]
fn companions(path: &Path) -> [PathBuf; 3] {
    let suffixed = |suffix: &str| {
        let mut name = path.as_os_str().to_owned();
        name.push(suffix);
        PathBuf::from(name)
    };
    [path.to_path_buf(), suffixed("-wal"), suffixed("-shm")]
}

/// The permission bits of a file; `None` when it does not exist (or cannot be looked at).
#[cfg(unix)]
fn mode_of(path: &Path) -> Option<u32> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path)
        .ok()
        .map(|metadata| metadata.permissions().mode() & 0o777)
}

/// Creates the database file with mode 0600 when it does not exist yet. Failing (the file exists,
/// the directory cannot be written) is no problem: SQLite then reports what is wrong when it opens.
pub(crate) fn create_private(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        let _created = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(PRIVATE_MODE)
            .open(path);
    }
    #[cfg(not(unix))]
    let _ = path;
}

/// Sets mode 0600 on the database file and on its `-wal` and `-shm` when group or others can
/// read them. A file that cannot be changed stays as it is ([`exposed_files`] reports it).
pub(crate) fn tighten(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for file in companions(path) {
            if mode_of(&file).is_some_and(|mode| mode & GROUP_AND_OTHERS != 0) {
                let _changed =
                    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(PRIVATE_MODE));
            }
        }
    }
    #[cfg(not(unix))]
    let _ = path;
}

/// The file at `path` when it exists and group or others can access it; for files next to the
/// database that hold a secret too. Always `None` where the platform has no permission bits.
#[must_use]
pub fn exposed_file(path: &Path) -> Option<ExposedFile> {
    #[cfg(unix)]
    {
        mode_of(path)
            .filter(|mode| mode & GROUP_AND_OTHERS != 0)
            .map(|mode| ExposedFile {
                path: path.to_path_buf(),
                mode,
            })
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        None
    }
}

/// The files of the database at `path` that exist and that group or others can read. Always empty
/// where the platform has no permission bits (Windows).
#[must_use]
pub fn exposed_files(path: &Path) -> Vec<ExposedFile> {
    #[cfg(unix)]
    {
        companions(path)
            .iter()
            .filter_map(|file| exposed_file(file))
            .collect()
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        Vec::new()
    }
}

#[cfg(test)]
#[cfg(unix)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;
    use crate::Database;

    fn set_mode(path: &Path, mode: u32) {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
    }

    fn mode(path: &Path) -> u32 {
        mode_of(path).unwrap()
    }

    fn files(path: &Path) -> [PathBuf; 3] {
        companions(path)
    }

    #[test]
    fn the_files_of_a_database_are_the_file_its_log_and_its_index() {
        let [db, wal, shm] = companions(Path::new("/data/app.sqlite3"));
        assert_eq!(db, Path::new("/data/app.sqlite3"));
        assert_eq!(wal, Path::new("/data/app.sqlite3-wal"));
        assert_eq!(shm, Path::new("/data/app.sqlite3-shm"));
    }

    #[test]
    fn a_file_is_exposed_when_group_or_others_have_any_access() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("secret");
        assert_eq!(exposed_file(&path), None, "a missing file");
        std::fs::write(&path, b"").unwrap();
        for safe in [0o600, 0o400, 0o700] {
            set_mode(&path, safe);
            assert_eq!(exposed_file(&path), None, "{safe:o}");
        }
        for wide in [0o640, 0o620, 0o610, 0o604, 0o602, 0o601, 0o666] {
            set_mode(&path, wide);
            let expected = ExposedFile {
                path: path.clone(),
                mode: wide,
            };
            assert_eq!(exposed_file(&path), Some(expected), "{wide:o}");
        }
    }

    #[test]
    fn a_new_database_and_its_log_files_are_owner_only() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("app.sqlite3");
        let db = Database::open(&path).unwrap();
        let _report = db.migrate().unwrap();
        for file in files(&path) {
            assert!(file.exists(), "{}", file.display());
            assert_eq!(mode(&file), 0o600, "{}", file.display());
        }
        assert_eq!(exposed_files(&path), Vec::new());
    }

    #[test]
    fn a_mode_given_by_a_wide_umask_does_not_matter() {
        // The file exists with the mode SQLite would have made it with (0644 under umask 022).
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("app.sqlite3");
        std::fs::write(&path, b"").unwrap();
        set_mode(&path, 0o644);
        let db = Database::open(&path).unwrap();
        let _report = db.migrate().unwrap();
        assert_eq!(mode(&path), 0o600);
    }

    #[test]
    fn existing_files_that_others_can_read_are_tightened() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("app.sqlite3");
        let first = Database::open(&path).unwrap();
        let _report = first.migrate().unwrap();
        // As a file system of an older version or a restored backup left them.
        for (file, wide) in files(&path).iter().zip([0o644, 0o664, 0o666]) {
            set_mode(file, wide);
        }
        assert_eq!(exposed_files(&path).len(), 3);
        let _second = Database::open(&path).unwrap();
        for file in files(&path) {
            assert_eq!(mode(&file), 0o600, "{}", file.display());
        }
        assert_eq!(exposed_files(&path), Vec::new());
    }

    #[test]
    fn a_mode_with_only_one_wide_bit_is_tightened() {
        for wide in [0o640, 0o604, 0o660, 0o602, 0o610, 0o601, 0o677] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("app.sqlite3");
            std::fs::write(&path, b"").unwrap();
            set_mode(&path, wide);
            tighten(&path);
            assert_eq!(mode(&path), 0o600, "{wide:o}");
        }
    }

    #[test]
    fn a_file_that_is_owner_only_already_is_left_alone() {
        for narrow in [0o600, 0o400, 0o700, 0o200] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("app.sqlite3");
            std::fs::write(&path, b"").unwrap();
            set_mode(&path, narrow);
            tighten(&path);
            assert_eq!(mode(&path), narrow, "{narrow:o}");
            assert_eq!(exposed_files(&path), Vec::new(), "{narrow:o}");
        }
    }

    #[test]
    fn creating_a_private_file_does_not_touch_an_existing_one() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("app.sqlite3");
        create_private(&path);
        assert_eq!(mode(&path), 0o600);
        std::fs::write(&path, b"content").unwrap();
        set_mode(&path, 0o644);
        create_private(&path);
        assert_eq!(std::fs::read(&path).unwrap(), b"content");
        assert_eq!(mode(&path), 0o644);
        // A directory that is not there: nothing is created, nothing fails.
        create_private(&dir.path().join("missing").join("app.sqlite3"));
        assert!(!dir.path().join("missing").exists());
    }

    #[test]
    fn exposed_files_lists_what_exists_with_its_mode() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("app.sqlite3");
        assert_eq!(exposed_files(&path), Vec::new());
        let [db, wal, shm] = files(&path);
        std::fs::write(&db, b"").unwrap();
        std::fs::write(&shm, b"").unwrap();
        set_mode(&db, 0o644);
        set_mode(&shm, 0o640);
        assert_eq!(
            exposed_files(&path),
            vec![
                ExposedFile {
                    path: db,
                    mode: 0o644
                },
                ExposedFile {
                    path: shm,
                    mode: 0o640
                },
            ]
        );
        assert!(!wal.exists());
    }
}
