//! Sites in the way of a change (H-02, ADR 0047): the answer to a write that would strand them, and the check at the
//! start that the app address is not the one of a site, and that the settings about new sites can be read.

use serde::Serialize;
use stuffcloud_core::hosting::Visibility;
use stuffcloud_db::{Database, StrandedSites, Stranding};
use utoipa::ToSchema;

use crate::problem::{Problem, ProblemKind};

/// What the change would do to a site.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum StrandingReason {
    /// The sub-level of the zone changes, and with it the address of the site.
    SubLevel,
    /// The site is public, and the zone would allow no public sites.
    PublicSites,
    /// The name of the site would be reserved.
    ReservedName,
    /// The address of the site would be the site base of a zone, or above it.
    NestedZone,
    /// The zone of the site would be gone.
    ZoneDeleted,
    /// The address of the site is the one of the app, or above it.
    AppAddress,
    /// The service account the site belongs to would be gone.
    AccountDeleted,
}

impl From<Stranding> for StrandingReason {
    fn from(reason: Stranding) -> Self {
        match reason {
            Stranding::SubLevel => Self::SubLevel,
            Stranding::PublicSites => Self::PublicSites,
            Stranding::ReservedName => Self::ReservedName,
            Stranding::NestedZone => Self::NestedZone,
            Stranding::ZoneDeleted => Self::ZoneDeleted,
            Stranding::AppAddress => Self::AppAddress,
            Stranding::AccountDeleted => Self::AccountDeleted,
        }
    }
}

impl StrandingReason {
    const fn text(self) -> &'static str {
        match self {
            Self::SubLevel => "its address would change",
            Self::PublicSites => "it is public",
            Self::ReservedName => "its name would be reserved",
            Self::NestedZone => "a zone would take its address",
            Self::ZoneDeleted => "its zone would be gone",
            Self::AppAddress => "the app has its address",
            Self::AccountDeleted => "its account would be gone",
        }
    }
}

/// A site that is in the way of a change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct AffectedSiteDocument {
    /// Where the site is.
    #[schema(example = "garden.example.org")]
    pub address: String,
    /// The domain of its zone.
    #[schema(example = "example.org")]
    pub zone: String,
    /// Its name in the zone.
    #[schema(example = "garden")]
    pub name: String,
    /// Who may see it.
    pub visibility: Visibility,
    /// What the change would do to it.
    pub reason: StrandingReason,
}

/// The sites that a refused change would strand.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct AffectedSites {
    /// How many there are. A site counts once for each reason.
    pub total: usize,
    /// The first 100 of them.
    pub sites: Vec<AffectedSiteDocument>,
}

impl From<StrandedSites> for AffectedSites {
    fn from(found: StrandedSites) -> Self {
        Self {
            total: found.total,
            sites: found
                .sites
                .into_iter()
                .map(|entry| AffectedSiteDocument {
                    address: entry.site.address,
                    zone: entry.site.zone,
                    name: entry.site.name,
                    visibility: entry.site.visibility,
                    reason: entry.reason.into(),
                })
                .collect(),
        }
    }
}

impl AffectedSites {
    /// One line for each listed site, and one for those that are not.
    #[must_use]
    pub fn lines(&self) -> Vec<String> {
        let mut lines: Vec<String> = self
            .sites
            .iter()
            .map(|site| {
                format!(
                    "{} ({}): {}",
                    site.address,
                    site.visibility.as_str(),
                    site.reason.text()
                )
            })
            .collect();
        let more = self.total.saturating_sub(self.sites.len());
        if more > 0 {
            lines.push(format!("and {more} more"));
        }
        lines
    }
}

/// 409: the change would strand sites, with the list of them.
#[must_use]
pub fn stranded(found: StrandedSites) -> Problem {
    let sites = AffectedSites::from(found);
    let detail = if sites.total == 1 {
        "1 site is in the way of this change; nothing was written".to_owned()
    } else {
        format!(
            "{} sites are in the way of this change; nothing was written",
            sites.total
        )
    };
    Problem::with_detail(ProblemKind::StrandedSites, detail).with_sites(sites)
}

/// The app does not start on the address of a site, or below it: whoever owns the site would get what is meant
/// for the app (`docs/security/hosting.md` section 5.1).
///
/// # Errors
///
/// The sites and the way out, as a text for the operator.
pub fn check_app_address(db: &Database, app_host: &str) -> Result<(), String> {
    let found = db
        .sites_at_app_address(app_host)
        .map_err(|error| format!("cannot read the sites: {error}"))?;
    let Some(found) = found else {
        return Ok(());
    };
    let lines = AffectedSites::from(found).lines().join("\n  ");
    Err(format!(
        "STUFFCLOUD_APP_URL: the host {app_host} belongs to a site; use another address, or start with the old one and delete the site:\n  {lines}"
    ))
}

/// What the start does about its own address: [`check_app_address`], and then the hold of the address, so that no
/// site can take it for a while when the app moves away (#457).
///
/// # Errors
///
/// A text for the operator.
pub fn claim_app_address(db: &Database, app_host: &str, now: i64) -> Result<(), String> {
    check_app_address(db, app_host)?;
    db.hold_app_address(app_host, now)
        .map_err(|error| format!("cannot note the address of the app: {error}"))
}

/// Says in the log when a stored settings group about new sites cannot be read. The app starts all the same: an
/// admin has to be able to replace it. Returns whether all is well.
pub fn report_site_settings(db: &Database) -> bool {
    match db.check_site_settings() {
        Ok(()) => true,
        Err(error) => {
            tracing::error!(
                target: "stuffcloud::error",
                error = %error,
                "nobody can create a site until this settings group is replaced (PUT /api/v1/settings/<group>, or stuffcloud-app settings put <group>)"
            );
            false
        }
    }
}

#[cfg(test)]
#[path = "stranded_tests.rs"]
pub(crate) mod tests;
