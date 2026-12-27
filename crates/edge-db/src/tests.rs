use std::path::PathBuf;

use super::*;

fn key(byte: u8) -> PassKey {
    PassKey::new([byte; KEY_BYTES])
}

fn site(host: &str, public: bool, byte: u8) -> ProtectedSite {
    ProtectedSite {
        host: host.to_owned(),
        public,
        password: Some(password(byte)),
        once: None,
    }
}

fn password(byte: u8) -> Password {
    Password {
        hash: format!("hash {byte}"),
        version: PasswordVersion([byte; VERSION_BYTES]),
    }
}

/// As it is in the file: a key made at the time that is its number.
fn dated(byte: u8) -> DatedKey {
    DatedKey {
        key: key(byte),
        made_at: i64::from(byte),
    }
}

const MARK: Mark = Mark([5; MARK_BYTES]);

fn contents() -> Contents {
    Contents {
        mark: MARK,
        sites: vec![
            site("open.example.org", true, 1),
            site("home.example.org", false, 2),
        ],
        keys: vec![dated(7), dated(8)],
    }
}

fn directory() -> tempfile::TempDir {
    tempfile::tempdir().unwrap()
}

fn names(directory: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(directory)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

fn protection(byte: u8) -> Protection {
    Protection {
        password: Some(password(byte)),
        once: None,
        signs: key(8),
        keys: vec![key(8), key(7)],
    }
}

#[test]
fn each_side_finds_its_sites() {
    let dir = directory();
    write(dir.path(), &contents()).unwrap();
    let find = |side, host| find(dir.path(), side, host).unwrap();
    assert_eq!(find(Side::Lan, "open.example.org"), Some(protection(1)));
    assert_eq!(
        find(Side::Internet, "open.example.org"),
        Some(protection(1))
    );
    assert_eq!(find(Side::Lan, "home.example.org"), Some(protection(2)));
    assert_eq!(find(Side::Internet, "home.example.org"), None);
    for host in [
        "",
        "never.example.org",
        "OPEN.example.org",
        "open.example.org.",
        "%",
    ] {
        assert_eq!(find(Side::Lan, host), None, "{host}");
        assert_eq!(find(Side::Internet, host), None, "{host}");
    }
    check(dir.path()).unwrap();
}

#[test]
fn a_text_that_can_be_read_once_is_found_with_and_without_a_password() {
    let dir = directory();
    let id = ReadId::from_bytes([9; READ_ID_BYTES]);
    let text = |host: &str, password, once| ProtectedSite {
        host: host.to_owned(),
        public: true,
        password,
        once: Some(once),
    };
    let contents = Contents {
        mark: MARK,
        sites: vec![
            text("a.example.org", None, Once::Unread(id)),
            text("b.example.org", Some(password(3)), Once::Unread(id)),
            text("c.example.org", None, Once::Read),
            text("d.example.org", None, Once::Unknown),
            text("e.example.org", Some(password(3)), Once::Unknown),
        ],
        keys: vec![dated(1)],
    };
    write(dir.path(), &contents).unwrap();
    assert_eq!(read(dir.path()).unwrap(), contents);
    for site in &contents.sites {
        let found = find(dir.path(), Side::Internet, &site.host)
            .unwrap()
            .unwrap();
        assert_eq!(
            (found.password, found.once),
            (site.password.clone(), site.once)
        );
    }
    // Neither a password nor anything else to decide about.
    let nothing = Contents {
        sites: vec![ProtectedSite {
            once: None,
            ..text("f.example.org", None, Once::Read)
        }],
        ..contents
    };
    assert!(matches!(
        write(dir.path(), &nothing),
        Err(EdgeDbError::Sqlite(_))
    ));
}

/// Whoever writes a state that says two things gets an error, and no file from which somebody could read the id.
#[test]
fn a_text_that_nobody_knows_about_has_no_id_in_the_file() {
    let dir = directory();
    write(dir.path(), &contents()).unwrap();
    let conn = Connection::open(dir.path().join(FILE_NAME)).unwrap();
    let insert = |once: bool, id: Option<[u8; READ_ID_BYTES]>| {
        conn.execute(
            "INSERT INTO protected_sites (host, is_public, password_hash, password_version, read_once, read_id, read_unknown)
             VALUES ('x.example.org', 1, 'a hash', zeroblob(16), ?1, ?2, 1)",
            params![once, id],
        )
    };
    assert!(insert(false, None).is_err());
    assert!(insert(true, Some([0; READ_ID_BYTES])).is_err());
    assert_eq!(insert(true, None).unwrap(), 1);
    drop(conn);
    let found = find(dir.path(), Side::Internet, "x.example.org")
        .unwrap()
        .unwrap();
    assert_eq!(found.once, Some(Once::Unknown));
}

/// After an update the file is that of another build, and still says which one it is.
#[test]
fn the_mark_can_be_read_whatever_the_format() {
    let dir = directory();
    assert_eq!(mark_of(dir.path()).unwrap(), None);
    write(dir.path(), &contents()).unwrap();
    let conn = Connection::open(dir.path().join(FILE_NAME)).unwrap();
    conn.execute_batch("PRAGMA user_version = 2; DROP TABLE protected_sites;")
        .unwrap();
    drop(conn);
    assert!(matches!(read(dir.path()), Err(EdgeDbError::Format(2))));
    assert_eq!(mark_of(dir.path()).unwrap(), Some(MARK));
    fs::write(dir.path().join(FILE_NAME), "no database").unwrap();
    assert!(mark_of(dir.path()).unwrap_err().is_damaged());
    // An empty file is a database without tables.
    fs::write(dir.path().join(FILE_NAME), "").unwrap();
    assert!(mark_of(dir.path()).unwrap_err().is_damaged());
    // What is in the way of reading says nothing about what is there.
    fs::remove_file(dir.path().join(FILE_NAME)).unwrap();
    fs::create_dir(dir.path().join(FILE_NAME)).unwrap();
    assert!(!mark_of(dir.path()).unwrap_err().is_damaged());
    let gone = mark_of(&dir.path().join("missing")).unwrap_err();
    assert!(matches!(gone, EdgeDbError::Io(_)) && !gone.is_damaged());
    // Nor does something else where the directory should be.
    #[cfg(unix)]
    {
        let file = dir.path().join("file");
        fs::write(&file, "x").unwrap();
        assert!(matches!(mark_of(&file), Err(EdgeDbError::Io(_))));
    }
}

#[test]
fn a_new_file_replaces_the_old_one_as_a_whole() {
    let dir = directory();
    write(dir.path(), &contents()).unwrap();
    // A reader that is in the middle of the old one goes on with it.
    let reader = open(dir.path()).unwrap();
    // A writer was cut off.
    fs::write(dir.path().join(NEW_FILE_NAME), "half of a file").unwrap();
    let next = Contents {
        mark: MARK,
        sites: vec![site("home.example.org", true, 3)],
        keys: vec![dated(9)],
    };
    write(dir.path(), &next).unwrap();
    assert_eq!(names(dir.path()), [FILE_NAME]);
    let count: i64 = reader
        .query_row("SELECT count(*) FROM protected_sites", [], |row| row.get(0))
        .unwrap();
    assert_eq!(count, 2);
    assert_eq!(
        find(dir.path(), Side::Lan, "open.example.org").unwrap(),
        None
    );
    let found = find(dir.path(), Side::Internet, "home.example.org")
        .unwrap()
        .unwrap();
    assert_eq!((found.signs, found.keys), (key(9), vec![key(9)]));
}

#[test]
fn a_write_that_fails_leaves_the_old_file() {
    let dir = directory();
    write(dir.path(), &contents()).unwrap();
    let twice = Contents {
        mark: MARK,
        sites: vec![
            site("a.example.org", true, 1),
            site("a.example.org", true, 2),
        ],
        keys: vec![dated(1)],
    };
    assert!(matches!(
        write(dir.path(), &twice),
        Err(EdgeDbError::Sqlite(_))
    ));
    assert_eq!(names(dir.path()), [FILE_NAME], "nothing is left behind");
    let without_key = Contents {
        mark: MARK,
        sites: Vec::new(),
        keys: Vec::new(),
    };
    assert!(matches!(
        write(dir.path(), &without_key),
        Err(EdgeDbError::NoKey)
    ));
    assert!(
        find(dir.path(), Side::Lan, "open.example.org")
            .unwrap()
            .is_some()
    );
    // Something in the way that is no file.
    fs::create_dir(dir.path().join(NEW_FILE_NAME)).unwrap();
    assert!(matches!(
        write(dir.path(), &contents()),
        Err(EdgeDbError::Io(_))
    ));
    assert!(matches!(
        write(&dir.path().join("missing"), &contents()),
        Err(EdgeDbError::Io(_))
    ));
}

#[test]
fn the_app_reads_what_it_wrote() {
    let dir = directory();
    write(dir.path(), &contents()).unwrap();
    let mut by_host = contents();
    by_host.sites.reverse();
    assert_eq!(read(dir.path()).unwrap(), by_host);
    remove(dir.path()).unwrap();
    assert!(matches!(read(dir.path()), Err(EdgeDbError::Missing)));
    remove(dir.path()).unwrap();
    assert_eq!(names(dir.path()), Vec::<String>::new());
}

#[test]
fn what_cannot_be_removed_or_replaced_is_an_error() {
    let dir = directory();
    let place = dir.path().join(FILE_NAME);
    fs::create_dir(&place).unwrap();
    fs::write(place.join("x"), "").unwrap();
    assert!(remove(dir.path()).is_err());
    assert!(matches!(
        write(dir.path(), &contents()),
        Err(EdgeDbError::Io(_))
    ));
    assert_eq!(names(dir.path()), [FILE_NAME], "nothing is left behind");
}

#[cfg(unix)]
#[test]
fn only_a_directory_that_is_there_can_be_settled() {
    let dir = directory();
    settle(dir.path()).unwrap();
    assert!(settle(&dir.path().join("missing")).is_err());
}

/// Writes a file, changes it, and says what a reader makes of it.
fn read_after(change: &str) -> EdgeDbError {
    let dir = directory();
    write(dir.path(), &contents()).unwrap();
    let conn = Connection::open(dir.path().join(FILE_NAME)).unwrap();
    conn.execute_batch(change).unwrap();
    drop(conn);
    // Whoever writes it anew reads it with the same rules.
    assert_eq!(
        read(dir.path()).unwrap_err().to_string(),
        check(dir.path()).unwrap_err().to_string()
    );
    check(dir.path()).unwrap_err()
}

#[test]
fn a_file_that_cannot_be_used_is_an_error() {
    assert!(matches!(
        read_after("PRAGMA user_version = 1"),
        EdgeDbError::Format(1)
    ));
    assert!(matches!(
        read_after("PRAGMA user_version = 0"),
        EdgeDbError::Format(0)
    ));
    assert!(matches!(
        read_after("DELETE FROM pass_keys"),
        EdgeDbError::NoKey
    ));
    assert!(matches!(
        read_after("DROP TABLE protected_sites"),
        EdgeDbError::Sqlite(_)
    ));
    let dir = directory();
    assert!(matches!(check(dir.path()), Err(EdgeDbError::Missing)));
    assert_eq!(
        names(dir.path()),
        Vec::<String>::new(),
        "a reader makes no file"
    );
    for damaged in [
        "",
        "this is not a database, and it is long enough to be looked at by SQLite, which reads 100 bytes first",
    ] {
        fs::write(dir.path().join(FILE_NAME), damaged).unwrap();
        assert!(check(dir.path()).is_err());
    }
}

#[test]
fn a_reader_cannot_write() {
    let dir = directory();
    write(dir.path(), &contents()).unwrap();
    let conn = open(dir.path()).unwrap();
    assert!(conn.execute("DELETE FROM protected_sites", []).is_err());
    let trusted: i64 = conn
        .query_row("PRAGMA trusted_schema", [], |row| row.get(0))
        .unwrap();
    assert_eq!(trusted, 0);
    let checked: i64 = conn
        .query_row("PRAGMA cell_size_check", [], |row| row.get(0))
        .unwrap();
    assert_eq!(checked, 1);
}

#[cfg(unix)]
#[test]
fn the_file_is_no_link_and_the_directory_may_be_one() {
    let dir = directory();
    let real = dir.path().join("real");
    fs::create_dir(&real).unwrap();
    write(&real, &contents()).unwrap();
    let link = dir.path().join("link");
    std::os::unix::fs::symlink(&real, &link).unwrap();
    check(&link).unwrap();
    let planted = dir.path().join("planted");
    fs::create_dir(&planted).unwrap();
    std::os::unix::fs::symlink(real.join(FILE_NAME), planted.join(FILE_NAME)).unwrap();
    assert!(matches!(check(&planted), Err(EdgeDbError::Sqlite(_))));
    // The one that is being written neither.
    assert!(open_new(&planted.join(FILE_NAME)).is_err());
    let real = real.canonicalize().unwrap();
    assert!(open_new(&real.join(FILE_NAME)).is_ok());
    // Writing goes through the link of a directory.
    write(&link, &contents()).unwrap();
}

/// The acceptance criterion of #104: no accounts, sessions or credentials.
#[test]
fn the_file_holds_these_columns_and_no_others() {
    let dir = directory();
    write(dir.path(), &contents()).unwrap();
    let conn = open(dir.path()).unwrap();
    let mut statement = conn
        .prepare(
            "SELECT tables.name || '.' || columns.name FROM sqlite_schema AS tables, pragma_table_info(tables.name) AS columns
             ORDER BY 1",
        )
        .unwrap();
    let columns: Vec<String> = statement
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(
        columns,
        [
            "file_mark.mark",
            "pass_keys.id",
            "pass_keys.key",
            "pass_keys.made_at",
            "protected_sites.host",
            "protected_sites.is_public",
            "protected_sites.password_hash",
            "protected_sites.password_version",
            "protected_sites.read_id",
            "protected_sites.read_once",
            "protected_sites.read_unknown",
        ]
    );
}

#[cfg(unix)]
#[test]
fn the_group_reads_the_file_and_nobody_else() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = directory();
    write(dir.path(), &contents()).unwrap();
    let path: PathBuf = dir.path().join(FILE_NAME);
    let mode = fs::metadata(path).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o640);
}

