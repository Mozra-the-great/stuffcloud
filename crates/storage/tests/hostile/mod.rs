//! Somebody else has put links, pipes and names of their own into the store, or swaps them while it works.
//! Nothing outside may be read, written, listed or deleted.

use std::ffi::OsStr;
use std::fs;
use std::os::unix::ffi::OsStrExt as _;
use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _, symlink};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use stuffcloud_storage::{
    DEFAULT_GRACE, DraftId, FsStorage, Limits, SiteKey, StorageBackend as _, StorageError, Tree,
};
use tempfile::TempDir;

use crate::contract::{Backend, all, draft, filled, get, path, put, site};

const SECRET: &[u8] = b"outside";

struct World {
    backend: Backend,
    store: PathBuf,
    outside: PathBuf,
    _dir: TempDir,
}

/// A store next to a directory it must not touch.
async fn world() -> World {
    let dir = tempfile::tempdir().unwrap();
    let (store, outside) = (dir.path().join("store"), dir.path().join("outside"));
    fs::create_dir(&store).unwrap();
    fs::create_dir_all(outside.join("inner")).unwrap();
    fs::write(outside.join("secret"), SECRET).unwrap();
    fs::write(outside.join("inner/secret"), SECRET).unwrap();
    let backend = FsStorage::open(&store, Duration::ZERO).await.unwrap();
    World {
        backend: Arc::new(backend),
        store,
        outside,
        _dir: dir,
    }
}

impl World {
    fn draft(&self, id: &DraftId) -> PathBuf {
        self.store.join(".work/drafts").join(id.as_str())
    }

    fn live(&self) -> PathBuf {
        self.store.join("example.com/site")
    }

    fn assert_outside_is_untouched(&self) {
        let mut names: Vec<_> = fs::read_dir(&self.outside)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        names.sort();
        assert_eq!(names, ["inner", "secret"]);
        assert_eq!(fs::read_dir(self.outside.join("inner")).unwrap().count(), 1);
        for name in ["secret", "inner/secret"] {
            assert_eq!(fs::read(self.outside.join(name)).unwrap(), SECRET);
            let metadata = fs::metadata(self.outside.join(name)).unwrap();
            assert_eq!(metadata.mode() & 0o777, 0o644 & !umask());
        }
    }
}

/// The umask, read from a file made without asking for a mode.
fn umask() -> u32 {
    let file = tempfile::tempdir().unwrap();
    let name = file.path().join("x");
    fs::write(&name, "").unwrap();
    0o666 & !fs::metadata(&name).unwrap().mode()
}

fn is_foreign<T: std::fmt::Debug>(result: Result<T, StorageError>, expected: &str) {
    match result {
        Err(StorageError::Foreign { path }) => assert_eq!(path, expected),
        other => panic!("{expected}: {other:?}"),
    }
}

fn pipe(at: &Path) {
    rustix::fs::mknodat(
        rustix::fs::CWD,
        at,
        rustix::fs::FileType::Fifo,
        rustix::fs::Mode::from_bits_truncate(0o600),
        0,
    )
    .unwrap();
}

/// Everything that is no plain file, at `at`.
fn plant(kind: &str, world: &World, at: &Path) {
    match kind {
        "link to a file" => symlink(world.outside.join("secret"), at).unwrap(),
        "link to a directory" => symlink(world.outside.join("inner"), at).unwrap(),
        "link to nothing" => symlink("nowhere", at).unwrap(),
        "link inside the tree" => symlink("index.html", at).unwrap(),
        "link to a device" => symlink("/dev/zero", at).unwrap(),
        "hard link" => fs::hard_link(world.outside.join("secret"), at).unwrap(),
        "pipe" => pipe(at),
        "socket" => drop(std::os::unix::net::UnixListener::bind(at).unwrap()),
        other => panic!("{other}"),
    }
}

const PLANTED: [&str; 8] = [
    "link to a file",
    "link to a directory",
    "link to nothing",
    "link inside the tree",
    "link to a device",
    "hard link",
    "pipe",
    "socket",
];

