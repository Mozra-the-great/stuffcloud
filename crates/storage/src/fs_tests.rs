//! The store looked at and made to fail before every single step it does to the disk.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use proptest::prelude::*;
use proptest::test_runner::TestRunner;
use tempfile::TempDir;

use super::*;
use crate::usage::LimitKind;

/// Every file below a directory with its content.
type Files = BTreeMap<String, String>;

fn files(list: &[(&str, &str)]) -> Files {
    list.iter()
        .map(|(name, content)| ((*name).to_owned(), (*content).to_owned()))
        .collect()
}

fn old() -> Files {
    files(&[("index.html", "old"), ("d/a", "old"), ("only-old", "old")])
}

fn new() -> Files {
    files(&[("index.html", "new"), ("d/a", "new"), ("only-new/x", "new")])
}

fn id(number: u8) -> DraftId {
    DraftId::from_bytes([number; 16])
}

fn site() -> SiteKey {
    SiteKey::new("example.com", "site").unwrap()
}

fn path(text: &str) -> SafeRelPath {
    SafeRelPath::parse(text).unwrap()
}

/// What is on the disk below `dir`, without asking the store; `None` when it does not exist.
fn on_disk(dir: &Path) -> Option<Files> {
    fn collect(dir: &Path, above: &str, files: &mut Files) {
        for entry in fs::read_dir(dir).unwrap() {
            let entry = entry.unwrap();
            let name = format!("{above}{}", entry.file_name().to_str().unwrap());
            if entry.file_type().unwrap().is_dir() {
                collect(&entry.path(), &format!("{name}/"), files);
            } else {
                let content = fs::read_to_string(entry.path()).unwrap();
                let _none = files.insert(name, content);
            }
        }
    }
    let mut files = Files::new();
    dir.exists().then(|| collect(dir, "", &mut files))?;
    Some(files)
}

/// The state of the disk as a crash would leave it, with the modes.
fn copy(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy(&entry.path(), &target);
        } else if entry.file_type().unwrap().is_symlink() {
            #[cfg(unix)]
            std::os::unix::fs::symlink(fs::read_link(entry.path()).unwrap(), target).unwrap();
        } else {
            let _size = fs::copy(entry.path(), target).unwrap();
        }
    }
    fs::set_permissions(to, fs::metadata(from).unwrap().permissions()).unwrap();
}

/// A hook that can be exchanged while the store is open.
#[derive(Clone, Default)]
struct Script(Arc<Mutex<Option<folder::Hook>>>);

impl Script {
    fn set(&self, hook: impl Fn(Step, &OsStr) -> io::Result<()> + Send + Sync + 'static) {
        *lock(&self.0) = Some(Arc::new(hook));
    }

    fn clear(&self) {
        *lock(&self.0) = None;
    }

    fn probe(&self) -> Probe {
        let script = Arc::clone(&self.0);
        Probe(Some(Arc::new(move |step, name| {
            let hook = lock(&script).clone();
            hook.map_or(Ok(()), |hook| hook(step, name))
        })))
    }
}

fn is_locked(mutex: &Mutex<()>) -> bool {
    matches!(mutex.try_lock(), Err(std::sync::TryLockError::WouldBlock))
}

/// Whether somebody reads a site.
fn is_read(lock: &RwLock<()>) -> bool {
    matches!(lock.try_write(), Err(std::sync::TryLockError::WouldBlock))
}

/// Whether nobody can read a site.
fn is_closed(lock: &RwLock<()>) -> bool {
    matches!(lock.try_read(), Err(std::sync::TryLockError::WouldBlock))
}

struct World {
    storage: FsStorage,
    script: Script,
    dir: TempDir,
}

/// How a site is replaced: in one step where that exists, or in two.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Way {
    One,
    Two,
}

/// The ways this machine can take. The temporary directory of a Linux machine is on a file system that swaps
/// (ext4, tmpfs, overlay, ...); `the_swap_is_used_where_it_exists` fails where it is not.
fn ways() -> Vec<Way> {
    if cfg!(target_os = "linux") {
        vec![Way::One, Way::Two]
    } else {
        vec![Way::Two]
    }
}

async fn reopen(dir: &Path, way: Way, grace: Duration, script: &Script) -> FsStorage {
    if way == Way::Two {
        script.set(|step, _| match step {
            Step::Exchange => Err(io::ErrorKind::Unsupported.into()),
            _ => Ok(()),
        });
    }
    let storage = FsStorage::open_probed(dir.to_owned(), grace, script.probe())
        .await
        .unwrap();
    script.clear();
    assert_eq!(storage.replaces_in_one_step(), way == Way::One);
    storage
}

/// A store with the old version published and the new one as draft 2.
async fn world(way: Way) -> World {
    let dir = tempfile::tempdir().unwrap();
    let script = Script::default();
    let storage = reopen(dir.path(), way, Duration::ZERO, &script).await;
    fill(&storage, &id(1), &old()).await;
    let _done = storage
        .publish(&id(1), &site(), Limits::NONE)
        .await
        .unwrap();
    fill(&storage, &id(2), &new()).await;
    World {
        storage,
        script,
        dir,
    }
}

async fn fill(storage: &FsStorage, id: &DraftId, files: &Files) {
    storage.create(id).await.unwrap();
    for (name, content) in files {
        let _size = write(storage, id, name, content).await.unwrap();
    }
}

async fn write(
    storage: &FsStorage,
    id: &DraftId,
    name: &str,
    content: &str,
) -> Result<u64, StorageError> {
    storage
        .put(id, &path(name), Limits::NONE, &mut content.as_bytes())
        .await
        .map(|stored| stored.size)
}

fn live(root: &Path) -> Option<Files> {
    on_disk(&root.join("example.com/site"))
}

/// What the store says a tree holds; `None` when it does not exist. Its numbers have to fit.
async fn content(storage: &FsStorage, tree: Tree) -> Option<Files> {
    let entries = match storage.list(&tree).await {
        Ok(entries) => entries,
        Err(StorageError::DraftNotFound | StorageError::SiteNotFound) => return None,
        Err(other) => panic!("{other:?}"),
    };
    let mut found = Files::new();
    let mut bytes = 0;
    for entry in entries {
        let mut object = storage.get(&tree, &entry.path).await.unwrap();
        let mut text = String::new();
        let _read = object.reader.read_to_string(&mut text).await.unwrap();
        bytes = entry.size.checked_add(bytes).unwrap();
        let _none = found.insert(entry.path.as_str().to_owned(), text);
    }
    let usage = storage.usage(&tree).await.unwrap();
    assert_eq!(usage.bytes, bytes);
    assert_eq!(usage.files, u64::try_from(found.len()).unwrap());
    Some(found)
}

/// Nothing but the lock, the drafts and the sites is left on the disk.
async fn assert_clean(storage: &FsStorage, root: &Path) {
    let drafts = fs::read_dir(root.join(WORK).join("drafts"))
        .unwrap()
        .count();
    assert_eq!(drafts, storage.drafts().await.unwrap().len());
    for name in ["parts", "moved", "trash"] {
        let left = fs::read_dir(root.join(WORK).join(name)).unwrap().count();
        assert_eq!(left, 0, "{name}");
    }
}

#[derive(Debug, Clone, Copy)]
enum Action {
    Create,
    PutNew,
    PutOver,
    Delete,
    Discard,
    Publish,
    PublishFirst,
    Unpublish,
    Remove,
}

const ACTIONS: [Action; 9] = [
    Action::Create,
    Action::PutNew,
    Action::PutOver,
    Action::Delete,
    Action::Discard,
    Action::Publish,
    Action::PublishFirst,
    Action::Unpublish,
    Action::Remove,
];

impl Action {
    async fn run(self, storage: &FsStorage) -> Result<(), StorageError> {
        match self {
            Self::Create => storage.create(&id(3)).await,
            Self::PutNew => write(storage, &id(2), "e/f/g", "put").await.map(drop),
            Self::PutOver => write(storage, &id(2), "d/a", "put").await.map(drop),
            Self::Delete => storage
                .delete(&id(2), &path("only-new/x"))
                .await
                .map(|_changed| ()),
            Self::Discard => storage.discard(&id(2)).await,
            Self::Publish => storage
                .publish(&id(2), &site(), Limits::NONE)
                .await
                .map(drop),
            Self::PublishFirst => {
                let first = SiteKey::new("example.org", "first").unwrap();
                storage
                    .publish(&id(2), &first, Limits::NONE)
                    .await
                    .map(drop)
            }
            Self::Unpublish => storage.unpublish(&site(), &id(3)).await,
            Self::Remove => storage.remove(&site()).await,
        }
    }

    /// The state of [`world`] when it has not happened, or has: the site, the draft 2, the draft 3 and the
    /// first site of another base.
    fn state(self, done: bool) -> State {
        let mut state = State {
            site: Some(old()),
            two: Some(new()),
            three: None,
            first: None,
        };
        if !done {
            return state;
        }
        let mut changed = new();
        match self {
            Self::Create => state.three = Some(Files::new()),
            Self::PutNew => {
                let _none = changed.insert("e/f/g".to_owned(), "put".to_owned());
                state.two = Some(changed);
            }
            Self::PutOver => {
                let _old = changed.insert("d/a".to_owned(), "put".to_owned());
                state.two = Some(changed);
            }
            Self::Delete => {
                let _old = changed.remove("only-new/x");
                state.two = Some(changed);
            }
            Self::Discard => state.two = None,
            Self::Publish => state.site = state.two.take(),
            Self::PublishFirst => state.first = state.two.take(),
            Self::Unpublish => state.three = state.site.take(),
            Self::Remove => state.site = None,
        }
        state
    }
}

#[derive(Debug, PartialEq, Eq)]
struct State {
    site: Option<Files>,
    two: Option<Files>,
    three: Option<Files>,
    first: Option<Files>,
}

async fn state(storage: &FsStorage) -> State {
    let first = SiteKey::new("example.org", "first").unwrap();
    let state = State {
        site: content(storage, Tree::Site(site())).await,
        two: content(storage, Tree::Draft(id(2))).await,
        three: content(storage, Tree::Draft(id(3))).await,
        first: content(storage, Tree::Site(first)).await,
    };
    // The lists agree.
    let ids = [(2, &state.two), (3, &state.three)];
    let ids: Vec<DraftId> = ids
        .into_iter()
        .filter(|(_, draft)| draft.is_some())
        .map(|(number, _)| id(number))
        .collect();
    assert_eq!(storage.drafts().await.unwrap(), ids);
    state
}

/// Runs `action` and returns the steps it took.
async fn steps(way: Way, action: Action) -> Vec<Step> {
    let world = world(way).await;
    let seen = Arc::new(Mutex::new(Vec::new()));
    world.script.set({
        let seen = Arc::clone(&seen);
        move |step, _| {
            lock(&seen).push(step);
            Ok(())
        }
    });
    action.run(&world.storage).await.unwrap();
    world.script.clear();
    assert_eq!(
        state(&world.storage).await,
        action.state(true),
        "{action:?}"
    );
    world.storage.sweep().await.unwrap();
    assert_clean(&world.storage, world.dir.path()).await;
    lock(&seen).clone()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_crash_before_any_step_leaves_all_or_nothing() {
    for way in ways() {
        for action in ACTIONS {
            let world = world(way).await;
            let crashes = tempfile::tempdir().unwrap();
            let count = Arc::new(AtomicU64::new(0));
            world.script.set({
                let (from, to) = (world.dir.path().to_owned(), crashes.path().to_owned());
                let count = Arc::clone(&count);
                move |_, _| {
                    let number = count.fetch_add(1, Ordering::Relaxed);
                    copy(&from, &to.join(number.to_string()));
                    Ok(())
                }
            });
            action.run(&world.storage).await.unwrap();
            world.script.clear();
            let count = count.load(Ordering::Relaxed);
            assert!(count >= 3, "{action:?}: {count}");

            let mut was_done = false;
            for number in 0..count {
                let root = crashes.path().join(number.to_string());
                let what = format!("{way:?} {action:?} before step {number}");
                // What the web server has, before anybody repairs anything: a whole version, or none, and none
                // only where the action takes the site away or cannot do better.
                let served = live(&root);
                let gap = way == Way::Two && matches!(action, Action::Publish);
                let whole = [action.state(false).site, action.state(true).site];
                assert!(
                    whole.contains(&served) || (gap && served.is_none()),
                    "{what}: {served:?}"
                );

                let storage = reopen(&root, way, Duration::ZERO, &Script::default()).await;
                let found = state(&storage).await;
                let done = found == action.state(true);
                assert!(done || found == action.state(false), "{what}: {found:?}");
                assert!(done || !was_done, "{what}: done, then not done");
                was_done = done;
                storage.sweep().await.unwrap();
                assert_clean(&storage, &root).await;
                // It goes on from there: once more, unless it has happened.
                if !done {
                    action.run(&storage).await.unwrap();
                }
                assert_eq!(state(&storage).await, action.state(true), "{what}");
            }
        }
    }
}

/// Draft 3 with everything in one directory; what it is after [`lift`](StorageBackend::lift).
async fn wrapped(storage: &FsStorage) {
    let files = new();
    let below = files
        .iter()
        .map(|(name, content)| (format!("top/{name}"), content.clone()))
        .collect();
    fill(storage, &id(3), &below).await;
}

async fn lift(storage: &FsStorage) -> Result<Changed, StorageError> {
    storage.lift(&id(3), &path("top")).await
}

/// The one change of a draft that is not all or nothing: the draft is as it was, or lifted, or not there, and never
/// something else. The site knows nothing of it, and nothing is left when the draft is thrown away.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_lift_that_is_cut_off_or_fails_leaves_a_whole_draft_or_none() {
    let ends = |found: &Option<Files>, what: &str| {
        let whole = found.as_ref().is_none_or(|found| {
            *found == new() || found.keys().all(|name| name.starts_with("top/")) && found.len() == 3
        });
        assert!(whole, "{what}: {found:?}");
    };
    let first = world(Way::Two).await;
    wrapped(&first.storage).await;
    let crashes = tempfile::tempdir().unwrap();
    let count = Arc::new(AtomicU64::new(0));
    first.script.set({
        let (from, to) = (first.dir.path().to_owned(), crashes.path().to_owned());
        let count = Arc::clone(&count);
        move |_, _| {
            let number = count.fetch_add(1, Ordering::Relaxed);
            copy(&from, &to.join(number.to_string()));
            Ok(())
        }
    });
    let changed = lift(&first.storage).await.unwrap();
    first.script.clear();
    assert_eq!((changed.before.folders, changed.after.folders), (3, 2));
    assert_eq!(
        content(&first.storage, Tree::Draft(id(3))).await,
        Some(new())
    );
    // Nothing is left for a sweep to clear away.
    assert_clean(&first.storage, first.dir.path()).await;
    let count = count.load(Ordering::Relaxed);
    assert!(count >= 4, "{count}");

    for number in 0..count {
        let what = format!("before step {number}");
        let root = crashes.path().join(number.to_string());
        let storage = reopen(&root, Way::Two, Duration::ZERO, &Script::default()).await;
        ends(&content(&storage, Tree::Draft(id(3))).await, &what);
        storage.discard(&id(3)).await.unwrap();
        storage.sweep().await.unwrap();
        assert_clean(&storage, &root).await;
        assert_eq!(live(&root), Some(old()), "{what}");

        let world = world(Way::Two).await;
        wrapped(&world.storage).await;
        let calls = AtomicU64::new(0);
        world.script.set(move |_, _| {
            if calls.fetch_add(1, Ordering::Relaxed) == number {
                return Err(io::ErrorKind::StorageFull.into());
            }
            Ok(())
        });
        let result = lift(&world.storage).await;
        world.script.clear();
        let found = content(&world.storage, Tree::Draft(id(3))).await;
        ends(&found, &what);
        assert!(result.is_err() || found == Some(new()), "{what}");
        world.storage.discard(&id(3)).await.unwrap();
        world.storage.sweep().await.unwrap();
        assert_clean(&world.storage, world.dir.path()).await;
        assert_eq!(live(world.dir.path()), Some(old()), "{what}");
    }
}