#[cfg(unix)]
fn group_of(path: &Path) -> u32 {
    use std::os::unix::fs::MetadataExt as _;
    fs::metadata(path).unwrap().gid()
}

/// A group that whoever runs the tests is in, other than the one of new files. Without root there is no other way to get one.
#[cfg(unix)]
fn another_group() -> u32 {
    let own = group_of(directory().path());
    let said = std::process::Command::new("id").arg("-G").output().unwrap();
    String::from_utf8(said.stdout)
        .unwrap()
        .split_whitespace()
        .map(|group| group.parse().unwrap())
        .find(|group| *group != own)
        .expect("whoever runs this test has to be in a second group")
}

/// #104: the file is for the group of its directory, which is the one of `edge` and not the one of `app`.
#[cfg(unix)]
#[test]
fn the_file_gets_the_group_of_its_directory() {
    let dir = directory();
    let path = dir.path().join(FILE_NAME);
    assert!(!has_its_group(dir.path()), "there is none");
    write(dir.path(), &contents()).unwrap();
    assert!(has_its_group(dir.path()));
    let other = another_group();
    std::os::unix::fs::chown(dir.path(), None, Some(other)).unwrap();
    assert!(!has_its_group(dir.path()));
    write(dir.path(), &contents()).unwrap();
    assert_eq!(group_of(&path), other);
    assert!(has_its_group(dir.path()));
}

