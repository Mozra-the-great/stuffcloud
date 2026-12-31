//! `stuffcloud-app settings ...`: the settings groups, as the operator (A-09, ADR 0038). The same
//! documents, rules and audit rows as the API ([`crate::settings`]). A document comes on stdin, never
//! as an argument: that of `smtp` or `oidc` may hold a secret.

use std::io::Read;

use serde::Serialize;
use stuffcloud_core::anonymous_sites::AnonymousSites;
use stuffcloud_core::archive_settings::ArchiveSettings;
use stuffcloud_core::blocklist_limits::BlocklistLimits;
use stuffcloud_core::body::Writable;
use stuffcloud_core::legal::Legal;
use stuffcloud_core::lifetime::Lifetimes;
use stuffcloud_core::list_query::Parameter;
use stuffcloud_core::oidc::Oidc;
use stuffcloud_core::provider_only::ProviderOnly;
use stuffcloud_core::required_factor::RequiredFactor;
use stuffcloud_core::settings::{Appearance, Quotas, ReservedNames, Signup, TokenLimits};
use stuffcloud_core::smtp::Smtp;
use stuffcloud_core::text_settings::TextSettings;
use stuffcloud_core::tool_switches::ToolSwitches;
use stuffcloud_db::{DbError, Document, Preconditions};
use utoipa::ToSchema;
use zeroize::Zeroizing;

use crate::cli::{CommandError, Opener, json, operator_context, problem_text};
use crate::cli_user::arguments;
use crate::config::DEFAULT_MAX_BODY_BYTES;
use crate::problem::{Problem, ProblemKind};
use crate::resource::{deleted, draft, envelope, not_found, written};
use crate::secrets::Vault;
use crate::settings::KIND;

/// What a command works with.
struct Host<'a> {
    open: &'a Opener<'a>,
    vault: &'a Vault,
    group: &'static str,
}

