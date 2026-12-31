//! A new version of a site from one archive (#52, ADR 0065): `POST /api/v1/sites/{domain}/{name}/archive`.
//!
//! - **All or nothing.** The version is there from the first byte on, marked as one that is being filled: nobody else changes or
//!   publishes it. When the archive is refused, does not come as a whole or the server ends, it is gone with everything that was
//!   unpacked, and its room is free again. What is published is never touched; publishing is a step of its own.
//! - **Nothing of the archive is on the disk, only files that a site can have.** It is read while it arrives, and a
//!   file is stored while it comes out. So the memory does not depend on the size of the archive, of a file or of the site, only the list
//!   of names on their number.
//! - **What it takes is reserved before it is written**, by what has really come out, not by what the archive announces.
//! - Unpacking runs on the threads for blocking work, a piece of 64 KiB at a time. Its disk writes run in the store.
//! - The work belongs to a task that goes on when the request goes away, and only it cleans up.

use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll, ready};

use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::header::CONTENT_TYPE;
use axum::http::request::Parts;
use axum::http::{Request, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use stuffcloud_core::archive_settings::ArchiveSettings;
use stuffcloud_core::settings::BYTES_PER_ENTRY;
use stuffcloud_db::{
    Database, Preconditions, Site, SiteStep, SiteTarget, SiteUsage, UploadRequest, UploadRoom,
    UsageChange, WriteContext,
};
use stuffcloud_storage::{DraftId, Limits, StorageError, Stored, Tree, Usage};
use tokio::io::{AsyncRead, AsyncReadExt as _, ReadBuf};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use utoipa::ToSchema;

use crate::archive_trial::{
    ArchiveDocument, Batch, Fault, Outcome, PIECE_BYTES, Piece, Trial, most_bytes, while_unpacking,
};
use crate::auth::Authentication;
use crate::hosting::{ArchiveMemory, Hosting, Room, site_limits, storage_problem};
use crate::incoming::Incoming;
use crate::problem::{Problem, ProblemBody, ProblemKind};
use crate::resource::preconditions;
use crate::site_files::{announced, broken, to_the_end};
use crate::sites::{Host, SiteKeyPath, SiteWritten, View, failed, find, stepped, written};
use crate::state::AppState;
use crate::token_api::{write, write_context, written_response};

/// Starts a version with the content of an archive; below `/api/v1`.
pub const ARCHIVE_PATH: &str = "/sites/{domain}/{name}/archive";

/// The types that say "a ZIP archive", and the one that says nothing.
const TYPES: [&str; 3] = [
    "application/zip",
    "application/x-zip-compressed",
    "application/octet-stream",
];

/// Room is reserved for this much more than what is needed now, so that not every file asks the database. When the account has less, only for what is
/// needed.
const AHEAD: SiteUsage = SiteUsage {
    bytes: 8_000_000,
    files: 256,
    folders: 256,
};

/// The answer to an archive.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct SiteArchiveWritten {
    /// The site with its new version, as after the start of an empty one.
    #[serde(flatten)]
    pub written: SiteWritten,
    /// What the archive came to.
    pub archive: ArchiveDocument,
}

/// An archive that somebody sends.
struct Archive {
    parts: Parts,
    host: Host,
    key: SiteKeyPath,
    preconditions: Preconditions,
    ctx: WriteContext,
    /// Those that held when the request started.
    settings: ArchiveSettings,
    draft: DraftId,
    length: u64,
    body: Body,
}

