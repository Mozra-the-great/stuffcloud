//! A text becomes a site with files (#534, ADR 0071): `POST /api/v1/sites/{domain}/{name}/text/to-files`. The other way is a `PUT` of the text with
//! `?replace_files=true` ([`crate::site_texts`]).
//!
//! - **The raw files become the files of the site**, under the names that they have in the text. The page of the text, its title, the languages and the edit
//!   link go. The name, who may see the site, its password and its end stay.
//! - **A file can get another type with that.** In a text everything is plain text, and whoever has the edit link can put a page or a script there that does
//!   nothing. In a site with files it does. So the answer says which files these are, and without `accept_types` nothing happens. The yes is
//!   about one text: `If-Match` has to name it.
//! - **One request is the whole version**, by the same steps as a text: until the last of them the text stays as it is and is served.
//! - Names of files are in the answers to their owner, and in no log line and no metric.

use std::sync::Arc;

use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::Request;
use axum::http::request::Parts;
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use stuffcloud_core::content_type::{ContentRule, Delivery, PLAIN_TEXT};
use stuffcloud_core::etag::Condition;
use stuffcloud_core::field::{FieldError, FieldErrorCode, JsonPointer};
use stuffcloud_core::hosting::SiteClass;
use stuffcloud_core::path::SafeRelPath;
use stuffcloud_core::settings::BYTES_PER_ENTRY;
use stuffcloud_core::site_request::ToFilesRequest;
use stuffcloud_core::site_state::Refusal;
use stuffcloud_db::{Preconditions, Site, SiteUsage, TextStart, ToFiles, WriteContext};
use stuffcloud_storage::{DraftId, Limits, StorageBackend, StorageError};
use utoipa::ToSchema;

use crate::accounts::parse_body;
use crate::hosting::{site_limits, storage_problem};
use crate::problem::{Problem, ProblemBody, ProblemKind};
use crate::resource::preconditions;
use crate::site_files::to_the_end;
use crate::site_texts::{
    TextSpec, abandon, alone, exceeded, length, needs, new_draft, read_text, restless, saved,
};
use crate::site_work::carry_out;
use crate::sites::{Host, SiteKeyPath, SiteWritten, View, failed, find, stepped, written};
use crate::state::AppState;
use crate::text_shares::Room;
use crate::token_api::{run, write, write_context, written_response};

/// Makes a text a site with files; below `/api/v1`.
pub const TO_FILES_PATH: &str = "/sites/{domain}/{name}/text/to-files";

/// The file that a visitor gets who asks for the address alone.
const START_PAGE: &str = "index.html";

/// How often a text is read again that somebody replaced meanwhile.
const READS: u32 = 3;

/// A file of a text as a file of the site.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct ConvertedFile {
    /// Where it is, below the address of the site.
    #[schema(example = "notes.md")]
    pub path: String,
    /// The `Content-Type` that it is served with then.
    #[schema(example = "text/plain; charset=utf-8")]
    pub content_type: String,
    /// Whether browsers save it instead of showing it.
    pub download: bool,
    /// Whether that is something else than now: in a text every file is shown as plain text. A page or a script runs then.
    pub changes_type: bool,
}

/// The answer when a text becomes a site with files.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct TextToFiles {
    /// The site after it. `diff` has the text that goes, and with it `edit_link_since` when there was an edit link, which ends.
    #[serde(flatten)]
    pub site: SiteWritten,
    /// The files that the site has then, in the order of the text. Its page is not among them.
    pub files: Vec<ConvertedFile>,
    /// Whether one of them is `index.html`. Without it the address of the site alone shows nothing (`404`).
    pub start_page: bool,
    /// The `ETag` of the text that this was about. When a file changes its type, a request that is no dry run sends it as `If-Match`.
    pub text_etag: String,
}

/// What becomes of the file `path` on a site of an account; `None`: no site can have it.
fn converted(path: &SafeRelPath) -> Option<ConvertedFile> {
    let rule = ContentRule::of(path);
    let (content_type, download) = match rule.delivery(SiteClass::Account) {
        Delivery::Inline => (rule.content_type, false),
        Delivery::Text => (PLAIN_TEXT, false),
        Delivery::Download => (rule.content_type, true),
        Delivery::Refuse => return None,
    };
    Some(ConvertedFile {
        path: path.as_str().to_owned(),
        content_type: content_type.to_owned(),
        download,
        changes_type: download || content_type != PLAIN_TEXT,
    })
}