#[tokio::test]
async fn what_is_no_plain_file_is_never_read_or_published() {
    for kind in PLANTED {
        let world = world().await;
        let backend = &world.backend;
        let id = filled(backend, &[("index.html", b"x"), ("d/a", b"x")]).await;
        plant(kind, &world, &world.draft(&id).join("d/bad"));
        let tree = Tree::Draft(id.clone());
        is_foreign(get(backend, &tree, "d/bad").await, "d/bad");
        is_foreign(backend.stat(&tree, &path("d/bad")).await, "d/bad");
        is_foreign(backend.list(&tree).await, "d/bad");
        is_foreign(backend.usage(&tree).await, "d/bad");
        let key = site("site");
        is_foreign(backend.publish(&id, &key, Limits::NONE).await, "d/bad");
        assert!(backend.sites().await.unwrap().is_empty(), "{kind}");
        assert_eq!(get(backend, &tree, "d/a").await.unwrap(), b"x");

        // Planted into a site that is served, it is not read here either.
        fs::remove_file(world.draft(&id).join("d/bad")).unwrap();
        let _done = backend.publish(&id, &key, Limits::NONE).await.unwrap();
        plant(kind, &world, &world.live().join("bad"));
        let tree = Tree::Site(key.clone());
        is_foreign(get(backend, &tree, "bad").await, "bad");
        is_foreign(backend.usage(&tree).await, "bad");

        // It goes with the tree; what it points to stays.
        backend.remove(&key).await.unwrap();
        backend.sweep().await.unwrap();
        assert!(!world.live().exists());
        world.assert_outside_is_untouched();
    }
}

#[tokio::test]
async fn a_link_instead_of_a_directory_leads_nowhere() {
    let world = world().await;
    let backend = &world.backend;
    let id = filled(backend, &[("d/a", b"x"), ("e/a", b"x")]).await;
    let tree = Tree::Draft(id.clone());
    let folder = world.draft(&id).join("d");
    fs::remove_dir_all(&folder).unwrap();
    symlink(world.outside.join("inner"), &folder).unwrap();
    is_foreign(get(backend, &tree, "d/secret").await, "d/secret");
    is_foreign(put(backend, &id, "d/new", b"x").await, "d/new");
    is_foreign(backend.delete(&id, &path("d/a")).await, "d");
    world.assert_outside_is_untouched();
    backend.discard(&id).await.unwrap();
    world.assert_outside_is_untouched();
}

#[tokio::test]
async fn a_put_writes_through_no_link() {
    let world = world().await;
    let backend = &world.backend;
    for kind in ["link to a file", "hard link"] {
        let id = filled(backend, &[("a", b"x")]).await;
        let name = world.draft(&id).join("a");
        fs::remove_file(&name).unwrap();
        plant(kind, &world, &name);
        // The name is replaced, not what it stands for.
        let _size = put(backend, &id, "a", b"new").await.unwrap();
        assert_eq!(
            all(backend, &Tree::Draft(id)).await,
            [("a".to_owned(), b"new".to_vec())]
        );
        world.assert_outside_is_untouched();
    }
}

#[tokio::test]
async fn a_link_instead_of_a_site_or_a_site_base_leads_nowhere() {
    let world = world().await;
    let backend = &world.backend;
    let key = site("site");
    let id = filled(backend, &[("a", b"x")]).await;

    symlink(&world.outside, world.store.join("example.com")).unwrap();
    is_foreign(
        backend.publish(&id, &key, Limits::NONE).await,
        "example.com",
    );
    is_foreign(backend.usage(&Tree::Site(key.clone())).await, "example.com");
    is_foreign(backend.remove(&key).await, "example.com");
    is_foreign(backend.unpublish(&key, &draft()).await, "example.com");
    assert!(backend.sites().await.unwrap().is_empty());
    fs::remove_file(world.store.join("example.com")).unwrap();

    fs::create_dir(world.store.join("example.com")).unwrap();
    symlink(world.outside.join("inner"), world.live()).unwrap();
    let place = "example.com/site";
    is_foreign(backend.publish(&id, &key, Limits::NONE).await, place);
    is_foreign(backend.usage(&Tree::Site(key.clone())).await, place);
    is_foreign(backend.unpublish(&key, &draft()).await, place);
    assert!(backend.sites().await.unwrap().is_empty());
    // Removing it takes the link away.
    backend.remove(&key).await.unwrap();
    backend.sweep().await.unwrap();
    assert!(fs::symlink_metadata(world.live()).is_err());

    fs::write(world.live(), "a file").unwrap();
    is_foreign(backend.publish(&id, &key, Limits::NONE).await, place);
    backend.remove(&key).await.unwrap();
    let _done = backend.publish(&id, &key, Limits::NONE).await.unwrap();
    world.assert_outside_is_untouched();
}

