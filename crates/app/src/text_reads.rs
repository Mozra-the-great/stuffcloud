//! Texts that can be read once (#53, ADR 0074): what the app does with the marks of `edge`, and what the operator can say about texts when the
//! app cannot know (`POST /api/v1/admin/texts/presume-read` and `.../confirm-unread`, `stuffcloud-app site settle-texts <read|unread>`).
//!
//! `edge` decides who is the first, with a mark in `STUFFCLOUD_EDGE_MARKS_DIR` ([`stuffcloud_edge_db::marks`]). Each pass of
//! [`crate::site_routes`] that has the lock does three things with it, in this order:
//!
//! 1. **`EdgeFile::look`, before anything else is read.** Is the file of `edge` the one that this database left there? If not, the database may be
//!    an older copy that was put back. It does not know which texts were read since, so nobody gets those that it takes for unread, until the operator says what they are. Then the
//!    marks of the unread texts are looked for, each by its name, so nothing that lies there can hide one.
//! 2. The file of `edge` follows, and says that these texts were read.
//! 3. **`EdgeFile::clear`, only when that file is safely on the disk:** marks go that no text needs any more. While a file could still say "unread", its mark
//!    stays. One that cannot be removed does no harm.

use std::collections::BTreeSet;
use std::path::Path;

use axum::Json;
use axum::body::Body;
use axum::extract::State;
use axum::http::Request;
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use stuffcloud_core::read_once::ReadId;
use stuffcloud_db::{Database, DbError, EdgeOrigin, GuardedSite, GuardedText, WriteContext};
use stuffcloud_edge_db::{MARK_BYTES, Mark};
use utoipa::ToSchema;

use crate::edge_file::EdgeFile;
use crate::problem::{Problem, ProblemBody, ProblemKind};
use crate::site_routes::SiteRoutes;
use crate::site_work::by_itself;
use crate::sites::failed;
use crate::state::AppState;
use crate::token_api::{write, write_context};

/// Ends all unread texts; below `/api/v1`.
pub const PRESUME_READ_PATH: &str = "/admin/texts/presume-read";

/// Says that nobody has read the texts that nobody gets for now; below `/api/v1`.
pub const CONFIRM_UNREAD_PATH: &str = "/admin/texts/confirm-unread";

/// How many marks one pass looks at to take them away.
const MARKS_PER_PASS: usize = 1_000;

/// 409: nobody could read such a text here.
pub(crate) fn not_configured() -> Problem {
    Problem::with_detail(
        ProblemKind::ReadOnceNotConfigured,
        "this instance has no texts that can be read once: its operator has not set STUFFCLOUD_EDGE_DIR and STUFFCLOUD_EDGE_MARKS_DIR",
    )
}

/// What came of [`EdgeFile::look`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Looked {
    /// Every text that was read is noted.
    All,
    /// The marks cannot be read, for this reason. `edge` knows better than the file, so that may follow.
    MarksUnread(String),
    /// Nobody can say whether the file belongs to this database, for this reason. It must stay as it is: a new one would hide that.
    FileUnknown(String),
}

/// What is there instead of the file, as far as the database is concerned.
enum Found {
    File(Mark),
    Nothing,
    /// Something that is no such file.
    Damaged,
}

impl Found {
    const fn mark(&self) -> Option<&[u8; MARK_BYTES]> {
        match self {
            Self::File(mark) => Some(&mark.0),
            Self::Nothing | Self::Damaged => None,
        }
    }

    const fn reason(&self) -> &'static str {
        match self {
            Self::File(_) => {
                "it was made from another database, or from this one before an older copy was put back"
            }
            Self::Nothing => "it is gone, and the app did not delete it",
            Self::Damaged => "it is damaged",
        }
    }
}

impl EdgeFile {
    /// Notes which texts were read. Whoever calls this has the lock of the routes, and reads the database for the file only after it.
    pub(crate) fn look(&self, db: &Database) -> Looked {
        if let Err(reason) = self.recognise(db) {
            return Looked::FileUnknown(format!(
                "nobody can say whether the file of edge belongs to the database, and there are texts that can be read once: {reason}"
            ));
        }
        match self.take_reads(db) {
            Ok(_taken) => Looked::All,
            Err(reason) => Looked::MarksUnread(format!(
                "nobody can say which texts were read that can be read once: {reason}"
            )),
        }
    }

