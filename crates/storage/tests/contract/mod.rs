//! What every storage backend has to do, written against the trait alone.
//!
//! A backend runs the suite with [`contract!`](crate::contract) in a test file of its own; `filesystem.rs`
//! does it for the file system. Nothing here may use what only one backend has.

use std::io;
use std::num::NonZeroUsize;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};
use std::task::{Context, Poll};

use stuffcloud_core::path::SafeRelPath;
use stuffcloud_storage::{
    DraftId, LimitKind, Limits, SiteKey, StorageBackend, StorageError, StoreId, Tree, Usage,
};
use tokio::io::{AsyncRead, AsyncReadExt as _, AsyncWriteExt as _, ReadBuf};

/// Makes a test of every case. `$open` is an async function that returns a new, empty backend and
/// something that keeps it alive.
#[macro_export]
macro_rules! contract {
    ($open:path: $($case:ident)+) => {
        $(
            #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
            async fn $case() {
                let (backend, _guard) = $open().await;
                contract::$case(std::sync::Arc::new(backend)).await;
            }
        )+
    };
    ($open:path) => {
        $crate::contract!($open:
            files_come_back_as_they_were_sent
            a_draft_has_to_exist
            a_put_replaces_and_a_delete_repeats
            every_change_says_what_it_did
            a_name_is_free_again_after_a_delete
            names_that_collide_are_refused
            the_byte_limit_stops_the_stream
            the_limits_count_files_and_folders
            a_stream_that_breaks_off_changes_nothing
            a_put_that_is_given_up_leaves_nothing
            puts_at_once_all_arrive
            puts_at_once_share_the_limit
            puts_at_once_to_one_name_leave_one_of_them
            a_publish_makes_the_draft_the_site
            a_publish_replaces_everything
            a_publish_over_the_limit_changes_nothing
            a_site_can_go_offline_and_come_back
            a_removed_site_is_gone
            of_two_publishes_at_once_one_stays_whole
            a_put_that_ends_after_the_publish_does_not_reach_the_site
            drafts_and_sites_are_listed
            long_and_deep_paths_work
            many_files_work
            a_folder_becomes_the_draft
            a_forgotten_draft_is_as_it_was
            a_page_is_a_piece_of_the_list
            a_store_keeps_its_id
            a_sweep_takes_nothing_that_is_used
        );
    };
}

pub(crate) type Backend = Arc<dyn StorageBackend>;

static NEXT: AtomicU8 = AtomicU8::new(1);

pub(crate) fn draft() -> DraftId {
    let mut bytes = [7; 16];
    bytes[15] = NEXT.fetch_add(1, Ordering::Relaxed);
    DraftId::from_bytes(bytes)
}

pub(crate) fn site(name: &str) -> SiteKey {
    SiteKey::new("example.com", name).unwrap()
}

pub(crate) fn path(text: &str) -> SafeRelPath {
    SafeRelPath::parse(text).unwrap()
}

pub(crate) async fn put(
    backend: &Backend,
    draft: &DraftId,
    name: &str,
    content: &[u8],
) -> Result<u64, StorageError> {
    backend
        .put(draft, &path(name), Limits::NONE, &mut &*content)
        .await
        .map(|stored| stored.size)
}

pub(crate) async fn get(
    backend: &Backend,
    tree: &Tree,
    name: &str,
) -> Result<Vec<u8>, StorageError> {
    let mut object = backend.get(tree, &path(name)).await?;
    let mut content = Vec::new();
    let _read = object.reader.read_to_end(&mut content).await.unwrap();
    assert_eq!(object.size, count(content.len()));
    Ok(content)
}

/// Every file of a tree with its content.
pub(crate) async fn all(backend: &Backend, tree: &Tree) -> Vec<(String, Vec<u8>)> {
    let mut files = Vec::new();
    for entry in backend.list(tree).await.unwrap() {
        let content = get(backend, tree, entry.path.as_str()).await.unwrap();
        assert_eq!(entry.size, count(content.len()));
        files.push((entry.path.as_str().to_owned(), content));
    }
    files
}

pub(crate) async fn filled(backend: &Backend, files: &[(&str, &[u8])]) -> DraftId {
    let id = draft();
    backend.create(&id).await.unwrap();
    for (name, content) in files {
        let _size = put(backend, &id, name, content).await.unwrap();
    }
    id
}

fn owned(files: &[(&str, &[u8])]) -> Vec<(String, Vec<u8>)> {
    files
        .iter()
        .map(|(name, content)| ((*name).to_owned(), content.to_vec()))
        .collect()
}

fn bytes(limit: u64) -> Limits {
    Limits {
        bytes: limit,
        ..Limits::NONE
    }
}

/// A length as the store reports it.
fn count(length: usize) -> u64 {
    u64::try_from(length).unwrap()
}

async fn usage(backend: &Backend, tree: &Tree) -> (u64, u64, u64) {
    let usage = backend.usage(tree).await.unwrap();
    (usage.bytes, usage.files, usage.folders)
}

/// A stream without an end that counts what is taken from it.
struct Endless(Arc<AtomicU64>);