#[tokio::test]
async fn a_link_instead_of_a_draft_is_no_draft() {
    let world = world().await;
    let backend = &world.backend;
    let id = draft();
    symlink(&world.outside, world.draft(&id)).unwrap();
    is_foreign(backend.usage(&Tree::Draft(id.clone())).await, id.as_str());
    is_foreign(put(backend, &id, "secret", b"x").await, id.as_str());
    is_foreign(
        backend.publish(&id, &site("site"), Limits::NONE).await,
        id.as_str(),
    );
    assert!(matches!(
        backend.create(&id).await,
        Err(StorageError::DraftExists)
    ));
    backend.discard(&id).await.unwrap();
    assert!(backend.drafts().await.unwrap().is_empty());
    world.assert_outside_is_untouched();
}

#[tokio::test]
async fn the_directories_of_the_store_are_no_links() {
    for name in [
        ".work",
        ".work/drafts",
        ".work/moved",
        ".work/trash",
        ".work/lock",
    ] {
        let dir = tempfile::tempdir().unwrap();
        let (store, outside) = (dir.path().join("store"), dir.path().join("outside"));
        fs::create_dir(&outside).unwrap();
        fs::create_dir_all(store.join(name).parent().unwrap()).unwrap();
        symlink(&outside, store.join(name)).unwrap();
        let last = name.rsplit('/').next().unwrap();
        is_foreign(FsStorage::open(&store, Duration::ZERO).await, last);
        assert_eq!(fs::read_dir(&outside).unwrap().count(), 0);
    }
    // Of the parts nothing is ever kept, so whatever is there makes way.
    let dir = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    fs::write(outside.path().join("a"), "x").unwrap();
    fs::create_dir(dir.path().join(".work")).unwrap();
    symlink(outside.path(), dir.path().join(".work/parts")).unwrap();
    let _storage = FsStorage::open(dir.path(), Duration::ZERO).await.unwrap();
    assert!(outside.path().join("a").exists());
    let parts = fs::symlink_metadata(dir.path().join(".work/parts")).unwrap();
    assert!(parts.is_dir());
}

#[tokio::test]
async fn names_no_upload_can_have_are_foreign() {
    let bad: [&[u8]; 7] = [
        b".hidden",
        b"a\\b",
        b"nul.txt",
        b"new\nline",
        b"\xff\xfe",
        // Decomposed: a request for the composed name would not find it.
        b"cafe\xcc\x81",
        b"end ",
    ];
    for name in bad {
        let world = world().await;
        let backend = &world.backend;
        let id = filled(backend, &[("d/a", b"x")]).await;
        fs::write(world.draft(&id).join("d").join(OsStr::from_bytes(name)), "").unwrap();
        let text = format!("d/{}", String::from_utf8_lossy(name));
        is_foreign(backend.list(&Tree::Draft(id.clone())).await, &text);
        is_foreign(
            backend.publish(&id, &site("site"), Limits::NONE).await,
            &text,
        );
        backend.discard(&id).await.unwrap();
        assert!(!world.draft(&id).exists());
        assert_eq!(trash(&world), 0);
    }
    // Two names no draft can hold together.
    let world = world().await;
    let id = filled(&world.backend, &[("a", b"x")]).await;
    fs::write(world.draft(&id).join("A"), "").unwrap();
    let error = world.backend.usage(&Tree::Draft(id)).await.unwrap_err();
    assert!(matches!(error, StorageError::Foreign { .. }));
}

fn trash(world: &World) -> usize {
    fs::read_dir(world.store.join(".work/trash"))
        .unwrap()
        .count()
}

