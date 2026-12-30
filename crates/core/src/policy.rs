//! The permission matrix and the one function that decides (A-07, SPEC 6 and 10.4, ADR 0005
//! and ADR 0010 decision 5).
//!
//! Every request has a [`Subject`] (anonymous, an account with a session, or an API token and
//! its owner) and every route declares a [`Requirement`]. [`decide`] turns the pair into a
//! [`Decision`]; nothing else in the code base decides who may do what. Deny is the default:
//! a permission nobody is granted in [`grant`] is refused for everyone, and a role or a scope
//! that is not named grants nothing.
//!
//! The rules, in one place:
//!
//! - [`grant`] is the matrix: for each [`Permission`] the lowest [`Role`] that has it and
//!   whether anonymous clients have it too. Roles are ordered (`user` < `moderator` <
//!   `admin`), so a higher role has everything a lower one has (SPEC 6: "all of the above").
//! - An account with a session has the permissions of its role. A **service account** never
//!   has a session ([`Denial::ServiceSession`]): it has tokens only.
//! - A route that works on what an account owns declares [`Requirement::Account`] when the matrix grants its permission
//!   to anonymous clients too: these never pass it.
//! - A route that changes how an account proves who it is (the second factor, A-05) declares
//!   [`Requirement::StepUp`]: the permission **and** a session whose owner entered the password
//!   (and the second factor) or confirmed a passkey a short time ago ([`Subject::FreshSession`], see
//!   [`crate::second_factor::step_up_active`]). A token never qualifies: it has no session to
//!   step up.
//! - A route that issues a credential (creating, changing or rotating an API token, A-08)
//!   declares [`Requirement::Issue`]: a browser session needs a fresh step-up, exactly as for
//!   `StepUp`, so a stolen session alone cannot mint a token that outlives it; a token passes on
//!   its scope, because what it may issue is bounded by itself
//!   ([`crate::api_token::check_grant`]: a subset of its own scopes, never longer-lived). A
//!   token still never satisfies `StepUp`. The role of a service account is such a route too
//!   (ADR 0046): a higher one wakes tokens that hold more than the role before allowed.
//! - A **token** has what its scopes grant intersected with what its owner's role has
//!   ([`effective`]). It never exceeds its owner, and an admin scope stops working the moment
//!   the owner is no longer an admin, because the role is read at every request.
//! - Anonymous clients have the permissions with `anonymous` set, nothing else.
//! - A person who needs a second factor and has none (#514, ADR 0077) does nothing but set one up:
//!   [`admit`], which decides for a route, refuses what [`decide`] would allow unless the route says
//!   that it is open for that ([`Access::open_to`]). A route that says nothing is closed, and
//!   an API token passes none of them.
//! - When the time for that is over (#566, ADR 0080) only the routes are left that say so too
//!   ([`Requirement::while_locked`]): what it takes to log out.
//!
//! The function is pure, so property tests and the matrix test of `app` reach every
//! combination without a server.

use std::collections::BTreeSet;

use crate::scope::{Area, Level, Permission, Scopes};
use crate::session::{Role, UserKind};

/// Who has a permission: the lowest role that does, and whether anonymous clients do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Grant {
    /// Whether a client without an account has the permission.
    pub anonymous: bool,
    /// The lowest role that has it; every higher role has it too.
    pub role: Role,
}

impl Grant {
    /// From this role up.
    const fn from(role: Role) -> Self {
        Self {
            anonymous: false,
            role,
        }
    }

    /// Everyone, anonymous clients included.
    const fn everyone() -> Self {
        Self {
            anonymous: true,
            role: Role::User,
        }
    }
}

/// The permission matrix (SPEC 6): who has `permission`.
///
/// Exhaustive on purpose: a new [`Area`] does not compile until its row is written here.
#[must_use]
pub const fn grant(permission: Permission) -> Grant {
    match (permission.area, permission.level) {
        // Sites: only accounts list and manage sites; anonymous clients may create temporary
        // internal sites where a zone allows it (the zone rules of `hosting` decide).
        (Area::Sites, Level::Read) | (Area::Account | Area::Tokens, _) => Grant::from(Role::User),
        (Area::Sites, Level::Write) => Grant::everyone(),
        // Moderators handle reports, takedowns and the blocklist (SPEC 6, 8.6).
        (Area::Moderation | Area::AdminBlocklist, _) => Grant::from(Role::Moderator),
        // Everything else that configures the instance is for admins.
        (
            Area::AdminZones
            | Area::AdminUsers
            | Area::AdminSettings
            | Area::AdminTokens
            | Area::AdminAudit,
            _,
        ) => Grant::from(Role::Admin),
    }
}

/// An account as the policy sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Account<'a> {
    /// Login name (the natural key; the allow-list of a zone names accounts by it).
    pub login: &'a str,
    /// Person or service account.
    pub kind: UserKind,
    /// Role, as stored now (never a copy that a token or session carries).
    pub role: Role,
}