impl AsyncRead for Endless {
    fn poll_read(
        self: Pin<&mut Self>,
        _: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let room = buffer.remaining().min(1000);
        buffer.put_slice(&vec![b'x'; room]);
        let _before = self.0.fetch_add(count(room), Ordering::Relaxed);
        Poll::Ready(Ok(()))
    }
}

/// A stream that fails after its content.
struct Breaking<'a>(&'a [u8]);

impl AsyncRead for Breaking<'_> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        _: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        if self.0.is_empty() {
            return Poll::Ready(Err(io::ErrorKind::ConnectionReset.into()));
        }
        let (now, later) = self.0.split_at(self.0.len().min(buffer.remaining()));
        buffer.put_slice(now);
        self.0 = later;
        Poll::Ready(Ok(()))
    }
}

pub(crate) async fn files_come_back_as_they_were_sent(backend: Backend) {
    let id = filled(&backend, &[]).await;
    let tree = Tree::Draft(id.clone());
    assert_eq!(usage(&backend, &tree).await, (0, 0, 0));
    let mut total = 0;
    for size in [0, 1, 65_535, 65_536, 65_537, 300_000] {
        let content: Vec<u8> = (0..size)
            .map(|at| u8::try_from(at % 251).unwrap())
            .collect();
        let name = format!("a/{size}.bin");
        assert_eq!(put(&backend, &id, &name, &content).await.unwrap(), size);
        assert!(
            get(&backend, &tree, &name).await.unwrap() == content,
            "{size}"
        );
        let entry = backend.stat(&tree, &path(&name)).await.unwrap();
        assert_eq!((entry.path.as_str(), entry.size), (name.as_str(), size));
        total += size;
    }
    assert_eq!(usage(&backend, &tree).await, (total, 6, 1));

    // Sorted by the bytes of the whole path: `-` is before `/`.
    let _size = put(&backend, &id, "a-b", b"1").await.unwrap();
    let _size = put(&backend, &id, "Z", b"1").await.unwrap();
    let names: Vec<String> = backend
        .list(&tree)
        .await
        .unwrap()
        .into_iter()
        .map(|entry| entry.path.as_str().to_owned())
        .collect();
    let mut sorted = names.clone();
    sorted.sort();
    assert_eq!(names, sorted);
    assert_eq!(names[..2], ["Z", "a-b"]);

    for missing in ["b", "a", "a/x", "a/0.bin/x", "x/0.bin"] {
        let name = path(missing);
        let error = backend.get(&tree, &name).await.unwrap_err();
        assert!(matches!(error, StorageError::FileNotFound), "{missing}");
        let error = backend.stat(&tree, &name).await.unwrap_err();
        assert!(matches!(error, StorageError::FileNotFound), "{missing}");
    }
}

pub(crate) async fn a_draft_has_to_exist(backend: Backend) {
    let id = draft();
    let tree = Tree::Draft(id.clone());
    let missing = |error: StorageError| assert!(matches!(error, StorageError::DraftNotFound));
    missing(put(&backend, &id, "a", b"1").await.unwrap_err());
    missing(backend.delete(&id, &path("a")).await.unwrap_err());
    missing(backend.get(&tree, &path("a")).await.unwrap_err());
    missing(backend.stat(&tree, &path("a")).await.unwrap_err());
    missing(backend.list(&tree).await.unwrap_err());
    missing(backend.usage(&tree).await.unwrap_err());
    let site = site("site");
    missing(backend.publish(&id, &site, Limits::NONE).await.unwrap_err());
    assert_eq!(backend.sites().await.unwrap(), []);
    backend.discard(&id).await.unwrap();

    backend.create(&id).await.unwrap();
    let error = backend.create(&id).await.unwrap_err();
    assert!(matches!(error, StorageError::DraftExists));
    let _size = put(&backend, &id, "a", b"1").await.unwrap();
    backend.discard(&id).await.unwrap();
    missing(put(&backend, &id, "a", b"1").await.unwrap_err());
    missing(backend.usage(&tree).await.unwrap_err());

    let tree = Tree::Site(site);
    let missing = |error: StorageError| assert!(matches!(error, StorageError::SiteNotFound));
    missing(backend.get(&tree, &path("a")).await.unwrap_err());
    missing(backend.stat(&tree, &path("a")).await.unwrap_err());
    missing(backend.list(&tree).await.unwrap_err());
    missing(backend.usage(&tree).await.unwrap_err());
}

pub(crate) async fn a_put_replaces_and_a_delete_repeats(backend: Backend) {
    let id = filled(&backend, &[("a/b", b"long content"), ("c", b"1")]).await;
    let tree = Tree::Draft(id.clone());
    assert_eq!(put(&backend, &id, "a/b", b"new").await.unwrap(), 3);
    assert_eq!(
        all(&backend, &tree).await,
        owned(&[("a/b", b"new"), ("c", b"1")])
    );
    assert_eq!(usage(&backend, &tree).await, (4, 2, 1));
    for _ in 0..2 {
        let _changed = backend.delete(&id, &path("a/b")).await.unwrap();
        assert_eq!(all(&backend, &tree).await, owned(&[("c", b"1")]));
        assert_eq!(usage(&backend, &tree).await, (1, 1, 0));
    }
}