#[tokio::test]
async fn a_tree_deeper_than_any_upload_is_refused_and_deleted() {
    let world = world().await;
    let backend = &world.backend;
    let id = filled(backend, &[("a", b"x")]).await;
    let mut deep = world.draft(&id);
    for _ in 0..300 {
        deep.push("d");
    }
    fs::create_dir_all(&deep).unwrap();
    fs::write(deep.join("f"), "").unwrap();
    symlink(&world.outside, deep.join("link")).unwrap();
    let error = backend
        .publish(&id, &site("site"), Limits::NONE)
        .await
        .unwrap_err();
    assert!(matches!(error, StorageError::Foreign { .. }));
    backend.discard(&id).await.unwrap();
    assert_eq!(trash(&world), 0);
    world.assert_outside_is_untouched();
}

#[tokio::test]
async fn other_things_in_the_root_are_left_alone() {
    let world = world().await;
    let backend = &world.backend;
    for name in ["lost+found/x", "Example.com/site", "example.com/Site"] {
        fs::create_dir_all(world.store.join(name)).unwrap();
    }
    fs::create_dir(world.store.join(OsStr::from_bytes(b"\xff"))).unwrap();
    fs::create_dir(
        world
            .store
            .join("example.com")
            .join(OsStr::from_bytes(b"\xff")),
    )
    .unwrap();
    fs::write(world.store.join("example.org"), "a file").unwrap();
    fs::write(world.store.join("example.com/file"), "a file").unwrap();
    fs::create_dir(world.store.join(".work/drafts/notes")).unwrap();
    assert!(backend.sites().await.unwrap().is_empty());
    assert!(backend.drafts().await.unwrap().is_empty());
    let id = filled(backend, &[("a", b"x")]).await;
    let _done = backend
        .publish(&id, &site("site"), Limits::NONE)
        .await
        .unwrap();
    assert_eq!(backend.sites().await.unwrap(), [site("site")]);
    backend.sweep().await.unwrap();
    assert!(world.store.join("lost+found/x").exists());
    assert!(world.store.join("example.org").exists());
}

fn mode(path: &Path) -> u32 {
    fs::symlink_metadata(path).unwrap().mode() & 0o7777
}

#[tokio::test]
async fn nobody_but_the_group_reads_and_nothing_is_executable() {
    let world = world().await;
    let backend = &world.backend;
    let id = filled(backend, &[("d/a.sh", b"#!/bin/sh"), ("d/e/b", b"x")]).await;
    assert_eq!(mode(&world.store.join(".work")), 0o700);
    for name in ["drafts", "parts", "moved", "trash"] {
        assert_eq!(mode(&world.store.join(".work").join(name)), 0o700, "{name}");
    }
    // Somebody loosens what is there already.
    let set =
        |name: PathBuf, mode| fs::set_permissions(name, fs::Permissions::from_mode(mode)).unwrap();
    set(world.draft(&id), 0o777);
    set(world.draft(&id).join("d/e"), 0o2777);
    set(world.draft(&id).join("d/a.sh"), 0o4755);
    let _done = backend
        .publish(&id, &site("site"), Limits::NONE)
        .await
        .unwrap();
    for (name, expected) in [
        ("", 0o750),
        ("..", 0o750),
        ("d", 0o750),
        ("d/e", 0o750),
        ("d/a.sh", 0o640),
        ("d/e/b", 0o640),
    ] {
        assert_eq!(mode(&world.live().join(name)), expected, "{name}");
    }
}

#[tokio::test]
async fn the_store_belongs_to_one_process() {
    let dir = tempfile::tempdir().unwrap();
    let first = FsStorage::open(dir.path(), DEFAULT_GRACE).await.unwrap();
    let id = draft();
    first.create(&id).await.unwrap();
    let error = FsStorage::open(dir.path(), DEFAULT_GRACE)
        .await
        .unwrap_err();
    assert!(matches!(error, StorageError::InUse));
    drop(first);
    let again = FsStorage::open(dir.path(), DEFAULT_GRACE).await.unwrap();
    assert_eq!(again.drafts().await.unwrap(), [id]);

    let missing = dir.path().join("missing");
    let error = FsStorage::open(&missing, DEFAULT_GRACE).await.unwrap_err();
    assert!(matches!(error, StorageError::Io { .. }));
    assert!(!missing.exists());
}

