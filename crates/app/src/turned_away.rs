//! Clients that the server does not wait for any longer, or has no place for (#541, ADR 0070): the count for the metrics, and a log line now and then.
//!
//! A client can cause this at will, so there is one line a minute for each reason. It names no address and no account.

use std::sync::Arc;
use std::time::Duration;

use prometheus_client::metrics::counter::Counter;
use prometheus_client::metrics::family::Family;
use prometheus_client::metrics::gauge::Gauge;
use prometheus_client::registry::Registry;

use crate::metrics::ReasonLabels;
use crate::sampler::LogSampler;

/// At most one log line in this time for each reason.
const LOG_INTERVAL: Duration = Duration::from_mins(1);

/// Why somebody had to go, or did not get in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Reason {
    /// The head of a request did not arrive in time.
    HeadTooSlow,
    /// A JSON body came too slowly.
    BodyTooSlow,
    /// The client did not take its answer, or took it too slowly.
    AnswerTooSlow,
    /// Somebody else needed the connection.
    ConnectionNeeded,
    /// Somebody else needed the place of the request.
    PlaceNeeded,
    /// No connection was free, and none could be freed.
    NoConnection,
    /// No place for a request was free, and none could be freed.
    NoPlace,
    /// The account has as many requests as it can at once.
    AccountFull,
}

impl Reason {
    /// Every reason.
    pub(crate) const ALL: [Self; 8] = [
        Self::HeadTooSlow,
        Self::BodyTooSlow,
        Self::AnswerTooSlow,
        Self::ConnectionNeeded,
        Self::PlaceNeeded,
        Self::NoConnection,
        Self::NoPlace,
        Self::AccountFull,
    ];

    /// The label in the metrics.
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::HeadTooSlow => "head_too_slow",
            Self::BodyTooSlow => "body_too_slow",
            Self::AnswerTooSlow => "answer_too_slow",
            Self::ConnectionNeeded => "connection_needed",
            Self::PlaceNeeded => "place_needed",
            Self::NoConnection => "no_connection",
            Self::NoPlace => "no_place",
            Self::AccountFull => "account_full",
        }
    }
}

/// The counts, shared by the metrics and those who turn somebody away.
#[derive(Debug)]
pub struct TurnedAway {
    counts: Family<ReasonLabels, Counter>,
    connections: Gauge,
    lines: [(Reason, LogSampler); 8],
}

impl Default for TurnedAway {
    fn default() -> Self {
        Self {
            counts: Family::default(),
            connections: Gauge::default(),
            lines: Reason::ALL.map(|reason| (reason, LogSampler::new(LOG_INTERVAL))),
        }
    }
}

impl TurnedAway {
    /// None yet, with a place in the metrics.
    pub(crate) fn registered(registry: &mut Registry) -> Arc<Self> {
        let new = Self::default();
        registry.register(
            "clients_turned_away",
            "Clients that were too slow, had to make room for another one or found no place, by reason",
            new.counts.clone(),
        );
        registry.register("connections_open", "Open connections", new.connections());
        Arc::new(new)
    }

    /// The connections that are open now.
    pub(crate) fn connections(&self) -> Gauge {
        self.connections.clone()
    }

    /// How many there were for this reason.
    #[cfg(test)]
    pub(crate) fn count(&self, reason: Reason) -> u64 {
        let reason = reason.as_str().to_owned();
        self.counts.get_or_create(&ReasonLabels { reason }).get()
    }

    /// Counts one and says so, unless there was a line about this reason a moment ago.
    pub(crate) fn note(self: &Arc<Self>, reason: Reason) {
        let label = reason.as_str();
        let _total = self
            .counts
            .get_or_create(&ReasonLabels {
                reason: label.to_owned(),
            })
            .inc();
        let suppressed = self
            .lines
            .iter()
            .find(|(of, _)| *of == reason)
            .and_then(|(_, sampler)| sampler.admit());
        if let Some(suppressed) = suppressed {
            tracing::warn!(
                target: "stuffcloud::server",
                reason = label,
                suppressed,
                "a client was too slow, or there was no place for it (logged once per interval; the count is stuffcloud_clients_turned_away_total)"
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    #[test]
    fn every_reason_has_a_name_and_a_count_of_its_own() {
        let names: BTreeSet<&str> = Reason::ALL.iter().map(|reason| reason.as_str()).collect();
        assert_eq!(names.len(), Reason::ALL.len());
        let turned_away = Arc::new(TurnedAway::default());
        for (times, reason) in (1_u64..).zip(Reason::ALL) {
            for _ in 0..times {
                turned_away.note(reason);
            }
            assert_eq!(turned_away.count(reason), times, "{reason:?}");
            // One of them was logged, the others wait for the next line.
            let (of, sampler) = turned_away
                .lines
                .iter()
                .find(|(of, _)| *of == reason)
                .unwrap();
            assert_eq!(*of, reason);
            assert_eq!(sampler.flush(true), times.checked_sub(1).filter(|n| *n > 0));
        }
    }
}