/// Whether the client says that it sends an archive.
fn check_type(parts: &Parts) -> Result<(), Problem> {
    let sent = parts
        .headers
        .get(CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .map_or("", |value| {
            value
                .split_once(';')
                .map_or(value, |(sent, _parameters)| sent)
        })
        .trim();
    if TYPES.iter().any(|known| sent.eq_ignore_ascii_case(known)) {
        return Ok(());
    }
    Err(Problem::with_detail(
        ProblemKind::UnsupportedMediaType,
        "the body has to be a ZIP archive with the Content-Type application/zip. TAR archives are not read",
    ))
}

/// The bytes of a file on their way from the archive into the store. The end of the file is said; when the sender goes away without
/// that, the file did not come as a whole and is not stored.
struct Unpacked {
    pieces: mpsc::Receiver<Option<Vec<u8>>>,
    piece: Vec<u8>,
    given: usize,
    over: bool,
}

impl AsyncRead for Unpacked {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        // Each round takes a piece from the channel, or waits, or ends.
        while self.given >= self.piece.len() {
            if self.over {
                return Poll::Ready(Ok(()));
            }
            match ready!(self.pieces.poll_recv(cx)) {
                Some(Some(piece)) => (self.piece, self.given) = (piece, 0),
                Some(None) => self.over = true,
                None => {
                    let error =
                        std::io::Error::other("the archive did not come to the end of the file");
                    return Poll::Ready(Err(error));
                }
            }
        }
        let rest = self.piece.get(self.given..).unwrap_or_default();
        let length = rest.len().min(buffer.remaining());
        buffer.put_slice(rest.get(..length).unwrap_or_default());
        self.given = self.given.saturating_add(length);
        Poll::Ready(Ok(()))
    }
}

/// A file that is being stored.
struct Storing {
    pieces: mpsc::Sender<Option<Vec<u8>>>,
    stored: JoinHandle<Result<Stored, StorageError>>,
    name: String,
}

/// Where the files go.
struct Sink {
    state: AppState,
    caller: Authentication,
    host: Host,
    site: i64,
    draft: DraftId,
    /// Those of the site.
    limits: Limits,
    unpacking: Limits,
    /// What the account counts for this version.
    reserved: SiteUsage,
    /// How many files and directories the pace of the account has counted.
    counted: u64,
    /// The disk has room for the last reservation, and for the one before, whose files may still be on their way.
    rooms: [Option<Room>; 2],
    open: Option<Storing>,
}

/// What of `wanted` is not in `reserved`, with `ahead` more of each that is not.
fn missing(wanted: Usage, reserved: SiteUsage, ahead: SiteUsage) -> SiteUsage {
    let more = |wanted: u64, reserved: u64, ahead: u64| match wanted.saturating_sub(reserved) {
        0 => 0,
        missing => missing.saturating_add(ahead),
    };
    SiteUsage {
        bytes: more(wanted.bytes, reserved.bytes, ahead.bytes),
        files: more(wanted.files, reserved.files, ahead.files),
        folders: more(wanted.folders, reserved.folders, ahead.folders),
    }
}

fn no_room(most: u64, used: u64) -> Problem {
    Problem::with_detail(
        ProblemKind::LimitReached,
        format!(
            "all sites of this account can take {most} bytes together, with the versions that are not published yet. They take {used} so far, and the archive has more in it than fits: each file and each directory counts {BYTES_PER_ENTRY} bytes on top of its content. The version that is online counts until the new one replaces it. To make room, drop a version that is not published, or delete a site"
        ),
    )
}

impl Sink {
    /// Makes sure that the account has room for all that has come out so far.
    async fn reserve(&mut self, wanted: Usage) -> Result<(), Problem> {
        if missing(wanted, self.reserved, AHEAD) == SiteUsage::default() {
            return Ok(());
        }
        let mut full = None;
        for ahead in [AHEAD, SiteUsage::default()] {
            let needs = missing(wanted, self.reserved, ahead);
            let (site, now) = (self.site, self.state.now_millis());
            let (host, draft) = (self.host.clone(), self.draft.as_str().to_owned());
            let room = self
                .state
                .db_as(&self.caller, move |db| {
                    let request = UploadRequest {
                        site,
                        draft: &draft,
                        filling: true,
                        needs,
                        now,
                    };
                    db.reserve_upload(&request, &host.owner())
                })
                .await?;
            match room {
                UploadRoom::Reserved(_quotas) => {
                    self.reserved = SiteUsage {
                        bytes: self.reserved.bytes.saturating_add(needs.bytes),
                        files: self.reserved.files.saturating_add(needs.files),
                        folders: self.reserved.folders.saturating_add(needs.folders),
                    };
                    let room = self.state.hosting().begin_room(needs).await?;
                    let [last, _before] = &mut self.rooms;
                    let last = last.replace(room);
                    let [_new, before] = &mut self.rooms;
                    *before = last;
                    return Ok(());
                }
                UploadRoom::StorageFull { most, used } => full = Some(no_room(most, used)),
                // An archive goes into the site of an account, which is never denied here.
                UploadRoom::NotFound | UploadRoom::Refused(_) | UploadRoom::Denied(_) => {
                    return Err(dropped());
                }
            }
        }
        Err(full.unwrap_or_else(dropped))
    }