/// `/` belongs to root, and whoever runs the tests is not in that group.
#[cfg(unix)]
#[test]
fn a_group_that_the_writer_is_not_in_is_named() {
    let dir = directory();
    let file = fs::File::create(dir.path().join("file")).unwrap();
    let error = share(&file, Path::new("/")).unwrap_err();
    assert!(matches!(error, EdgeDbError::ForeignGroup(0)));
    assert_eq!(
        error.to_string(),
        "its directory belongs to the group 0, and app is not in that group: give app this group as an additional one (docs/EDGE.md)"
    );
    assert!(matches!(
        share(&file, &dir.path().join("gone")),
        Err(EdgeDbError::Io(_))
    ));
}

/// What an operator sees who did not give `edge` its group: which one it needs.
#[cfg(unix)]
#[test]
fn a_file_that_nobody_lets_us_read_says_whose_it_is() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = directory();
    write(dir.path(), &contents()).unwrap();
    let file = dir.path().join(FILE_NAME);
    let mode = |path: &Path, bits| {
        fs::set_permissions(path, fs::Permissions::from_mode(bits)).unwrap();
    };
    let group = group_of(dir.path());
    let hint = "edge has to run with the group of the directory, and app gives it to the file at its start (docs/EDGE.md)";
    mode(&file, 0o040);
    mode(dir.path(), 0o750);
    assert_eq!(
        check(dir.path()).unwrap_err().to_string(),
        format!(
            "no permission to read it: the directory belongs to the group {group} (mode 750), the file to the group {group} (mode 040). {hint}"
        )
    );
    mode(dir.path(), 0o050);
    let hidden = check(dir.path());
    mode(dir.path(), 0o700);
    assert_eq!(
        hidden.unwrap_err().to_string(),
        format!(
            "no permission to read it: the directory belongs to the group {group} (mode 050), the file to a group that cannot be seen from here. {hint}"
        )
    );
}

