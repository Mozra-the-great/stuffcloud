//! How often somebody may report a site (H-11, ADR 0082).
//!
//! In memory only and under hashes, as in [`crate::limits`]: neither an address nor a name is kept, and a restart forgets everything. A hash goes
//! once its pace is over, two hours after two reports about one site at the latest, and [`Paces::tidy`] looks for those without a new report.
//!
//! - **A line** (an IPv4 address, or a /56 of IPv6) can report one site twice, and then once an hour. Over all sites it has ten reports, and then one in
//!   ten minutes.
//! - **A network** (a /24 of IPv4, or a /48 of IPv6) has sixty, and then one a minute.
//! - **A site** can be reported ten times, and then twice a minute. Whoever uses that up keeps others from reporting this site, but not
//!   unnoticed: then many reports about it wait already.
//!
//! A client without a known address has the pace of the site only: a rule for everybody together would let one keep all others out. How much there
//! can be on the disk does not depend on these paces ([`stuffcloud_edge_db::reports`]).

use std::collections::HashMap;
use std::hash::{BuildHasher as _, RandomState};
use std::net::IpAddr;
use std::sync::{Mutex, PoisonError};

use stuffcloud_core::client_ip::{line_of, network_of};
use stuffcloud_core::throttle::Pace;

use crate::limits::{forget_idle, remember, state};

/// Reports of one line about one site.
pub const LINE_HERE: Pace = pace(3_600_000, 2);

/// Reports of one line.
pub const LINE: Pace = pace(600_000, 10);

/// Reports of one network.
pub const NETWORK: Pace = pace(60_000, 60);

/// Reports about one site.
pub const SITE: Pace = pace(30_000, 10);

const fn pace(interval_ms: i64, burst: i64) -> Pace {
    Pace {
        interval_ms,
        burst,
        overdraft: 0,
    }
}

/// The rules in the order of [`Paces::spent`].
const RULES: [Pace; 4] = [LINE_HERE, LINE, NETWORK, SITE];

/// The reports so far.
#[derive(Debug)]
pub struct Paces {
    random: RandomState,
    /// What was spent, for each of [`RULES`].
    spent: Mutex<[HashMap<u64, i64>; 4]>,
    capacity: usize,
}

impl Paces {
    /// Nobody has reported anything yet; at most `capacity` entries of each kind are remembered.
    #[must_use]
    pub fn new(capacity: usize) -> Self {
        Self {
            random: RandomState::new(),
            spent: Mutex::default(),
            capacity,
        }
    }

    /// Admits a report about `host` at `now` (Unix milliseconds) and counts it. `client` is `None` when nobody can say who it is.
    ///
    /// # Errors
    ///
    /// The time to wait in milliseconds. Then nothing was counted.
    pub fn admit(&self, client: Option<IpAddr>, host: &str, now: i64) -> Result<(), i64> {
        let line = client.map(line_of);
        let keys = [
            line.map(|line| self.random.hash_one((line, host))),
            line.map(|line| self.random.hash_one(line)),
            client.map(|client| self.random.hash_one(network_of(client))),
            Some(self.random.hash_one(host)),
        ];
        let mut maps = self.spent.lock().unwrap_or_else(PoisonError::into_inner);
        let mut admitted = Vec::with_capacity(RULES.len());
        let mut wait = None;
        for ((map, rule), key) in maps.iter_mut().zip(RULES).zip(keys) {
            forget_idle(map, rule, now);
            let Some(key) = key else { continue };
            match rule.admit(state(map, key), now) {
                Ok(spent) => admitted.push((map, key, spent)),
                Err(longer) => wait = wait.max(Some(longer)),
            }
        }
        if let Some(wait) = wait {
            return Err(wait);
        }
        for (map, key, spent) in admitted {
            remember(map, key, spent, self.capacity, |spent| *spent);
        }
        Ok(())
    }

    /// Forgets everything that slows nobody down at `now`.
    pub fn tidy(&self, now: i64) {
        let mut maps = self.spent.lock().unwrap_or_else(PoisonError::into_inner);
        for (map, rule) in maps.iter_mut().zip(RULES) {
            forget_idle(map, rule, now);
        }
    }