    /// Counts the files and directories that came since the last time for the pace of the account. They count for good, also when the
    /// archive ends before its last one.
    fn count(&mut self, usage: Usage) {
        let entries = usage.files.saturating_add(usage.folders);
        let more = entries.saturating_sub(self.counted);
        self.counted = entries;
        let steady = self.state.steady_millis();
        self.state
            .hosting()
            .count_entries(self.host.user_id(), steady, more);
    }

    /// Stores what came out of a piece of the archive.
    async fn take(&mut self, pieces: Vec<Piece>) -> Result<(), Problem> {
        for piece in pieces {
            match piece {
                Piece::File(path) => {
                    let hosting = Arc::clone(self.state.hosting());
                    let (sender, receiver) = mpsc::channel(1);
                    let (draft, limits) = (self.draft.clone(), self.unpacking);
                    let name = path.as_str().to_owned();
                    let stored = tokio::spawn(async move {
                        let mut source = Unpacked {
                            pieces: receiver,
                            piece: Vec::new(),
                            given: 0,
                            over: false,
                        };
                        let files = hosting.opened().map(crate::hosting::Store::files);
                        let files = files.ok_or(StorageError::DraftNotFound)?;
                        files.put(&draft, &path, limits, &mut source).await
                    });
                    self.open = Some(Storing {
                        pieces: sender,
                        stored,
                        name,
                    });
                }
                Piece::Data(data) => self.send(Some(data)).await?,
                Piece::FileEnd => {
                    self.send(None).await?;
                    self.close().await?;
                }
            }
        }
        Ok(())
    }

    /// Gives the store the next piece of the open file, or says that it is over.
    async fn send(&mut self, piece: Option<Vec<u8>>) -> Result<(), Problem> {
        let Some(open) = &self.open else {
            return Ok(());
        };
        if open.pieces.send(piece).await.is_ok() {
            return Ok(());
        }
        // The store wants no more, and says why.
        self.close().await
    }

    /// Waits until the store is done with the open file. One whose end was not said is not stored.
    async fn close(&mut self) -> Result<(), Problem> {
        let Some(open) = self.open.take() else {
            return Ok(());
        };
        drop(open.pieces);
        let stored = open
            .stored
            .await
            .map_err(|error| Problem::internal(&error))?;
        stored
            .map(drop)
            .map_err(|error| self.problem(Some(open.name), error))
    }

    fn problem(&self, name: Option<String>, error: StorageError) -> Problem {
        if matches!(error, StorageError::DraftNotFound) {
            return dropped();
        }
        let hosting = self.state.hosting();
        if storage_problem(&error, &self.limits).kind() == ProblemKind::StorageUnavailable {
            hosting.note_failure("unpacking an archive", &error);
        }
        Fault::Store(name, error).problem(&self.limits)
    }

    /// Makes the version what the archive says, and a version like any other.
    async fn finish(&mut self, outcome: &Outcome, ctx: &WriteContext) -> Result<Site, Problem> {
        let hosting = Arc::clone(self.state.hosting());
        let files = hosting.files()?;
        if let Some(folder) = &outcome.folder {
            let _changed = files
                .lift(&self.draft, folder)
                .await
                .map_err(|error| self.problem(None, error))?;
        }
        let usage = files
            .usage(&Tree::Draft(self.draft.clone()))
            .await
            .map_err(|error| self.problem(None, error))?;
        let (site, draft, reserved) = (self.site, self.draft.as_str().to_owned(), self.reserved);
        let (change, ctx) = (all_of(usage), ctx.clone());
        let step = self
            .state
            .db_as(&self.caller, move |db| {
                db.settle_upload(&draft, &reserved, &change, ctx.now)?;
                db.finish_filling(site, &draft, &ctx)
            })
            .await?;
        match step {
            SiteStep::Done(_change, site) => Ok(*site),
            _ => Err(dropped()),
        }
    }