/// `edge` has its directory from a mount that it cannot write to, and `app` may be down.
#[cfg(unix)]
#[test]
fn a_directory_without_write_permission_is_enough_for_a_reader() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = directory();
    write(dir.path(), &contents()).unwrap();
    let mode = |bits| fs::set_permissions(dir.path(), fs::Permissions::from_mode(bits)).unwrap();
    mode(0o500);
    let found = find(dir.path(), Side::Internet, "open.example.org");
    mode(0o700);
    assert_eq!(found.unwrap(), Some(protection(1)));
}

#[test]
fn the_messages_name_no_site() {
    assert_eq!(EdgeDbError::NoKey.to_string(), "the file has no key");
    assert_eq!(
        EdgeDbError::Missing.to_string(),
        "there is no file; app writes it at its start"
    );
    assert_eq!(
        EdgeDbError::Format(5).to_string(),
        "the file has format 5, this build reads 4"
    );
    assert_eq!(
        EdgeDbError::Io(io::Error::other("full")).to_string(),
        "file system: full"
    );
    let dir = directory();
    let twice = Contents {
        mark: MARK,
        sites: vec![
            site("secret-name.example.org", true, 1),
            site("secret-name.example.org", true, 2),
        ],
        keys: vec![dated(1)],
    };
    let error = write(dir.path(), &twice).unwrap_err();
    assert!(error.to_string().starts_with("sqlite: "));
    assert!(!format!("{error} {error:?}").contains("secret-name"));
}