/// What each change did adds up to the usage of the draft, also when many run at once.
pub(crate) async fn every_change_says_what_it_did(backend: Backend) {
    let id = filled(&backend, &[("a/b", b"12345")]).await;
    let numbers = |usage: Usage| (usage.bytes, usage.files, usage.folders);
    let content = b"123";
    let stored = backend
        .put(&id, &path("a/c/d"), Limits::NONE, &mut &content[..])
        .await
        .unwrap();
    assert_eq!(stored.size, 3);
    assert_eq!(numbers(stored.change.before), (5, 1, 1));
    assert_eq!(numbers(stored.change.after), (8, 2, 2));
    let stored = backend
        .put(&id, &path("a/b"), Limits::NONE, &mut &content[..])
        .await
        .unwrap();
    assert_eq!(numbers(stored.change.before), (8, 2, 2));
    assert_eq!(numbers(stored.change.after), (6, 2, 2));
    let deleted = backend.delete(&id, &path("a/c/d")).await.unwrap();
    assert_eq!(numbers(deleted.before), (6, 2, 2));
    assert_eq!(numbers(deleted.after), (3, 1, 1));
    let again = backend.delete(&id, &path("a/c/d")).await.unwrap();
    assert_eq!(numbers(again.before), (3, 1, 1));
    assert_eq!(again.after, again.before);

    let mut tasks = Vec::new();
    for number in 0..12_usize {
        let (backend, id) = (Arc::clone(&backend), id.clone());
        tasks.push(tokio::spawn(async move {
            // Some of them replace what another one has stored.
            let name = path(&format!("n{}", number % 5));
            let content = vec![1; number];
            backend
                .put(&id, &name, Limits::NONE, &mut &content[..])
                .await
                .unwrap()
                .change
        }));
    }
    let (mut bytes, mut files) = (3_i128, 1_i128);
    for task in tasks {
        let change = task.await.unwrap();
        bytes += i128::from(change.after.bytes) - i128::from(change.before.bytes);
        files += i128::from(change.after.files) - i128::from(change.before.files);
    }
    let usage = backend.usage(&Tree::Draft(id)).await.unwrap();
    assert_eq!(
        (bytes, files),
        (i128::from(usage.bytes), i128::from(usage.files))
    );
}

pub(crate) async fn a_name_is_free_again_after_a_delete(backend: Backend) {
    let id = filled(&backend, &[("a/b/c", b"1"), ("a/d", b"2")]).await;
    let tree = Tree::Draft(id.clone());
    let _changed = backend.delete(&id, &path("a/b/c")).await.unwrap();
    // `a/b` is no directory any more, `a` still is.
    let _size = put(&backend, &id, "a/b", b"3").await.unwrap();
    assert!(put(&backend, &id, "a", b"4").await.is_err());
    let _changed = backend.delete(&id, &path("a/b")).await.unwrap();
    let _changed = backend.delete(&id, &path("a/d")).await.unwrap();
    let _size = put(&backend, &id, "A", b"5").await.unwrap();
    assert_eq!(all(&backend, &tree).await, owned(&[("A", b"5")]));
}

pub(crate) async fn names_that_collide_are_refused(backend: Backend) {
    let files: &[(&str, &[u8])] = &[
        ("Dir/File.txt", b"1"),
        ("caf\u{e9}.html", b"2"),
        ("stra\u{df}e", b"3"),
    ];
    let id = filled(&backend, files).await;
    let tree = Tree::Draft(id.clone());
    for (name, there) in [
        ("Dir/file.txt", "Dir/File.txt"),
        ("dir/other.txt", "Dir"),
        ("Dir", "Dir"),
        ("DIR", "Dir"),
        ("Dir/File.txt/x", "Dir/File.txt"),
        ("CAF\u{c9}.html", "caf\u{e9}.html"),
        ("STRASSE", "stra\u{df}e"),
    ] {
        match put(&backend, &id, name, b"x").await {
            Err(StorageError::Collision { existing }) => assert_eq!(existing, there, "{name}"),
            other => panic!("{name}: {other:?}"),
        }
    }
    // The decomposed form is the same name, not another one.
    let _size = put(&backend, &id, "cafe\u{301}.html", b"22").await.unwrap();
    assert_eq!(usage(&backend, &tree).await, (4, 3, 1));
}

