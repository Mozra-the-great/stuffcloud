//! What the API says about sites whose owner may not host them any more (#525, ADR 0078): at a site, and in the answer to a
//! change of a zone or of a role. The days are counted in [`stuffcloud_db::hosting_periods`].

use serde::Serialize;
use stuffcloud_core::hosting_period::LossCause;
use stuffcloud_db::{HostingLoss, HostingMoves};
use utoipa::ToSchema;

use crate::problem::Problem;
use crate::resource::rfc3339;

/// Since when the owner of a site may not host it where it is, and until when it stays online all the same.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct HostingLostDocument {
    /// What took the right away. `zone`: others may host in the zone now. `role`: the account has another role. `unknown`: the server
    /// found it so.
    pub reason: LossCause,
    /// Since when (RFC 3339, UTC).
    pub since: String,
    /// From when on the site is offline (RFC 3339, UTC). A right that comes and goes does not move it further away each time: only an
    /// owner who had the right for seven days gets seven new ones.
    pub until: String,
    /// Whether the site is offline for this. It comes back when the owner may host there again; nothing is deleted meanwhile.
    pub over: bool,
}

impl HostingLostDocument {
    pub(crate) fn new(loss: HostingLoss) -> Result<Self, Problem> {
        Ok(Self {
            reason: loss.cause,
            since: rfc3339(loss.since)?,
            until: rfc3339(loss.until)?,
            over: loss.over,
        })
    }
}

/// The published sites whose owners may not host them any more after a change. They stay online for some days.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct SitesLosingDocument {
    /// How many sites.
    pub sites: u64,
    /// How many accounts they belong to.
    pub accounts: u64,
    /// When the first of them goes offline (RFC 3339, UTC). It is the time of the change when its days were used up before.
    pub first_until: String,
    /// When the last of them does.
    pub last_until: String,
}

impl SitesLosingDocument {
    /// `None`: there are none.
    pub(crate) fn new(moves: &HostingMoves) -> Result<Option<Self>, Problem> {
        moves
            .until
            .map(|(first, last)| {
                Ok(Self {
                    sites: moves.lost_sites,
                    accounts: moves.lost_accounts,
                    first_until: rfc3339(first)?,
                    last_until: rfc3339(last)?,
                })
            })
            .transpose()
    }
}

/// The published sites whose owners may host them again after a change: they stay online, or come back.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
pub struct SitesReturningDocument {
    /// How many sites.
    pub sites: u64,
    /// How many accounts they belong to.
    pub accounts: u64,
}

impl SitesReturningDocument {
    /// `None`: there are none.
    pub(crate) const fn new(moves: &HostingMoves) -> Option<Self> {
        if moves.returned_sites == 0 {
            return None;
        }
        Some(Self {
            sites: moves.returned_sites,
            accounts: moves.returned_accounts,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_site_says() {
        let loss = HostingLoss {
            cause: LossCause::Zone,
            since: 0,
            until: 604_800_000,
            over: true,
        };
        assert_eq!(
            serde_json::to_value(HostingLostDocument::new(loss).unwrap()).unwrap(),
            serde_json::json!({
                "reason": "zone",
                "since": "1970-01-01T00:00:00Z",
                "until": "1970-01-08T00:00:00Z",
                "over": true,
            })
        );
    }

    #[test]
    fn what_a_change_says() {
        let none = HostingMoves::default();
        assert_eq!(SitesLosingDocument::new(&none).unwrap(), None);
        assert_eq!(SitesReturningDocument::new(&none), None);
        let moves = HostingMoves {
            lost_sites: 3,
            lost_accounts: 2,
            until: Some((0, 1000)),
            returned_sites: 1,
            returned_accounts: 1,
        };
        assert_eq!(
            SitesLosingDocument::new(&moves).unwrap(),
            Some(SitesLosingDocument {
                sites: 3,
                accounts: 2,
                first_until: "1970-01-01T00:00:00Z".to_owned(),
                last_until: "1970-01-01T00:00:01Z".to_owned(),
            })
        );
        assert_eq!(
            SitesReturningDocument::new(&moves),
            Some(SitesReturningDocument {
                sites: 1,
                accounts: 1
            })
        );
    }
}
