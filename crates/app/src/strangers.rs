//! Clients that host without an account (#54, ADR 0083): where they have to be, and how much one of them may do.
//!
//! - **Only from the local network** (`stranger_of`). The app is not on the internet anyway (ADR 0009); this holds when a proxy or a tunnel was
//!   pointed at it by mistake. Headers only ever take the right away here, they never give it.
//! - **By line and by network** ([`stuffcloud_core::client_ip`]), as nobody has a name: one device cannot use up what is there for all, and
//!   neither can one with many IPv6 addresses.
//! - **In memory, and no address in it**: a random number of this process is mixed into every key, and what slows nobody down is forgotten.
//! - All of them together get a part of the places for uploads and for calls of the store, so accounts always find others.

use std::hash::{BuildHasher as _, RandomState};
use std::net::IpAddr;
use std::sync::Arc;

use axum::http::HeaderName;
use axum::http::request::Parts;
use stuffcloud_core::client_ip::{
    CLIENT_HEADERS, FORWARDING_HEADERS, LocalAddresses, UNKNOWN_PROXY_MARK, client_address,
    forwarded_names_local_only, line_of, names_local_only, network_of, on_local_network,
};
use stuffcloud_core::throttle::Pace;
use stuffcloud_db::Database;

use crate::accounts::{REASON_NOT_LOCAL, Route, route_of};
use crate::auth::note_rejection;
use crate::held_time::Holder;
use crate::hosting::{Place, Places};
use crate::problem::{Problem, ProblemKind};
use crate::state::AppState;
use crate::tokens::TokenPaces;

/// What Cloudflare puts on every request that comes through it, also through a tunnel. Its connector stands in the local network, so without this
/// a visitor from the internet would look like a client there when a trusted proxy names the connector.
const CLOUDFLARE_CLIENT: HeaderName = HeaderName::from_static("cf-connecting-ip");

/// What our Caddy says of a request that another proxy sent it ([`UNKNOWN_PROXY_MARK`]).
const UNKNOWN_PROXY: HeaderName = HeaderName::from_static(UNKNOWN_PROXY_MARK);

const fn pace(interval_ms: i64, burst: i64) -> Pace {
    Pace {
        interval_ms,
        burst,
        overdraft: 0,
    }
}

/// How fast sites are made without an account, by one line and by one network: 5 at once and then one in ten minutes, and 30 and one a minute.
pub const STRANGER_CREATIONS: [Pace; 2] = [pace(600_000, 5), pace(60_000, 30)];

/// How fast such sites are changed: 60 at once and then two a minute, and 300 and twelve a minute. Taking a site offline, deleting it and
/// dropping a version never count.
pub const STRANGER_WRITES: [Pace; 2] = [pace(30_000, 60), pace(5_000, 300)];

/// How fast files are sent and removed: 1000 at once and then one a second, and 10 000 and ten a second. A directory that is made counts as a file.
pub const STRANGER_FILES: [Pace; 2] = [pace(1_000, 1_000), pace(100, 10_000)];

/// How many uploads, and how many other calls of the store, all clients without an account have at once.
pub const STRANGER_PLACES: [usize; 2] = [8, 4];

/// How many of either one line has.
pub const PLACES_PER_LINE: usize = 2;

/// Somebody without an account, as this process tells them apart until it ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stranger {
    line: i64,
    network: i64,
}

/// One pace for each line and one for each network.
#[derive(Debug)]
struct Paces {
    lines: TokenPaces,
    networks: TokenPaces,
}

impl Paces {
    fn new([line, network]: [Pace; 2]) -> Self {
        Self {
            lines: TokenPaces::new(line),
            networks: TokenPaces::new(network),
        }
    }

    /// Counts one, or says how long to wait. What the network refuses does not count for the line.
    fn admit(&self, stranger: Stranger, now: i64) -> Result<(), i64> {
        self.networks.check(stranger.network, now)?;
        self.lines.admit(stranger.line, now)?;
        self.networks.charge(stranger.network, now, 1);
        Ok(())
    }

    fn charge(&self, stranger: Stranger, now: i64, count: i64) {
        self.lines.charge(stranger.line, now, count);
        self.networks.charge(stranger.network, now, count);
    }

    fn sweep(&self, now: i64) {
        let _idle = self.lines.sweep(now);
        let _idle = self.networks.sweep(now);
    }
}

/// What the clients without an account do at the moment, and did lately.
#[derive(Debug)]
pub(crate) struct Strangers {
    random: RandomState,
    creations: Paces,
    writes: Paces,
    files: Paces,
    uploading: Arc<Places>,
    calling: Arc<Places>,
}

impl Default for Strangers {
    fn default() -> Self {
        Self {
            random: RandomState::new(),
            creations: Paces::new(STRANGER_CREATIONS),
            writes: Paces::new(STRANGER_WRITES),
            files: Paces::new(STRANGER_FILES),
            uploading: Arc::default(),
            calling: Arc::default(),
        }
    }
}

/// Two places that are given back together: one among those of the line, and one among those of everybody.
#[derive(Debug)]
pub(crate) struct StrangerPlace {
    _own: Place,
    _shared: Place,
}

impl Stranger {
    /// Whose time counts.
    pub(crate) const fn holder(self) -> Holder {
        Holder::Stranger(self.line)
    }
}

impl Strangers {
    fn key(&self, address: IpAddr) -> i64 {
        i64::from_ne_bytes(self.random.hash_one(address).to_ne_bytes())
    }

    /// The client with this address.
    pub(crate) fn of(&self, address: IpAddr) -> Stranger {
        Stranger {
            line: self.key(line_of(address)),
            network: self.key(network_of(address)),
        }
    }