/// `put`: the document, `--managed` and `--dry-run`.
type Put = fn(&Host<'_>, &[u8], Option<bool>, bool) -> Result<String, CommandError>;

/// The commands of one settings group.
struct Group {
    name: &'static str,
    get: fn(&Host<'_>) -> Result<String, CommandError>,
    put: Put,
    delete: fn(&Host<'_>, bool) -> Result<String, CommandError>,
}

impl Group {
    const fn new<T: Writable + Serialize + ToSchema>(name: &'static str) -> Self {
        Self {
            name,
            get: get::<T>,
            put: put::<T>,
            delete: delete::<T>,
        }
    }
}

/// Every settings group (a test compares them with the `OpenAPI` document).
const GROUPS: [Group; 16] = [
    Group::new::<AnonymousSites>(AnonymousSites::GROUP),
    Group::new::<Appearance>(Appearance::GROUP),
    Group::new::<ArchiveSettings>(ArchiveSettings::GROUP),
    Group::new::<BlocklistLimits>(BlocklistLimits::GROUP),
    Group::new::<Legal>(Legal::GROUP),
    Group::new::<Lifetimes>(Lifetimes::GROUP),
    Group::new::<Oidc>(Oidc::GROUP),
    Group::new::<ProviderOnly>(ProviderOnly::GROUP),
    Group::new::<Quotas>(Quotas::GROUP),
    Group::new::<ReservedNames>(ReservedNames::GROUP),
    Group::new::<RequiredFactor>(RequiredFactor::GROUP),
    Group::new::<Signup>(Signup::GROUP),
    Group::new::<Smtp>(Smtp::GROUP),
    Group::new::<TextSettings>(TextSettings::GROUP),
    Group::new::<TokenLimits>(TokenLimits::GROUP),
    Group::new::<ToolSwitches>(ToolSwitches::GROUP),
];

fn failed(problem: &Problem) -> CommandError {
    CommandError::Failed(problem_text(problem))
}

fn database(error: &DbError) -> CommandError {
    failed(&Problem::database(error))
}

fn get<T: Writable + Serialize + ToSchema>(host: &Host<'_>) -> Result<String, CommandError> {
    let (stored, secrets) = (host.open.read)()?
        .get_with_secrets(KIND, host.group)
        .map_err(|error| database(&error))?
        .ok_or_else(|| failed(&not_found(KIND, host.group)))?;
    json(
        &envelope::<T>(host.vault, (KIND, host.group), &stored, &secrets).map_err(|problem| {
            if problem.kind() == ProblemKind::UnreadableDocument && T::SECRETS.is_empty() {
                // The operator sees what has to be entered again. Not for a group with a secret: nobody
                // knows what a document that was changed outside the app holds.
                let text = stored.body.replace(char::is_control, "\u{fffd}");
                CommandError::Failed(format!("{}\n  stored: {text}", problem_text(&problem)))
            } else {
                failed(&problem)
            }
        })?,
    )
}

fn put<T: Writable + Serialize + ToSchema>(
    host: &Host<'_>,
    document: &[u8],
    managed: Option<bool>,
    dry_run: bool,
) -> Result<String, CommandError> {
    let draft =
        draft::<T>(host.vault, KIND, host.group, document).map_err(|problem| failed(&problem))?;
    let outcome = (host.open.write)()?
        .put_document(
            KIND,
            host.group,
            &Document {
                body: &draft.canonical,
                secrets: &draft.secrets,
                managed,
            },
            &Preconditions::default(),
            &operator_context(dry_run),
        )
        .map_err(|error| database(&error))?;
    let (result, _stored) =
        written::<T>(host.vault, outcome, KIND, host.group, &draft.after, dry_run)
            .map_err(|problem| failed(&problem))?;
    json(&result)
}

fn delete<T: Writable + Serialize + ToSchema>(
    host: &Host<'_>,
    dry_run: bool,
) -> Result<String, CommandError> {
    let outcome = (host.open.write)()?
        .delete(
            KIND,
            host.group,
            &Preconditions::default(),
            &operator_context(dry_run),
        )
        .map_err(|error| database(&error))?;
    json(&deleted::<T>(outcome, KIND, host.group, dry_run).map_err(|problem| failed(&problem))?)
}

/// The option of `put` besides `--dry-run`, like the parameter of the API.
pub(crate) const PARAMETERS: [Parameter; 1] = [Parameter::new("managed", "true or false")];

/// The value of `--managed`.
pub(crate) fn mark(filters: &[(&str, &str)]) -> Result<Option<bool>, CommandError> {
    match filters {
        [] => Ok(None),
        [(_managed, "true")] => Ok(Some(true)),
        [(_managed, "false")] => Ok(Some(false)),
        _ => Err(CommandError::Usage),
    }
}

/// Reads the document, at most as much as the API takes by default.
pub(crate) fn document(input: &mut dyn Read) -> Result<Zeroizing<Vec<u8>>, CommandError> {
    let mut bytes = Zeroizing::new(Vec::new());
    let limit = u64::try_from(DEFAULT_MAX_BODY_BYTES).unwrap_or(u64::MAX);
    let _read = input
        .take(limit.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|error| format!("cannot read the document from stdin: {error}"))?;
    if bytes.len() > DEFAULT_MAX_BODY_BYTES {
        return Err(format!("the document is larger than {DEFAULT_MAX_BODY_BYTES} bytes").into());
    }
    Ok(bytes)
}

/// Runs a `settings` command; the answer is the document of the API as JSON.
pub(crate) fn work(
    open: &Opener<'_>,
    vault: &Vault,
    args: &[String],
    input: &mut dyn Read,
) -> Result<String, CommandError> {
    let args = arguments(args, &PARAMETERS).ok_or(CommandError::Usage)?;
    let [verb, name] = *args.words.as_slice() else {
        return Err(CommandError::Usage);
    };
    let group = || {
        GROUPS
            .iter()
            .find(|group| group.name == name)
            .ok_or_else(|| {
                let known = GROUPS.map(|group| group.name).join(", ");
                CommandError::Failed(format!("{name:?} is not a settings group ({known})"))
            })
    };
    let host = |group: &Group| Host {
        open,
        vault,
        group: group.name,
    };
    let managed = mark(&args.filters)?;
    match (verb, args.dry_run) {
        ("delete" | "get", _) if managed.is_some() => Err(CommandError::Usage),
        ("get", false) => {
            let group = group()?;
            (group.get)(&host(group))
        }
        ("put", dry_run) => {
            let group = group()?;
            (group.put)(&host(group), &document(input)?, managed, dry_run)
        }
        ("delete", dry_run) => {
            let group = group()?;
            (group.delete)(&host(group), dry_run)
        }
        _ => Err(CommandError::Usage),
    }
}

#[cfg(test)]
#[path = "cli_settings_tests.rs"]
mod tests;