/// Who sent a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Subject<'a> {
    /// No valid session and no valid token.
    Anonymous,
    /// A browser session of an account.
    Session(Account<'a>),
    /// A browser session whose step-up is valid now (A-05): the same account, which entered
    /// its password again a short time ago.
    FreshSession(Account<'a>),
    /// An API token: its owner and its scopes.
    Token {
        /// The account the token belongs to.
        owner: Account<'a>,
        /// What the token was created with.
        scopes: &'a Scopes,
    },
    /// Somebody with the edit link of a text (ADR 0069). The link stands for nobody and has no permission: it opens the
    /// routes with [`Requirement::EditLink`] for one text, and what is open to everybody.
    EditLink,
    /// Somebody with the key of a site without an account (ADR 0083). It stands for nobody and has no permission, like
    /// [`Subject::EditLink`]: it opens the routes with [`Requirement::SiteKey`] for one site, and what is open to everybody.
    SiteKey,
}

impl<'a> Subject<'a> {
    /// The account behind the subject, if there is one.
    #[must_use]
    pub const fn account(&self) -> Option<&Account<'a>> {
        match self {
            Self::Anonymous | Self::EditLink | Self::SiteKey => None,
            Self::Session(account)
            | Self::FreshSession(account)
            | Self::Token { owner: account, .. } => Some(account),
        }
    }
}

/// What a route needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Requirement {
    /// Nothing: probes, the API description, the CSRF token endpoint and the settings groups
    /// the client needs before it logs in. Never use it for anything that changes state or
    /// holds an operator's data.
    Public,
    /// A browser session of a person. Tokens and anonymous clients never qualify (logout,
    /// "logout everywhere").
    Session,
    /// A permission: the role (or, for a token, the scope and the owner's role) must have it.
    Permit(Permission),
    /// A permission, and an account behind the request: a session or a token. For what the matrix also grants to anonymous
    /// clients, on a route that works on what an account owns (the sites of #49). Anonymous clients never qualify.
    Account(Permission),
    /// A permission, and a browser session that stepped up a short time ago (A-05): changing the
    /// second factor and the other things that must not follow from a stolen session alone.
    /// Tokens never qualify.
    StepUp(Permission),
    /// A permission for issuing a credential (an API token, A-08): a browser session must also
    /// have stepped up a short time ago, like [`Requirement::StepUp`]; a token passes with the
    /// scope alone (what it may issue is bounded by `api_token::check_grant`).
    Issue(Permission),
    /// The edit link of a text (ADR 0069). No account passes with what it may do otherwise, whatever its role: the link says
    /// which text it is.
    EditLink,
    /// The key of a site without an account (ADR 0083). Nobody else passes, whatever the role: the key says which site it is.
    SiteKey,
}

impl Requirement {
    /// A short label for logs and documents: `public`, `session` or the permission.
    #[must_use]
    pub fn label(&self) -> String {
        match self {
            Self::Public => "public".to_owned(),
            Self::Session => "session".to_owned(),
            Self::EditLink => "edit link".to_owned(),
            Self::SiteKey => "site key".to_owned(),
            Self::Permit(permission) => permission.to_string(),
            Self::Account(permission) => format!("{permission} (account)"),
            Self::StepUp(permission) => format!("{permission} (step-up)"),
            Self::Issue(permission) => format!("{permission} (step-up for a session)"),
        }
    }
}

/// What an account may do for lack of the second factor the instance asks of it, or of a login through the provider, as stored now
/// (ADR 0077, ADR 0080, ADR 0081). The later ones leave less.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Hold {
    /// It lacks none: everything.
    #[default]
    None,
    /// It can set one up, log out and delete itself.
    SettingUp,
    /// The time for that is over: it can log out, until an admin releases it.
    Locked,
    /// Not for lack of a factor: it logs in through the provider only, and the last login there was too long ago (ADR 0081). Its API
    /// tokens wait until the next one. A session of it is over, so none is ever in this state.
    AwaitsProvider,
}

impl Hold {
    /// All of them.
    pub const ALL: [Self; 4] = [
        Self::None,
        Self::SettingUp,
        Self::Locked,
        Self::AwaitsProvider,
    ];

    /// Whether the account lacks the factor it needs.
    #[must_use]
    pub const fn lacks_factor(self) -> bool {
        matches!(self, Self::SettingUp | Self::Locked)
    }
}

/// What a route declares: what it needs, and whether an account can use it that still has to set up the
/// second factor the instance asks of it. A [`Requirement`] alone is closed for such an account.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Access {
    /// What the route needs.
    pub requirement: Requirement,
    /// The heaviest hold of an account whose session can still use it.
    pub open_to: Hold,
}

impl From<Requirement> for Access {
    fn from(requirement: Requirement) -> Self {
        Self {
            requirement,
            open_to: Hold::None,
        }
    }
}

impl Requirement {
    /// The same requirement for a route that somebody needs to set up a second factor, to log out or to
    /// leave (ADR 0077). Nothing else belongs here: whoever knows no more than the password gets this far.
    #[must_use]
    pub const fn while_setting_up(self) -> Access {
        Access {
            requirement: self,
            open_to: Hold::SettingUp,
        }
    }