    /// Counts a site that is about to be made.
    ///
    /// # Errors
    ///
    /// 429 when there were too many ([`STRANGER_CREATIONS`]).
    pub(crate) fn admit_creation(&self, stranger: Stranger, now: i64) -> Result<(), Problem> {
        self.creations
            .admit(stranger, now)
            .map_err(Problem::stranger_site_rate)
    }

    /// Counts a change of a site or of a version, also one that is refused later.
    ///
    /// # Errors
    ///
    /// 429 when there were too many ([`STRANGER_WRITES`]).
    pub(crate) fn admit_write(&self, stranger: Stranger, now: i64) -> Result<(), Problem> {
        self.writes
            .admit(stranger, now)
            .map_err(Problem::stranger_write_rate)
    }

    /// Counts a file that is sent or removed. `steady` is the time that only passes.
    ///
    /// # Errors
    ///
    /// 429 when there were too many ([`STRANGER_FILES`]).
    pub(crate) fn admit_file(&self, stranger: Stranger, steady: i64) -> Result<(), Problem> {
        self.files
            .admit(stranger, steady)
            .map_err(Problem::stranger_file_rate)
    }

    /// Counts directories that were made for a file.
    pub(crate) fn count_entries(&self, stranger: Stranger, steady: i64, entries: u64) {
        let entries = i64::try_from(entries).unwrap_or(i64::MAX);
        self.files.charge(stranger, steady, entries);
    }

    /// A place for an upload, out of `shared` too, where those of the accounts are.
    pub(crate) fn begin_upload(
        &self,
        stranger: Stranger,
        shared: (&Arc<Places>, usize),
    ) -> Result<StrangerPlace, Problem> {
        let [most, _calls] = STRANGER_PLACES;
        take((&self.uploading, stranger), shared, most, "uploads")
    }

    /// The same for another call of the store.
    pub(crate) fn begin_call(
        &self,
        stranger: Stranger,
        shared: (&Arc<Places>, usize),
    ) -> Result<StrangerPlace, Problem> {
        let [_uploads, most] = STRANGER_PLACES;
        let what = "requests for files";
        take((&self.calling, stranger), shared, most, what)
    }

    /// Forgets the clients that did nothing for a while.
    pub(crate) fn sweep(&self, now: i64, steady: i64) {
        self.creations.sweep(now);
        self.writes.sweep(now);
        self.files.sweep(steady);
    }
}

fn take(
    (own, stranger): (&Arc<Places>, Stranger),
    (shared, total): (&Arc<Places>, usize),
    most: usize,
    what: &str,
) -> Result<StrangerPlace, Problem> {
    let holder = stranger.holder();
    // How many there are in all is a matter of the shared places.
    let own = own.take(holder, (usize::MAX, PLACES_PER_LINE), what)?;
    Ok(StrangerPlace {
        _own: own,
        _shared: shared.take(Holder::Strangers, (total, most), what)?,
    })
}

/// Whoever sends the request, when they are in the local network for sure; `None`: they are not, or nobody can say. A request without a peer has
/// none either.
///
/// Every header of [`FORWARDING_HEADERS`] is a doubt about a peer that is not a listed proxy. A listed one writes some of them itself and passes
/// others on; what they mean there our Caddy says. But whoever is named in one of them has to be local too: a listed proxy that sets `X-Real-IP` and
/// passes on the `X-Forwarded-For` of the client would otherwise let everybody choose their address.
///
/// The networks that an admin named ([`stuffcloud_core::local_networks`]) are read for every request, so one that is taken out of the list counts no more
/// at once. While they cannot be read there are none.
///
/// # Errors
///
/// 500 when the database fails.
pub(crate) async fn stranger_of(
    state: &AppState,
    parts: &Parts,
) -> Result<Option<Stranger>, Problem> {
    let local = state.db(Database::local_addresses).await?;
    Ok(local_stranger(state, parts, &local))
}

/// [`stranger_of`] with the addresses that are local.
fn local_stranger(state: &AppState, parts: &Parts, networks: &LocalAddresses) -> Option<Stranger> {
    let Route {
        peer,
        forwarded,
        forwarding: _of_two_headers,
    } = route_of(parts);
    let has = |name: &str| parts.headers.contains_key(name);
    let forwarding = FORWARDING_HEADERS.into_iter().any(has);
    let every = |name: &str, local: fn(&[u8], &LocalAddresses) -> bool| {
        let mut values = parts.headers.get_all(name).iter();
        values.all(|value| local(value.as_bytes(), networks))
    };
    let named_local = CLIENT_HEADERS
        .into_iter()
        .all(|name| every(name, names_local_only))
        && every("forwarded", forwarded_names_local_only);
    let (peer, trusted) = (peer?, &state.accounts().trusted_proxies);
    let local = !parts.headers.contains_key(CLOUDFLARE_CLIENT)
        && !parts.headers.contains_key(UNKNOWN_PROXY)
        && named_local
        && on_local_network(peer, &forwarded, trusted, forwarding, networks);
    local.then(|| {
        let address = client_address(peer, &forwarded, trusted);
        state.hosting().stranger(address)
    })
}

/// As [`stranger_of`], and otherwise the refusal, which is counted.
///
/// # Errors
///
/// 403, or that of [`stranger_of`].
pub(crate) async fn admit_stranger(state: &AppState, parts: &Parts) -> Result<Stranger, Problem> {
    stranger_of(state, parts).await?.ok_or_else(|| {
        note_rejection(state, REASON_NOT_LOCAL, parts.method.as_str());
        Problem::with_detail(
            ProblemKind::Forbidden,
            "hosting without an account works only from the local network of this server. Log in to host from elsewhere",
        )
    })
}

#[cfg(test)]
#[path = "strangers_tests.rs"]
mod tests;
