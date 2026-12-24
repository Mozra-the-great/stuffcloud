//! The mails that wait in memory for their next attempt (ADR 0042): a reset mail carries a token that is
//! stored nowhere, so it cannot wait in the database like the mails about changes.
//!
//! - An account has at most one mail waiting: a newer one takes the place of the older one, whose link no
//!   longer works anyway.
//! - All accounts together have a fixed number of places. When there is none left, the mail that failed most
//!   often gives way (the oldest of those). So addresses that are always deferred lose their places to
//!   mails that failed for the first time, and cannot keep them from being tried again.

use std::collections::BTreeMap;
use std::ops::Bound;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use tokio::sync::oneshot;

#[derive(Debug)]
struct Entry {
    user_id: i64,
    failures: usize,
    /// Dropped with the entry, which is how the mail learns that its place is gone.
    _held: oneshot::Sender<()>,
}

#[derive(Debug, Default)]
struct Entries {
    last_ticket: u64,
    waiting: BTreeMap<u64, Entry>,
}

/// The places of the mails that wait for a retry.
#[derive(Debug)]
pub(crate) struct Waiting {
    capacity: usize,
    entries: Mutex<Entries>,
}

/// The place of one mail; free again when it is dropped.
#[derive(Debug)]
pub(crate) struct Place {
    waiting: Arc<Waiting>,
    ticket: u64,
    gone: oneshot::Receiver<()>,
}

impl Waiting {
    /// `capacity` places.
    pub(crate) fn new(capacity: usize) -> Arc<Self> {
        Arc::new(Self {
            capacity,
            entries: Mutex::default(),
        })
    }

    fn lock(&self) -> MutexGuard<'_, Entries> {
        self.entries.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The number of a new mail; a later mail has a higher one.
    pub(crate) fn ticket(&self) -> u64 {
        let mut entries = self.lock();
        entries.last_ticket = entries.last_ticket.saturating_add(1);
        entries.last_ticket
    }

    /// A place for the mail `ticket` to the account `user_id`, which has failed `failures` times. `None`
    /// when it is the one that has to give way.
    pub(crate) fn enter(
        self: &Arc<Self>,
        ticket: u64,
        user_id: i64,
        failures: usize,
    ) -> Option<Place> {
        let mut entries = self.lock();
        let waiting = &mut entries.waiting;
        let newer = waiting
            .range((Bound::Excluded(ticket), Bound::Unbounded))
            .any(|(_, entry)| entry.user_id == user_id);
        if newer {
            return None;
        }
        waiting.retain(|_, entry| entry.user_id != user_id);
        let (held, gone) = oneshot::channel();
        let entry = Entry {
            user_id,
            failures,
            _held: held,
        };
        let _none = waiting.insert(ticket, entry);
        if waiting.len() > self.capacity {
            let out = waiting
                .iter()
                .max_by_key(|(ticket, entry)| (entry.failures, std::cmp::Reverse(**ticket)))
                .map(|(ticket, _)| *ticket);
            let _entry = out.and_then(|out| waiting.remove(&out));
        }
        let stays = waiting.contains_key(&ticket);
        drop(entries);
        stays.then(|| Place {
            waiting: Arc::clone(self),
            ticket,
            gone,
        })
    }
}

impl Place {
    /// Returns when another mail has taken the place.
    pub(crate) async fn lost(&mut self) {
        let _closed = (&mut self.gone).await;
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let _entry = self.waiting.lock().waiting.remove(&self.ticket);
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn tickets(waiting: &Waiting) -> Vec<u64> {
        waiting.lock().waiting.keys().copied().collect()
    }

    async fn is_lost(place: &mut Place) -> bool {
        tokio::select! {
            biased;
            () = place.lost() => true,
            () = std::future::ready(()) => false,
        }
    }

    #[tokio::test]
    async fn a_newer_mail_to_the_same_account_takes_the_place() {
        let waiting = Waiting::new(8);
        let (old, new) = (waiting.ticket(), waiting.ticket());
        assert_eq!((old, new), (1, 2));
        let mut first = waiting.enter(old, 7, 3).unwrap();
        let _other = waiting.enter(waiting.ticket(), 8, 1).unwrap();
        assert!(!is_lost(&mut first).await);
        let mut second = waiting.enter(new, 7, 1).unwrap();
        assert!(is_lost(&mut first).await);
        assert!(!is_lost(&mut second).await);
        // The older one does not come back while the newer one waits, and its end frees nothing.
        assert!(waiting.enter(old, 7, 4).is_none());
        drop(first);
        assert_eq!(tickets(&waiting), [2, 3]);
        drop(second);
        assert_eq!(tickets(&waiting), [3]);
        // The same mail comes back for its next wait.
        assert!(waiting.enter(new, 7, 2).is_some());
    }

    #[tokio::test]
    async fn the_mail_that_failed_most_gives_way_and_the_oldest_of_those() {
        let waiting = Waiting::new(3);
        let mut places: Vec<Place> = [(1, 1), (2, 2), (3, 2)]
            .into_iter()
            .map(|(user_id, failures)| waiting.enter(waiting.ticket(), user_id, failures).unwrap())
            .collect();
        let _new = waiting.enter(waiting.ticket(), 4, 1).unwrap();
        assert_eq!(tickets(&waiting), [1, 3, 4]);
        assert!(is_lost(&mut places[1]).await);
        assert!(!is_lost(&mut places[0]).await);
        assert!(!is_lost(&mut places[2]).await);
        // The one that comes can be the one itself.
        assert!(waiting.enter(waiting.ticket(), 5, 3).is_none());
        assert_eq!(tickets(&waiting), [1, 3, 4]);
    }

    proptest! {
        /// Whatever comes: never more places than there are, one mail an account, and a mail that failed
        /// for the first time gets a place as long as one that failed more often has one.
        #[test]
        fn the_places_are_bounded_and_fair(
            capacity in 1_usize..6,
            steps in prop::collection::vec((0_i64..12, 1_usize..5), 1..60),
        ) {
            let waiting = Waiting::new(capacity);
            let mut places = Vec::new();
            for (user_id, failures) in steps {
                let worse = waiting
                    .lock()
                    .waiting
                    .values()
                    .any(|entry| entry.user_id != user_id && entry.failures > failures);
                let place = waiting.enter(waiting.ticket(), user_id, failures);
                prop_assert!(place.is_some() || !worse);
                places.extend(place);
                let entries = waiting.lock();
                prop_assert!(entries.waiting.len() <= capacity);
                let mut users: Vec<i64> =
                    entries.waiting.values().map(|entry| entry.user_id).collect();
                let all = users.len();
                users.sort_unstable();
                users.dedup();
                prop_assert_eq!(users.len(), all);
            }
            drop(places);
            prop_assert!(waiting.lock().waiting.is_empty());
        }
    }
}