/// The draft lies among the parts for a moment, and a sweep takes parts that nobody is at.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_sweep_leaves_a_draft_that_is_lifted() {
    let world = world(Way::Two).await;
    wrapped(&world.storage).await;
    let store = Arc::clone(&world.storage.store);
    let seen = Arc::new(AtomicU64::new(0));
    world.script.set({
        let seen = Arc::clone(&seen);
        move |step, _| {
            if step == Step::Rename && store.parts.names().is_ok_and(|names| !names.is_empty()) {
                store.clear_parts().unwrap();
                let _before = seen.fetch_add(1, Ordering::Relaxed);
            }
            Ok(())
        }
    });
    let _changed = lift(&world.storage).await.unwrap();
    world.script.clear();
    assert_eq!(seen.load(Ordering::Relaxed), 1);
    assert_eq!(
        content(&world.storage, Tree::Draft(id(3))).await,
        Some(new())
    );
    assert!(lock(&world.storage.store.active).is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_failure_of_any_step_leaves_all_or_nothing() {
    for way in ways() {
        for action in ACTIONS {
            let count = steps(way, action).await.len();
            for failing in 0..count {
                let world = world(way).await;
                let what = format!("{way:?} {action:?}, step {failing} fails");
                let number = Arc::new(Mutex::new(0));
                world.script.set({
                    let number = Arc::clone(&number);
                    move |_, _| {
                        let mut number = lock(&number);
                        *number += 1;
                        if *number == failing + 1 {
                            return Err(io::ErrorKind::StorageFull.into());
                        }
                        Ok(())
                    }
                });
                let result = action.run(&world.storage).await;
                world.script.clear();
                let mut found = state(&world.storage).await;
                if way == Way::Two && matches!(action, Action::Publish) && found.site.is_none() {
                    // Moving the old version back failed as well; the next change of a site does it.
                    world.storage.sweep().await.unwrap();
                    found = state(&world.storage).await;
                }
                let done = found == action.state(true);
                assert!(done || found == action.state(false), "{what}: {found:?}");
                match (&result, action) {
                    (Ok(()), _) => assert!(done, "{what}: not done, and no error"),
                    // #503: who gets "full" counts nothing, so then the file must not be there.
                    (Err(StorageError::Full), Action::PutNew | Action::PutOver) => {
                        assert!(!done, "{what}: done, and said to be full");
                    }
                    (Err(StorageError::Io { source, .. }), Action::PutNew | Action::PutOver) => {
                        assert!(done, "{what}: not done, and it may be");
                        assert_eq!(source.kind(), io::ErrorKind::StorageFull, "{what}");
                    }
                    (Err(StorageError::Full), _) => {}
                    (Err(error), _) => panic!("{what}: {error:?}"),
                }
                if !done {
                    action.run(&world.storage).await.unwrap();
                    assert_eq!(state(&world.storage).await, action.state(true), "{what}");
                }
                world.storage.sweep().await.unwrap();
                assert_clean(&world.storage, world.dir.path()).await;
            }
        }
    }
}

/// A caller that gets an error from a publish discards the draft. Whatever failed, and whether the disk works
/// again by then or not, the site stays: the old version, or the new one when the publish has happened.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_failed_publish_and_a_discard_leave_the_site() {
    for way in ways() {
        let count = steps(way, Action::Publish).await.len();
        for (failing, for_good) in (0..count).flat_map(|step| [(step, false), (step, true)]) {
            let world = world(way).await;
            let what = format!("{way:?}, step {failing} fails, and all after it: {for_good}");
            let number = AtomicU64::new(0);
            let failing = u64::try_from(failing).unwrap();
            world.script.set(move |_, _| {
                let number = number.fetch_add(1, Ordering::Relaxed);
                if number == failing || (for_good && number > failing) {
                    return Err(io::Error::other("broken"));
                }
                Ok(())
            });
            let _result = Action::Publish.run(&world.storage).await;
            world.script.clear();
            let happened = world.storage.drafts().await.unwrap().is_empty();
            if for_good {
                world
                    .script
                    .set(|_, _| Err(io::Error::other("still broken")));
                let _result = world.storage.discard(&id(2)).await;
                world.script.clear();
            }
            world.storage.discard(&id(2)).await.unwrap();
            let expected = State {
                site: Some(if happened { new() } else { old() }),
                two: None,
                three: None,
                first: None,
            };
            assert_eq!(state(&world.storage).await, expected, "{what}");
            world.storage.sweep().await.unwrap();
            assert_eq!(state(&world.storage).await, expected, "{what}, swept");
            assert_clean(&world.storage, world.dir.path()).await;
        }
    }
}

/// The machine stops at any moment between a publish that failed and the end of the discard after it: the site
/// is there, the draft is there or not, and the discard can be done again.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_crash_between_a_failed_publish_and_the_end_of_the_discard_leaves_the_site() {
    for way in ways() {
        let count = steps(way, Action::Publish).await.len();
        for (failing, for_good) in (0..count).flat_map(|step| [(step, false), (step, true)]) {
            let world = world(way).await;
            let crashes = tempfile::tempdir().unwrap();
            let failing = u64::try_from(failing).unwrap();
            let number = Arc::new(AtomicU64::new(0));
            // Copies the disk before each step after the one that fails.
            let hook = |for_good: bool| {
                let (from, to) = (world.dir.path().to_owned(), crashes.path().to_owned());
                let number = Arc::clone(&number);
                move |_: Step, _: &OsStr| {
                    let number = number.fetch_add(1, Ordering::Relaxed);
                    if number > failing {
                        copy(&from, &to.join(number.to_string()));
                    }
                    if number == failing || (for_good && number > failing) {
                        return Err(io::Error::other("broken"));
                    }
                    Ok(())
                }
            };
            world.script.set(hook(for_good));
            let _result = Action::Publish.run(&world.storage).await;
            world.script.clear();
            let happened = world.storage.drafts().await.unwrap().is_empty();
            world.script.set(hook(false));
            world.storage.discard(&id(2)).await.unwrap();
            world.script.clear();
            let end = number.load(Ordering::Relaxed);
            copy(world.dir.path(), &crashes.path().join(end.to_string()));

            let mut expected = State {
                site: Some(if happened { new() } else { old() }),
                two: None,
                three: None,
                first: None,
            };
            let mut was_gone = happened;
            assert!(end > failing + 1);
            for number in failing + 1..=end {
                let root = crashes.path().join(number.to_string());
                let what = format!("{way:?}, {failing} fails, {for_good}, crash before {number}");
                let served = live(&root);
                assert!(
                    served == expected.site || (way == Way::Two && served.is_none()),
                    "{what}: {served:?}"
                );
                let storage = reopen(&root, way, Duration::ZERO, &Script::default()).await;
                let gone = storage.drafts().await.unwrap().is_empty();
                assert!(gone || !was_gone, "{what}: the draft is back");
                was_gone = gone;
                expected.two = (!gone).then(new);
                assert_eq!(state(&storage).await, expected, "{what}");
                storage.discard(&id(2)).await.unwrap();
                storage.sweep().await.unwrap();
                expected.two = None;
                assert_eq!(state(&storage).await, expected, "{what}, discarded");
                assert_clean(&storage, &root).await;
            }
            assert!(was_gone);
        }
    }
}

/// Publishes draft 2 in two steps, and everything after the first one fails: the old version stays moved away.
async fn world_without_its_site() -> World {
    let world = world(Way::Two).await;
    take_the_site_away(&world).await;
    world
}

async fn take_the_site_away(world: &World) {
    let renames = AtomicU64::new(0);
    world.script.set(move |step, _| {
        if step == Step::Rename && renames.fetch_add(1, Ordering::Relaxed) > 0 {
            return Err(io::Error::other("broken"));
        }
        Ok(())
    });
    let _error = Action::Publish.run(&world.storage).await.unwrap_err();
    world.script.clear();
    assert_eq!(live(world.dir.path()), None);
}

/// The directory of the site base looks empty while its only site is moved away. Deleting it costs nothing,
/// whatever fails while it is made again.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_site_comes_back_without_the_directory_of_its_base() {
    let mut failed = 0;
    for failing in 0.. {
        let world = world_without_its_site().await;
        let base = world.dir.path().join("example.com");
        fs::remove_dir(&base).unwrap();
        let number = Arc::new(AtomicU64::new(0));
        world.script.set({
            let number = Arc::clone(&number);
            move |_, _| {
                if number.fetch_add(1, Ordering::Relaxed) == failing {
                    return Err(io::Error::other("broken"));
                }
                Ok(())
            }
        });
        let result = world.storage.discard(&id(2)).await;
        world.script.clear();
        failed += u32::from(result.is_err());
        world.storage.discard(&id(2)).await.unwrap();
        world.storage.sweep().await.unwrap();
        assert_eq!(live(world.dir.path()), Some(old()), "step {failing} fails");
        assert_clean(&world.storage, world.dir.path()).await;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = fs::metadata(&base).unwrap().permissions().mode();
            assert_eq!(mode & 0o7777, FOLDER_MODE);
        }
        if number.load(Ordering::Relaxed) <= failing {
            break;
        }
    }
    // Making the directory, moving the site back, noting both, and the draft.
    assert!(failed >= 6, "{failed}");
}

/// Something that is no site in the place of the site is no reason to give the old version up.
#[tokio::test]
async fn a_site_whose_place_is_taken_is_kept_until_it_is_free() {
    for name in ["example.com/site", "example.com"] {
        let world = world_without_its_site().await;
        let taken = world.dir.path().join(name);
        if name == "example.com" {
            fs::remove_dir(&taken).unwrap();
        }
        fs::write(&taken, "").unwrap();
        for _ in 0..2 {
            let error = world.storage.discard(&id(2)).await.unwrap_err();
            assert!(
                matches!(&error, StorageError::Foreign { path } if path == name),
                "{error:?}"
            );
        }
        assert_eq!(world.storage.drafts().await.unwrap(), [id(2)]);
        fs::remove_file(&taken).unwrap();
        world.storage.discard(&id(2)).await.unwrap();
        assert_eq!(live(world.dir.path()), Some(old()));
        world.storage.sweep().await.unwrap();
        assert_clean(&world.storage, world.dir.path()).await;
    }
}

/// The old version could not be thrown away after the publish, and then the draft is made again under the same
/// id: the new version stays.
#[tokio::test]
async fn a_replaced_version_does_not_come_back_for_a_new_draft() {
    let world = world(Way::Two).await;
    let renames = AtomicU64::new(0);
    world.script.set(move |step, _| {
        if step == Step::Rename && renames.fetch_add(1, Ordering::Relaxed) == 2 {
            return Err(io::Error::other("broken"));
        }
        Ok(())
    });
    Action::Publish.run(&world.storage).await.unwrap();
    // As long as it is there, no draft comes into being under that id, in neither way.
    world.script.set(|step, _| match step {
        Step::Rename => Err(io::Error::other("still broken")),
        _ => Ok(()),
    });
    let other = SiteKey::new("example.org", "other").unwrap();
    for result in [
        world.storage.create(&id(2)).await,
        world.storage.unpublish(&other, &id(2)).await,
    ] {
        assert_eq!(
            result.unwrap_err().to_string(),
            "the storage failed while renaming"
        );
        assert_eq!(world.storage.drafts().await.unwrap(), []);
    }
    world.script.clear();
    world.storage.create(&id(2)).await.unwrap();
    assert_eq!(world.storage.unsettled(), []);
    world.storage.sweep().await.unwrap();
    assert_eq!(live(world.dir.path()), Some(new()));
    assert_clean(&world.storage, world.dir.path()).await;
}

/// In two steps: as long as the disk may not know the new version, the old one is not thrown away, and whoever
/// does it later makes the new one last first.
#[tokio::test]
async fn the_old_version_stays_until_the_new_one_is_on_the_disk() {
    use Step::{Rename, Sync};
    // The directory of the site and that of the drafts, right after the new version was moved in.
    for failing in [0, 1] {
        let world = world(Way::Two).await;
        let trash = || {
            fs::read_dir(world.dir.path().join(".work/trash"))
                .unwrap()
                .count()
        };
        let (renames, syncs) = (AtomicU64::new(0), AtomicU64::new(0));
        world.script.set(move |step, _| {
            if step == Rename {
                let _before = renames.fetch_add(1, Ordering::Relaxed);
            }
            if step == Sync
                && renames.load(Ordering::Relaxed) == 2
                && syncs.fetch_add(1, Ordering::Relaxed) == failing
            {
                return Err(io::Error::other("broken"));
            }
            Ok(())
        });
        let _error = Action::Publish.run(&world.storage).await.unwrap_err();
        assert_eq!(live(world.dir.path()), Some(new()));
        let moved = world.dir.path().join(".work/moved").join(id(2).as_str());
        assert_eq!(on_disk(&moved.join("example.com/site")), Some(old()));
        assert_eq!(trash(), 0);
        let seen = Arc::new(Mutex::new(Vec::new()));
        world.script.set({
            let seen = Arc::clone(&seen);
            move |step, _| {
                if matches!(step, Rename | Sync) {
                    lock(&seen).push(step);
                }
                Ok(())
            }
        });
        world.storage.sweep().await.unwrap();
        world.script.clear();
        assert_eq!(lock(&seen)[..3], [Sync, Sync, Rename]);
        assert_eq!(live(world.dir.path()), Some(new()));
        assert_clean(&world.storage, world.dir.path()).await;
    }
}