    /// Takes away what was unpacked, whatever became of the version meanwhile.
    async fn give_up(&mut self) {
        let _stopped = self.close().await;
        let (site, draft) = (self.site, self.draft.as_str().to_owned());
        let ctx = WriteContext {
            now: self.state.now_millis(),
            actor: None,
            dry_run: false,
        };
        let step = self
            .state
            .db(move |db| db.fail_filling(site, &draft, &ctx))
            .await;
        if matches!(step, Ok(SiteStep::Done(..))) {
            // The store keeper has it on its list now.
            self.state.hosting().wake();
            return;
        }
        // Somebody dropped the version, maybe before its draft was made; or the database fails, and the next start finds the mark.
        if let Some(store) = self.state.hosting().opened()
            && let Err(error) = store.files().discard(&self.draft).await
        {
            self.state
                .hosting()
                .note_failure("dropping an archive", &error);
        }
    }
}

/// The numbers of a version as the change from nothing.
fn all_of(usage: Usage) -> UsageChange {
    let stored = |number: u64| i64::try_from(number).unwrap_or(i64::MAX);
    UsageChange {
        bytes: stored(usage.bytes),
        files: stored(usage.files),
        folders: stored(usage.folders),
    }
}

fn dropped() -> Problem {
    Problem::with_detail(
        ProblemKind::Conflict,
        "the version was dropped, or the site deleted, while the archive was being unpacked",
    )
}

/// The archive on its way through the reader.
struct Reading {
    trial: Trial,
    input: Vec<u8>,
    /// Which part of `input` is still to be read.
    from: usize,
    to: usize,
}

impl Reading {
    fn new(limits: Limits, settings: &ArchiveSettings) -> Self {
        Self {
            trial: Trial::new(limits, settings),
            input: vec![0; PIECE_BYTES],
            from: 0,
            to: 0,
        }
    }

    fn next(&mut self) -> Result<Batch, Fault> {
        let input = self.input.get(self.from..self.to).unwrap_or_default();
        let mut rest = input;
        let batch = self.trial.read(&mut rest);
        self.from = self.to.saturating_sub(rest.len());
        batch
    }
}

/// Unpacks on a thread for blocking work.
async fn blocking<T: Send + 'static>(
    mut reading: Reading,
    work: impl FnOnce(&mut Reading) -> T + Send + 'static,
) -> Result<(Reading, T), Problem> {
    tokio::task::spawn_blocking(move || {
        let result = work(&mut reading);
        (reading, result)
    })
    .await
    .map_err(|error| Problem::internal(&error))
}

/// Reads the whole archive, and gives `sink` what comes out; `None` in a dry run.
async fn unpack(
    incoming: &mut Incoming,
    (limits, settings): (Limits, &ArchiveSettings),
    (hosting, memory): (&Hosting, &mut ArchiveMemory),
    mut sink: Option<&mut Sink>,
) -> Result<(Outcome, Usage), Problem> {
    let mut reading = Reading::new(limits, settings);
    loop {
        reading.from = 0;
        reading.to = match incoming.read(&mut reading.input).await {
            Ok(0) => break,
            Ok(read) => read,
            Err(error) => {
                return Err(incoming.broken().map_or_else(
                    || Problem::internal(&error),
                    |reason| broken(reason, &hosting.upload_limits()),
                ));
            }
        };
        let mut more = true;
        while more {
            let (after, batch) = blocking(reading, Reading::next).await?;
            reading = after;
            let batch = batch.map_err(|fault| fault.problem(&limits))?;
            more = batch.more;
            hosting.hold_archive_memory(memory, reading.trial.memory())?;
            if let Some(sink) = &mut sink {
                sink.reserve(reading.trial.usage()).await?;
                sink.count(reading.trial.usage());
                sink.take(batch.pieces).await?;
            }
        }
    }
    let usage = reading.trial.usage();
    reading
        .trial
        .finish()
        .map(|outcome| (outcome, usage))
        .map_err(|fault| fault.problem(&limits))
}

/// What the start of the version says, before anything of the archive was read.
struct Started {
    before: Site,
    site: Site,
    limits: Limits,
    /// What the account can use, and what it uses.
    most: u64,
    used: u64,
}

