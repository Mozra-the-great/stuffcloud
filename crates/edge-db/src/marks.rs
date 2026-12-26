//! The marks of the texts that were read (ADR 0060, decision 15; ADR 0074): what `edge` says to `app`.
//!
//! - **`edge` makes them, `app` takes them away.** A mark is an empty file with the name of the version ([`ReadId::name`]). Nobody writes into one or
//!   reads what is in it.
//! - **The first one wins**: a file is made only when it is not there, so of all who ask at once exactly one gets [`Marking::First`], in this process and
//!   in every other one.
//! - **It is on the disk before anybody says yes.** When that cannot be done, nobody has read the text as far as the answer goes, but the mark
//!   may be there: then the text is gone. Rather that than twice.
//!
//! `app` reads the directory as something that a stranger wrote: it takes names in the one form and nothing else.

use std::fs;
use std::io;
use std::path::Path;

use stuffcloud_core::read_once::ReadId;

use crate::settle;

/// What came of [`mark()`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Marking {
    /// Nobody was here before: the text may be sent, this once.
    First,
    /// Somebody was.
    Taken,
}

/// Notes that this version is read now.
///
/// # Errors
///
/// What the file system says: the text must not be sent.
pub fn mark(directory: &Path, id: ReadId) -> io::Result<Marking> {
    let mut options = fs::OpenOptions::new();
    let options = options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        let _same = options.mode(0o600);
    }
    match options.open(directory.join(id.name())) {
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(Marking::Taken),
        Err(error) => Err(error),
        Ok(file) => {
            file.sync_all()?;
            settle(directory)?;
            Ok(Marking::First)
        }
    }
}

/// When this version was read, by the clock of the file system (Unix milliseconds); `None`: there is no mark. Whatever has the name is one: a link,
/// a directory.
///
/// # Errors
///
/// What the file system says. Then nobody knows, and the text counts as neither.
pub fn marked_at(directory: &Path, id: ReadId) -> io::Result<Option<i64>> {
    let found = match fs::symlink_metadata(directory.join(id.name())) {
        // The directory itself has to be there: an unmounted volume says nothing about a text.
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            let _there = fs::metadata(directory)?;
            return Ok(None);
        }
        found => found?,
    };
    let at = found.modified()?.duration_since(std::time::UNIX_EPOCH);
    Ok(Some(at.map_or(0, |since| {
        i64::try_from(since.as_millis()).unwrap_or(i64::MAX)
    })))
}

/// The marks that are there, `limit` at most. What has no name of a mark is left out, and counted in the second part.
///
/// # Errors
///
/// What the file system says.
pub fn list(directory: &Path, limit: usize) -> io::Result<(Vec<ReadId>, usize)> {
    let (mut ids, mut others) = (Vec::new(), 0_usize);
    for entry in fs::read_dir(directory)?.take(limit) {
        let name = entry?.file_name();
        match name.to_str().map(ReadId::parse) {
            Some(Ok(id)) => ids.push(id),
            _ => others = others.saturating_add(1),
        }
    }
    Ok((ids, others))
}

/// Takes a mark away; one that is not there is fine.
///
/// # Errors
///
/// What the file system says. Then it stays, and does no harm: nothing with its name is ever sent again.
pub fn remove(directory: &Path, id: ReadId) -> io::Result<()> {
    crate::remove_file(&directory.join(id.name()))
}

#[cfg(test)]
mod tests {
    use std::sync::Barrier;

    use super::*;

    fn id(byte: u8) -> ReadId {
        ReadId::from_bytes([byte; 16])
    }

    #[test]
    fn of_many_at_once_one_is_the_first() {
        let dir = tempfile::tempdir().unwrap();
        for round in 0..20 {
            let start = Barrier::new(8);
            let firsts: usize = std::thread::scope(|scope| {
                let all: Vec<_> = (0..8)
                    .map(|_one| {
                        scope.spawn(|| {
                            let _all = start.wait();
                            mark(dir.path(), id(round)).unwrap()
                        })
                    })
                    .collect();
                all.into_iter()
                    .map(|one| usize::from(one.join().unwrap() == Marking::First))
                    .sum()
            });
            assert_eq!(firsts, 1);
        }
    }

    #[test]
    fn a_mark_is_found_until_it_is_taken_away() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(marked_at(dir.path(), id(1)).unwrap(), None);
        assert_eq!(mark(dir.path(), id(1)).unwrap(), Marking::First);
        assert_eq!(mark(dir.path(), id(1)).unwrap(), Marking::Taken);
        let at = marked_at(dir.path(), id(1)).unwrap().unwrap();
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis();
        assert!(now.abs_diff(u128::try_from(at).unwrap()) < 60_000);
        assert_eq!(marked_at(dir.path(), id(2)).unwrap(), None);
        remove(dir.path(), id(1)).unwrap();
        remove(dir.path(), id(1)).unwrap();
        assert_eq!(marked_at(dir.path(), id(1)).unwrap(), None);
    }

    #[test]
    fn without_the_directory_nobody_is_the_first() {
        let dir = tempfile::tempdir().unwrap();
        let gone = dir.path().join("gone");
        assert!(mark(&gone, id(1)).is_err());
        assert!(marked_at(&gone, id(1)).is_err());
        assert!(list(&gone, 5).is_err());
        assert!(remove(&gone, id(1)).is_ok());
        // Something else is there: that is no answer about a text either.
        #[cfg(unix)]
        {
            let file = dir.path().join("file");
            fs::write(&file, "x").unwrap();
            assert!(marked_at(&file, id(1)).is_err());
        }
    }

    #[test]
    fn whatever_has_the_name_counts() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join(id(3).name())).unwrap();
        assert_eq!(mark(dir.path(), id(3)).unwrap(), Marking::Taken);
        assert!(marked_at(dir.path(), id(3)).unwrap().is_some());
        assert!(remove(dir.path(), id(3)).is_err());
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink("/nowhere", dir.path().join(id(4).name())).unwrap();
            assert_eq!(mark(dir.path(), id(4)).unwrap(), Marking::Taken);
            assert!(marked_at(dir.path(), id(4)).unwrap().is_some());
            remove(dir.path(), id(4)).unwrap();
            assert_eq!(marked_at(dir.path(), id(4)).unwrap(), None);
        }
    }

    #[test]
    fn a_list_has_names_in_our_form_and_an_end() {
        let dir = tempfile::tempdir().unwrap();
        for byte in 1..=3 {
            let _first = mark(dir.path(), id(byte)).unwrap();
        }
        for name in ["note.txt", "ABABABABABABABABABABABABABABABAB"] {
            fs::write(dir.path().join(name), "x").unwrap();
        }
        let (mut ids, others) = list(dir.path(), 10).unwrap();
        ids.sort();
        assert_eq!((ids, others), (vec![id(1), id(2), id(3)], 2));
        let (ids, others) = list(dir.path(), 4).unwrap();
        assert_eq!(ids.len() + others, 4);
    }
}