/// `Ok` means that it lasts, also from the call after the one that could not note it on the disk. The same holds for
/// the errors by which a repeated call says that its work is done.
#[tokio::test]
async fn a_repeated_call_notes_it_on_the_disk() {
    for way in ways() {
        // With the directories a repeated call has to write: that of the site base and that of the drafts, or one.
        for (action, expected) in [
            (Action::Create, 1),
            (Action::Delete, 1),
            (Action::Discard, 1),
            (Action::Publish, 2),
            (Action::Unpublish, 2),
            (Action::Remove, 1),
        ] {
            let what = format!("{way:?} {action:?}");
            let world = world(way).await;
            let syncs = Arc::new(AtomicU64::new(0));
            let broken = Arc::new(AtomicBool::new(true));
            let happened = AtomicBool::new(false);
            world.script.set({
                let (syncs, broken) = (Arc::clone(&syncs), Arc::clone(&broken));
                move |step, name| {
                    // What does the work. A publish in two steps makes and moves other things before.
                    let work = match action {
                        Action::Publish => {
                            matches!(step, Step::Exchange | Step::Rename) && name == id(2).as_str()
                        }
                        _ => matches!(step, Step::Make | Step::Rename | Step::DeleteFile),
                    };
                    let _before = happened.fetch_or(work, Ordering::Relaxed);
                    if step == Step::Sync && happened.load(Ordering::Relaxed) {
                        if broken.load(Ordering::Relaxed) {
                            return Err(io::Error::other("broken"));
                        }
                        let _before = syncs.fetch_add(1, Ordering::Relaxed);
                    }
                    Ok(())
                }
            });
            // Done, but nobody knows whether it lasts; asking again does not help while the disk is broken.
            for _ in 0..3 {
                let error = action.run(&world.storage).await.unwrap_err();
                assert_eq!(
                    error.to_string(),
                    "the storage failed while writing a directory to the disk",
                    "{what}"
                );
                assert_eq!(state(&world.storage).await, action.state(true), "{what}");
            }
            broken.store(false, Ordering::Relaxed);
            let result = action.run(&world.storage).await;
            let done = match action {
                Action::Create | Action::Unpublish => {
                    matches!(result, Err(StorageError::DraftExists))
                }
                Action::Publish => matches!(result, Err(StorageError::DraftNotFound)),
                _ => result.is_ok(),
            };
            assert!(done, "{what}: {result:?}");
            assert_eq!(syncs.load(Ordering::Relaxed), expected, "{what}");
            world.script.clear();
        }
    }
}

/// The names of the steps, for tests in which it matters where something happens.
fn record(script: &Script) -> Arc<Mutex<Vec<(Step, String)>>> {
    let seen = Arc::new(Mutex::new(Vec::new()));
    script.set({
        let seen = Arc::clone(&seen);
        move |step, name| {
            lock(&seen).push((step, name.to_string_lossy().into_owned()));
            Ok(())
        }
    });
    seen
}

/// Without the file it is the directory in which something was deleted last that has to be written: the innermost one
/// that is left.
#[tokio::test]
async fn a_repeated_delete_writes_the_directory_that_changed() {
    let world = world(ways()[0]).await;
    for name in ["d/e/f/x", "d/b"] {
        let _size = write(&world.storage, &id(2), name, "x").await.unwrap();
    }
    world.script.set(|step, _| match step {
        Step::Sync => Err(io::Error::other("broken")),
        _ => Ok(()),
    });
    let file = path("d/e/f/x");
    let _error = world.storage.delete(&id(2), &file).await.unwrap_err();
    world.script.clear();
    // Reads the draft from the disk, so that only the directories on the way are opened below.
    let _error = write(&world.storage, &id(2), "D", "").await.unwrap_err();
    let seen = record(&world.script);
    let _changed = world.storage.delete(&id(2), &file).await.unwrap();
    world.script.clear();
    let expected = [
        (Step::Open, id(2).as_str().to_owned()),
        (Step::Open, "d".to_owned()),
        (Step::Sync, String::new()),
    ];
    assert_eq!(*lock(&seen), expected);
}

/// The first site of a base makes its directory. When noting that fails, the next attempt finds the directory and
/// notes it before the site is moved in.
#[tokio::test]
async fn the_directory_of_a_base_lasts_before_its_first_site() {
    use Step::{Rename, Sync};
    let world = world(ways()[0]).await;
    world.script.set(|step, _| match step {
        Sync => Err(io::Error::other("broken")),
        _ => Ok(()),
    });
    let _error = Action::PublishFirst.run(&world.storage).await.unwrap_err();
    assert!(world.dir.path().join("example.org").exists());
    let seen = record(&world.script);
    Action::PublishFirst.run(&world.storage).await.unwrap();
    world.script.clear();
    let mut steps: Vec<Step> = lock(&seen).iter().map(|(step, _)| *step).collect();
    steps.retain(|step| matches!(step, Step::Make | Rename | Sync));
    assert_eq!(steps, [Sync, Rename, Sync, Sync]);
}

/// Who throws the version away that a publish replaced.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Cleaner {
    Sweep,
    Discard,
    Open,
}

/// The publish has happened, but the disk may not know it, and somebody may still be reading the old version. Whoever
/// throws that away makes the new one last first, and keeps the files for as long as after any other publish.
#[tokio::test]
async fn a_version_whose_publish_failed_at_the_end_rests_too() {
    use Step::{Exchange, Rename, Sync};
    for way in ways() {
        for failing in [0, 1] {
            for cleaner in [Cleaner::Sweep, Cleaner::Discard, Cleaner::Open] {
                let what = format!("{way:?}, sync {failing} fails, {cleaner:?}");
                let world = world(way).await;
                // A second base: after a swap nobody knows in which one it was.
                fill(&world.storage, &id(4), &new()).await;
                let first = SiteKey::new("example.org", "first").unwrap();
                let _done = world
                    .storage
                    .publish(&id(4), &first, Limits::NONE)
                    .await
                    .unwrap();
                drop(world.storage);
                let hour = Duration::from_hours(1);
                let mut storage = reopen(world.dir.path(), way, hour, &world.script).await;
                let (moved, syncs) = (AtomicBool::new(false), AtomicU64::new(0));
                world.script.set(move |step, name| {
                    if matches!(step, Exchange | Rename) && name == id(2).as_str() {
                        moved.store(true, Ordering::Relaxed);
                    }
                    if step == Sync
                        && moved.load(Ordering::Relaxed)
                        && syncs.fetch_add(1, Ordering::Relaxed) == failing
                    {
                        return Err(io::Error::other("broken"));
                    }
                    Ok(())
                });
                let _error = Action::Publish.run(&storage).await.unwrap_err();
                world.script.clear();
                assert_eq!(live(world.dir.path()), Some(new()), "{what}");
                assert!(storage.drafts().await.unwrap().is_empty(), "{what}");

                let trash = || on_disk(&world.dir.path().join(".work/trash")).unwrap();
                let work = |name: &str| {
                    let name = format!(".work/{name}/{}", id(2));
                    on_disk(&world.dir.path().join(name))
                };
                let kept = || match way {
                    Way::One => work("drafts") == Some(old()),
                    Way::Two => work("moved").is_some_and(|files| files.len() == old().len()),
                };
                assert!(kept(), "{what}");
                // It stays where it is while the disk cannot be written.
                world.script.set(|step, _| match step {
                    Sync => Err(io::Error::other("still broken")),
                    _ => Ok(()),
                });
                let _error = storage.sweep().await.unwrap_err();
                let _error = storage.discard(&id(2)).await.unwrap_err();
                world.script.clear();
                assert!(kept(), "{what}");
                assert!(trash().is_empty(), "{what}");

                let seen = record(&world.script);
                match cleaner {
                    Cleaner::Sweep => storage.sweep().await.unwrap(),
                    Cleaner::Discard => storage.discard(&id(2)).await.unwrap(),
                    Cleaner::Open => {
                        drop(storage);
                        storage = FsStorage::open_probed(
                            world.dir.path().to_owned(),
                            hour,
                            world.script.probe(),
                        )
                        .await
                        .unwrap();
                    }
                }
                world.script.clear();
                let mut steps = lock(&seen).clone();
                steps.retain(|(step, _)| matches!(step, Sync | Rename));
                let at = steps
                    .iter()
                    .position(|(step, name)| *step == Rename && name == id(2).as_str())
                    .unwrap();
                // The base of the site, or both bases; and the drafts.
                let before = if way == Way::One { 3 } else { 2 };
                assert!(at >= before, "{what}: {steps:?}");
                let before = &steps[at - before..at];
                assert!(
                    before.iter().all(|(step, _)| *step == Sync),
                    "{what}: {steps:?}"
                );

                assert!(!kept(), "{what}");
                assert_eq!(trash().len(), old().len(), "{what}");
                assert_eq!(lock(&storage.store.resting).len(), 1, "{what}");
                storage.sweep().await.unwrap();
                assert_eq!(trash().len(), old().len(), "{what}");
                assert_eq!(live(world.dir.path()), Some(new()), "{what}");
                drop(storage);
                let storage = reopen(world.dir.path(), way, Duration::ZERO, &world.script).await;
                assert_clean(&storage, world.dir.path()).await;
            }
        }
    }
}

/// A sweep that finds nothing writes nothing.
#[tokio::test]
async fn a_sweep_without_work_does_not_write() {
    let world = world(ways()[0]).await;
    world.storage.sweep().await.unwrap();
    let seen = record(&world.script);
    world.storage.sweep().await.unwrap();
    world.script.clear();
    // What was moved away; and the draft, for its mark.
    let expected = [
        (Step::List, String::new()),
        (Step::Open, id(2).as_str().to_owned()),
    ];
    assert_eq!(*lock(&seen), expected);
}

/// One draft that cannot be looked at does not keep the versions that were replaced.
#[tokio::test]
#[cfg(target_os = "linux")]
async fn a_sweep_goes_on_after_a_draft_it_cannot_open() {
    let world = world(Way::One).await;
    world.script.set(|step, _| match step {
        Step::Rename => Err(io::Error::other("broken")),
        _ => Ok(()),
    });
    // Swapped, and the old version not thrown away.
    Action::Publish.run(&world.storage).await.unwrap();
    world.script.clear();
    for number in [3, 4, 5] {
        world.storage.create(&id(number)).await.unwrap();
    }
    world.script.set(|step, name| {
        if step == Step::Open && name == id(4).as_str() {
            return Err(io::Error::other("broken"));
        }
        Ok(())
    });
    let error = world.storage.sweep().await.unwrap_err();
    world.script.clear();
    assert_eq!(
        error.to_string(),
        "the storage failed while opening a directory"
    );
    assert_clean(&world.storage, world.dir.path()).await;
    assert_eq!(live(world.dir.path()), Some(new()));
}

/// What stands where the old version of the site has to go back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Obstacle {
    File,
    EmptyFolder,
    Folder,
    FileAsBase,
    #[cfg(unix)]
    Link,
    #[cfg(unix)]
    LinkAsBase,
}

const OBSTACLES: &[Obstacle] = &[
    Obstacle::File,
    Obstacle::EmptyFolder,
    Obstacle::Folder,
    Obstacle::FileAsBase,
    #[cfg(unix)]
    Obstacle::Link,
    #[cfg(unix)]
    Obstacle::LinkAsBase,
];

impl Obstacle {
    /// Its path below the root, as the store has to name it.
    fn place(self) -> &'static str {
        match self {
            Self::File | Self::EmptyFolder | Self::Folder => "example.com/site",
            Self::FileAsBase => "example.com",
            #[cfg(unix)]
            Self::Link => "example.com/site",
            #[cfg(unix)]
            Self::LinkAsBase => "example.com",
        }
    }

    fn put(self, root: &Path) {
        let at = root.join(self.place());
        if self.place() == "example.com" {
            fs::remove_dir(&at).unwrap();
        }
        match self {
            Self::File | Self::FileAsBase => fs::write(at, "foreign").unwrap(),
            Self::EmptyFolder => fs::create_dir(at).unwrap(),
            Self::Folder => {
                fs::create_dir(&at).unwrap();
                fs::write(at.join("foreign"), "").unwrap();
            }
            #[cfg(unix)]
            Self::Link | Self::LinkAsBase => std::os::unix::fs::symlink("nowhere", at).unwrap(),
        }
    }

    /// What the operator does.
    fn take_away(self, root: &Path) {
        let at = root.join(self.place());
        match self {
            Self::EmptyFolder | Self::Folder => fs::remove_dir_all(at).unwrap(),
            _ => fs::remove_file(at).unwrap(),
        }
    }

    /// Another site; below the same base where that is free.
    fn other(self) -> SiteKey {
        let base = match self.place() {
            "example.com" => "example.org",
            _ => "example.com",
        };
        SiteKey::new(base, "other").unwrap()
    }

    fn unsettled(self) -> Unsettled {
        Unsettled {
            draft: id(2).as_str().to_owned(),
            sites: vec!["example.com/site".to_owned()],
            in_the_way: Some(self.place().to_owned()),
            missing: None,
        }
    }
}

/// The old version of the site cannot go back. Next to it: another site, and draft 4.
async fn blocked(obstacle: Obstacle) -> World {
    let world = world(Way::Two).await;
    fill(&world.storage, &id(5), &old()).await;
    let _done = world
        .storage
        .publish(&id(5), &obstacle.other(), Limits::NONE)
        .await
        .unwrap();
    fill(&world.storage, &id(4), &new()).await;
    take_the_site_away(&world).await;
    obstacle.put(world.dir.path());
    world
}

fn assert_in_the_way<T: std::fmt::Debug>(result: Result<T, StorageError>, obstacle: Obstacle) {
    match result {
        Err(StorageError::Foreign { path }) => assert_eq!(path, obstacle.place(), "{obstacle:?}"),
        other => panic!("{obstacle:?}: {other:?}"),
    }
}