/// The whole of it, in the task that goes on when the request goes away.
async fn receive(state: AppState, archive: Archive) -> Result<SiteArchiveWritten, Problem> {
    let Archive {
        parts,
        host,
        key,
        preconditions,
        ctx,
        settings,
        draft,
        length,
        body,
    } = archive;
    let hosting = Arc::clone(state.hosting());
    let files = hosting.files()?;
    let started = {
        let (key, host, ctx) = (key.clone(), host.clone(), ctx.clone());
        let version = draft.as_str().to_owned();
        write(&state, &parts, move |db| {
            let before = find(db, &key, host.whose())?;
            let quotas = db.quotas_for(Some(host.user_id())).map_err(failed)?;
            let limits = site_limits(&quotas);
            if length > most_bytes(&limits) {
                return Err(Problem::with_detail(
                    ProblemKind::LimitReached,
                    format!(
                        "an archive for a site of this account can have {} bytes at most",
                        most_bytes(&limits)
                    ),
                ));
            }
            let usage = db.hosting_usage(host.user_id()).map_err(failed)?;
            let target = SiteTarget {
                id: before.id,
                preconditions: Some(&preconditions),
            };
            let step = db
                .start_filling(target, &version, &host.owner(), &ctx)
                .map_err(failed)?;
            let (_change, site) = stepped(step, || key.unknown())?;
            Ok(Started {
                before,
                site,
                limits,
                most: quotas.storage_bytes(),
                used: usage.usage.storage(),
            })
        })
        .await?
    };
    let mut incoming = Incoming::new(body, length, hosting.upload_limits());
    let limits = (started.limits, &settings);
    // Until the end of this: the store keeps the names of a version that is being filled too.
    let mut memory = hosting.begin_archive_memory(host.user_id());
    let memory = (&*hosting, &mut memory);
    if ctx.dry_run {
        // As the unpacking counts it, with the folder that everything lies in: it is lifted when all files are there.
        let (outcome, usage) = unpack(&mut incoming, limits, memory, None).await?;
        let wanted = SiteUsage {
            bytes: usage.bytes,
            files: usage.files,
            folders: usage.folders,
        };
        if started.used.saturating_add(wanted.storage()) > started.most {
            return Err(no_room(started.most, started.used));
        }
        return answer(&started.before, &started.site, outcome, &ctx);
    }
    let mut sink = Sink {
        caller: Authentication::of(&parts),
        host,
        site: started.site.id,
        draft,
        limits: started.limits,
        unpacking: while_unpacking(started.limits),
        reserved: SiteUsage::default(),
        counted: 0,
        rooms: [None, None],
        open: None,
        state: state.clone(),
    };
    let unpacked = match files.create(&sink.draft).await {
        Ok(()) => match unpack(&mut incoming, limits, memory, Some(&mut sink)).await {
            Ok((outcome, _usage)) => sink
                .finish(&outcome, &ctx)
                .await
                .map(|site| (site, outcome)),
            Err(problem) => Err(problem),
        },
        Err(error) => Err(sink.problem(None, error)),
    };
    let answered = match unpacked {
        Ok((site, outcome)) => answer(&started.before, &site, outcome, &ctx),
        Err(problem) => {
            sink.give_up().await;
            Err(problem)
        }
    };
    // The store would remember the names for some minutes more, and the memory for them goes back now. What it does not forget here
    // it forgets in one of its next sweeps.
    let _forgotten = files.forget(&sink.draft).await;
    answered
}

fn answer(
    before: &Site,
    site: &Site,
    outcome: Outcome,
    ctx: &WriteContext,
) -> Result<SiteArchiveWritten, Problem> {
    let change = stuffcloud_db::Change::Updated.into();
    Ok(SiteArchiveWritten {
        written: written(change, Some(before), Some(site), View::Own, ctx)?,
        archive: outcome.document,
    })
}