/// The names of files for a sentence.
fn list<'a>(names: impl Iterator<Item = &'a str>) -> String {
    names.collect::<Vec<_>>().join(", ")
}

/// The files that a text becomes.
fn become_files(text: &TextSpec) -> Result<Vec<ConvertedFile>, Problem> {
    let mut files = Vec::with_capacity(text.files.len());
    let mut refused = Vec::new();
    for file in &text.files {
        match SafeRelPath::parse(&file.name)
            .ok()
            .as_ref()
            .and_then(converted)
        {
            Some(file) => files.push(file),
            None => refused.push(file.name.as_str()),
        }
    }
    if refused.is_empty() {
        return Ok(files);
    }
    Err(Problem::with_detail(
        ProblemKind::Conflict,
        format!(
            "no site can have a file of this type (docs/security/hosting.md, section 7), so the text needs other names for: {}",
            list(refused.into_iter())
        ),
    ))
}

/// Whether the caller has said yes to the new types of `files`, and to those of this very text.
fn agreed(
    files: &[ConvertedFile],
    accept_types: bool,
    wanted: &Preconditions,
) -> Result<(), Problem> {
    let mut changed = files
        .iter()
        .filter(|file| file.changes_type)
        .map(|file| file.path.as_str())
        .peekable();
    if changed.peek().is_none() {
        return Ok(());
    }
    if !accept_types {
        return Err(Problem::validation(vec![FieldError::new(
            JsonPointer::root().key("accept_types"),
            FieldErrorCode::InvalidValue,
            format!(
                "these files are plain text now and get another type, so pages and scripts among them run then; it needs true: {}",
                list(changed)
            ),
        )]));
    }
    if !matches!(wanted.if_match, Some(Condition::Tags(_))) {
        return Err(Problem::with_detail(
            ProblemKind::PreconditionRequired,
            "send the etag of the text whose files you have looked at as If-Match, so that nobody puts another page or script there meanwhile",
        ));
    }
    Ok(())
}

fn usage_of(text: &TextSpec) -> SiteUsage {
    SiteUsage {
        bytes: text.files.iter().fold(0, |sum: u64, file| {
            sum.saturating_add(length(file.content.len()))
        }),
        files: length(text.files.len()),
        folders: 0,
    }
}

fn no_room(most: u64, used: u64, needed: u64) -> Problem {
    Problem::with_detail(
        ProblemKind::LimitReached,
        format!(
            "all sites of this account can take {most} bytes together, with the versions that are not published yet. They take {used}, and the files of this text need {needed}, {BYTES_PER_ENTRY} bytes for each file among them. The text counts until its files are online. To make room, drop a version that is not published, or delete a site"
        ),
    )
}

/// Somebody who wants to make a text a site with files.
struct Wanted {
    parts: Parts,
    host: Host,
    key: SiteKeyPath,
    preconditions: Preconditions,
    accept_types: bool,
    ctx: WriteContext,
}

/// The site and its text, as they belong together. The memory for the text is bounded by the places for renderings, one of which the caller gets with it.
async fn whole_text(
    state: &AppState,
    files: &dyn StorageBackend,
    wanted: &Wanted,
) -> Result<(Site, TextSpec, tokio::sync::OwnedSemaphorePermit), Problem> {
    for _read in 0..READS {
        let (key, host) = (wanted.key.clone(), wanted.host.clone());
        let (site, room) = run(state, move |db| {
            let site = find(db, &key, host.whose())?;
            let room = Room::read(db, &site).map_err(failed)?;
            Ok((site, room))
        })
        .await?;
        let record = saved(&site)?;
        if record.once.is_some() {
            return Err(Problem::with_detail(
                ProblemKind::Conflict,
                Refusal::ReadOnce.to_string(),
            ));
        }
        let place = state.hosting().begin_rendering(room, needs(record)).await?;
        if let Some(text) = read_text(files, &site, &record.record).await? {
            return Ok((site, text, place));
        }
    }
    Err(restless())
}