pub(crate) async fn the_byte_limit_stops_the_stream(backend: Backend) {
    let id = filled(&backend, &[("old", b"12345")]).await;
    let tree = Tree::Draft(id.clone());
    let limit = 200_000;
    let taken = Arc::new(AtomicU64::new(0));
    let error = backend
        .put(
            &id,
            &path("new"),
            bytes(limit),
            &mut Endless(Arc::clone(&taken)),
        )
        .await
        .unwrap_err();
    assert!(matches!(error, StorageError::Limit(LimitKind::Bytes)));
    let taken = taken.load(Ordering::Relaxed);
    assert!(taken < limit + 1_000_000, "{taken}");
    assert_eq!(all(&backend, &tree).await, owned(&[("old", b"12345")]));

    for (name, size, fits) in [
        ("new", 5, true),
        ("new", 6, false),
        // What is replaced gives its bytes back.
        ("old", 10, false),
        ("old", 5, true),
        ("more", 1, false),
        ("more", 0, true),
    ] {
        let result = backend
            .put(&id, &path(name), bytes(10), &mut &vec![0; size][..])
            .await;
        match result {
            Ok(_) => assert!(fits, "{name} {size}"),
            Err(StorageError::Limit(LimitKind::Bytes)) => assert!(!fits, "{name} {size}"),
            Err(other) => panic!("{other:?}"),
        }
    }
    assert_eq!(usage(&backend, &tree).await, (10, 3, 0));
    // A limit that was lowered below what is there stops everything but a smaller file.
    let lower = async |name: &str, size: usize| {
        backend
            .put(&id, &path(name), bytes(5), &mut &vec![0; size][..])
            .await
            .is_ok()
    };
    assert!(!lower("more", 0).await);
    assert!(!lower("old", 1).await);
    assert!(lower("old", 0).await);
}

pub(crate) async fn the_limits_count_files_and_folders(backend: Backend) {
    let id = filled(&backend, &[("a/1", b"")]).await;
    let limits = Limits {
        bytes: 100,
        files: 3,
        folders: 2,
    };
    for (name, expected) in [
        ("b/c/1", Some(LimitKind::Folders)),
        ("b/1", None),
        ("c/1", Some(LimitKind::Folders)),
        ("b/2", None),
        ("b/3", Some(LimitKind::Files)),
        ("b/2", None),
    ] {
        match backend.put(&id, &path(name), limits, &mut &b""[..]).await {
            Ok(_) => assert_eq!(expected, None, "{name}"),
            Err(StorageError::Limit(kind)) => assert_eq!(expected, Some(kind), "{name}"),
            Err(other) => panic!("{other:?}"),
        }
    }
    assert_eq!(usage(&backend, &Tree::Draft(id)).await, (0, 3, 2));
}

pub(crate) async fn a_stream_that_breaks_off_changes_nothing(backend: Backend) {
    let id = filled(&backend, &[("a", b"old")]).await;
    let tree = Tree::Draft(id.clone());
    let content = vec![1; 100_000];
    for name in ["a", "b/c"] {
        let error = backend
            .put(&id, &path(name), bytes(100_003), &mut Breaking(&content))
            .await
            .unwrap_err();
        assert!(matches!(error, StorageError::Source(_)), "{name}");
        assert_eq!(all(&backend, &tree).await, owned(&[("a", b"old")]));
        assert_eq!(usage(&backend, &tree).await, (3, 1, 0));
    }
    // What it had received does not count any more.
    let size = backend
        .put(&id, &path("b"), bytes(100_003), &mut &content[..])
        .await
        .unwrap()
        .size;
    assert_eq!(size, 100_000);
}

pub(crate) async fn a_put_that_is_given_up_leaves_nothing(backend: Backend) {
    let id = filled(&backend, &[]).await;
    // The last byte is only taken from the sender when 90 have arrived.
    let (mut sender, mut receiver) = tokio::io::duplex(10);
    let task = tokio::spawn({
        let (backend, id) = (Arc::clone(&backend), id.clone());
        async move {
            backend
                .put(&id, &path("a"), bytes(100), &mut receiver)
                .await
        }
    });
    sender.write_all(&[0; 100]).await.unwrap();
    task.abort();
    assert!(task.await.unwrap_err().is_cancelled());
    let tree = Tree::Draft(id.clone());
    assert_eq!(usage(&backend, &tree).await, (0, 0, 0));
    let size = backend
        .put(&id, &path("a"), bytes(100), &mut &[1; 100][..])
        .await
        .unwrap()
        .size;
    assert_eq!(size, 100);
}

pub(crate) async fn puts_at_once_all_arrive(backend: Backend) {
    let id = filled(&backend, &[]).await;
    let mut tasks = Vec::new();
    for number in 0..24_usize {
        let (backend, id) = (Arc::clone(&backend), id.clone());
        tasks.push(tokio::spawn(async move {
            let name = format!("d{}/e/{number}", number % 3);
            put(&backend, &id, &name, &vec![1; number]).await
        }));
    }
    for (number, task) in tasks.into_iter().enumerate() {
        assert_eq!(task.await.unwrap().unwrap(), count(number));
    }
    assert_eq!(usage(&backend, &Tree::Draft(id)).await, (276, 24, 6));
}