    /// Closes all unread texts when the file is not the one that this database left there.
    fn recognise(&self, db: &Database) -> Result<(), String> {
        let said = |error: DbError| error.to_string();
        let origin = db.edge_origin().map_err(said)?;
        let unread = db.has_unread_texts().map_err(said)?;
        let found = match self.files.mark_of(&self.directory) {
            Ok(Some(mark)) => Found::File(mark),
            Ok(None) => Found::Nothing,
            Err(error) if error.is_damaged() => Found::Damaged,
            Err(error) if unread => return Err(error.to_string()),
            // What cannot be read is replaced as always.
            Err(_nobody_needs_it) => return Ok(()),
        };
        let ours = !matches!(found, Found::Damaged) && origin.left(found.mark());
        let settled = EdgeOrigin {
            written: found.mark().copied(),
            writing: None,
            deleted: found.mark().is_none(),
        };
        if ours {
            // The last writer was cut off after the file was there, or could not delete it. What it left half done must not explain a later loss.
            if origin != settled {
                db.set_edge_origin(&settled).map_err(said)?;
            }
            return Ok(());
        }
        let ctx = by_itself(self.clock.now_millis());
        let texts = db.doubt_unread(&settled, &ctx).map_err(said)?;
        if texts > 0 {
            tracing::error!(
                target: "stuffcloud::routes",
                texts,
                reason = found.reason(),
                "the file of edge is not the one that this database left there, so nobody knows which texts were read that can be read once: nobody gets them any more, and nothing is deleted. Say what they are with `stuffcloud-app site settle-texts read` or `unread` (docs/EDGE.md)"
            );
        }
        Ok(())
    }

    /// The marks of unread texts, with their times.
    fn reads(&self, db: &Database) -> Result<Vec<(ReadId, i64)>, String> {
        let Some(marks) = &self.marks else {
            return Ok(Vec::new());
        };
        let mut reads = Vec::new();
        for id in db.unread_texts().map_err(|error| error.to_string())? {
            let at = self.files.marked_at(marks, id);
            if let Some(at) = at.map_err(|error| error.to_string())? {
                reads.push((id, at));
            }
        }
        Ok(reads)
    }

    /// Whether somebody has read a text since the last look.
    pub(crate) fn has_reads(&self, db: &Database) -> bool {
        self.reads(db).is_ok_and(|reads| !reads.is_empty())
    }

    /// Notes the texts that have a mark. Returns how many.
    pub(crate) fn take_reads(&self, db: &Database) -> Result<usize, String> {
        let reads = self.reads(db)?;
        if reads.is_empty() {
            return Ok(0);
        }
        let ctx = by_itself(self.clock.now_millis());
        let texts = db
            .note_reads(&reads, &ctx)
            .map_err(|error| error.to_string())?;
        tracing::info!(target: "stuffcloud::routes", texts, "texts were read that could be read once; their content goes");
        Ok(texts)
    }

    /// Takes the marks away that no text needs. `told`: the sites that the file of `edge` has, which is on the disk.
    pub(crate) fn clear(&self, db: &Database, told: &[GuardedSite]) {
        let Some(marks) = &self.marks else {
            return;
        };
        if let Err(reason) = self.clear_in(marks, db, told)
            && let Some(suppressed) = self.log.admit()
        {
            tracing::warn!(
                target: "stuffcloud::routes",
                reason,
                suppressed,
                "marks of texts that were read stay in STUFFCLOUD_EDGE_MARKS_DIR. They do no harm, but they fill it (docs/EDGE.md)"
            );
        }
    }

    fn clear_in(&self, marks: &Path, db: &Database, told: &[GuardedSite]) -> Result<(), String> {
        let listed = self.files.list_marks(marks, MARKS_PER_PASS);
        let (found, others) = listed.map_err(|error| error.to_string())?;
        // Read after the marks, and with what the file says: a mark that `edge` could still need is in one of the two.
        let mut needed: BTreeSet<ReadId> = told
            .iter()
            .filter_map(|site| match site.once {
                Some(GuardedText::Unread(id)) => Some(id),
                _ => None,
            })
            .collect();
        needed.extend(db.unread_texts().map_err(|error| error.to_string())?);
        let mut left = Ok(());
        for id in found.into_iter().filter(|id| !needed.contains(id)) {
            if let Err(error) = self.files.remove_mark(marks, id) {
                left = Err(format!("one cannot be removed: {error}"));
            }
        }
        left?;
        if others > 0 {
            return Err(format!("{others} files there are no marks"));
        }
        Ok(())
    }
}