    /// The same for a route that stays open when the time for the set-up is over (ADR 0080): what it takes to log out.
    #[must_use]
    pub const fn while_locked(self) -> Access {
        Access {
            requirement: self,
            open_to: Hold::Locked,
        }
    }
}

/// Why a request is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Denial {
    /// The client is anonymous and the route needs an account: answer 401.
    Unauthenticated,
    /// The account's role is too low (also: the owner's role, for a token): answer 403.
    InsufficientRole,
    /// The token has no scope that grants the permission: answer 403.
    MissingScope,
    /// A service account has no interactive session: answer 403.
    ServiceSession,
    /// The route needs a browser session and the caller used a token: answer 403.
    SessionRequired,
    /// The route needs a recent step-up and the session has none (A-05): answer 403, the client
    /// steps up and repeats the request.
    StepUpRequired,
    /// The account needs a second factor and has none (ADR 0077): answer 403, the person sets one up.
    SecondFactorMissing,
    /// The account needs a second factor, and its time for setting one up is over (ADR 0080): answer 403, an admin
    /// releases it.
    SecondFactorOverdue,
    /// The account logs in through the provider only, and the last login there was too long ago (ADR 0081): answer 403, the person
    /// logs in.
    ProviderLoginRequired,
}

impl Denial {
    /// A stable rule name for metrics and the audit log; never contains request data.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::Unauthenticated => "unauthenticated",
            Self::InsufficientRole => "insufficient_role",
            Self::MissingScope => "missing_scope",
            Self::ServiceSession => "service_session",
            Self::SessionRequired => "session_required",
            Self::StepUpRequired => "step_up_required",
            Self::SecondFactorMissing => "second_factor_missing",
            Self::SecondFactorOverdue => "second_factor_overdue",
            Self::ProviderLoginRequired => "provider_login_required",
        }
    }

    /// Whether the client is simply not logged in (401) rather than not allowed (403).
    #[must_use]
    pub const fn is_unauthenticated(self) -> bool {
        matches!(self, Self::Unauthenticated)
    }
}

/// The answer of [`decide`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    /// Go ahead.
    Allow,
    /// Refuse, for this reason.
    Deny(Denial),
}

impl Decision {
    /// Whether the request may go ahead.
    #[must_use]
    pub const fn is_allowed(self) -> bool {
        matches!(self, Self::Allow)
    }
}

/// Whether the role has the permission.
fn role_has(role: Role, permission: Permission) -> bool {
    role >= grant(permission).role
}

/// Decides one permission for a subject.
fn permit(subject: &Subject<'_>, permission: Permission) -> Decision {
    match subject {
        Subject::Anonymous => {
            if grant(permission).anonymous {
                Decision::Allow
            } else {
                Decision::Deny(Denial::Unauthenticated)
            }
        }
        // Not what everybody may do either: each is for one text or site, and says nothing about who holds it.
        Subject::EditLink | Subject::SiteKey => Decision::Deny(Denial::Unauthenticated),
        Subject::Session(account) | Subject::FreshSession(account) => match account.kind {
            UserKind::Service => Decision::Deny(Denial::ServiceSession),
            UserKind::Person if role_has(account.role, permission) => Decision::Allow,
            UserKind::Person => Decision::Deny(Denial::InsufficientRole),
        },
        Subject::Token { owner, scopes } => {
            if !scopes.covers(permission) {
                Decision::Deny(Denial::MissingScope)
            } else if !role_has(owner.role, permission) {
                Decision::Deny(Denial::InsufficientRole)
            } else {
                Decision::Allow
            }
        }
    }
}

/// The one decision: may `subject` do what `requirement` names?
#[must_use]
pub fn decide(subject: &Subject<'_>, requirement: Requirement) -> Decision {
    match requirement {
        Requirement::Public => Decision::Allow,
        Requirement::EditLink => match subject {
            Subject::EditLink => Decision::Allow,
            _other => Decision::Deny(Denial::Unauthenticated),
        },
        Requirement::SiteKey => match subject {
            Subject::SiteKey => Decision::Allow,
            _other => Decision::Deny(Denial::Unauthenticated),
        },
        Requirement::Session => match subject {
            Subject::Anonymous | Subject::EditLink | Subject::SiteKey => {
                Decision::Deny(Denial::Unauthenticated)
            }
            Subject::Token { .. } => Decision::Deny(Denial::SessionRequired),
            Subject::Session(account) | Subject::FreshSession(account) => match account.kind {
                UserKind::Person => Decision::Allow,
                UserKind::Service => Decision::Deny(Denial::ServiceSession),
            },
        },
        Requirement::Permit(permission) => permit(subject, permission),
        Requirement::Account(permission) => match subject {
            Subject::Anonymous => Decision::Deny(Denial::Unauthenticated),
            _account => permit(subject, permission),
        },
        Requirement::StepUp(permission) => match subject {
            Subject::Anonymous | Subject::EditLink | Subject::SiteKey => {
                Decision::Deny(Denial::Unauthenticated)
            }
            Subject::Token { .. } => Decision::Deny(Denial::SessionRequired),
            Subject::FreshSession(_) => permit(subject, permission),
            Subject::Session(_) => stale(subject, permission),
        },
        Requirement::Issue(permission) => match subject {
            Subject::Anonymous | Subject::EditLink | Subject::SiteKey => {
                Decision::Deny(Denial::Unauthenticated)
            }
            Subject::Token { .. } | Subject::FreshSession(_) => permit(subject, permission),
            Subject::Session(_) => stale(subject, permission),
        },
    }
}