pub(crate) async fn puts_at_once_share_the_limit(backend: Backend) {
    let id = filled(&backend, &[]).await;
    let limits = Limits {
        bytes: 100_000,
        files: 5,
        folders: 0,
    };
    let mut tasks = Vec::new();
    for number in 0..12 {
        let (backend, id) = (Arc::clone(&backend), id.clone());
        tasks.push(tokio::spawn(async move {
            let content = vec![1; 30_000];
            backend
                .put(&id, &path(&format!("{number}")), limits, &mut &content[..])
                .await
        }));
    }
    let mut stored = 0;
    for task in tasks {
        match task.await.unwrap() {
            Ok(_) => stored += 1,
            Err(StorageError::Limit(_)) => {}
            Err(other) => panic!("{other:?}"),
        }
    }
    assert!(stored <= 3, "{stored}");
    let tree = Tree::Draft(id.clone());
    assert_eq!(usage(&backend, &tree).await, (stored * 30_000, stored, 0));
    // Nothing stays reserved: one after the other, exactly three fit.
    for number in 0..12 {
        let content = vec![1; 30_000];
        let _result = backend
            .put(&id, &path(&format!("{number}")), limits, &mut &content[..])
            .await;
    }
    assert_eq!(usage(&backend, &tree).await, (90_000, 3, 0));
}

pub(crate) async fn puts_at_once_to_one_name_leave_one_of_them(backend: Backend) {
    let id = filled(&backend, &[]).await;
    let mut tasks = Vec::new();
    for number in 1..=8_u8 {
        let (backend, id) = (Arc::clone(&backend), id.clone());
        tasks.push(tokio::spawn(async move {
            let content = vec![number; 70_000 + usize::from(number)];
            put(&backend, &id, "a/same", &content).await
        }));
    }
    for task in tasks {
        let _size = task.await.unwrap().unwrap();
    }
    let tree = Tree::Draft(id);
    let content = get(&backend, &tree, "a/same").await.unwrap();
    assert_eq!(content.len(), 70_000 + usize::from(content[0]));
    assert!(content.iter().all(|byte| *byte == content[0]));
    assert_eq!(usage(&backend, &tree).await, (count(content.len()), 1, 1));
}

pub(crate) async fn a_publish_makes_the_draft_the_site(backend: Backend) {
    let files: &[(&str, &[u8])] = &[
        ("a/b.css", b"css"),
        ("d/e/1", b"1"),
        ("d/f/2", b"2"),
        ("index.html", b"<p>"),
    ];
    let id = filled(&backend, files).await;
    let site = site("site");
    let published = backend.publish(&id, &site, Limits::NONE).await.unwrap();
    assert!(!published.replaced);
    assert_eq!(
        published.usage,
        Usage {
            bytes: 8,
            files: 4,
            folders: 4
        }
    );
    let tree = Tree::Site(site.clone());
    assert_eq!(all(&backend, &tree).await, owned(files));
    assert_eq!(backend.usage(&tree).await.unwrap(), published.usage);
    let error = backend.usage(&Tree::Draft(id.clone())).await.unwrap_err();
    assert!(matches!(error, StorageError::DraftNotFound));
    // A second time it is not there, and that harms nobody.
    let error = backend.publish(&id, &site, Limits::NONE).await.unwrap_err();
    assert!(matches!(error, StorageError::DraftNotFound));
    assert_eq!(all(&backend, &tree).await, owned(files));
}

pub(crate) async fn a_publish_replaces_everything(backend: Backend) {
    let site = site("site");
    let other = SiteKey::new("example.org", "site").unwrap();
    let old: &[(&str, &[u8])] = &[("a/b", b"old"), ("index.html", b"old")];
    let new: &[(&str, &[u8])] = &[("a", b"new"), ("index.html", b"new")];
    for key in [&site, &other] {
        let id = filled(&backend, old).await;
        let _done = backend.publish(&id, key, Limits::NONE).await.unwrap();
    }
    for _ in 0..3 {
        let id = filled(&backend, new).await;
        let published = backend.publish(&id, &site, Limits::NONE).await.unwrap();
        assert!(published.replaced);
        assert_eq!(all(&backend, &Tree::Site(site.clone())).await, owned(new));
        assert_eq!(backend.drafts().await.unwrap(), []);
    }
    // The site of the same name below another base is another site.
    assert_eq!(all(&backend, &Tree::Site(other)).await, owned(old));
}

pub(crate) async fn a_publish_over_the_limit_changes_nothing(backend: Backend) {
    let site = site("site");
    let old = filled(&backend, &[("a", b"old")]).await;
    let _done = backend.publish(&old, &site, Limits::NONE).await.unwrap();
    let id = filled(&backend, &[("a/b", b"12345")]).await;
    let exact = Limits {
        bytes: 5,
        files: 1,
        folders: 1,
    };
    for (limits, kind) in [
        (Limits { bytes: 4, ..exact }, LimitKind::Bytes),
        (Limits { files: 0, ..exact }, LimitKind::Files),
        (
            Limits {
                folders: 0,
                ..exact
            },
            LimitKind::Folders,
        ),
    ] {
        match backend.publish(&id, &site, limits).await {
            Err(StorageError::Limit(found)) => assert_eq!(found, kind),
            other => panic!("{other:?}"),
        }
        assert_eq!(
            all(&backend, &Tree::Site(site.clone())).await,
            owned(&[("a", b"old")])
        );
    }
    let _done = backend.publish(&id, &site, exact).await.unwrap();
    assert_eq!(
        all(&backend, &Tree::Site(site)).await,
        owned(&[("a/b", b"12345")])
    );
}