/// Whether there are unread texts that nobody can read, because `routes` does not know where the marks are.
pub(crate) fn lacks_marks(routes: &SiteRoutes, db: &Database) -> bool {
    !routes.can_read_once() && db.unread_texts().is_ok_and(|unread| !unread.is_empty())
}

/// The answer to `POST /api/v1/admin/texts/confirm-unread`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
pub struct TextsConfirmedUnread {
    /// Whether this was a dry run (then nothing was changed).
    pub dry_run: bool,
    /// How many texts there were that nobody got. Each can be read once now (or could be, in a dry run).
    pub texts: usize,
}

/// The answer to `POST /api/v1/admin/texts/presume-read`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
pub struct TextsPresumedRead {
    /// Whether this was a dry run (then nothing was changed).
    pub dry_run: bool,
    /// How many texts there were that nobody had read. Their content is gone now (or would be, in a dry run).
    pub texts: usize,
}

/// Lets all unread texts of everybody count as read.
///
/// # Errors
///
/// 500.
pub(crate) fn presume_read(
    db: &Database,
    ctx: &WriteContext,
) -> Result<TextsPresumedRead, Problem> {
    Ok(TextsPresumedRead {
        dry_run: ctx.dry_run,
        texts: db.presume_read(ctx).map_err(failed)?,
    })
}

/// Says that nobody has read the texts that nobody gets for now.
///
/// # Errors
///
/// 500.
pub(crate) fn confirm_unread(
    db: &Database,
    ctx: &WriteContext,
) -> Result<TextsConfirmedUnread, Problem> {
    Ok(TextsConfirmedUnread {
        dry_run: ctx.dry_run,
        texts: db.confirm_unread(ctx).map_err(failed)?,
    })
}

/// `POST /api/v1/admin/texts/presume-read`.
#[utoipa::path(
    post,
    path = "/api/v1/admin/texts/presume-read",
    tag = "sites",
    operation_id = "presumeTextsRead",
    params(
        ("dry_run" = Option<bool>, Query, description = "Count only, change nothing"),
        ("X-CSRF-Token" = Option<String>, Header, description = "The CSRF token from GET /api/v1/auth/session (required for browser sessions)"),
    ),
    responses(
        (status = 200, description = "All texts of this instance that can be read once and that nobody had read count as read, and their content goes for good (or a dry run); also those that nobody gets for now (`read_state` is `unknown`). For after a restore: the copy does not know which of them were read since", body = TextsPresumedRead),
        (status = 400, description = "Malformed query", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The account or token lacks the permission admin:zones:write, or the Origin or CSRF check failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 503, description = "The texts count as read in the database, but the web server may still send one (still-served)", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn presume_texts_read(State(state): State<AppState>, request: Request<Body>) -> Response {
    let (parts, _body) = request.into_parts();
    let ctx = match write_context(&state, &parts) {
        Ok(ctx) => ctx,
        Err(problem) => return problem.into_response(),
    };
    write(&state, &parts, move |db| presume_read(db, &ctx))
        .await
        .map_or_else(IntoResponse::into_response, |done| {
            Json(done).into_response()
        })
}

/// `POST /api/v1/admin/texts/confirm-unread`.
#[utoipa::path(
    post,
    path = "/api/v1/admin/texts/confirm-unread",
    tag = "sites",
    operation_id = "confirmTextsUnread",
    params(
        ("dry_run" = Option<bool>, Query, description = "Count only, change nothing"),
        ("X-CSRF-Token" = Option<String>, Header, description = "The CSRF token from GET /api/v1/auth/session (required for browser sessions)"),
    ),
    responses(
        (status = 200, description = "All texts of this instance that nobody got, because nobody knew whether they were read (`read_state` is `unknown`), can be read once again (or a dry run). For after a move to another server or a lost file of edge, and never after an older database was put back: a text that was read since could be read a second time", body = TextsConfirmedUnread),
        (status = 400, description = "Malformed query", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The account or token lacks the permission admin:zones:write, or the Origin or CSRF check failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 503, description = "The texts are open in the database, but something else that has to go is still served (still-served)", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn confirm_texts_unread(
    State(state): State<AppState>,
    request: Request<Body>,
) -> Response {
    let (parts, _body) = request.into_parts();
    let ctx = match write_context(&state, &parts) {
        Ok(ctx) => ctx,
        Err(problem) => return problem.into_response(),
    };
    write(&state, &parts, move |db| confirm_unread(db, &ctx))
        .await
        .map_or_else(IntoResponse::into_response, |done| {
            Json(done).into_response()
        })
}