/// Makes the draft and puts the files into it.
async fn fill(
    files: &dyn StorageBackend,
    draft: &DraftId,
    text: &TextSpec,
    limits: Limits,
) -> Result<(), StorageError> {
    files.create(draft).await?;
    for file in &text.files {
        // Every name was read before ([`become_files`]).
        if let Ok(path) = SafeRelPath::parse(&file.name) {
            let mut content = file.content.as_bytes();
            let _stored = files.put(draft, &path, limits, &mut content).await?;
        }
    }
    Ok(())
}

/// Stores the files of `text` as the version `draft` of the site and publishes it. The site after it.
async fn publish(
    state: &AppState,
    files: &dyn StorageBackend,
    wanted: &Wanted,
    (site, draft): (i64, &DraftId),
    (text, usage): (&TextSpec, SiteUsage),
    limits: Limits,
) -> Result<Site, Problem> {
    let hosting = state.hosting();
    let unknown = || wanted.key.unknown();
    let _room = hosting.begin_room(usage).await?;
    // Counted and never refused, as with a text.
    hosting.count_entries(wanted.host.user_id(), state.steady_millis(), usage.files);
    fill(files, draft, text, limits).await.map_err(|error| {
        hosting.note_failure("making a text a site with files", &error);
        storage_problem(&error, &limits)
    })?;
    let (version, by, host) = (
        draft.as_str().to_owned(),
        wanted.ctx.clone(),
        wanted.host.clone(),
    );
    let step = write(state, &wanted.parts, move |db| {
        db.begin_to_files(site, &version, &host.owner(), &by)
            .map_err(failed)
    })
    .await?;
    let (_change, begun) = stepped(step, unknown)?;
    let step = carry_out(state, files, &begun, draft.as_str()).await?;
    let (_change, site) = stepped(step, unknown)?;
    Ok(site)
}

/// The whole of the request, in the task that goes on when the request goes away.
async fn convert(state: AppState, wanted: Wanted) -> Result<TextToFiles, Problem> {
    let hosting = Arc::clone(state.hosting());
    let files = hosting.files()?;
    let _alone = if wanted.ctx.dry_run {
        None
    } else {
        let (key, host) = (wanted.key.clone(), wanted.host.clone());
        let site = run(&state, move |db| find(db, &key, host.whose())).await?;
        Some(alone(&hosting, site.id).await?)
    };
    let (before, text, _memory) = whole_text(&state, files, &wanted).await?;
    let new_files = become_files(&text)?;
    if !wanted.ctx.dry_run {
        agreed(&new_files, wanted.accept_types, &wanted.preconditions)?;
    }
    let (site, usage) = (before.id, usage_of(&text));
    let etag = saved(&before)?.record.etag.clone();
    let draft = new_draft()?;
    let (start, limits) = {
        let (host, ctx, wanted_tag) = (
            wanted.host.clone(),
            wanted.ctx.clone(),
            wanted.preconditions.clone(),
        );
        let (version, etag) = (draft.as_str().to_owned(), etag.clone());
        write(&state, &wanted.parts, move |db| {
            let limits = site_limits(&db.quotas_for(Some(host.user_id())).map_err(failed)?);
            if let Some(kind) = exceeded(&usage, &limits) {
                return Err(storage_problem(&StorageError::Limit(kind), &limits));
            }
            let new = ToFiles {
                site,
                preconditions: &wanted_tag,
                etag: &etag,
                draft: &version,
                usage,
            };
            let start = db
                .start_to_files(&new, &host.owner(), &ctx)
                .map_err(failed)?;
            Ok((start, limits))
        })
        .await?
    };
    let answer = |after: &Site| -> Result<TextToFiles, Problem> {
        Ok(TextToFiles {
            start_page: new_files.iter().any(|file| file.path == START_PAGE),
            files: new_files.clone(),
            text_etag: format!("\"{etag}\""),
            site: written(
                stuffcloud_db::Change::Updated.into(),
                Some(&before),
                Some(after),
                View::Own,
                &wanted.ctx,
            )?,
        })
    };
    let unknown = || wanted.key.unknown();
    match start {
        TextStart::Started(_, site) | TextStart::Unchanged(site) => {
            if wanted.ctx.dry_run {
                return answer(&site);
            }
        }
        TextStart::Stopped(step) => {
            let (_change, site) = stepped(step, unknown)?;
            return answer(&site);
        }
        TextStart::StorageFull { most, used } => {
            return Err(no_room(most, used, usage.storage()));
        }
    }
    let new = (&text, usage);
    match publish(&state, files, &wanted, (site, &draft), new, limits).await {
        Ok(site) => answer(&site),
        Err(problem) => {
            abandon(&state, files, site, &draft).await;
            Err(problem)
        }
    }
}