/// The decision for a route: [`decide`], and what is left to an account that needs a second factor and
/// has none, or that has to log in through the provider again (`hold`, as stored now).
///
/// Such an account passes only a public route and, with a session, one that is open to it
/// ([`Access::open_to`]). A refusal that a second factor would not change stays what it is,
/// so that nobody sets one up in vain; a missing step-up does not, because it alone would not help. An API token is not told
/// whether the time for the set-up is over: whoever found it learns no more than that it waits.
#[must_use]
pub fn admit(subject: &Subject<'_>, access: Access, hold: Hold) -> Decision {
    let decision = decide(subject, access.requirement);
    let is_session = matches!(subject, Subject::Session(_) | Subject::FreshSession(_));
    if hold == Hold::None
        || access.requirement == Requirement::Public
        || (is_session && hold <= access.open_to)
    {
        return decision;
    }
    match decision {
        Decision::Allow | Decision::Deny(Denial::StepUpRequired) => Decision::Deny(match hold {
            Hold::AwaitsProvider => Denial::ProviderLoginRequired,
            Hold::Locked if is_session => Denial::SecondFactorOverdue,
            Hold::None | Hold::SettingUp | Hold::Locked => Denial::SecondFactorMissing,
        }),
        refused @ Decision::Deny(_) => refused,
    }
}

/// The decision for a session that did not step up on a route that needs it. The role and the
/// kind are checked first: a refusal that no step-up can fix is not answered with "step up".
fn stale(subject: &Subject<'_>, permission: Permission) -> Decision {
    match permit(subject, permission) {
        Decision::Allow => Decision::Deny(Denial::StepUpRequired),
        refused @ Decision::Deny(_) => refused,
    }
}

/// The permissions a role has.
#[must_use]
pub fn role_permissions(role: Role) -> BTreeSet<Permission> {
    Permission::all()
        .filter(|permission| role_has(role, *permission))
        .collect()
}

/// The permissions an anonymous client has.
#[must_use]
pub fn anonymous_permissions() -> BTreeSet<Permission> {
    Permission::all()
        .filter(|permission| grant(*permission).anonymous)
        .collect()
}