/// Something foreign in the place of one site is the trouble of that site only: the store starts, says what is wrong,
/// cleans up, and changes and reads all others.
#[tokio::test]
async fn something_in_the_place_of_a_site_stops_only_that_site() {
    for &obstacle in OBSTACLES {
        let world = blocked(obstacle).await;
        let storage = &world.storage;
        let root = world.dir.path();

        // Nothing changes the site, nor takes away what says that the old version has to come back.
        for _ in 0..2 {
            assert_in_the_way(
                storage.publish(&id(2), &site(), Limits::NONE).await,
                obstacle,
            );
            assert_in_the_way(
                storage.publish(&id(4), &site(), Limits::NONE).await,
                obstacle,
            );
            assert_in_the_way(storage.unpublish(&site(), &id(3)).await, obstacle);
            assert_in_the_way(storage.remove(&site()).await, obstacle);
            assert_in_the_way(storage.discard(&id(2)).await, obstacle);
            assert_in_the_way(
                storage
                    .publish(&id(2), &obstacle.other(), Limits::NONE)
                    .await,
                obstacle,
            );
            assert_eq!(storage.unsettled(), [obstacle.unsettled()]);
        }

        // Parts and trash go, and the sweep still says what is wrong.
        fs::write(root.join(".work/parts/77"), "").unwrap();
        fs::write(root.join(".work/trash/note"), "").unwrap();
        assert_in_the_way(storage.sweep().await, obstacle);
        for name in ["parts", "trash"] {
            let left = fs::read_dir(root.join(WORK).join(name)).unwrap().count();
            assert_eq!(left, 0, "{obstacle:?} {name}");
        }

        // The same after a restart, which does not fail.
        fs::write(root.join(".work/parts/77"), "").unwrap();
        drop(world.storage);
        let storage = reopen(root, Way::Two, Duration::ZERO, &world.script).await;
        assert_eq!(storage.unsettled(), [obstacle.unsettled()]);
        for name in ["parts", "trash"] {
            let left = fs::read_dir(root.join(WORK).join(name)).unwrap().count();
            assert_eq!(left, 0, "{obstacle:?} {name}");
        }

        // Another site of the same base, and one of the same name below another base.
        let other = obstacle.other();
        let same_name = SiteKey::new("example.org", "site").unwrap();
        assert_eq!(
            content(&storage, Tree::Site(other.clone())).await,
            Some(old())
        );
        let _size = write(&storage, &id(4), "more", "").await.unwrap();
        let _changed = storage.delete(&id(4), &path("more")).await.unwrap();
        let published = storage.publish(&id(4), &other, Limits::NONE).await.unwrap();
        assert!(published.replaced);
        storage.unpublish(&other, &id(3)).await.unwrap();
        let _done = storage
            .publish(&id(3), &same_name, Limits::NONE)
            .await
            .unwrap();
        assert_eq!(
            content(&storage, Tree::Site(same_name.clone())).await,
            Some(new())
        );
        storage.remove(&same_name).await.unwrap();
        storage.create(&id(6)).await.unwrap();
        storage.discard(&id(6)).await.unwrap();
        assert_eq!(storage.drafts().await.unwrap(), [id(2)]);
        assert_eq!(storage.unsettled(), [obstacle.unsettled()]);

        // Once the place is free, any call that settles brings the old version back.
        obstacle.take_away(root);
        storage.sweep().await.unwrap();
        assert_eq!(storage.unsettled(), []);
        assert_eq!(live(root), Some(old()), "{obstacle:?}");
        Action::Publish.run(&storage).await.unwrap();
        assert_eq!(live(root), Some(new()));
        storage.sweep().await.unwrap();
        assert_clean(&storage, root).await;
    }
}

/// What happens to other sites while one cannot go back.
#[derive(Debug, Clone, Copy)]
enum Beside {
    Sweep,
    Create,
    Discard,
    Replace,
    First,
    Unpublish,
    Remove,
    /// Refused, whatever else fails.
    Refused,
}

impl Beside {
    const ALL: [Self; 8] = [
        Self::Sweep,
        Self::Create,
        Self::Discard,
        Self::Replace,
        Self::First,
        Self::Unpublish,
        Self::Remove,
        Self::Refused,
    ];

    async fn run(self, storage: &FsStorage, obstacle: Obstacle) -> Result<(), StorageError> {
        let other = obstacle.other();
        match self {
            Self::Sweep => storage.sweep().await,
            Self::Create => storage.create(&id(3)).await,
            Self::Discard => storage.discard(&id(4)).await,
            Self::Replace => storage
                .publish(&id(4), &other, Limits::NONE)
                .await
                .map(drop),
            Self::First => {
                let first = SiteKey::new("example.org", "first").unwrap();
                storage
                    .publish(&id(4), &first, Limits::NONE)
                    .await
                    .map(drop)
            }
            Self::Unpublish => storage.unpublish(&other, &id(3)).await,
            Self::Remove => storage.remove(&other).await,
            Self::Refused => {
                let _error = storage.discard(&id(2)).await.unwrap_err();
                let _error = storage
                    .publish(&id(2), &other, Limits::NONE)
                    .await
                    .unwrap_err();
                let _error = storage
                    .publish(&id(4), &site(), Limits::NONE)
                    .await
                    .unwrap_err();
                let _error = storage.remove(&site()).await.unwrap_err();
                Ok(())
            }
        }
    }
}