async fn start_inner(
    state: &AppState,
    key: SiteKeyPath,
    request: Request<Body>,
) -> Result<Response, Problem> {
    let (parts, body) = request.into_parts();
    let host = Host::of(&parts)?;
    let hosting = state.hosting();
    // Whoever has to wait takes no place, not even for a moment.
    hosting.check_archive(host.user_id(), state.steady_millis())?;
    let settings = state.db(Database::archive_settings).await?;
    let places = (
        hosting.begin_archive(host.user_id(), &settings)?,
        hosting.begin_upload(host.user_id())?,
    );
    // Again with a place: whoever comes behind archives that run sees what they have taken so far. And before the change is counted: whoever
    // asks again and again while the files are made up for can still publish.
    hosting.check_archive(host.user_id(), state.steady_millis())?;
    hosting.admit_write(host.user_id(), state.now_millis())?;
    let ctx = write_context(state, &parts)?;
    let preconditions = preconditions(&parts.headers)?;
    check_type(&parts)?;
    let length = announced(&parts)?;
    let _files = hosting.files()?;
    let mut bytes = [0; 16];
    getrandom::fill(&mut bytes).map_err(|error| Problem::internal(&error))?;
    let archive = Archive {
        parts,
        host,
        key,
        preconditions,
        ctx,
        settings,
        draft: DraftId::from_bytes(bytes),
        length,
        body,
    };
    let state = state.clone();
    let received = to_the_end(async move {
        let _places = places;
        receive(state, archive).await
    })
    .await?;
    let status = if received.written.dry_run {
        StatusCode::OK
    } else {
        StatusCode::CREATED
    };
    let etag = received
        .written
        .resource
        .as_ref()
        .map(|site| site.meta.resource.etag.clone());
    let (result, dry_run) = (received.written.result, received.written.dry_run);
    let mut answer = written_response(result, dry_run, etag, received);
    *answer.status_mut() = status;
    Ok(answer)
}

/// `POST /api/v1/sites/{domain}/{name}/archive`.
#[utoipa::path(
    post,
    path = "/api/v1/sites/{domain}/{name}/archive",
    tag = "sites",
    operation_id = "startSiteVersionFromArchive",
    params(
        SiteKeyPath,
        ("dry_run" = Option<bool>, Query, description = "Read and check the whole archive, store nothing. The id of the version in the answer is an example"),
        ("Content-Length" = u64, Header, description = "The size of the archive; nothing is taken without it"),
        ("If-Match" = Option<String>, Header, description = "Write only if the current ETag matches"),
        ("If-None-Match" = Option<String>, Header, description = "Write only if the current ETag does not match"),
        ("X-CSRF-Token" = Option<String>, Header, description = "The CSRF token from GET /api/v1/auth/session (required for browser sessions)"),
    ),
    request_body(content = Vec<u8>, content_type = "application/zip", description = "A ZIP archive with index.html at the top, or directly in the one folder that everything else lies in. application/x-zip-compressed and application/octet-stream are taken too"),
    responses(
        (status = 200, description = "A dry run: a site can have what is in the archive", body = SiteArchiveWritten),
        (status = 201, description = "The site has a new version with the content of the archive: `meta.version.id`. What is published stays as it is until the version is", body = SiteArchiveWritten),
        (status = 400, description = "Malformed header or query, or the archive did not arrive as announced", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The token lacks the permission sites:write, the caller may not host there any more, or the Origin or CSRF check failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "The caller has no such site", body = ProblemBody, content_type = "application/problem+json"),
        (status = 409, description = "The site is a text or has a new version already, or somebody dropped this one meanwhile (conflict), the site or the account would have too much (limit-reached), or this instance hosts no sites (hosting-not-configured)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 411, description = "No Content-Length", body = ProblemBody, content_type = "application/problem+json"),
        (status = 412, description = "If-Match / If-None-Match failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 415, description = "The body is no ZIP archive by its Content-Type", body = ProblemBody, content_type = "application/problem+json"),
        (status = 422, description = "It is no ZIP archive that this server reads, or no site can have what is in it (archive-refused); `entry` says which entry is at fault. Nothing of it is kept", body = ProblemBody, content_type = "application/problem+json"),
        (status = 429, description = "As many archives of the account, or in all, are being unpacked as the settings group archives allows, or too many changes or files in a short time; see Retry-After. Because of the files it is only refused before anything of it is read, also in a dry run", body = ProblemBody, content_type = "application/problem+json"),
        (status = 503, description = "The storage of the sites cannot be used or has no room to spare (storage-unavailable), or the archive came too slowly (timeout)", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn start_site_version_from_archive(
    State(state): State<AppState>,
    Path(key): Path<SiteKeyPath>,
    request: Request<Body>,
) -> Response {
    start_inner(&state, key, request)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

#[cfg(test)]
#[path = "site_archive_tests.rs"]
mod tests;