    /// How many hashes there are of each kind.
    #[cfg(test)]
    pub(crate) fn remembered(&self) -> [usize; 4] {
        self.spent.lock().unwrap().each_ref().map(HashMap::len)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_800_000_000_000;
    const HOUR: i64 = 3_600_000;

    fn ip(address: &str) -> IpAddr {
        address.parse().unwrap()
    }

    /// How many reports get in one after another, up to 100. `next` says who sends which one.
    fn many(paces: &Paces, now: i64, next: impl Fn(u8) -> (Option<IpAddr>, String)) -> usize {
        (0..100)
            .take_while(|number| {
                let (client, host) = next(*number);
                paces.admit(client, &host, now).is_ok()
            })
            .count()
    }

    #[test]
    fn a_line_reports_a_site_twice_and_then_once_an_hour() {
        let paces = Paces::new(100);
        let one = Some(ip("192.0.2.1"));
        assert_eq!(many(&paces, NOW, |_| (one, "a".to_owned())), 2);
        assert_eq!(paces.admit(one, "a", NOW), Err(HOUR));
        // Another line in the same network, and the same one at another site.
        assert_eq!(paces.admit(Some(ip("192.0.2.2")), "a", NOW), Ok(()));
        assert_eq!(paces.admit(one, "b", NOW), Ok(()));
        assert_eq!(paces.admit(one, "a", NOW + HOUR - 1), Err(1));
        assert_eq!(paces.admit(one, "a", NOW + HOUR), Ok(()));
        assert_eq!(paces.admit(one, "a", NOW + HOUR), Err(HOUR));
        // Every address of a /56 is the same line.
        let paces = Paces::new(100);
        let lines = |number| {
            (
                Some(ip(&format!("2001:db8:0:{number:x}::1"))),
                "a".to_owned(),
            )
        };
        assert_eq!(many(&paces, NOW, lines), 2);
    }

    #[test]
    fn a_line_has_ten_over_all_sites() {
        let paces = Paces::new(100);
        let sites = |number| (Some(ip("192.0.2.1")), format!("site{number}"));
        assert_eq!(many(&paces, NOW, sites), 10);
        assert_eq!(paces.admit(Some(ip("192.0.2.1")), "b", NOW), Err(600_000));
        assert_eq!(paces.admit(Some(ip("192.0.2.2")), "b", NOW), Ok(()));
        assert_eq!(
            paces.admit(Some(ip("192.0.2.1")), "b", NOW + 600_000),
            Ok(())
        );
    }

    #[test]
    fn a_network_has_sixty() {
        let paces = Paces::new(100);
        let lines = |number| {
            (
                Some(ip(&format!("192.0.2.{number}"))),
                format!("site{number}"),
            )
        };
        assert_eq!(many(&paces, NOW, lines), 60);
        assert_eq!(paces.admit(Some(ip("192.0.2.200")), "b", NOW), Err(60_000));
        assert_eq!(paces.admit(Some(ip("198.51.100.1")), "b", NOW), Ok(()));
    }

    #[test]
    fn a_site_has_ten_from_everybody_also_without_an_address() {
        let networks = |number| (Some(ip(&format!("203.0.{number}.1"))), "a".to_owned());
        for known in [true, false] {
            let paces = Paces::new(100);
            let next = |number| {
                let (client, host) = networks(number);
                (client.filter(|_client| known), host)
            };
            assert_eq!(many(&paces, NOW, next), 10);
            assert_eq!(paces.admit(None, "a", NOW), Err(30_000));
            assert_eq!(paces.admit(None, "b", NOW), Ok(()));
        }
        // Nobody else is slowed down by those without one.
        let paces = Paces::new(100);
        assert_eq!(
            many(&paces, NOW, |number| (None, format!("s{number}"))),
            100
        );
    }

    #[test]
    fn a_refused_report_counts_nowhere_and_says_the_longest_wait() {
        let paces = Paces::new(100);
        assert_eq!(many(&paces, NOW, |_| (None, "a".to_owned())), 10);
        let one = Some(ip("192.0.2.1"));
        for _refused in 0..20 {
            assert_eq!(paces.admit(one, "a", NOW), Err(30_000));
        }
        let sites = |number| (one, format!("site{number}"));
        assert_eq!(many(&paces, NOW, sites), 10);
        assert_eq!(paces.admit(one, "a", NOW), Err(600_000));
    }

    /// What docs/ACCOUNT-DATA.md says.
    #[test]
    fn nothing_is_remembered_longer_than_two_hours() {
        let paces = Paces::new(100);
        let one = Some(ip("192.0.2.1"));
        assert_eq!(many(&paces, NOW, |_| (one, "a".to_owned())), 2);
        assert_eq!(paces.remembered(), [1; 4]);
        paces.tidy(NOW + 2 * HOUR - 1);
        assert_eq!(paces.remembered(), [1, 0, 0, 0]);
        paces.tidy(NOW + 2 * HOUR);
        assert_eq!(paces.remembered(), [0; 4]);
    }

    #[test]
    fn a_clock_that_was_set_back_and_a_full_table_lock_nobody_out() {
        let paces = Paces::new(100);
        let one = Some(ip("192.0.2.1"));
        assert_eq!(many(&paces, NOW, |_| (one, "a".to_owned())), 2);
        assert_eq!(paces.admit(one, "a", 1_000), Err(HOUR));
        assert_eq!(paces.admit(one, "a", 1_000 + HOUR), Ok(()));

        let paces = Paces::new(3);
        assert_eq!(
            many(&paces, NOW, |number| (None, format!("s{number}"))),
            100
        );
        let kept: Vec<usize> = paces
            .spent
            .lock()
            .unwrap()
            .iter()
            .map(HashMap::len)
            .collect();
        assert_eq!(kept, [0, 0, 0, 3]);
        assert_eq!(paces.admit(None, "b", NOW + HOUR), Ok(()));
        let kept = paces.spent.lock().unwrap()[3].len();
        assert_eq!(kept, 1);
    }
}