async fn to_files_inner(
    state: &AppState,
    key: SiteKeyPath,
    request: Request<Body>,
) -> Result<Response, Problem> {
    let (parts, body) = request.into_parts();
    let host = Host::of(&parts)?;
    state
        .hosting()
        .admit_write(host.user_id(), state.now_millis())?;
    let ctx = write_context(state, &parts)?;
    let preconditions = preconditions(&parts.headers)?;
    let request: ToFilesRequest = parse_body(&parts, body).await?;
    let _files = state.hosting().files()?;
    let place = state.hosting().begin_call(host.user_id())?;
    let wanted = Wanted {
        parts,
        host,
        key,
        preconditions,
        accept_types: request.accept_types,
        ctx,
    };
    let state = state.clone();
    let made = to_the_end(async move {
        let _place = place;
        convert(state, wanted).await
    })
    .await?;
    let etag = made.site.resource.as_ref();
    let etag = etag.map(|site| site.meta.resource.etag.clone());
    Ok(written_response(
        made.site.result,
        made.site.dry_run,
        etag,
        made,
    ))
}

/// `POST /api/v1/sites/{domain}/{name}/text/to-files`.
#[utoipa::path(
    post,
    path = "/api/v1/sites/{domain}/{name}/text/to-files",
    tag = "sites",
    operation_id = "convertTextToFiles",
    params(
        SiteKeyPath,
        ("dry_run" = Option<bool>, Query, description = "Say what would go and which files would get another type, change nothing. It needs no `accept_types`"),
        ("If-Match" = Option<String>, Header, description = "Only while the ETag of the text matches; that of the site is another one. Required with an entity tag as soon as a file gets another type"),
        ("If-None-Match" = Option<String>, Header, description = "Only while the ETag of the text does not match"),
        ("X-CSRF-Token" = Option<String>, Header, description = "The CSRF token from GET /api/v1/auth/session (required for browser sessions)"),
    ),
    request_body(content = ToFilesRequest, description = "Whether files may get another type, or `{}`"),
    responses(
        (status = 200, description = "The site has the raw files of its text as its files, and is no text any more (or a dry run). Its name, who may see it, its password and its end stay. Its page, its title and its edit link are gone. A site that was taken offline stays offline", body = TextToFiles, headers(("ETag" = String, description = "The entity tag of the site"))),
        (status = 400, description = "Malformed body, header or query", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The token lacks the permission sites:write, the caller may not host such a site there any more, or the Origin or CSRF check failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "The caller has no such site, or it is not a text", body = ProblemBody, content_type = "application/problem+json"),
        (status = 409, description = "No site can have one of the files, the site is over and needs a new end first, it has a new version or is being published (conflict), the account would have too much (limit-reached), or this instance hosts no sites (hosting-not-configured)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 412, description = "If-Match / If-None-Match failed: it is another text by now", body = ProblemBody, content_type = "application/problem+json"),
        (status = 413, description = "Body too large", body = ProblemBody, content_type = "application/problem+json"),
        (status = 415, description = "Body is not JSON", body = ProblemBody, content_type = "application/problem+json"),
        (status = 422, description = "Invalid fields, or files get another type and `accept_types` is not true; the detail names them", body = ProblemBody, content_type = "application/problem+json"),
        (status = 428, description = "Files get another type, and there is no If-Match with an entity tag", body = ProblemBody, content_type = "application/problem+json"),
        (status = 429, description = "Too many requests for files at once, or too many changes to the sites of the account in a short time; see Retry-After", body = ProblemBody, content_type = "application/problem+json"),
        (status = 503, description = "The storage of the sites failed or has no room to spare (storage-unavailable). When `meta.version.state` of the site is `publishing`, the server repeats the publish until it is done; otherwise the site is the text that it was", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn text_to_files(
    State(state): State<AppState>,
    Path(key): Path<SiteKeyPath>,
    request: Request<Body>,
) -> Response {
    to_files_inner(&state, key, request)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

#[cfg(test)]
#[path = "site_conversions_tests.rs"]
mod tests;