pub(crate) async fn a_site_can_go_offline_and_come_back(backend: Backend) {
    let files: &[(&str, &[u8])] = &[("a/b", b"1"), ("c", b"2")];
    let key = site("site");
    let away = draft();
    let error = backend.unpublish(&key, &away).await.unwrap_err();
    assert!(matches!(error, StorageError::SiteNotFound));

    let id = filled(&backend, files).await;
    let _done = backend.publish(&id, &key, Limits::NONE).await.unwrap();
    let error = backend.unpublish(&site("other"), &away).await.unwrap_err();
    assert!(matches!(error, StorageError::SiteNotFound));
    backend.unpublish(&key, &away).await.unwrap();
    let error = backend.usage(&Tree::Site(key.clone())).await.unwrap_err();
    assert!(matches!(error, StorageError::SiteNotFound));
    assert_eq!(backend.drafts().await.unwrap(), std::slice::from_ref(&away));
    // Again: the draft says that it was done.
    let error = backend.unpublish(&key, &away).await.unwrap_err();
    assert!(matches!(error, StorageError::DraftExists));

    // It is a draft like any other.
    let _size = put(&backend, &away, "d", b"3").await.unwrap();
    let _changed = backend.delete(&away, &path("a/b")).await.unwrap();
    let published = backend.publish(&away, &key, Limits::NONE).await.unwrap();
    assert!(!published.replaced);
    assert_eq!(
        all(&backend, &Tree::Site(key)).await,
        owned(&[("c", b"2"), ("d", b"3")])
    );
}

pub(crate) async fn a_removed_site_is_gone(backend: Backend) {
    let key = site("site");
    backend.remove(&key).await.unwrap();
    for name in ["site", "stays"] {
        let id = filled(&backend, &[("a", b"1")]).await;
        let _done = backend
            .publish(&id, &site(name), Limits::NONE)
            .await
            .unwrap();
    }
    for _ in 0..2 {
        backend.remove(&key).await.unwrap();
        assert_eq!(backend.sites().await.unwrap(), [site("stays")]);
        backend.sweep().await.unwrap();
    }
    assert_eq!(backend.drafts().await.unwrap(), []);
    let id = filled(&backend, &[("b", b"2")]).await;
    let published = backend.publish(&id, &key, Limits::NONE).await.unwrap();
    assert!(!published.replaced);
}

pub(crate) async fn of_two_publishes_at_once_one_stays_whole(backend: Backend) {
    let key = site("site");
    let versions: [&[(&str, &[u8])]; 2] = [
        &[("a", b"1"), ("b", b"1"), ("one", b"1")],
        &[("a", b"2"), ("b", b"2"), ("two/x", b"2")],
    ];
    for _ in 0..10 {
        let mut tasks = Vec::new();
        for files in versions {
            let id = filled(&backend, files).await;
            let (backend, key) = (Arc::clone(&backend), key.clone());
            tasks.push(tokio::spawn(async move {
                backend.publish(&id, &key, Limits::NONE).await
            }));
        }
        for task in tasks {
            let _done = task.await.unwrap().unwrap();
        }
        let now = all(&backend, &Tree::Site(key.clone())).await;
        assert!(versions.iter().any(|files| owned(files) == now), "{now:?}");
        assert_eq!(backend.drafts().await.unwrap(), []);
    }
}

pub(crate) async fn a_put_that_ends_after_the_publish_does_not_reach_the_site(backend: Backend) {
    let key = site("site");
    let id = filled(&backend, &[("a", b"1")]).await;
    let (mut sender, mut receiver) = tokio::io::duplex(16);
    let task = tokio::spawn({
        let (backend, id) = (Arc::clone(&backend), id.clone());
        async move {
            backend
                .put(&id, &path("late"), Limits::NONE, &mut receiver)
                .await
        }
    });
    sender.write_all(&[0; 64]).await.unwrap();
    let _done = backend.publish(&id, &key, Limits::NONE).await.unwrap();
    drop(sender);
    let error = task.await.unwrap().unwrap_err();
    assert!(matches!(error, StorageError::DraftNotFound));
    let tree = Tree::Site(key);
    assert_eq!(all(&backend, &tree).await, owned(&[("a", b"1")]));
}

pub(crate) async fn drafts_and_sites_are_listed(backend: Backend) {
    assert_eq!(backend.drafts().await.unwrap(), []);
    assert_eq!(backend.sites().await.unwrap(), []);
    let mut keys = Vec::new();
    for (base, name) in [
        ("web.example.com", "b"),
        ("example.com", "z"),
        ("example.com", "a"),
    ] {
        let key = SiteKey::new(base, name).unwrap();
        let id = filled(&backend, &[("a", b"1")]).await;
        let _done = backend.publish(&id, &key, Limits::NONE).await.unwrap();
        keys.push(key);
    }
    keys.sort();
    assert_eq!(backend.sites().await.unwrap(), keys);
    let mut ids = vec![filled(&backend, &[]).await, filled(&backend, &[]).await];
    ids.sort();
    assert_eq!(backend.drafts().await.unwrap(), ids);
}