/// Everything a subject may do: for a token the scopes intersected with the owner's role, for
/// a session the role, for an anonymous client the anonymous permissions, for a service
/// account's session nothing.
#[must_use]
pub fn effective(subject: &Subject<'_>) -> BTreeSet<Permission> {
    Permission::all()
        .filter(|permission| permit(subject, *permission).is_allowed())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(text: &str) -> Permission {
        Permission::parse(text).unwrap()
    }

    fn account(kind: UserKind, role: Role) -> Account<'static> {
        Account {
            login: "someone",
            kind,
            role,
        }
    }

    fn person(role: Role) -> Account<'static> {
        account(UserKind::Person, role)
    }

    /// Who has what, written out per permission (the matrix of SPEC 6 as literal data):
    /// anonymous, then the lowest role.
    const MATRIX: [(&str, bool, Role); 20] = [
        ("sites:read", false, Role::User),
        ("sites:write", true, Role::User),
        ("account:read", false, Role::User),
        ("account:write", false, Role::User),
        ("tokens:read", false, Role::User),
        ("tokens:write", false, Role::User),
        ("admin:zones:read", false, Role::Admin),
        ("admin:zones:write", false, Role::Admin),
        ("admin:users:read", false, Role::Admin),
        ("admin:users:write", false, Role::Admin),
        ("admin:settings:read", false, Role::Admin),
        ("admin:settings:write", false, Role::Admin),
        ("admin:blocklist:read", false, Role::Moderator),
        ("admin:blocklist:write", false, Role::Moderator),
        ("admin:tokens:read", false, Role::Admin),
        ("admin:tokens:write", false, Role::Admin),
        ("admin:audit:read", false, Role::Admin),
        ("admin:audit:write", false, Role::Admin),
        ("moderation:read", false, Role::Moderator),
        ("moderation:write", false, Role::Moderator),
    ];

    #[test]
    fn the_matrix_is_the_one_of_the_spec() {
        let listed: BTreeSet<Permission> = MATRIX.iter().map(|(name, _, _)| p(name)).collect();
        assert_eq!(listed, Permission::all().collect());
        for (name, anonymous, role) in MATRIX {
            assert_eq!(grant(p(name)), Grant { anonymous, role }, "{name}");
        }
    }

    #[test]
    fn role_by_role_permissions() {
        let names = |set: BTreeSet<Permission>| -> Vec<String> {
            set.iter().map(ToString::to_string).collect()
        };
        assert_eq!(
            names(anonymous_permissions()),
            ["sites:write"],
            "anonymous clients have exactly one permission"
        );
        assert_eq!(
            names(role_permissions(Role::User)),
            [
                "sites:read",
                "sites:write",
                "account:read",
                "account:write",
                "tokens:read",
                "tokens:write"
            ]
        );
        assert_eq!(
            names(role_permissions(Role::Moderator)),
            [
                "sites:read",
                "sites:write",
                "account:read",
                "account:write",
                "tokens:read",
                "tokens:write",
                "admin:blocklist:read",
                "admin:blocklist:write",
                "moderation:read",
                "moderation:write"
            ]
        );
        assert_eq!(role_permissions(Role::Admin).len(), 20);
    }

    #[test]
    fn requirement_labels() {
        assert_eq!(Requirement::Public.label(), "public");
        assert_eq!(Requirement::Session.label(), "session");
        assert_eq!(Requirement::EditLink.label(), "edit link");
        assert_eq!(Requirement::SiteKey.label(), "site key");
        assert_eq!(
            Requirement::Permit(p("admin:zones:write")).label(),
            "admin:zones:write"
        );
        assert_eq!(
            Requirement::Account(p("sites:write")).label(),
            "sites:write (account)"
        );
        assert_eq!(
            Requirement::StepUp(p("account:write")).label(),
            "account:write (step-up)"
        );
        assert_eq!(
            Requirement::Issue(p("tokens:write")).label(),
            "tokens:write (step-up for a session)"
        );
    }

    /// ADR 0077 and 0080: without the factor an account needs, a route is closed unless it says otherwise, and one that is open for
    /// the set-up closes when the time for that is over.
    #[test]
    fn an_account_without_the_factor_it_needs_only_sets_one_up() {
        let admin = person(Role::Admin);
        let all = Scopes::of(Permission::all());
        let sessions = [Subject::Session(admin), Subject::FreshSession(admin)];
        let token = Subject::Token {
            owner: admin,
            scopes: &all,
        };
        let missing = Decision::Deny(Denial::SecondFactorMissing);
        let overdue = Decision::Deny(Denial::SecondFactorOverdue);
        let write = p("admin:settings:write");
        for requirement in [
            Requirement::Session,
            Requirement::Permit(write),
            Requirement::Account(write),
            Requirement::StepUp(write),
            Requirement::Issue(write),
        ] {
            let closed = Access::from(requirement);
            let (set_up, log_out) = (requirement.while_setting_up(), requirement.while_locked());
            for subject in &sessions {
                let usual = decide(subject, requirement);
                for (access, setting_up, locked) in [
                    (closed, missing, overdue),
                    (set_up, usual, overdue),
                    (log_out, usual, usual),
                ] {
                    assert_eq!(admit(subject, access, Hold::None), usual);
                    assert_eq!(admit(subject, access, Hold::SettingUp), setting_up);
                    assert_eq!(admit(subject, access, Hold::Locked), locked);
                }
            }
            // A token sets nothing up, so nothing is open to it, and it does not learn which of the two it is.
            let usual = decide(&token, requirement);
            let refused = if usual.is_allowed() { missing } else { usual };
            for access in [closed, set_up, log_out] {
                assert_eq!(admit(&token, access, Hold::None), usual);
                for hold in [Hold::SettingUp, Hold::Locked] {
                    assert_eq!(admit(&token, access, hold), refused);
                }
                // For want of a login through the provider it is told what to do (ADR 0081), and so would a session be.
                let waits = Decision::Deny(Denial::ProviderLoginRequired);
                assert_eq!(
                    admit(&token, access, Hold::AwaitsProvider),
                    if usual.is_allowed() { waits } else { usual }
                );
                assert_eq!(admit(&sessions[1], access, Hold::AwaitsProvider), waits);
            }
        }
        for subject in sessions.iter().chain([&token]) {
            for hold in Hold::ALL {
                let public = Requirement::Public.into();
                assert_eq!(admit(subject, public, hold), Decision::Allow);
            }
        }
    }

    /// Setting one up would not help here, so the answer does not send anybody to do it.
    #[test]
    fn a_refusal_that_a_second_factor_does_not_change_stays() {
        let user = Subject::Session(person(Role::User));
        let requirement = Requirement::StepUp(p("admin:users:write"));
        let scopes = Scopes::none();
        let token = Subject::Token {
            owner: person(Role::Admin),
            scopes: &scopes,
        };
        for hold in Hold::ALL {
            assert_eq!(
                admit(&user, requirement.into(), hold),
                Decision::Deny(Denial::InsufficientRole)
            );
            assert_eq!(
                admit(&token, Requirement::Permit(p("sites:read")).into(), hold),
                Decision::Deny(Denial::MissingScope)
            );
        }
    }

    #[test]
    fn a_requirement_alone_is_closed_while_setting_up() {
        let access = Access::from(Requirement::Session);
        assert_eq!(access.requirement, Requirement::Session);
        assert_eq!(access.open_to, Hold::None);
        for (open, to) in [
            (Requirement::Session.while_setting_up(), Hold::SettingUp),
            (Requirement::Session.while_locked(), Hold::Locked),
        ] {
            assert_eq!(open.requirement, Requirement::Session);
            assert_eq!(open.open_to, to);
        }
        assert_eq!(
            Hold::ALL.map(Hold::lacks_factor),
            [false, true, true, false],
            "which holds are for want of a factor"
        );
        assert_eq!(Hold::default(), Hold::None);
    }

    #[test]
    fn an_issue_route_wants_a_fresh_session_or_a_token_with_the_scope() {
        let all = Scopes::of(Permission::all());
        let nothing = Scopes::none();
        for (name, _anonymous, lowest) in MATRIX {
            let needed = Requirement::Issue(p(name));
            // Not even where the permission is anonymous: issuing needs an account.
            assert_eq!(
                decide(&Subject::Anonymous, needed),
                Decision::Deny(Denial::Unauthenticated),
                "{name}"
            );
            for role in Role::ALL {
                let allowed = role >= lowest;
                assert_eq!(
                    decide(&Subject::Session(person(role)), needed),
                    if allowed {
                        Decision::Deny(Denial::StepUpRequired)
                    } else {
                        Decision::Deny(Denial::InsufficientRole)
                    },
                    "{role:?} {name}"
                );
                assert_eq!(
                    decide(&Subject::FreshSession(person(role)), needed),
                    if allowed {
                        Decision::Allow
                    } else {
                        Decision::Deny(Denial::InsufficientRole)
                    },
                    "{role:?} {name}"
                );
                // A token needs no step-up, but the scope and its owner's role.
                for kind in UserKind::ALL {
                    assert_eq!(
                        decide(
                            &Subject::Token {
                                owner: account(kind, role),
                                scopes: &all
                            },
                            needed
                        ),
                        if allowed {
                            Decision::Allow
                        } else {
                            Decision::Deny(Denial::InsufficientRole)
                        },
                        "{kind:?} {role:?} {name}"
                    );
                    assert_eq!(
                        decide(
                            &Subject::Token {
                                owner: account(kind, role),
                                scopes: &nothing
                            },
                            needed
                        ),
                        Decision::Deny(Denial::MissingScope),
                        "{kind:?} {role:?} {name}"
                    );
                }
                for session in [
                    Subject::Session(account(UserKind::Service, role)),
                    Subject::FreshSession(account(UserKind::Service, role)),
                ] {
                    assert_eq!(
                        decide(&session, needed),
                        Decision::Deny(Denial::ServiceSession)
                    );
                }
            }
        }
    }

    #[test]
    fn public_is_for_everyone() {
        let all_scopes = Scopes::of(Permission::all());
        let nothing = Scopes::none();
        let subjects = [
            Subject::Anonymous,
            Subject::EditLink,
            Subject::SiteKey,
            Subject::Session(person(Role::User)),
            Subject::Session(account(UserKind::Service, Role::Admin)),
            Subject::FreshSession(person(Role::User)),
            Subject::Token {
                owner: person(Role::User),
                scopes: &nothing,
            },
            Subject::Token {
                owner: account(UserKind::Service, Role::Admin),
                scopes: &all_scopes,
            },
        ];
        for subject in subjects {
            assert_eq!(decide(&subject, Requirement::Public), Decision::Allow);
        }
    }

    /// ADR 0069 and 0083: each of the two opens its own routes and nothing else, and nobody else opens them.
    #[test]
    fn a_link_and_a_key_open_their_own_routes_only() {
        let refused = Decision::Deny(Denial::Unauthenticated);
        let all = Scopes::of(Permission::all());
        for (holder, own, other) in [
            (
                Subject::EditLink,
                Requirement::EditLink,
                Requirement::SiteKey,
            ),
            (
                Subject::SiteKey,
                Requirement::SiteKey,
                Requirement::EditLink,
            ),
        ] {
            assert_eq!(decide(&holder, own), Decision::Allow);
            assert_eq!(decide(&holder, other), refused);
            assert_eq!(decide(&holder, Requirement::Session), refused);
            assert_eq!(effective(&holder), BTreeSet::new());
            assert_eq!(holder.account(), None);
            for permission in Permission::all() {
                for needed in [
                    // Also where everybody has the permission.
                    Requirement::Permit(permission),
                    Requirement::Account(permission),
                    Requirement::StepUp(permission),
                    Requirement::Issue(permission),
                ] {
                    assert_eq!(decide(&holder, needed), refused, "{}", needed.label());
                }
            }
            for subject in [
                Subject::Anonymous,
                Subject::Session(person(Role::Admin)),
                Subject::FreshSession(person(Role::Admin)),
                Subject::Token {
                    owner: person(Role::Admin),
                    scopes: &all,
                },
            ] {
                assert_eq!(decide(&subject, own), refused);
            }
        }
    }

    #[test]
    fn a_session_route_wants_a_person_with_a_session() {
        let scopes = Scopes::of(Permission::all());
        assert_eq!(
            decide(&Subject::Anonymous, Requirement::Session),
            Decision::Deny(Denial::Unauthenticated)
        );
        for role in Role::ALL {
            for session in [
                Subject::Session(person(role)),
                Subject::FreshSession(person(role)),
            ] {
                assert_eq!(decide(&session, Requirement::Session), Decision::Allow);
            }
            for session in [
                Subject::Session(account(UserKind::Service, role)),
                Subject::FreshSession(account(UserKind::Service, role)),
            ] {
                assert_eq!(
                    decide(&session, Requirement::Session),
                    Decision::Deny(Denial::ServiceSession)
                );
            }
            assert_eq!(
                decide(
                    &Subject::Token {
                        owner: person(role),
                        scopes: &scopes
                    },
                    Requirement::Session
                ),
                Decision::Deny(Denial::SessionRequired)
            );
        }
    }

    #[test]
    fn a_fresh_session_has_the_permissions_of_its_role_too() {
        for role in Role::ALL {
            for (name, _, lowest) in MATRIX {
                let decision = decide(
                    &Subject::FreshSession(person(role)),
                    Requirement::Permit(p(name)),
                );
                if role >= lowest {
                    assert_eq!(decision, Decision::Allow, "{role:?} {name}");
                } else {
                    assert_eq!(decision, Decision::Deny(Denial::InsufficientRole));
                }
            }
            assert_eq!(
                effective(&Subject::FreshSession(person(role))),
                role_permissions(role)
            );
            let service = Subject::FreshSession(account(UserKind::Service, role));
            assert_eq!(
                decide(&service, Requirement::Permit(p("sites:read"))),
                Decision::Deny(Denial::ServiceSession)
            );
        }
    }

    /// The sites of an account: what the matrix grants to everyone still needs an account on such a route.
    #[test]
    fn an_account_route_never_lets_anonymous_clients_in() {
        for (name, _, _) in MATRIX {
            let (account, permit) = (Requirement::Account(p(name)), Requirement::Permit(p(name)));
            assert_eq!(
                decide(&Subject::Anonymous, account),
                Decision::Deny(Denial::Unauthenticated),
                "{name}"
            );
            let scopes = Scopes::of([p("sites:write")]);
            for role in Role::ALL {
                for subject in [
                    Subject::Session(person(role)),
                    Subject::FreshSession(person(role)),
                    Subject::Token {
                        owner: person(role),
                        scopes: &scopes,
                    },
                ] {
                    assert_eq!(
                        decide(&subject, account),
                        decide(&subject, permit),
                        "{name}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_step_up_route_needs_the_permission_and_a_fresh_session() {
        let scopes = Scopes::of(Permission::all());
        for (name, _, lowest) in MATRIX {
            let needed = Requirement::StepUp(p(name));
            // Anonymous clients are never let in, not even where the permission is theirs.
            assert_eq!(
                decide(&Subject::Anonymous, needed),
                Decision::Deny(Denial::Unauthenticated),
                "{name}"
            );
            for role in Role::ALL {
                let allowed = role >= lowest;
                // Without a step-up: refused, with the reason that can be fixed by a step-up
                // only when the role is not the problem.
                assert_eq!(
                    decide(&Subject::Session(person(role)), needed),
                    if allowed {
                        Decision::Deny(Denial::StepUpRequired)
                    } else {
                        Decision::Deny(Denial::InsufficientRole)
                    },
                    "{role:?} {name}"
                );
                assert_eq!(
                    decide(&Subject::FreshSession(person(role)), needed),
                    if allowed {
                        Decision::Allow
                    } else {
                        Decision::Deny(Denial::InsufficientRole)
                    },
                    "{role:?} {name}"
                );
                // A token has no session to step up, whatever its scopes and its owner.
                assert_eq!(
                    decide(
                        &Subject::Token {
                            owner: person(role),
                            scopes: &scopes
                        },
                        needed
                    ),
                    Decision::Deny(Denial::SessionRequired),
                    "{role:?} {name}"
                );
                for session in [
                    Subject::Session(account(UserKind::Service, role)),
                    Subject::FreshSession(account(UserKind::Service, role)),
                ] {
                    assert_eq!(
                        decide(&session, needed),
                        Decision::Deny(Denial::ServiceSession)
                    );
                }
            }
        }
    }

    #[test]
    fn anonymous_clients_have_only_the_anonymous_permissions() {
        for permission in Permission::all() {
            let decision = decide(&Subject::Anonymous, Requirement::Permit(permission));
            if permission == p("sites:write") {
                assert_eq!(decision, Decision::Allow);
            } else {
                assert_eq!(
                    decision,
                    Decision::Deny(Denial::Unauthenticated),
                    "{permission}"
                );
            }
        }
    }

    #[test]
    fn a_session_has_the_permissions_of_its_role() {
        for role in Role::ALL {
            for (name, _, lowest) in MATRIX {
                let decision = decide(
                    &Subject::Session(person(role)),
                    Requirement::Permit(p(name)),
                );
                if role >= lowest {
                    assert_eq!(decision, Decision::Allow, "{role:?} {name}");
                } else {
                    assert_eq!(
                        decision,
                        Decision::Deny(Denial::InsufficientRole),
                        "{role:?} {name}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_service_account_has_no_session() {
        for role in Role::ALL {
            let subject = Subject::Session(account(UserKind::Service, role));
            for permission in Permission::all() {
                assert_eq!(
                    decide(&subject, Requirement::Permit(permission)),
                    Decision::Deny(Denial::ServiceSession)
                );
            }
            assert!(effective(&subject).is_empty());
        }
    }

    #[test]
    fn a_token_needs_the_scope_and_the_role() {
        // The scope is missing: refused whatever the role.
        let read_only = Scopes::parse(["admin:settings:read"]).unwrap();
        let admin_token = Subject::Token {
            owner: person(Role::Admin),
            scopes: &read_only,
        };
        assert_eq!(
            decide(&admin_token, Requirement::Permit(p("admin:settings:read"))),
            Decision::Allow
        );
        assert_eq!(
            decide(&admin_token, Requirement::Permit(p("admin:settings:write"))),
            Decision::Deny(Denial::MissingScope)
        );
        assert_eq!(
            decide(&admin_token, Requirement::Permit(p("admin:zones:read"))),
            Decision::Deny(Denial::MissingScope)
        );
        // The scope is there, the owner is not an admin (any more): refused.
        for role in [Role::User, Role::Moderator] {
            let token = Subject::Token {
                owner: person(role),
                scopes: &read_only,
            };
            assert_eq!(
                decide(&token, Requirement::Permit(p("admin:settings:read"))),
                Decision::Deny(Denial::InsufficientRole)
            );
            assert!(!effective(&token).contains(&p("admin:settings:read")));
        }
        // Without any scope a token of an admin does nothing.
        let nothing = Scopes::none();
        let empty = Subject::Token {
            owner: person(Role::Admin),
            scopes: &nothing,
        };
        assert!(effective(&empty).is_empty());
        // A write scope grants the read of its area.
        let write = Scopes::parse(["admin:zones:write"]).unwrap();
        let token = Subject::Token {
            owner: person(Role::Admin),
            scopes: &write,
        };
        assert_eq!(
            effective(&token),
            [p("admin:zones:read"), p("admin:zones:write")]
                .into_iter()
                .collect()
        );
        // A service account's token works within its role like a person's.
        let service = Subject::Token {
            owner: account(UserKind::Service, Role::Admin),
            scopes: &write,
        };
        assert_eq!(effective(&service), effective(&token));
    }

    #[test]
    fn the_scope_check_comes_before_the_role_check() {
        let scopes = Scopes::parse(["sites:read"]).unwrap();
        let token = Subject::Token {
            owner: person(Role::User),
            scopes: &scopes,
        };
        // Neither scope nor role: the missing scope is what is reported.
        assert_eq!(
            decide(&token, Requirement::Permit(p("admin:zones:write"))),
            Decision::Deny(Denial::MissingScope)
        );
    }

    #[test]
    fn effective_permissions_of_each_kind_of_subject() {
        assert_eq!(effective(&Subject::Anonymous), anonymous_permissions());
        for role in Role::ALL {
            assert_eq!(
                effective(&Subject::Session(person(role))),
                role_permissions(role)
            );
        }
    }

    #[test]
    fn denials_have_codes_and_a_status_class() {
        let all = [
            (Denial::Unauthenticated, "unauthenticated", true),
            (Denial::InsufficientRole, "insufficient_role", false),
            (Denial::MissingScope, "missing_scope", false),
            (Denial::ServiceSession, "service_session", false),
            (Denial::SessionRequired, "session_required", false),
            (Denial::StepUpRequired, "step_up_required", false),
            (Denial::SecondFactorMissing, "second_factor_missing", false),
            (Denial::SecondFactorOverdue, "second_factor_overdue", false),
            (
                Denial::ProviderLoginRequired,
                "provider_login_required",
                false,
            ),
        ];
        for (denial, code, unauthenticated) in all {
            assert_eq!(denial.code(), code);
            assert_eq!(denial.is_unauthenticated(), unauthenticated, "{code}");
        }
        assert!(Decision::Allow.is_allowed());
        assert!(!Decision::Deny(Denial::MissingScope).is_allowed());
    }

    #[test]
    fn the_account_behind_a_subject() {
        let scopes = Scopes::none();
        assert_eq!(Subject::Anonymous.account(), None);
        assert_eq!(
            Subject::Session(person(Role::User)).account(),
            Some(&person(Role::User))
        );
        assert_eq!(
            Subject::FreshSession(person(Role::Moderator)).account(),
            Some(&person(Role::Moderator))
        );
        assert_eq!(
            Subject::Token {
                owner: person(Role::Admin),
                scopes: &scopes
            }
            .account(),
            Some(&person(Role::Admin))
        );
    }
}