/// Somebody swaps a directory for a link to the outside, as fast as they can, while files go in and out.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_directory_that_becomes_a_link_while_it_is_used_leads_nowhere() {
    let world = world().await;
    let backend = &world.backend;
    let id = filled(backend, &[("d/secret", b"inside")]).await;
    let tree = Tree::Draft(id.clone());
    let stop = Arc::new(AtomicBool::new(false));
    let attacker = std::thread::spawn({
        let (stop, folder) = (Arc::clone(&stop), world.draft(&id).join("d"));
        let (aside, link) = (world.store.join("aside"), world.store.join("link"));
        symlink(world.outside.join("inner"), &link).unwrap();
        move || {
            while !stop.load(Ordering::Relaxed) {
                // Either may find the directory in another state than the last round left it.
                let _ = fs::rename(&folder, &aside);
                let _ = fs::rename(&link, &folder);
                let _ = fs::rename(&folder, &link);
                let _ = fs::rename(&aside, &folder);
            }
        }
    });
    let mut read = 0;
    for round in 0..1500 {
        if let Ok(content) = get(backend, &tree, "d/secret").await {
            assert_eq!(content, b"inside");
            read += 1;
        }
        let _ = put(backend, &id, "d/new", b"new").await;
        if let Ok(files) = backend.list(&tree).await {
            assert!(files.iter().all(|file| file.size != 7));
        }
        if round % 2 == 0 {
            let _ = backend.delete(&id, &path("d/new")).await;
        }
    }
    stop.store(true, Ordering::Relaxed);
    attacker.join().unwrap();
    assert!(read > 0);
    world.assert_outside_is_untouched();
    backend.discard(&id).await.unwrap();
    world.assert_outside_is_untouched();
}

/// Whoever reads the files without asking the store, like the web server, finds a whole version at every
/// moment.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_web_server_always_finds_a_whole_version() {
    let dir = tempfile::tempdir().unwrap();
    let storage = FsStorage::open(dir.path(), DEFAULT_GRACE).await.unwrap();
    if !storage.replaces_in_one_step() {
        // The temporary directory is on a file system without the swap; what that means is tested with it
        // switched off (`fs_tests.rs`).
        return;
    }
    let backend: Backend = Arc::new(storage);
    let key = SiteKey::new("example.com", "site").unwrap();
    let publish = async |version: u32| {
        let content = version.to_string().into_bytes();
        let id = filled(&backend, &[("a", &content), ("d/b", &content)]).await;
        let _done = backend.publish(&id, &key, Limits::NONE).await.unwrap();
    };
    publish(0).await;
    let stop = Arc::new(AtomicBool::new(false));
    let readers: Vec<_> = (0..3)
        .map(|_| {
            let (stop, live) = (Arc::clone(&stop), dir.path().join("example.com/site"));
            std::thread::spawn(move || {
                let mut last = 0;
                while !stop.load(Ordering::Relaxed) {
                    // One request: the path is there, always, and never older than the one before.
                    let now: u32 = fs::read_to_string(live.join("d/b"))
                        .unwrap()
                        .parse()
                        .unwrap();
                    assert!(now >= last);
                    last = now;
                    // One version: everything in the directory belongs together.
                    let folder = fs::File::open(&live).unwrap();
                    let inside = |name| {
                        let file = rustix::fs::openat(
                            &folder,
                            name,
                            rustix::fs::OFlags::RDONLY,
                            rustix::fs::Mode::empty(),
                        )
                        .unwrap();
                        std::io::read_to_string(fs::File::from(file)).unwrap()
                    };
                    assert_eq!(inside("a"), inside("d/b"));
                }
                last
            })
        })
        .collect();
    for version in 1..=150 {
        publish(version).await;
    }
    stop.store(true, Ordering::Relaxed);
    for reader in readers {
        let _last = reader.join().unwrap();
    }
    // They stayed for whoever had started to read them, and are gone when that time is over.
    backend.sweep().await.unwrap();
    let left = fs::read_dir(dir.path().join(".work/trash"))
        .unwrap()
        .count();
    assert!(left > 0);
}