pub(crate) async fn long_and_deep_paths_work(backend: Backend) {
    let part = "a".repeat(255);
    let long = format!("{part}/{part}/{part}/b/{}", "c".repeat(254));
    assert_eq!(long.len(), 1024);
    let deep = ["d"; 32].join("/");
    let id = filled(&backend, &[(&long, b"1"), (&deep, b"2")]).await;
    let key = site("site");
    let published = backend.publish(&id, &key, Limits::NONE).await.unwrap();
    assert_eq!(published.usage.folders, 4 + 31);
    let tree = Tree::Site(key.clone());
    assert_eq!(get(&backend, &tree, &long).await.unwrap(), b"1");
    assert_eq!(get(&backend, &tree, &deep).await.unwrap(), b"2");
    let away = draft();
    backend.unpublish(&key, &away).await.unwrap();
    let _changed = backend.delete(&away, &path(&deep)).await.unwrap();
    let tree = Tree::Draft(away.clone());
    assert_eq!(usage(&backend, &tree).await, (1, 1, 4));
    backend.discard(&away).await.unwrap();
    backend.sweep().await.unwrap();
}

pub(crate) async fn many_files_work(backend: Backend) {
    let id = filled(&backend, &[]).await;
    for number in 0..400 {
        let name = format!("{}/{number}.txt", number % 7);
        let _size = put(&backend, &id, &name, b"xyz").await.unwrap();
    }
    let key = site("site");
    let published = backend.publish(&id, &key, Limits::NONE).await.unwrap();
    assert_eq!(
        published.usage,
        Usage {
            bytes: 1200,
            files: 400,
            folders: 7
        }
    );
    let tree = Tree::Site(key.clone());
    assert_eq!(backend.list(&tree).await.unwrap().len(), 400);
    backend.remove(&key).await.unwrap();
    backend.sweep().await.unwrap();
}

pub(crate) async fn a_page_is_a_piece_of_the_list(backend: Backend) {
    let names = ["b/a", "a", "b.txt", "Z", "b/c/d"];
    let files: Vec<(&str, &[u8])> = names.iter().map(|name| (*name, &b"xy"[..])).collect();
    let id = filled(&backend, &files).await;
    let key = site("site");
    let live = filled(&backend, &files).await;
    let _done = backend.publish(&live, &key, Limits::NONE).await.unwrap();
    for tree in [Tree::Draft(id), Tree::Site(key)] {
        let list = backend.list(&tree).await.unwrap();
        assert_eq!(list.len(), 5);
        for limit in 1..=6 {
            let limit = NonZeroUsize::new(limit).unwrap();
            let mut seen = Vec::new();
            let mut after: Option<String> = None;
            // One round more than there are files: a page that does not move on fails instead of running for ever.
            for _ in 0..=list.len() {
                let page = backend.page(&tree, after.as_deref(), limit).await.unwrap();
                assert!(page.files.len() <= limit.get());
                after = page.files.last().map(|file| file.path.as_str().to_owned());
                seen.extend(page.files);
                assert_eq!(page.more, seen.len() < list.len());
                if !page.more {
                    break;
                }
            }
            assert_eq!(seen, list, "{limit}");
        }
        let one = NonZeroUsize::MIN;
        let page = backend.page(&tree, Some("b/b"), one).await.unwrap();
        assert_eq!(page.files[0].path.as_str(), "b/c/d");
    }
    let one = NonZeroUsize::MIN;
    let missing = backend.page(&Tree::Draft(draft()), None, one).await;
    assert!(matches!(missing, Err(StorageError::DraftNotFound)));
    let missing = backend.page(&Tree::Site(site("none")), None, one).await;
    assert!(matches!(missing, Err(StorageError::SiteNotFound)));
}

pub(crate) async fn a_store_keeps_its_id(backend: Backend) {
    assert_eq!(backend.id().await.unwrap(), None);
    assert!(!backend.is_handed_over().await.unwrap());
    let id = StoreId::from_bytes([5; 16]);
    backend.set_id(&id).await.unwrap();
    backend.sweep().await.unwrap();
    assert_eq!(backend.id().await.unwrap(), Some(id));
    // It is neither a site nor a draft.
    assert_eq!(backend.sites().await.unwrap(), []);
    assert_eq!(backend.drafts().await.unwrap(), []);
}

pub(crate) async fn a_sweep_takes_nothing_that_is_used(backend: Backend) {
    let key = site("site");
    let live = filled(&backend, &[("a", b"1")]).await;
    let _done = backend.publish(&live, &key, Limits::NONE).await.unwrap();
    let id = filled(&backend, &[("b", b"2")]).await;
    let (mut sender, mut receiver) = tokio::io::duplex(16);
    let task = tokio::spawn({
        let (backend, id) = (Arc::clone(&backend), id.clone());
        async move {
            backend
                .put(&id, &path("c"), Limits::NONE, &mut receiver)
                .await
        }
    });
    sender.write_all(&[3; 64]).await.unwrap();
    backend.sweep().await.unwrap();
    backend.sweep().await.unwrap();
    drop(sender);
    assert_eq!(task.await.unwrap().unwrap().size, 64);
    assert_eq!(
        all(&backend, &Tree::Draft(id)).await,
        owned(&[("b", b"2"), ("c", &[3; 64])])
    );
    assert_eq!(all(&backend, &Tree::Site(key)).await, owned(&[("a", b"1")]));
}