/// The version that was served is there again as soon as its place is free, with the draft that was to replace it.
/// The other site is a whole version or gone.
async fn assert_nothing_is_lost(storage: &FsStorage, root: &Path, obstacle: Obstacle, what: &str) {
    assert_eq!(storage.unsettled(), [obstacle.unsettled()], "{what}");
    let other = content(storage, Tree::Site(obstacle.other())).await;
    let whole = [Some(old()), Some(new()), None];
    assert!(whole.contains(&other), "{what}: {other:?}");
    obstacle.take_away(root);
    storage.sweep().await.unwrap();
    assert_eq!(live(root), Some(old()), "{what}");
    assert_eq!(
        content(storage, Tree::Draft(id(2))).await,
        Some(new()),
        "{what}"
    );
    assert_eq!(storage.unsettled(), [], "{what}");
    assert_clean(storage, root).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_crash_while_a_site_cannot_go_back_loses_nothing() {
    for &obstacle in OBSTACLES {
        for action in Beside::ALL {
            let world = blocked(obstacle).await;
            let crashes = tempfile::tempdir().unwrap();
            let count = Arc::new(AtomicU64::new(0));
            world.script.set({
                let (from, to) = (world.dir.path().to_owned(), crashes.path().to_owned());
                let count = Arc::clone(&count);
                move |_, _| {
                    let number = count.fetch_add(1, Ordering::Relaxed);
                    copy(&from, &to.join(number.to_string()));
                    Ok(())
                }
            });
            let result = action.run(&world.storage, obstacle).await;
            world.script.clear();
            assert_eq!(
                result.is_err(),
                matches!(action, Beside::Sweep),
                "{result:?}"
            );
            let count = count.load(Ordering::Relaxed);
            assert!(count >= 3, "{obstacle:?} {action:?}: {count}");
            for number in 0..count {
                let root = crashes.path().join(number.to_string());
                let what = format!("{obstacle:?} {action:?} before step {number}");
                let storage = reopen(&root, Way::Two, Duration::ZERO, &Script::default()).await;
                assert_nothing_is_lost(&storage, &root, obstacle, &what).await;
            }
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_failure_while_a_site_cannot_go_back_loses_nothing() {
    for &obstacle in OBSTACLES {
        for action in Beside::ALL {
            for failing in 0.. {
                let world = blocked(obstacle).await;
                let what = format!("{obstacle:?} {action:?}, step {failing} fails");
                let number = Arc::new(AtomicU64::new(0));
                world.script.set({
                    let number = Arc::clone(&number);
                    move |_, _| {
                        if number.fetch_add(1, Ordering::Relaxed) == failing {
                            return Err(io::Error::other("broken"));
                        }
                        Ok(())
                    }
                });
                let _result = action.run(&world.storage, obstacle).await;
                world.script.clear();
                // What was found out last may be the failure.
                let _error = world.storage.sweep().await.unwrap_err();
                assert_nothing_is_lost(&world.storage, world.dir.path(), obstacle, &what).await;
                if number.load(Ordering::Relaxed) <= failing {
                    assert!(failing >= 3, "{what}");
                    break;
                }
            }
        }
    }
}

/// While the new version may not last, the old one is still needed: changes of that site are refused, those of others are
/// not. Nothing stands in the way, so nothing is named.
#[tokio::test]
async fn a_failing_disk_stops_only_the_site_it_concerns() {
    let world = world(Way::Two).await;
    fill(&world.storage, &id(4), &new()).await;
    // Moving to the trash is what fails.
    world.script.set({
        let moved = AtomicU64::new(0);
        move |step, name| {
            if step == Step::Rename
                && name == id(2).as_str()
                && moved.fetch_add(1, Ordering::Relaxed) > 0
            {
                return Err(io::Error::other("broken"));
            }
            Ok(())
        }
    });
    Action::Publish.run(&world.storage).await.unwrap();
    let expected = Unsettled {
        draft: id(2).as_str().to_owned(),
        sites: vec!["example.com/site".to_owned()],
        in_the_way: None,
        missing: None,
    };
    assert_eq!(world.storage.unsettled(), std::slice::from_ref(&expected));
    for result in [
        world.storage.remove(&site()).await,
        world.storage.unpublish(&site(), &id(3)).await,
        world
            .storage
            .publish(&id(4), &site(), Limits::NONE)
            .await
            .map(drop),
        world.storage.sweep().await,
    ] {
        assert_eq!(
            result.unwrap_err().to_string(),
            "the storage failed while renaming"
        );
    }
    let first = SiteKey::new("example.org", "first").unwrap();
    let _done = world
        .storage
        .publish(&id(4), &first, Limits::NONE)
        .await
        .unwrap();
    assert_eq!(world.storage.unsettled(), [expected]);
    world.script.clear();
    world.storage.remove(&site()).await.unwrap();
    assert_eq!(world.storage.unsettled(), []);
    assert_eq!(world.storage.sites().await.unwrap(), [first]);
}

/// When it cannot be read whose version was moved away, it may be anybody's.
#[tokio::test]
async fn nobody_changes_a_site_while_it_is_unknown_what_was_moved_away() {
    let world = world(Way::Two).await;
    let moved = world.dir.path().join(".work/moved").join(id(9).as_str());
    fs::create_dir_all(moved.join("example.com/gone")).unwrap();
    fs::create_dir(world.dir.path().join("example.com/gone")).unwrap();
    world.script.set(|step, name| {
        if step == Step::Open && name == id(9).as_str() {
            return Err(io::Error::other("broken"));
        }
        Ok(())
    });
    let _error = Action::Remove.run(&world.storage).await.unwrap_err();
    assert_eq!(live(world.dir.path()), Some(old()));
    let _error = world.storage.sweep().await.unwrap_err();
    let expected = Unsettled {
        draft: id(9).as_str().to_owned(),
        sites: Vec::new(),
        in_the_way: None,
        missing: None,
    };
    assert_eq!(world.storage.unsettled(), [expected]);
    world.script.clear();
    Action::Remove.run(&world.storage).await.unwrap();
    assert_eq!(world.storage.unsettled(), []);
}

/// Of several, each is settled for itself, and one that somebody took away by hand is not reported any more.
#[tokio::test]
async fn every_interrupted_publish_is_settled_for_itself() {
    let world = blocked(Obstacle::File).await;
    let root = world.dir.path();
    let moved = |number| root.join(".work/moved").join(id(number).as_str());
    for number in [6, 7, 8, 9] {
        world.storage.create(&id(number)).await.unwrap();
        let away = moved(number).join(format!("example.com/s{number}"));
        fs::create_dir_all(&away).unwrap();
        fs::write(away.join("a"), "").unwrap();
    }
    fs::write(root.join("example.com/s7"), "").unwrap();
    let _error = world.storage.sweep().await.unwrap_err();
    let blocked = Unsettled {
        draft: id(7).as_str().to_owned(),
        sites: vec!["example.com/s7".to_owned()],
        in_the_way: Some("example.com/s7".to_owned()),
        missing: None,
    };
    assert_eq!(
        world.storage.unsettled(),
        [Obstacle::File.unsettled(), blocked]
    );
    for number in [6, 8, 9] {
        assert!(root.join(format!("example.com/s{number}/a")).exists());
        assert!(!moved(number).exists());
    }
    fs::remove_dir_all(moved(7)).unwrap();
    assert_in_the_way(world.storage.sweep().await, Obstacle::File);
    assert_eq!(world.storage.unsettled(), [Obstacle::File.unsettled()]);
}

/// What the operator does to the new version, or somebody else.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Taken {
    Site,
    Base,
    FileInstead,
    FileAsBase,
    #[cfg(unix)]
    LinkAsBase,
}

const TAKEN: &[Taken] = &[
    Taken::Site,
    Taken::Base,
    Taken::FileInstead,
    Taken::FileAsBase,
    #[cfg(unix)]
    Taken::LinkAsBase,
];

impl Taken {
    fn place(self) -> &'static str {
        match self {
            Self::Site | Self::FileInstead => "example.com/site",
            _ => "example.com",
        }
    }

    fn take(self, root: &Path, outside: &Path) {
        let at = root.join(self.place());
        fs::rename(&at, outside.join("kept")).unwrap();
        match self {
            Self::Site | Self::Base => {}
            Self::FileInstead | Self::FileAsBase => fs::write(at, "").unwrap(),
            #[cfg(unix)]
            Self::LinkAsBase => std::os::unix::fs::symlink("nowhere", at).unwrap(),
        }
    }

    fn put_back(self, root: &Path, outside: &Path) {
        let at = root.join(self.place());
        if !matches!(self, Self::Site | Self::Base) {
            fs::remove_file(&at).unwrap();
        }
        fs::rename(outside.join("kept"), at).unwrap();
    }
}

/// Draft 2 is published in two steps, but the old version cannot be thrown away. Then somebody takes the new one
/// away. Next to it: another site, and draft 4.
async fn taken(how: Taken, outside: &Path) -> World {
    let world = world(Way::Two).await;
    fill(&world.storage, &id(5), &old()).await;
    let other = SiteKey::new("example.org", "other").unwrap();
    let _done = world
        .storage
        .publish(&id(5), &other, Limits::NONE)
        .await
        .unwrap();
    fill(&world.storage, &id(4), &new()).await;
    let renames = AtomicU64::new(0);
    world.script.set(move |step, _| {
        if step == Step::Rename && renames.fetch_add(1, Ordering::Relaxed) == 2 {
            return Err(io::Error::other("broken"));
        }
        Ok(())
    });
    Action::Publish.run(&world.storage).await.unwrap();
    world.script.clear();
    assert_eq!(live(world.dir.path()), Some(new()));
    how.take(world.dir.path(), outside);
    world
}

fn assert_missing<T: std::fmt::Debug>(result: Result<T, StorageError>, what: &str) {
    match result {
        Err(StorageError::Missing { path }) => assert_eq!(path, "example.com/site", "{what}"),
        other => panic!("{what}: {other:?}"),
    }
}

/// #486: neither the draft nor the site is there, so the version that was replaced may be the only one left. It is
/// kept and reported until the new one is back or the site is removed.
#[tokio::test]
async fn an_old_version_is_kept_while_the_new_one_is_missing() {
    for (&how, removed) in TAKEN.iter().flat_map(|how| [(how, false), (how, true)]) {
        let what = format!("{how:?}, removed: {removed}");
        let outside = tempfile::tempdir().unwrap();
        let world = taken(how, outside.path()).await;
        let root = world.dir.path();
        let expected = [Unsettled {
            draft: id(2).as_str().to_owned(),
            sites: vec!["example.com/site".to_owned()],
            in_the_way: None,
            missing: Some("example.com/site".to_owned()),
        }];
        let kept = root
            .join(".work/moved")
            .join(id(2).as_str())
            .join("example.com/site");
        for _ in 0..2 {
            let storage = &world.storage;
            assert_missing(storage.sweep().await, &what);
            assert_missing(storage.create(&id(2)).await, &what);
            assert_missing(storage.discard(&id(2)).await, &what);
            assert_missing(storage.publish(&id(4), &site(), Limits::NONE).await, &what);
            assert_missing(storage.unpublish(&site(), &id(3)).await, &what);
            assert_eq!(storage.unsettled(), expected, "{what}");
            assert_eq!(on_disk(&kept), Some(old()), "{what}");
        }
        drop(world.storage);
        let storage = reopen(root, Way::Two, Duration::ZERO, &world.script).await;
        assert_eq!(storage.unsettled(), expected, "{what}");
        assert_eq!(on_disk(&kept), Some(old()), "{what}");
        // The others go on.
        let other = SiteKey::new("example.org", "other").unwrap();
        let published = storage.publish(&id(4), &other, Limits::NONE).await.unwrap();
        assert!(published.replaced, "{what}");
        assert_eq!(storage.sites().await.unwrap(), [other], "{what}");

        // A link in the place of the base is refused, as always.
        if removed && !root.join("example.com").is_symlink() {
            storage.remove(&site()).await.unwrap();
            assert_eq!(live(root), None, "{what}");
        } else {
            how.put_back(root, outside.path());
            storage.sweep().await.unwrap();
            assert_eq!(live(root), Some(new()), "{what}");
        }
        assert_eq!(storage.unsettled(), [], "{what}");
        storage.sweep().await.unwrap();
        assert_clean(&storage, root).await;
    }
}

/// Removing a site gives up what is kept of that site, and of no other.
#[tokio::test]
async fn a_removed_site_takes_only_its_own_old_version_with_it() {
    let outside = tempfile::tempdir().unwrap();
    let world = taken(Taken::Site, outside.path()).await;
    let moved = |number| {
        world
            .dir
            .path()
            .join(".work/moved")
            .join(id(number).as_str())
    };
    // Another site of the same base, and one of the same name below another base.
    let others = ["example.com/another", "example.net/site"];
    for name in others {
        let away = moved(8).join(name);
        fs::create_dir_all(&away).unwrap();
        fs::write(away.join("a"), "").unwrap();
    }
    world.storage.remove(&site()).await.unwrap();
    assert!(!moved(2).exists());
    for name in others {
        assert!(moved(8).join(name).join("a").exists(), "{name}");
    }
    let unsettled = world.storage.unsettled();
    assert_eq!(unsettled.len(), 1);
    assert_eq!(unsettled[0].draft, id(8).as_str());
    assert!(unsettled[0].missing.is_some());
}

/// The old version is in the trash, but the disk may not know it. When the site were taken away now and the machine
/// stopped, the old version would be back alone, as if the new one had been lost.
#[tokio::test]
async fn a_site_stays_until_the_disk_knows_that_the_old_version_is_gone() {
    let world = world(Way::Two).await;
    fill(&world.storage, &id(5), &old()).await;
    let other = SiteKey::new("example.org", "other").unwrap();
    let _done = world
        .storage
        .publish(&id(5), &other, Limits::NONE)
        .await
        .unwrap();
    let renames = AtomicU64::new(0);
    world.script.set(move |step, _| {
        let _before = renames.fetch_add(u64::from(step == Step::Rename), Ordering::Relaxed);
        if step == Step::Sync && renames.load(Ordering::Relaxed) == 3 {
            return Err(io::Error::other("broken"));
        }
        Ok(())
    });
    Action::Publish.run(&world.storage).await.unwrap();
    let moved = world.dir.path().join(".work/moved").join(id(2).as_str());
    assert!(!moved.exists());
    assert_eq!(world.storage.unsettled().len(), 1);
    world.script.set(|step, _| match step {
        Step::Sync => Err(io::Error::other("still broken")),
        _ => Ok(()),
    });
    let _error = world.storage.remove(&site()).await.unwrap_err();
    assert_eq!(live(world.dir.path()), Some(new()));
    // Another site has nothing to do with it, although this fails at the end as well.
    let _error = world.storage.remove(&other).await.unwrap_err();
    assert!(!world.dir.path().join("example.org/other").exists());
    assert_eq!(world.storage.unsettled().len(), 1);
    world.script.clear();
    world.storage.remove(&site()).await.unwrap();
    assert_eq!(live(world.dir.path()), None);
    assert_eq!(world.storage.unsettled(), []);
}

/// A store that cannot read what was moved away opens and serves, but changes no site. It says so, although it cannot
/// say which publishes there are.
#[tokio::test]
async fn a_store_that_cannot_read_what_was_moved_away_says_so() {
    let world = world(Way::Two).await;
    drop(world.storage);
    world.script.set(|step, _| match step {
        Step::Exchange => Err(io::ErrorKind::Unsupported.into()),
        Step::List => Err(io::Error::other("broken")),
        _ => Ok(()),
    });
    let storage = FsStorage::open_probed(
        world.dir.path().to_owned(),
        Duration::ZERO,
        world.script.probe(),
    )
    .await
    .unwrap();
    let expected = Unsettled {
        draft: String::new(),
        sites: Vec::new(),
        in_the_way: None,
        missing: None,
    };
    assert_eq!(storage.unsettled(), [expected]);
    for result in [storage.sweep().await, Action::Publish.run(&storage).await] {
        assert_eq!(
            result.unwrap_err().to_string(),
            "the storage failed while reading a directory"
        );
    }
    assert_eq!(content(&storage, Tree::Site(site())).await, Some(old()));
    // That it can be read again is all there is to do: nothing is written.
    let seen = record(&world.script);
    storage.sweep().await.unwrap();
    world.script.clear();
    assert_eq!(storage.unsettled(), []);
    assert!(lock(&seen).iter().all(|(step, _)| *step != Step::Sync));
    Action::Publish.run(&storage).await.unwrap();
    assert_eq!(live(world.dir.path()), Some(new()));
}

/// Why the caller must not take an aborted request for an answer (ADR 0049): the publish goes on, and until it is
/// through, the draft is there.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_publish_goes_on_when_its_caller_gives_up() {
    let world = world(ways()[0]).await;
    let (reached, arrival) = std::sync::mpsc::channel();
    let (go, wait) = std::sync::mpsc::channel::<()>();
    let gate = Mutex::new(Some((reached, wait)));
    world.script.set(move |step, _| {
        let first = (step == Step::Open).then(|| lock(&gate).take()).flatten();
        if let Some((reached, wait)) = first {
            reached.send(()).unwrap();
            // Bounded too: a publish that stops here with a lock in its hand keeps the test from its next line.
            wait.recv_timeout(Duration::from_secs(30)).unwrap();
        }
        Ok(())
    });
    let storage = world.storage.clone();
    let request = tokio::spawn(async move { Action::Publish.run(&storage).await });
    // Bounded: a hook that is never asked has to fail here, not to keep the test going (#372).
    let arrival =
        tokio::task::spawn_blocking(move || arrival.recv_timeout(Duration::from_secs(30)));
    arrival.await.unwrap().unwrap();
    request.abort();
    assert!(request.await.unwrap_err().is_cancelled());
    // Looks as if nothing had happened, and nothing will.
    assert_eq!(world.storage.drafts().await.unwrap(), [id(2)]);
    assert_eq!(live(world.dir.path()), Some(old()));
    go.send(()).unwrap();
    // A repeated publish waits for it and says that it is done.
    let again = Action::Publish.run(&world.storage).await;
    assert!(
        matches!(again, Err(StorageError::DraftNotFound)),
        "{again:?}"
    );
    assert_eq!(live(world.dir.path()), Some(new()));
}

/// One part that cannot be moved does not keep the others, nor the trash.
#[tokio::test]
async fn a_sweep_goes_on_after_a_part_it_cannot_move() {
    let world = world(ways()[0]).await;
    let work = world.dir.path().join(WORK);
    for name in ["parts/a", "parts/b", "parts/c", "trash/note"] {
        fs::write(work.join(name), "").unwrap();
    }
    world.script.set(|step, name| {
        if step == Step::Rename && name == "b" {
            return Err(io::Error::other("broken"));
        }
        Ok(())
    });
    let error = world.storage.sweep().await.unwrap_err();
    world.script.clear();
    assert_eq!(error.to_string(), "the storage failed while renaming");
    assert_eq!(on_disk(&work.join("parts")), Some(files(&[("b", "")])));
    assert_eq!(on_disk(&work.join("trash")), Some(Files::new()));
}

/// No draft comes into being while somebody settles under its id.
#[tokio::test]
async fn a_draft_is_made_under_the_lock() {
    let world = world(ways()[0]).await;
    let held = Arc::new(Mutex::new(Vec::new()));
    world.script.set({
        let (store, held) = (Arc::clone(&world.storage.store), Arc::clone(&held));
        move |step, _| {
            if step == Step::Make {
                lock(&held).push(is_locked(&store.switch));
            }
            Ok(())
        }
    });
    world.storage.create(&id(3)).await.unwrap();
    world.script.clear();
    assert_eq!(*lock(&held), [true]);
}

/// Nobody settles or clears away between the look at what was moved away and the move of the draft.
#[tokio::test]
async fn a_draft_is_discarded_under_one_lock() {
    let world = world_without_its_site().await;
    let held = Arc::new(Mutex::new(Vec::new()));
    world.script.set({
        let (store, held) = (Arc::clone(&world.storage.store), Arc::clone(&held));
        move |step, _| {
            if step == Step::Rename {
                lock(&held).push(is_locked(&store.switch));
            }
            Ok(())
        }
    });
    let store = Arc::clone(&world.storage.store);
    store.throw_away(&id(2)).unwrap();
    world.script.clear();
    // The old version comes back, its directory goes, the draft goes.
    assert_eq!(*lock(&held), [true, true, true]);
    assert!(!is_locked(&store.switch));
}

#[tokio::test]
#[cfg(target_os = "linux")]
async fn everything_is_written_to_the_disk_in_the_right_order() {
    use Step::{
        CreateFile, DeleteFile, DeleteFolder, Exchange, Make, Open, Rename, SetMode, Sync, Write,
    };
    // Looking and setting modes aside: what changes names, and when it is made to last.
    let order = async |way, action| {
        let mut steps = steps(way, action).await;
        steps.retain(|step| !matches!(step, Open | Step::List | SetMode));
        steps
    };
    assert_eq!(order(Way::One, Action::Create).await, [Make, Sync]);
    // Two directories, each noted in the one above it; then the file. The last step looks for a part that
    // is not there any more.
    assert_eq!(
        order(Way::One, Action::PutNew).await,
        [
            CreateFile, Write, Make, Sync, Make, Sync, Rename, Sync, DeleteFile
        ]
    );
    assert_eq!(
        order(Way::One, Action::PutOver).await,
        [CreateFile, Write, Rename, Sync, DeleteFile]
    );
    assert_eq!(
        order(Way::One, Action::Delete).await,
        [DeleteFile, DeleteFolder, Sync]
    );
    // The mark lasts before the swap, the swap before the old version is thrown away.
    assert_eq!(
        order(Way::One, Action::Publish).await,
        [Sync, Exchange, Sync, Sync, Rename]
    );
    assert_eq!(
        order(Way::Two, Action::Publish).await,
        [
            // Both directories twice: once for the caller, once by whoever throws the old version away. At the end
            // that this one is gone.
            Make, Sync, Make, Sync, Rename, Sync, Rename, Sync, Sync, Sync, Sync, Rename, Sync
        ]
    );
    assert_eq!(
        order(Way::One, Action::PublishFirst).await,
        // The base twice: it may be there from an attempt that failed at noting it.
        [Make, Sync, Sync, Rename, Sync, Sync]
    );
    assert_eq!(
        order(Way::One, Action::Unpublish).await,
        [Sync, Rename, Sync, Sync]
    );
    assert_eq!(order(Way::One, Action::Remove).await, [Rename, Sync]);
    // Gone for good, and only then its files are deleted.
    let discard = order(Way::One, Action::Discard).await;
    assert_eq!(discard[..2], [Rename, Sync]);
}

/// The old version is back on the disk before the draft goes, which says that it has to come back. Also when it
/// was moved back before, and only noting that has failed.
#[tokio::test]
async fn a_discard_makes_the_old_version_last_first() {
    use Step::{Rename, Sync};
    // In the order of a publish in two steps: the new version cannot be moved in, or it cannot and the old one
    // is moved back, which is not noted. The root is noted before anything is moved into a base.
    for (works, expected) in [
        (0, &[Sync, Rename, Sync, Rename, Sync, Rename, Sync][..]),
        (1, &[Sync, Sync, Rename, Sync, Rename, Sync][..]),
    ] {
        let world = world(Way::Two).await;
        let renames = AtomicU64::new(0);
        world.script.set(move |step, _| {
            let number = match step {
                Rename => renames.fetch_add(1, Ordering::Relaxed),
                _ => renames.load(Ordering::Relaxed),
            };
            // The first one moves the old version away, the second one is that of the draft.
            let broken = match step {
                Rename => number == 1 || number > 1 + works,
                Sync => number > 1 + works,
                _ => false,
            };
            if broken {
                return Err(io::Error::other("broken"));
            }
            Ok(())
        });
        let _error = Action::Publish.run(&world.storage).await.unwrap_err();
        let seen = Arc::new(Mutex::new(Vec::new()));
        world.script.set({
            let seen = Arc::clone(&seen);
            move |step, _| {
                if matches!(step, Rename | Sync | Step::DeleteFile) {
                    lock(&seen).push(step);
                }
                Ok(())
            }
        });
        world.storage.discard(&id(2)).await.unwrap();
        world.script.clear();
        assert_eq!(lock(&seen)[..expected.len()], *expected, "{works}");
        assert_eq!(live(world.dir.path()), Some(old()));
    }
}

#[tokio::test]
#[cfg(target_os = "linux")]
async fn a_mode_is_set_only_where_it_is_wrong() {
    let count = async |action| {
        let steps = steps(Way::One, action).await;
        steps.iter().filter(|step| **step == Step::SetMode).count()
    };
    // The part, and nothing in the draft; the mark, and none of the files.
    assert_eq!(count(Action::PutOver).await, 1);
    assert_eq!(count(Action::Publish).await, 1);
}

/// A publish that failed has marked the site as replaced. Taken offline after that, it must not be thrown
/// away like a replaced version.
#[tokio::test]
#[cfg(unix)]
async fn a_site_is_kept_after_a_publish_that_failed() {
    let world = world(ways()[0]).await;
    world.script.set(|step, _| match step {
        Step::Exchange => Err(io::Error::other("broken")),
        _ => Ok(()),
    });
    let _failed = Action::Publish.run(&world.storage).await.unwrap_err();
    world.script.clear();
    Action::Unpublish.run(&world.storage).await.unwrap();
    drop(world.storage);
    let storage = reopen(world.dir.path(), ways()[0], Duration::ZERO, &world.script).await;
    storage.sweep().await.unwrap();
    assert_eq!(state(&storage).await, Action::Unpublish.state(true));
}

/// What a publish in two steps moved away comes back only while its draft exists. Without the draft and without the
/// site it is kept, until somebody says that the site is to go.
#[tokio::test]
async fn a_removed_site_does_not_come_back() {
    let world = world(Way::Two).await;
    let moved = world.dir.path().join(".work/moved").join(id(9).as_str());
    fs::create_dir_all(moved.join("example.com/gone")).unwrap();
    fs::write(moved.join("example.com/gone/a"), "").unwrap();
    // Nor does the directory of its base, when that is gone too.
    fs::create_dir_all(moved.join("example.net/gone")).unwrap();
    // Next to the draft that exists: a file, which is no version of anything.
    let other = world.dir.path().join(".work/moved").join(id(2).as_str());
    fs::create_dir(&other).unwrap();
    fs::write(other.join("example.net"), "").unwrap();
    fs::create_dir(other.join("example.org")).unwrap();
    fs::write(other.join("example.org/note"), "").unwrap();
    for _ in 0..2 {
        let error = world.storage.sweep().await.unwrap_err();
        assert!(matches!(error, StorageError::Missing { .. }), "{error:?}");
        assert!(moved.join("example.com/gone/a").exists());
    }
    for base in ["example.com", "example.net"] {
        let gone = SiteKey::new(base, "gone").unwrap();
        world.storage.remove(&gone).await.unwrap();
    }
    world.storage.sweep().await.unwrap();
    assert!(!world.dir.path().join("example.com/gone").exists());
    assert!(!world.dir.path().join("example.net").exists());
    assert!(!world.dir.path().join("example.org/note").exists());
    assert_eq!(world.storage.sites().await.unwrap(), [site()]);
    assert_clean(&world.storage, world.dir.path()).await;
    #[cfg(unix)]
    {
        let moved = world.dir.path().join(".work/moved").join(id(2).as_str());
        std::os::unix::fs::symlink("nowhere", moved).unwrap();
        world.storage.sweep().await.unwrap();
        assert_clean(&world.storage, world.dir.path()).await;
    }
}

#[tokio::test]
async fn an_empty_directory_is_nothing() {
    let world = world(ways()[0]).await;
    drop(world.storage);
    let draft = world.dir.path().join(".work/drafts").join(id(2).as_str());
    fs::create_dir_all(draft.join("x/y")).unwrap();
    let storage = reopen(world.dir.path(), ways()[0], Duration::ZERO, &world.script).await;
    assert_eq!(content(&storage, Tree::Draft(id(2))).await, Some(new()));
    // Its name is free, also for a file.
    let _size = write(&storage, &id(2), "x", "x").await.unwrap();
}

#[tokio::test]
#[should_panic(expected = "as it was")]
async fn a_panic_on_a_blocking_thread_goes_on() {
    let _result = run::<()>(|| panic!("as it was")).await;
}

#[tokio::test]
async fn the_debug_texts_hold_no_content() {
    let world = world(ways()[0]).await;
    assert!(format!("{:?}", world.storage).contains("probe: Probe"));
    let object = world
        .storage
        .get(&Tree::Site(site()), &path("d/a"))
        .await
        .unwrap();
    assert_eq!(format!("{object:?}"), "Object { size: 3, .. }");
}

#[tokio::test]
#[cfg(target_os = "linux")]
async fn the_swap_is_used_where_it_exists() {
    let dir = tempfile::tempdir().unwrap();
    let open = async |kind: Option<io::ErrorKind>| {
        let script = Script::default();
        script.set(move |step, _| match (step, kind) {
            (Step::Exchange, Some(kind)) => Err(kind.into()),
            _ => Ok(()),
        });
        FsStorage::open_probed(dir.path().to_owned(), DEFAULT_GRACE, script.probe())
            .await
            .map(|storage| storage.replaces_in_one_step())
    };
    assert!(open(None).await.unwrap());
    assert!(!open(Some(io::ErrorKind::Unsupported)).await.unwrap());
    assert!(!open(Some(io::ErrorKind::InvalidInput)).await.unwrap());
    let error = open(Some(io::ErrorKind::PermissionDenied))
        .await
        .unwrap_err();
    assert_eq!(
        error.to_string(),
        "the storage failed while trying to swap two directories"
    );
}

#[tokio::test]
async fn the_files_of_a_replaced_site_stay_for_a_moment() {
    assert!(is_due(Duration::from_secs(10), DEFAULT_GRACE));
    assert!(is_due(Duration::from_secs(11), DEFAULT_GRACE));
    assert!(!is_due(Duration::from_millis(9_999), DEFAULT_GRACE));
    for way in ways() {
        let world = world(way).await;
        drop(world.storage);
        let hour = Duration::from_hours(1);
        let storage = reopen(world.dir.path(), way, hour, &world.script).await;
        let trash = || {
            fs::read_dir(world.dir.path().join(".work/trash"))
                .unwrap()
                .count()
        };
        let _done = storage
            .publish(&id(2), &site(), Limits::NONE)
            .await
            .unwrap();
        storage.sweep().await.unwrap();
        assert_eq!(trash(), 1, "{way:?}");
        storage.remove(&site()).await.unwrap();
        // A draft was served to nobody, so it goes at once.
        fill(&storage, &id(3), &new()).await;
        storage.discard(&id(3)).await.unwrap();
        assert_eq!(trash(), 2, "{way:?}");
        assert_eq!(lock(&storage.store.resting).len(), 2);
        drop(storage);
        // After a restart nobody knows since when, and enough time has passed.
        let storage = reopen(world.dir.path(), way, hour, &world.script).await;
        assert_eq!(trash(), 0, "{way:?}");
        drop(storage);
    }
}

#[tokio::test]
async fn nothing_is_remembered_about_a_draft_that_is_gone() {
    let world = world(ways()[0]).await;
    let known = || lock(&world.storage.store.known).len();
    // Draft 2 was written to, so its names are known; draft 1 was published.
    assert_eq!(known(), 1);
    let _none = world.storage.usage(&Tree::Draft(id(9))).await.unwrap_err();
    let _none = write(&world.storage, &id(9), "a", "").await.unwrap_err();
    let _none = world.storage.delete(&id(9), &path("a")).await.unwrap_err();
    world.storage.discard(&id(9)).await.unwrap();
    assert_eq!(known(), 1);
    // A put that comes too late.
    let store = Arc::clone(&world.storage.store);
    let upload = Upload::begin(&store, id(2), path("late"), Limits::NONE).unwrap();
    let _done = world
        .storage
        .publish(&id(2), &site(), Limits::NONE)
        .await
        .unwrap();
    assert_eq!(known(), 1);
    drop(upload);
    assert_eq!(known(), 0);
    assert!(lock(&store.active).is_empty());
}

#[tokio::test]
async fn a_draft_is_forgotten_when_its_caller_is_done() {
    let world = world(ways()[0]).await;
    let store = Arc::clone(&world.storage.store);
    let known = || lock(&store.known).len();
    let before = world.storage.usage(&Tree::Draft(id(2))).await.unwrap();
    assert_eq!(known(), 1);
    // One that is not there is not remembered by that either.
    world.storage.forget(&id(9)).await.unwrap();
    assert_eq!(known(), 1);
    world.storage.forget(&id(2)).await.unwrap();
    assert_eq!(known(), 0);
    let after = world.storage.usage(&Tree::Draft(id(2))).await.unwrap();
    assert_eq!(after, before);
    // Its names and its size count as before.
    let error = write(&world.storage, &id(2), "INDEX.html", "")
        .await
        .unwrap_err();
    assert!(matches!(error, StorageError::Collision { .. }));
    // A file that is on its way keeps its place in the limits, but not the names.
    let upload = Upload::begin(&store, id(2), path("late"), Limits::NONE).unwrap();
    world.storage.forget(&id(2)).await.unwrap();
    assert_eq!(known(), 1);
    assert!(lock(&store.known(&id(2)).index).is_none());
    drop(upload);
    assert_eq!(known(), 0);
}

#[tokio::test]
async fn a_draft_nobody_uses_is_forgotten_by_the_second_sweep() {
    let world = world(ways()[0]).await;
    let store = &world.storage.store;
    let known = || lock(&store.known).len();
    let sweep = async || world.storage.sweep().await.unwrap();
    assert_eq!(known(), 1);
    sweep().await;
    // It was used since the sweep before.
    assert_eq!(known(), 1);
    let _size = write(&world.storage, &id(2), "x", "x").await.unwrap();
    sweep().await;
    assert_eq!(known(), 1);
    // As long as a file is on its way, what it has reserved counts.
    let limits = Limits {
        bytes: 20,
        ..Limits::NONE
    };
    let mut upload = Upload::begin(store, id(2), path("y"), limits).unwrap();
    upload.reserve(10).unwrap();
    for _ in 0..3 {
        sweep().await;
    }
    let mut other = Upload::begin(store, id(2), path("z"), limits).unwrap();
    assert!(other.reserve(1).is_err());
    drop((upload, other));
    sweep().await;
    assert_eq!(known(), 1);
    // Also when the sweep has nothing but trouble otherwise.
    world
        .script
        .set(|_, _| Err(io::Error::other("still broken")));
    fs::write(world.dir.path().join(".work/moved/x"), "").unwrap();
    let _error = world.storage.sweep().await.unwrap_err();
    world.script.clear();
    assert_eq!(known(), 0);
    // It is read from the disk again.
    let error = write(&world.storage, &id(2), "X", "").await.unwrap_err();
    assert!(matches!(error, StorageError::Collision { existing } if existing == "x"));
}

#[tokio::test]
async fn a_refused_file_costs_no_look_at_the_disk() {
    let world = world(ways()[0]).await;
    let opened = Arc::new(AtomicU64::new(0));
    world.script.set({
        let opened = Arc::clone(&opened);
        move |step, _| {
            if step == Step::Open {
                let _before = opened.fetch_add(1, Ordering::Relaxed);
            }
            Ok(())
        }
    });
    let none = Limits {
        files: 0,
        ..Limits::NONE
    };
    for (name, limits) in [("D/a", Limits::NONE), ("x", none)] {
        for _ in 0..3 {
            let _refused = world
                .storage
                .put(&id(2), &path(name), limits, &mut &b""[..])
                .await
                .unwrap_err();
        }
    }
    assert_eq!(opened.load(Ordering::Relaxed), 0);
}

#[tokio::test]
async fn uploads_at_once_reserve_what_they_have_received() {
    let world = world(ways()[0]).await;
    let store = &world.storage.store;
    // The draft holds 9 bytes, 3 of them in `d/a`.
    let limits = Limits {
        bytes: 20,
        ..Limits::NONE
    };
    let mut one = Upload::begin(store, id(2), path("one"), limits).unwrap();
    let mut two = Upload::begin(store, id(2), path("d/a"), limits).unwrap();
    one.reserve(6).unwrap();
    one.reserve(5).unwrap();
    assert!(matches!(
        one.reserve(1),
        Err(StorageError::Limit(LimitKind::Bytes))
    ));
    two.reserve(3).unwrap();
    assert!(two.reserve(1).is_err());
    drop(one);
    two.reserve(11).unwrap();
    assert!(two.reserve(1).is_err());
    drop(two);
    let draft = store.known(&id(2));
    assert_eq!(lock(&draft.ledger).arriving, 0);
    assert_eq!(lock(&draft.ledger).stored, 9);
}

/// A file that is stored counts once, also in the moment before its upload is cleared away.
#[tokio::test]
async fn a_file_that_is_stored_does_not_count_as_arriving_too() {
    use std::io::Write as _;
    let world = world(ways()[0]).await;
    let store = &world.storage.store;
    // The draft holds 9 bytes: with these 10 there is room for one more.
    let limits = Limits {
        bytes: 20,
        ..Limits::NONE
    };
    let mut one = Upload::begin(store, id(2), path("one"), limits).unwrap();
    one.reserve(10).unwrap();
    one.file().unwrap().write_all(&[1; 10]).unwrap();
    let two = Upload::begin(store, id(2), path("two"), limits).unwrap();
    let two = Arc::new(Mutex::new(two));
    let asked = Arc::new(Mutex::new(Vec::new()));
    world.script.set({
        let (two, asked) = (Arc::clone(&two), Arc::clone(&asked));
        move |step, _| {
            // The last step of `one`: its part is looked for.
            if step == Step::DeleteFile {
                let mut two = lock(&two);
                lock(&asked).push((two.reserve(1).is_ok(), two.reserve(1).is_ok()));
            }
            Ok(())
        }
    });
    assert_eq!(one.finish().unwrap().size, 10);
    world.script.clear();
    assert_eq!(*lock(&asked), [(true, false)]);
    drop(two);
    let draft = store.known(&id(2));
    assert_eq!(lock(&draft.ledger).arriving, 0);
    assert_eq!(lock(&draft.ledger).stored, 19);
}

/// What others left in the trash is no reason to say that a draft is still there.
#[tokio::test]
async fn a_discard_does_not_report_the_trash_of_others() {
    let world = world(ways()[0]).await;
    let trash = world.dir.path().join(".work/trash/bad");
    fs::create_dir(&trash).unwrap();
    fs::write(trash.join("bad"), "").unwrap();
    world.script.set(|step, name| {
        if step == Step::DeleteFile && name == "bad" {
            return Err(io::Error::other("broken"));
        }
        Ok(())
    });
    world.storage.discard(&id(2)).await.unwrap();
    assert_eq!(world.storage.drafts().await.unwrap(), []);
    let _error = world.storage.sweep().await.unwrap_err();
    world.script.clear();
    world.storage.sweep().await.unwrap();
    assert_clean(&world.storage, world.dir.path()).await;
}

/// Somebody who walks through a site sees the site, also when it is taken offline and changed as a draft
/// meanwhile: the walk and the rename exclude each other. Asked in the middle of both, so nothing waits here.
#[tokio::test]
async fn a_site_does_not_change_under_its_reader() {
    let world = world(ways()[0]).await;
    let store = Arc::clone(&world.storage.store);
    let seen = Arc::new(Mutex::new(Vec::new()));
    world.script.set({
        let (store, seen) = (Arc::clone(&store), Arc::clone(&seen));
        move |step, name| {
            // The reader has the names of the site and is about to look into `d`.
            if step == Step::Open && name == "d" {
                lock(&seen).push(("walk", is_read(&store.reading)));
            }
            // The site is about to become a draft.
            if step == Step::Rename && name == "site" {
                lock(&seen).push(("rename", is_closed(&store.reading)));
            }
            Ok(())
        }
    });
    let entries = world.storage.list(&Tree::Site(site())).await.unwrap();
    let names: Vec<&str> = entries.iter().map(|entry| entry.path.as_str()).collect();
    assert_eq!(names, ["d/a", "index.html", "only-old"]);
    world.storage.unpublish(&site(), &id(3)).await.unwrap();
    world.script.clear();
    assert_eq!(*lock(&seen), [("walk", true), ("rename", true)]);
    assert!(!is_read(&store.reading) && !is_closed(&store.reading));
    assert_eq!(
        content(&world.storage, Tree::Draft(id(3))).await,
        Some(old())
    );
    assert_eq!(content(&world.storage, Tree::Site(site())).await, None);
}

/// Deleting the trash of many sites takes long. Meanwhile sites are read, and taken offline: that waits for
/// `reading` and holds `switch`. Only a second run of the same waits.
#[tokio::test]
async fn nobody_waits_until_the_trash_is_empty() {
    let world = world(ways()[0]).await;
    let store = Arc::clone(&world.storage.store);
    let seen = Arc::new(Mutex::new(Vec::new()));
    world.script.set({
        let (store, seen) = (Arc::clone(&store), Arc::clone(&seen));
        move |step, _| {
            if matches!(step, Step::DeleteFile | Step::DeleteFolder) {
                lock(&seen).push((
                    is_locked(&store.emptying),
                    is_read(&store.reading) || is_closed(&store.reading),
                    is_locked(&store.switch),
                ));
            }
            Ok(())
        }
    });
    world.storage.remove(&site()).await.unwrap();
    assert!(lock(&seen).is_empty());
    world.storage.sweep().await.unwrap();
    world.script.clear();
    let seen = lock(&seen).clone();
    // Three files, the site and the directory in it.
    assert_eq!(seen, [(true, false, false); 5]);
    assert!(!is_locked(&store.emptying));
    assert_clean(&world.storage, world.dir.path()).await;
}

#[tokio::test]
async fn a_part_that_could_not_be_deleted_goes_with_the_next_sweep() {
    let world = world(ways()[0]).await;
    let parts = || {
        fs::read_dir(world.dir.path().join(".work/parts"))
            .unwrap()
            .count()
    };
    world.script.set(|step, _| match step {
        Step::Write | Step::DeleteFile => Err(io::Error::other("broken")),
        _ => Ok(()),
    });
    let error = write(&world.storage, &id(2), "x", "x").await.unwrap_err();
    assert_eq!(error.to_string(), "the storage failed while writing a file");
    assert_eq!(parts(), 1);
    // A sweep that cannot delete says so.
    let error = world.storage.sweep().await.unwrap_err();
    assert_eq!(
        error.to_string(),
        "the storage failed while deleting a file"
    );
    world.script.clear();
    world.storage.sweep().await.unwrap();
    assert_eq!(parts(), 0);
    assert_clean(&world.storage, world.dir.path()).await;
}

#[tokio::test]
async fn one_thing_that_cannot_be_deleted_does_not_keep_the_rest() {
    let world = world(ways()[0]).await;
    let trash = world.dir.path().join(".work/trash");
    for name in ["bad", "good", "worse"] {
        fs::create_dir(trash.join(name)).unwrap();
        fs::write(trash.join(name).join(name), "").unwrap();
    }
    world.script.set(|step, name| {
        if step == Step::DeleteFile && (name == "bad" || name == "worse") {
            return Err(io::Error::other("broken"));
        }
        Ok(())
    });
    let _error = world.storage.sweep().await.unwrap_err();
    assert!(!trash.join("good").exists());
    assert!(trash.join("bad").exists());
    // Nor does it keep the store from opening.
    drop(world.storage);
    world.script.set(|step, _| match step {
        Step::DeleteFile => Err(io::Error::other("broken")),
        _ => Ok(()),
    });
    let storage = FsStorage::open_probed(
        world.dir.path().to_owned(),
        Duration::ZERO,
        world.script.probe(),
    )
    .await
    .unwrap();
    world.script.clear();
    storage.sweep().await.unwrap();
    assert_clean(&storage, world.dir.path()).await;
}

#[tokio::test]
async fn new_trash_never_meets_old_trash() {
    let dir = tempfile::tempdir().unwrap();
    let trash = dir.path().join(".work/trash");
    fs::create_dir_all(&trash).unwrap();
    fs::write(trash.join("41"), "").unwrap();
    fs::write(trash.join("note"), "").unwrap();
    let script = Script::default();
    // Nothing can be deleted, so everything that was moved there is still there.
    script.set(|step, _| match step {
        Step::DeleteFile | Step::DeleteFolder => Err(io::Error::other("broken")),
        _ => Ok(()),
    });
    let storage = FsStorage::open_probed(dir.path().to_owned(), Duration::ZERO, script.probe())
        .await
        .unwrap();
    assert!(trash.join("41").is_file());
    assert_eq!(storage.store.number().parse::<u64>().unwrap(), 44);
}

/// The error of a full disk, at each place that takes space.
#[tokio::test]
async fn a_full_disk_is_reported_and_leaves_nothing() {
    for full in [Step::CreateFile, Step::Write, Step::Make, Step::Rename] {
        let world = world(ways()[0]).await;
        world.script.set(move |step, _| {
            if step == full {
                return Err(io::ErrorKind::StorageFull.into());
            }
            Ok(())
        });
        let error = write(&world.storage, &id(2), "x/y", "x").await.unwrap_err();
        assert!(matches!(error, StorageError::Full), "{full:?}");
        world.script.clear();
        assert_eq!(
            content(&world.storage, Tree::Draft(id(2))).await,
            Some(new())
        );
        assert_clean(&world.storage, world.dir.path()).await;
        let _size = write(&world.storage, &id(2), "x/y", "x").await.unwrap();
    }
}

/// #503: the word of the operator holds until the store has its new id, and once.
#[tokio::test]
async fn a_store_is_handed_over_once() {
    let ids = [1, 2].map(|byte| StoreId::from_bytes([byte; 16]));
    let world = world(ways()[0]).await;
    let file = world.dir.path().join(".work").join(HANDED_OVER);
    assert!(!world.storage.is_handed_over().await.unwrap());
    fs::write(&file, "").unwrap();
    assert!(world.storage.is_handed_over().await.unwrap());
    world.script.set(|_, _| Err(io::Error::other("broken")));
    let _error = world.storage.set_id(&ids[0]).await.unwrap_err();
    world.script.clear();
    assert!(world.storage.is_handed_over().await.unwrap());
    world.storage.set_id(&ids[1]).await.unwrap();
    assert!(!world.storage.is_handed_over().await.unwrap());
    assert!(!file.exists());
    assert_eq!(world.storage.id().await.unwrap().as_ref(), Some(&ids[1]));
}

/// #503: a directory in the place of the file says nothing, and it is in nobody's way.
#[tokio::test]
async fn only_a_file_hands_a_store_over() {
    let world = world(ways()[0]).await;
    let folder = world.dir.path().join(".work").join(HANDED_OVER);
    fs::create_dir(&folder).unwrap();
    match world.storage.is_handed_over().await {
        Err(StorageError::Foreign { path }) => assert_eq!(path, ".work/hand-over"),
        other => panic!("{other:?}"),
    }
    let id = StoreId::from_bytes([1; 16]);
    world.storage.set_id(&id).await.unwrap();
    assert_eq!(world.storage.id().await.unwrap(), Some(id));
    assert!(folder.is_dir());
}

/// #503: a backup made of hard links gives the id a second name. It is read all the same, and a new id is not one for the copy.
#[tokio::test]
async fn the_id_of_the_store_may_have_a_second_name() {
    let ids = [1, 2, 3].map(|byte| StoreId::from_bytes([byte; 16]));
    let world = world(ways()[0]).await;
    world.storage.set_id(&ids[0]).await.unwrap();
    let work = world.dir.path().join(".work");
    let backup = tempfile::tempdir_in(world.dir.path().parent().unwrap()).unwrap();
    fs::hard_link(work.join(ID), backup.path().join("a")).unwrap();
    // What a crash left, with a second name too.
    fs::write(work.join(NEW_ID), ids[2].as_str()).unwrap();
    fs::hard_link(work.join(NEW_ID), backup.path().join("b")).unwrap();
    assert_eq!(world.storage.id().await.unwrap().as_ref(), Some(&ids[0]));
    world.storage.set_id(&ids[1]).await.unwrap();
    assert_eq!(world.storage.id().await.unwrap().as_ref(), Some(&ids[1]));
    for (copy, id) in [("a", &ids[0]), ("b", &ids[2])] {
        let text = fs::read_to_string(backup.path().join(copy)).unwrap();
        assert_eq!(text, id.as_str());
    }
}

/// #503: on a disk without any room a restart deletes before it makes anything, and it starts also when there is nothing to delete.
#[tokio::test]
async fn a_full_disk_is_emptied_at_the_start() {
    let makes = |step| {
        matches!(
            step,
            Step::Make | Step::CreateFile | Step::Write | Step::Rename
        )
    };
    for (left, renames) in [("trash", false), ("parts", true)] {
        let world = world(ways()[0]).await;
        let root = world.dir.path().to_owned();
        fs::write(root.join(WORK).join(left).join("77"), "x").unwrap();
        drop(world.storage);
        let full = AtomicBool::new(true);
        world.script.set(move |step, _| {
            if step == Step::DeleteFile {
                full.store(false, Ordering::Relaxed);
            }
            let refused = makes(step) && !(renames && step == Step::Rename);
            if refused && full.load(Ordering::Relaxed) {
                return Err(io::ErrorKind::StorageFull.into());
            }
            Ok(())
        });
        let probe = world.script.probe();
        let storage = FsStorage::open_probed(root.clone(), Duration::ZERO, probe).await;
        let storage = storage.unwrap();
        // It could try again after that, so nothing is lost.
        assert_eq!(storage.store.swaps, ways()[0] == Way::One, "{left}");
        world.script.clear();
        assert_clean(&storage, &root).await;
        drop(storage);

        // Still full, and nothing to throw away.
        world.script.set(move |step, _| {
            if makes(step) {
                return Err(io::ErrorKind::StorageFull.into());
            }
            Ok(())
        });
        let probe = world.script.probe();
        let storage = FsStorage::open_probed(root.clone(), Duration::ZERO, probe).await;
        assert!(!storage.unwrap().store.swaps);
        world.script.clear();
    }
}

/// Any other error in the trial of the swap still ends the start.
#[tokio::test]
async fn a_start_that_cannot_try_the_swap_ends() {
    let world = world(ways()[0]).await;
    drop(world.storage);
    world.script.set(|step, _| match step {
        Step::Make => Err(io::Error::other("broken")),
        _ => Ok(()),
    });
    let root = world.dir.path().to_owned();
    let opened = FsStorage::open_probed(root, Duration::ZERO, world.script.probe()).await;
    assert!(matches!(opened, Err(StorageError::Io { .. })));
}

/// #503: the id is there whole or not at all, whatever fails, and another try gives it.
#[tokio::test]
async fn the_id_of_the_store_is_written_whole() {
    let ids = [1, 2].map(|byte| StoreId::from_bytes([byte; 16]));
    let steps = {
        let world = world(ways()[0]).await;
        let steps = record(&world.script);
        world.storage.set_id(&ids[0]).await.unwrap();
        lock(&steps).len()
    };
    assert!(steps >= 4, "{steps}");
    for failing in 1..=steps {
        let world = world(ways()[0]).await;
        assert_eq!(world.storage.id().await.unwrap(), None);
        let number = Arc::new(AtomicU64::new(1));
        world.script.set(move |_, _| {
            let number = number.fetch_add(1, Ordering::Relaxed);
            if number == u64::try_from(failing).unwrap() {
                return Err(io::Error::other("broken"));
            }
            Ok(())
        });
        let _error = world.storage.set_id(&ids[0]).await.unwrap_err();
        world.script.clear();
        let found = world.storage.id().await.unwrap();
        assert!(
            found.is_none() || found.as_ref() == Some(&ids[0]),
            "step {failing}: {found:?}"
        );
        world.storage.set_id(&ids[1]).await.unwrap();
        assert_eq!(world.storage.id().await.unwrap().as_ref(), Some(&ids[1]));
        assert!(!world.dir.path().join(".work").join(NEW_ID).exists());
        // Another process finds it too.
        let World { storage, dir, .. } = world;
        drop(storage);
        let again = FsStorage::open(dir.path(), Duration::ZERO).await.unwrap();
        assert_eq!(again.id().await.unwrap().as_ref(), Some(&ids[1]));
    }
}

#[tokio::test]
async fn what_is_no_id_is_not_taken_for_one() {
    let world = world(ways()[0]).await;
    let file = world.dir.path().join(".work").join(ID);
    let digits = "0123456789abcdef0123456789abcdef";
    fs::write(&file, digits).unwrap();
    let id = world.storage.id().await.unwrap().unwrap();
    assert_eq!(id.as_str(), digits);
    let long = digits.repeat(1000);
    for wrong in [
        "",
        "x",
        digits.trim_start_matches('0'),
        &format!("{digits}\n"),
        &long,
    ] {
        fs::write(&file, wrong).unwrap();
        match world.storage.id().await {
            Err(StorageError::Foreign { path }) => assert_eq!(path, ".work/store-id"),
            other => panic!("{other:?}"),
        }
    }
    fs::write(&file, b"\xff").unwrap();
    assert!(world.storage.id().await.is_err());
}

#[test]
fn a_directory_that_is_not_there_has_no_free_space() {
    let dir = tempfile::tempdir().unwrap();
    assert!(free_space(dir.path()).is_ok());
    let missing = dir.path().join("missing");
    let error = free_space(&missing).unwrap_err();
    assert!(matches!(error, StorageError::Io { .. }), "{error:?}");
    assert!(!missing.exists());
}

#[cfg(unix)]
#[tokio::test]
async fn the_free_space_is_that_of_the_file_system() {
    let world = world(ways()[0]).await;
    let mut found = rustix::fs::statvfs(world.dir.path()).unwrap();
    let free = world.storage.free().await.unwrap();
    // Others write to this disk too, so only the size of the numbers is known.
    let bytes = free.bytes.unwrap();
    assert!(bytes <= found.f_blocks * found.f_frsize, "{bytes}");
    assert!(bytes > found.f_bavail, "bytes, not blocks: {bytes}");
    assert_eq!(free.entries.is_some(), found.f_files > 0);
    // The same without the store.
    let seen = free_space(world.dir.path()).unwrap();
    let seen_bytes = seen.bytes.unwrap();
    assert!(
        seen_bytes <= found.f_blocks * found.f_frsize,
        "{seen_bytes}"
    );
    assert!(
        seen_bytes > found.f_bavail,
        "bytes, not blocks: {seen_bytes}"
    );
    assert_eq!(seen.entries.is_some(), found.f_files > 0);

    found.f_blocks = 1;
    found.f_bavail = 7;
    found.f_bfree = 9;
    found.f_frsize = 512;
    found.f_bsize = 4096;
    found.f_files = 1;
    found.f_favail = 5;
    found.f_ffree = 6;
    let expected = Free {
        bytes: Some(3584),
        entries: Some(5),
    };
    assert_eq!(folder::free(&found), expected);
    found.f_favail = 0;
    assert_eq!(folder::free(&found).entries, Some(0));
    found.f_files = 0;
    assert_eq!(folder::free(&found).entries, None);
    found.f_bavail = 0;
    assert_eq!(folder::free(&found).bytes, Some(0));
    // It says nothing at all.
    found.f_blocks = 0;
    let unknown = Free {
        bytes: None,
        entries: None,
    };
    assert_eq!(folder::free(&found), unknown);
}

/// Between the look at a name and its use somebody puts a link there.
#[tokio::test]
#[cfg(unix)]
async fn what_becomes_a_link_between_check_and_use_is_refused() {
    use std::os::unix::fs::symlink;
    for name in ["d", "a"] {
        let world = world(ways()[0]).await;
        let outside = tempfile::tempdir().unwrap();
        fs::write(outside.path().join("a"), "outside").unwrap();
        let draft = world.dir.path().join(".work/drafts").join(id(2).as_str());
        let target = if name == "d" {
            draft.join("d")
        } else {
            draft.join("d/a")
        };
        let to = if name == "d" {
            outside.path().to_owned()
        } else {
            outside.path().join("a")
        };
        world.script.set(move |step, asked| {
            if step == Step::Open && asked == name && !target.is_symlink() {
                fs::rename(&target, target.with_extension("away")).unwrap();
                symlink(&to, &target).unwrap();
            }
            Ok(())
        });
        let error = world
            .storage
            .get(&Tree::Draft(id(2)), &path("d/a"))
            .await
            .unwrap_err();
        assert!(matches!(error, StorageError::Foreign { path } if path == "d/a"));
    }
}

/// A pipe that takes the place of a file must not hold the store up.
#[tokio::test]
#[cfg(unix)]
async fn what_becomes_a_pipe_between_check_and_use_is_refused() {
    let world = world(ways()[0]).await;
    let target = world.dir.path().join("example.com/site/index.html");
    world.script.set(move |step, asked| {
        if step == Step::Open && asked == "index.html" {
            fs::remove_file(&target).unwrap();
            rustix::fs::mknodat(
                rustix::fs::CWD,
                &target,
                rustix::fs::FileType::Fifo,
                rustix::fs::Mode::RUSR,
                0,
            )
            .unwrap();
        }
        Ok(())
    });
    let result = world
        .storage
        .get(&Tree::Site(site()), &path("index.html"))
        .await;
    assert!(matches!(result, Err(StorageError::Foreign { path }) if path == "index.html"));
}

/// The directory is swapped after it was opened: the file goes into the one that was opened.
#[tokio::test]
#[cfg(unix)]
async fn a_put_ends_in_the_directory_it_opened() {
    use std::os::unix::fs::symlink;
    let world = world(ways()[0]).await;
    let outside = tempfile::tempdir().unwrap();
    let folder = world
        .dir
        .path()
        .join(".work/drafts")
        .join(id(2).as_str())
        .join("d");
    world.script.set({
        let (folder, outside) = (folder.clone(), outside.path().to_owned());
        move |step, _| {
            if step == Step::Rename && !folder.is_symlink() {
                fs::rename(&folder, folder.with_extension("away")).unwrap();
                symlink(&outside, &folder).unwrap();
            }
            Ok(())
        }
    });
    let _size = write(&world.storage, &id(2), "d/new", "x").await.unwrap();
    assert_eq!(fs::read_dir(outside.path()).unwrap().count(), 0);
    assert!(folder.with_extension("away").join("new").exists());
}

#[derive(Debug, Clone)]
enum Change {
    Create(u8),
    Put(u8, &'static str, usize, bool),
    Delete(u8, &'static str),
    Discard(u8),
    Publish(u8, u8),
    Unpublish(u8, u8),
    Remove(u8),
    Sweep,
    Reopen,
}

const NAMES: [&str; 7] = ["a", "b", "d/a", "d/b", "d/e/f", "A", "D/x"];

/// The most bytes and files a draft of the model may hold.
const MODEL_LIMITS: Limits = Limits {
    bytes: 25,
    files: 3,
    folders: 2,
};

fn change() -> impl Strategy<Value = Change> {
    let name = || proptest::sample::select(&NAMES[..]);
    prop_oneof![
        3 => (0_u8..3).prop_map(Change::Create),
        8 => (0_u8..3, name(), 0_usize..12, proptest::bool::weighted(0.8))
            .prop_map(|(id, name, size, whole)| Change::Put(id, name, size, whole)),
        2 => (0_u8..3, name()).prop_map(|(id, name)| Change::Delete(id, name)),
        1 => (0_u8..3).prop_map(Change::Discard),
        3 => (0_u8..3, 0_u8..2).prop_map(|(id, site)| Change::Publish(id, site)),
        1 => (0_u8..2, 0_u8..3).prop_map(|(site, id)| Change::Unpublish(site, id)),
        1 => (0_u8..2).prop_map(Change::Remove),
        1 => Just(Change::Sweep),
        1 => Just(Change::Reopen),
    ]
}

/// What the store has to hold.
#[derive(Default)]
struct Model {
    drafts: BTreeMap<u8, Files>,
    sites: BTreeMap<u8, Files>,
}

fn key(number: u8) -> SiteKey {
    SiteKey::new("example.com", &format!("s{number}")).unwrap()
}

/// Whether the model takes the file, by rules written differently than those of the index.
fn fits(files: &Files, name: &str, content: &str) -> bool {
    let mut after = files.clone();
    let _old = after.insert(name.to_owned(), content.to_owned());
    let mut names: BTreeMap<String, (String, bool)> = BTreeMap::new();
    for file in after.keys() {
        let ends = file
            .match_indices('/')
            .map(|(at, _)| at)
            .chain([file.len()]);
        for end in ends {
            let name = file.split_at(end).0.to_owned();
            let entry = (name.clone(), end == file.len());
            if names
                .insert(name.to_lowercase(), entry.clone())
                .is_some_and(|there| there != entry)
            {
                return false;
            }
        }
    }
    let folders = names.values().filter(|(_, file)| !file).count();
    let bytes: usize = after.values().map(String::len).sum();
    bytes <= 25 && after.len() <= 3 && folders <= 2
}

async fn apply(
    storage: &mut Option<FsStorage>,
    dir: &Path,
    way: Way,
    model: &mut Model,
    change: Change,
) {
    let store = storage.clone().unwrap();
    match change {
        Change::Create(number) => {
            let result = store.create(&id(number)).await;
            assert_eq!(result.is_ok(), !model.drafts.contains_key(&number));
            let _files = model.drafts.entry(number).or_default();
        }
        Change::Put(number, name, size, whole) => {
            let content = "x".repeat(size);
            let result = if whole {
                let mut source = content.as_bytes();
                store
                    .put(&id(number), &path(name), MODEL_LIMITS, &mut source)
                    .await
            } else {
                let broken = breaking(&content);
                let mut broken = std::pin::pin!(broken);
                store
                    .put(&id(number), &path(name), MODEL_LIMITS, &mut broken)
                    .await
            };
            let files = model.drafts.get_mut(&number);
            let expected = whole
                && files
                    .as_ref()
                    .is_some_and(|files| fits(files, name, &content));
            assert_eq!(result.is_ok(), expected, "{name} {size}: {result:?}");
            if let (true, Some(files)) = (expected, files) {
                let _old = files.insert(name.to_owned(), content);
            }
        }
        Change::Delete(number, name) => {
            let result = store.delete(&id(number), &path(name)).await;
            let files = model.drafts.get_mut(&number);
            assert_eq!(result.is_ok(), files.is_some());
            let _old = files.and_then(|files| files.remove(name));
        }
        Change::Discard(number) => {
            store.discard(&id(number)).await.unwrap();
            let _files = model.drafts.remove(&number);
        }
        Change::Publish(number, site) => {
            let result = store.publish(&id(number), &key(site), MODEL_LIMITS).await;
            let files = model.drafts.remove(&number);
            assert_eq!(result.is_ok(), files.is_some());
            if let (Ok(published), Some(files)) = (result, files) {
                let old = model.sites.insert(site, files);
                assert_eq!(published.replaced, old.is_some());
            }
        }
        Change::Unpublish(site, number) => {
            let result = store.unpublish(&key(site), &id(number)).await;
            let free = !model.drafts.contains_key(&number);
            assert_eq!(result.is_ok(), free && model.sites.contains_key(&site));
            if let (true, Some(files)) = (free, model.sites.get(&site).cloned()) {
                let _files = model.sites.remove(&site);
                let _none = model.drafts.insert(number, files);
            }
        }
        Change::Remove(site) => {
            store.remove(&key(site)).await.unwrap();
            let _files = model.sites.remove(&site);
        }
        Change::Sweep => store.sweep().await.unwrap(),
        Change::Reopen => {
            drop((store, storage.take()));
            *storage = Some(reopen(dir, way, Duration::ZERO, &Script::default()).await);
        }
    }
}

/// A stream that fails after `content`.
fn breaking(content: &str) -> impl tokio::io::AsyncRead + Send + use<'_> {
    struct Broken;
    impl tokio::io::AsyncRead for Broken {
        fn poll_read(
            self: std::pin::Pin<&mut Self>,
            _: &mut std::task::Context<'_>,
            _: &mut tokio::io::ReadBuf<'_>,
        ) -> std::task::Poll<io::Result<()>> {
            std::task::Poll::Ready(Err(io::ErrorKind::ConnectionReset.into()))
        }
    }
    content.as_bytes().chain(Broken)
}

/// At least `cases`, and more with `PROPTEST_CASES`: as the square root, like the tests of `db` that work
/// on a disk too (`database_cases`).
fn disk_cases(cases: u32) -> ProptestConfig {
    let config = ProptestConfig::default();
    ProptestConfig {
        cases: cases.saturating_mul((config.cases / 256).isqrt().max(1)),
        ..config
    }
}

/// After any sequence of changes, failures and restarts the store holds what a plain map holds, and its
/// numbers are those of the files.
///
/// With a runner of its own: the macro `proptest!` puts `PROPTEST_CASES` over the number of its
/// configuration, and [`disk_cases`] would have no effect.
#[test]
fn it_agrees_with_a_map() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let changes = (proptest::collection::vec(change(), 1..40), any::<bool>());
    let mut runner = TestRunner::new(disk_cases(24));
    runner
        .run(&changes, |(changes, two)| {
            let way = if two { Way::Two } else { ways()[0] };
            runtime.block_on(compare(changes, way));
            Ok(())
        })
        .unwrap();
}

/// Applies the changes to a store and to the model and compares them after each.
async fn compare(changes: Vec<Change>, way: Way) {
    let dir = tempfile::tempdir().unwrap();
    let mut storage = Some(reopen(dir.path(), way, Duration::ZERO, &Script::default()).await);
    let mut model = Model::default();
    for change in changes {
        apply(&mut storage, dir.path(), way, &mut model, change).await;
        let store = storage.as_ref().unwrap();
        for number in 0..3 {
            let found = content(store, Tree::Draft(id(number))).await;
            assert_eq!(found.as_ref(), model.drafts.get(&number));
        }
        for number in 0..2 {
            let found = content(store, Tree::Site(key(number))).await;
            assert_eq!(found.as_ref(), model.sites.get(&number));
        }
    }
    let storage = storage.unwrap();
    storage.sweep().await.unwrap();
    assert_clean(&storage, dir.path()).await;
}