// ---- What production has to do too, but not every development machine can ----

#[cfg_attr(not(unix), expect(dead_code, reason = "not a case on Windows"))]
/// A reader that has started reads its version to the end.
pub(crate) async fn a_reader_keeps_the_version_it_has_opened(backend: Backend) {
    let key = site("site");
    let tree = Tree::Site(key.clone());
    let old = vec![1; 500_000];
    let id = filled(&backend, &[("a", &old)]).await;
    let _done = backend.publish(&id, &key, Limits::NONE).await.unwrap();
    let mut object = backend.get(&tree, &path("a")).await.unwrap();
    let mut content = vec![0; 1000];
    let _read = object.reader.read_exact(&mut content).await.unwrap();

    let id = filled(&backend, &[("a", &[2; 10])]).await;
    let _done = backend.publish(&id, &key, Limits::NONE).await.unwrap();
    assert_eq!(get(&backend, &tree, "a").await.unwrap(), [2; 10]);
    backend.remove(&key).await.unwrap();
    backend.sweep().await.unwrap();
    let _read = object.reader.read_to_end(&mut content).await.unwrap();
    assert_eq!(content.len(), old.len());
    assert!(content.iter().all(|byte| *byte == 1));
}

#[cfg_attr(not(unix), expect(dead_code, reason = "not a case on Windows"))]
/// A name is found as it was given only.
pub(crate) async fn a_lookup_is_exact(backend: Backend) {
    let id = filled(&backend, &[("Dir/File", b"1")]).await;
    let tree = Tree::Draft(id);
    for name in ["dir/File", "Dir/file"] {
        let error = backend.stat(&tree, &path(name)).await.unwrap_err();
        assert!(matches!(error, StorageError::FileNotFound), "{name}");
    }
}

/// To forget a draft changes nothing about it.
pub(crate) async fn a_forgotten_draft_is_as_it_was(backend: Backend) {
    backend.forget(&draft()).await.unwrap();
    let id = filled(&backend, &[("a/x", b"one"), ("b", b"two")]).await;
    let tree = Tree::Draft(id.clone());
    let before = backend.usage(&tree).await.unwrap();
    backend.forget(&id).await.unwrap();
    assert_eq!(backend.usage(&tree).await.unwrap(), before);
    let collision = put(&backend, &id, "B", b"").await.unwrap_err();
    assert!(matches!(collision, StorageError::Collision { .. }));
    let _size = put(&backend, &id, "c", b"three").await.unwrap();
    backend.forget(&id).await.unwrap();
    let site = site("forgotten");
    let _done = backend.publish(&id, &site, Limits::NONE).await.unwrap();
    let live = all(&backend, &Tree::Site(site)).await;
    let files: &[(&str, &[u8])] = &[("a/x", b"one"), ("b", b"two"), ("c", b"three")];
    assert_eq!(live, owned(files));
}

pub(crate) async fn a_folder_becomes_the_draft(backend: Backend) {
    let top = path("top");
    let missing = backend.lift(&draft(), &top).await;
    assert!(matches!(missing, Err(StorageError::DraftNotFound)));

    let files: &[(&str, &[u8])] = &[("top/top/x", b"deep"), ("top/index.html", b"page")];
    let id = filled(&backend, files).await;
    for other in ["none", "Top", "top/top"] {
        let result = backend.lift(&id, &path(other)).await;
        assert!(matches!(result, Err(StorageError::FileNotFound)), "{other}");
    }
    let _size = put(&backend, &id, "top.txt", b"").await.unwrap();
    let _size = put(&backend, &id, "z/a", b"").await.unwrap();
    let others = backend.lift(&id, &top).await.unwrap_err();
    assert!(matches!(others, StorageError::Collision { existing } if existing == "top.txt"));
    for name in ["top.txt", "z/a"] {
        let _changed = backend.delete(&id, &path(name)).await.unwrap();
    }
    // Nothing of that has touched it.
    let tree = Tree::Draft(id.clone());
    assert_eq!(all(&backend, &tree).await.len(), 2);

    let changed = backend.lift(&id, &top).await.unwrap();
    let usage = |folders| Usage {
        bytes: 8,
        files: 2,
        folders,
    };
    assert_eq!((changed.before, changed.after), (usage(2), usage(1)));
    let lifted = owned(&[("index.html", b"page"), ("top/x", b"deep")]);
    assert_eq!(all(&backend, &tree).await, lifted);
    assert_eq!(backend.usage(&tree).await.unwrap(), usage(1));

    // It is a draft like any other: files come and go, and it is published.
    let _size = put(&backend, &id, "index.html", b"more").await.unwrap();
    let _changed = backend.delete(&id, &path("top/x")).await.unwrap();
    let site = site("lifted");
    let _done = backend.publish(&id, &site, Limits::NONE).await.unwrap();
    let live = all(&backend, &Tree::Site(site)).await;
    assert_eq!(live, owned(&[("index.html", b"more")]));
    backend.sweep().await.unwrap();
}
