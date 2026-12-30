//! The optional mailer (A-10, SPEC 6, ADR 0015): a bounded queue in memory, a worker that turns a
//! request for a reset link into a mail and delivers it, with retries and back-off. It also
//! carries the notice to the owner of an account whose second
//! factor is being guessed ([`FailureJob`], ADR 0020 addendum): it holds only an account id and
//! what happened, and the text has no secret, code or link.
//!
//! The mails about a changed way to log in or API token (ADR 0040, ADR 0042) do not go through this queue: a
//! change leaves a row in the database, and `notify_once` looks for due ones every [`NOTICE_INTERVAL`]. So no
//! handler has to think of it, a restart loses none, and what the operator does on the host is mailed too.
//!
//! The mail to somebody whose sites go offline in some days (#525, ADR 0078) waits in the database the same way (`hosting`), and so does
//! the reminder of the second factor that an account has to set up (#566, ADR 0080, `factor`).
//!
//! - **Optional.** The mailer works only while the settings group `smtp` exists
//!   ([`smtp_settings`]); it is read for every job and every attempt, so an admin who sets
//!   mail up (or fixes it) changes what happens to mail already waiting. Without it nothing in
//!   the app depends on mail: the handlers say so ([`crate::mail_api`]) and the admin path stays.
//! - **In memory, on purpose.** A reset mail carries a one-time token that the database stores
//!   only as a hash. A durable queue would have to keep the token (or the whole message) in
//!   clear text, so the queue holds only what the person typed: the login name or address and the
//!   language. The token is made when the job runs and lives in memory until the mail is
//!   delivered or given up; a restart drops what is waiting and the person asks again.
//! - **The request does the least.** A handler only checks that mail is set up, throttles the
//!   client and puts the job in the queue ([`Mailer::submit`]); the answer is the same for every
//!   account. Looking the account up, issuing the token and talking to the server happen here,
//!   after the answer.
//! - **Retries.** A delivery that fails in a way that may pass ([`stuffcloud_mail::SendError::is_transient`]) is
//!   tried again after 15 seconds, 1 minute, 5 minutes and 15 minutes ([`Delivery::delay`]),
//!   with the settings read again each time; a refusal for good, a message that cannot be built
//!   and the end of the schedule give the mail up.
//! - **Nobody holds up anybody else** (ADR 0042). Mail that strangers can ask for (reset links) and mail
//!   about an account (notices) have a queue and places of their own (`Lane`), and in each of them first
//!   attempts ([`FIRST_AT_ONCE`]) and retries ([`RETRIES_AT_ONCE`]) too. A mail that waits for its next attempt
//!   holds none of them: a change waits in the database, any other mail in one of [`RETRIES_WAITING`]
//!   places, one an account, where the mail that failed most gives way (`mail_waiting`).
//!   Each queue holds [`QUEUE_CAPACITY`] requests, and a full one refuses new ones.
//! - **Nothing personal in the logs.** A line says what became of a mail (`sent`, `retry`,
//!   `failed`) with the kind of failure and the SMTP status code; never an address, a name, a
//!   token or what the server said. The counter `stuffcloud_mail_deliveries_total{result}` has
//!   the same words, and `expired` for a notice that became too old before it could be sent.
//! - **The SMTP password** is a reference to the deployment configuration ([`resolve_secret`]) or a
//!   stored secret (#152, [`crate::secrets`]), decrypted for each attempt ([`server_of`]). A stored
//!   one that does not open (no key, another key) turns mail off: [`MailSetup::blocked`] tells the
//!   handlers, and a mail that is already waiting is given up at once, not retried.

use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use stuffcloud_core::account::{Email, Identifier};
use stuffcloud_core::mail::{
    ChangeMail, DeletedMail, FailureMail, Language, Rendered, ResetMail, retry_delay,
};
use stuffcloud_core::second_factor::FailureAlert;
use stuffcloud_core::secret::SecretField;
use stuffcloud_core::session::MINUTE_MS;
use stuffcloud_core::smtp::{SecretRef, Smtp};
use stuffcloud_core::token::Token;
use stuffcloud_db::{DueNotice, MailedReset, Round, StoredSecret, token_hash};
use stuffcloud_mail::{Login, Outgoing, Password, Server, Transport};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, mpsc};
use tokio::task::{JoinHandle, JoinSet};
use zeroize::Zeroizing;

use crate::accounts::RESET_TTL_MS;
use crate::config::Environment;
use crate::invitations::reset_link;
use crate::mail_waiting::Waiting;
use crate::problem::Problem;
use crate::resource::rfc3339;
use crate::secrets::{Unavailable, Vault};
use crate::settings::KIND as SETTINGS_KIND;
use crate::state::AppState;

#[path = "mail_factor.rs"]
mod factor;
#[path = "mail_hosting.rs"]
mod hosting;

/// Metric label and log word: the mail was delivered to the server.
pub const RESULT_SENT: &str = "sent";
/// Metric label and log word: an attempt failed and another one is scheduled.
pub const RESULT_RETRY: &str = "retry";
/// Metric label and log word: the mail was given up.
pub const RESULT_FAILED: &str = "failed";
/// Metric label and log word: the settings group `smtp` is gone, so the mail was dropped.
pub const RESULT_NOT_CONFIGURED: &str = "not_configured";

/// Metric label and log word: a change is so old that nobody is told of it by mail any more.
pub const RESULT_EXPIRED: &str = "expired";

/// How many requests may wait in each queue.
pub const QUEUE_CAPACITY: usize = 64;

/// How many requests of each queue are being handled at the same time, up to the end of their first attempt.
pub const MAX_IN_FLIGHT: usize = 64;

/// How many mails of a `Lane` talk to the server for the first time at once.
pub const FIRST_AT_ONCE: usize = 2;

/// How many retries of a `Lane` talk to the server at once.
pub const RETRIES_AT_ONCE: usize = 1;

/// How many mails of a `Lane` may wait in memory for their next attempt.
pub const RETRIES_WAITING: usize = 256;

/// How often the mailer looks for changes to tell an owner of.
pub const NOTICE_INTERVAL: Duration = Duration::from_secs(10);

/// How many first mails about changes wait for their place at a time; the others wait in the database.
pub const NOTICES_AT_ONCE: usize = 8;

/// How many retries of mails about changes wait for their place at a time.
pub const NOTICE_RETRIES_AT_ONCE: usize = 4;

/// An account that got a reset token less than this ago gets no second one (5 minutes).
pub const RESET_COOLDOWN_MS: i64 = 5 * MINUTE_MS;

/// What a client is told to wait when the queue is full (one minute).
pub const QUEUE_FULL_WAIT_MS: i64 = MINUTE_MS;

/// A request for a reset link, as the queue holds it: what the person typed, nothing secret.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResetJob {
    /// The login name or address they named.
    pub identifier: Identifier,
    /// The language of the mail.
    pub language: Language,
}

/// A notice to the owner of an account that wrong second-factor codes were given for it (#283):
/// what the queue holds, nothing secret. The mail goes to the address stored for the account.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FailureJob {
    /// The account.
    pub user_id: i64,
    /// What happened.
    pub alert: FailureAlert,
}

/// The last mail to the owner of a deleted account (ADR 0045). The address is nowhere else any more: it stays
/// in memory until the mail is delivered or given up, and a restart loses it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeletedJob {
    /// The account that was.
    pub user_id: i64,
    /// Its e-mail address.
    pub to: Email,
    /// Its login name.
    pub login: String,
    /// When it was deleted (Unix milliseconds).
    pub at: i64,
    /// Whether the mail says that service accounts stay.
    pub service_accounts: bool,
}

/// What the queue of the notices holds.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Notice {
    /// Wrong second-factor codes.
    Failure(FailureJob),
    /// A deleted account.
    Deleted(DeletedJob),
}

/// Why a job was not queued.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rejected {
    /// The queue is full.
    Full,
    /// There is no worker (the mailer is disabled or has stopped).
    Unavailable,
}

/// The sending side of the queue. Cheap to clone.
#[derive(Debug, Clone)]
pub struct Mailer {
    queues: Option<(mpsc::Sender<ResetJob>, mpsc::Sender<Notice>)>,
}

impl Mailer {
    /// A mailer without a worker: every job is refused as [`Rejected::Unavailable`]. For the
    /// command line and for tests that have nothing to do with mail.
    #[must_use]
    pub const fn disabled() -> Self {
        Self { queues: None }
    }

    /// Queues of `capacity` jobs each, one for reset links and one for notices, and the worker that
    /// empties them.
    #[must_use]
    pub fn queue(capacity: usize) -> (Self, Worker) {
        let (reset, resets) = mpsc::channel(capacity.max(1));
        let (notice, notices) = mpsc::channel(capacity.max(1));
        (
            Self {
                queues: Some((reset, notice)),
            },
            Worker { resets, notices },
        )
    }

    /// Puts a job in the queue without waiting.
    ///
    /// # Errors
    ///
    /// [`Rejected::Full`] when the queue is full, [`Rejected::Unavailable`] without a worker.
    pub fn submit(&self, job: ResetJob) -> Result<(), Rejected> {
        enqueue(self.queues.as_ref().map(|(resets, _)| resets), job)
    }

    /// Puts a notice about wrong second-factor codes in the queue without waiting. The caller
    /// does not depend on it: without a mailer, or with a full queue, the notice is dropped.
    ///
    /// # Errors
    ///
    /// [`Rejected::Full`] when the queue is full, [`Rejected::Unavailable`] without a worker.
    pub fn submit_failure(&self, job: FailureJob) -> Result<(), Rejected> {
        self.notify(Notice::Failure(job))
    }

    /// Puts the last mail about a deleted account in the queue without waiting. The deletion does not depend
    /// on it either.
    ///
    /// # Errors
    ///
    /// As [`Mailer::submit_failure`].
    pub fn submit_deleted(&self, job: DeletedJob) -> Result<(), Rejected> {
        self.notify(Notice::Deleted(job))
    }

    fn notify(&self, notice: Notice) -> Result<(), Rejected> {
        enqueue(self.queues.as_ref().map(|(_, notices)| notices), notice)
    }
}

fn enqueue<T>(queue: Option<&mpsc::Sender<T>>, job: T) -> Result<(), Rejected> {
    match queue.map(|queue| queue.try_send(job)) {
        Some(Ok(())) => Ok(()),
        Some(Err(mpsc::error::TrySendError::Full(_job))) => Err(Rejected::Full),
        Some(Err(mpsc::error::TrySendError::Closed(_))) | None => Err(Rejected::Unavailable),
    }
}

/// The places of one sort of mail, so that no other sort can take them.
#[derive(Debug)]
struct Lane {
    /// For talking to the server the first time: [`FIRST_AT_ONCE`].
    first: Arc<Semaphore>,
    /// For talking to the server again: [`RETRIES_AT_ONCE`].
    again: Arc<Semaphore>,
    /// The mails that wait in memory for that: [`RETRIES_WAITING`].
    waiting: Arc<Waiting>,
}

impl Lane {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            first: Arc::new(Semaphore::new(FIRST_AT_ONCE)),
            again: Arc::new(Semaphore::new(RETRIES_AT_ONCE)),
            waiting: Waiting::new(RETRIES_WAITING),
        })
    }

    const fn places(&self, round: Round) -> &Arc<Semaphore> {
        match round {
            Round::First => &self.first,
            Round::Again => &self.again,
        }
    }
}

/// How a delivery is made: the transport, where secret references are looked up, and the
/// schedule of retries.
#[derive(Clone)]
pub struct Delivery {
    transport: Arc<dyn Transport>,
    env: Arc<dyn Environment + Send + Sync>,
    delays: Arc<[Duration]>,
    /// Mail with a reset link, which strangers can ask for.
    resets: Arc<Lane>,
    /// Mail to an owner about their account.
    notices: Arc<Lane>,
    /// How often to look for changes.
    notice_interval: Duration,
}

impl fmt::Debug for Delivery {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Delivery")
            .field("transport", &self.transport)
            .field("delays", &self.delays)
            .finish_non_exhaustive()
    }
}

impl Delivery {
    /// A delivery with the schedule of `stuffcloud_core::mail::retry_delay`.
    #[must_use]
    pub fn new(transport: Arc<dyn Transport>, env: Arc<dyn Environment + Send + Sync>) -> Self {
        let delays: Vec<Duration> = (1..).map_while(retry_delay).collect();
        Self::with_delays(transport, env, delays)
    }

    /// A delivery with the waits `delays` between its attempts (one more attempt than waits).
    #[must_use]
    pub fn with_delays(
        transport: Arc<dyn Transport>,
        env: Arc<dyn Environment + Send + Sync>,
        delays: Vec<Duration>,
    ) -> Self {
        Self {
            transport,
            env,
            delays: delays.into(),
            resets: Lane::new(),
            notices: Lane::new(),
            notice_interval: NOTICE_INTERVAL,
        }
    }

    /// The same delivery that looks for changes every `interval`.
    #[must_use]
    pub const fn noticing_every(mut self, interval: Duration) -> Self {
        self.notice_interval = interval;
        self
    }

    /// The wait after `failed` failed attempts; `None` when the mail has had its last one.
    #[must_use]
    pub fn delay(&self, failed: usize) -> Option<Duration> {
        failed
            .checked_sub(1)
            .and_then(|index| self.delays.get(index))
            .copied()
    }
}

/// The receiving side of the queues.
#[derive(Debug)]
pub struct Worker {
    resets: mpsc::Receiver<ResetJob>,
    notices: mpsc::Receiver<Notice>,
}

impl Worker {
    /// Handles the jobs of both queues until every [`Mailer`] is gone, and mails the changes of
    /// `notify_once` meanwhile.
    #[must_use]
    pub fn spawn(self, state: AppState, delivery: Delivery) -> JoinHandle<()> {
        for round in [Round::First, Round::Again] {
            let _noticing = tokio::spawn(notify(state.clone(), delivery.clone(), round));
        }
        let (to_state, to_delivery) = (state.clone(), delivery.clone());
        let _notices = tokio::spawn(empty(self.notices, move |job, held| {
            let (state, delivery) = (to_state.clone(), to_delivery.clone());
            async move { handle_notice(&state, &delivery, job, held).await }
        }));
        tokio::spawn(empty(self.resets, move |job, held| {
            let (state, delivery) = (state.clone(), delivery.clone());
            async move { handle_reset(&state, &delivery, job, held).await }
        }))
    }
}

/// Handles the jobs of one queue, [`MAX_IN_FLIGHT`] at a time. `handle` gets the place of the job and gives it
/// back after the first attempt.
async fn empty<T, H, F>(mut queue: mpsc::Receiver<T>, handle: H)
where
    H: Fn(T, OwnedSemaphorePermit) -> F,
    F: Future<Output = ()> + Send + 'static,
{
    let in_flight = Arc::new(Semaphore::new(MAX_IN_FLIGHT));
    while let Some(job) = queue.recv().await {
        let Ok(held) = Arc::clone(&in_flight).acquire_owned().await else {
            return;
        };
        let _task = tokio::spawn(handle(job, held));
    }
}

/// Looks for changes to mail, again and again. First attempts and retries each have a loop, so that neither waits
/// for the places of the other.
async fn notify(state: AppState, delivery: Delivery, round: Round) {
    loop {
        notify_once(&state, &delivery, round).await;
        hosting::notify_once(&state, &delivery, round).await;
        factor::notify_once(&state, &delivery, round).await;
        tokio::time::sleep(delivery.notice_interval).await;
    }
}

/// The settings group, when a mail can be sent with it: it is there, and its stored password opens.
async fn working_settings(state: &AppState) -> Option<Smtp> {
    let setup = smtp_settings(state).await.ok()??;
    setup.blocked(state.vault()).is_none().then_some(setup.smtp)
}

/// Starts an attempt for the changes whose mail is due, and returns when each has started. While mail is not set up
/// (or its stored password does not open), they stay where they are until they are too old. That is a failure to
/// report at once, unless nobody has set up mail: then nobody expects one (#445).
async fn notify_once(state: &AppState, delivery: &Delivery, round: Round) {
    let Ok(setup) = smtp_settings(state).await else {
        return;
    };
    let works = setup
        .as_ref()
        .is_some_and(|setup| setup.blocked(state.vault()).is_none());
    let limit = match round {
        Round::First => NOTICES_AT_ONCE,
        Round::Again => NOTICE_RETRIES_AT_ONCE,
    };
    let now = state.now_millis();
    // A failure is logged by `db`; the changes are still there the next time.
    let Ok((expired, due)) = state
        .db(move |db| {
            let expired = db.expire_notices(now)?;
            let due = if works {
                db.due_notices(round, limit, now)?
            } else {
                Vec::new()
            };
            Ok((expired, due))
        })
        .await
    else {
        return;
    };
    if setup.is_some() && expired > 0 {
        for _ in 0..expired {
            state.metrics().record_mail(RESULT_EXPIRED);
        }
        tracing::warn!(
            target: "stuffcloud::mail",
            result = RESULT_EXPIRED,
            count = expired,
            "mails about changes given up: they could not be sent for an hour"
        );
    }
    let mut starting = JoinSet::new();
    for notice in due {
        let _task = starting.spawn(start_change(state.clone(), delivery.clone(), notice, round));
    }
    while starting.join_next().await.is_some() {}
}

/// Waits for a place, marks the change and starts the attempt. The place comes first: however long the mail waits for
/// it, the time of the attempt has not begun, so nobody else makes the same one (#430).
async fn start_change(state: AppState, delivery: Delivery, notice: DueNotice, round: Round) {
    let Ok(place) = Arc::clone(delivery.notices.places(round))
        .acquire_owned()
        .await
    else {
        return;
    };
    // Without settings (they went away just now) the change stays as it is.
    let Some(smtp) = working_settings(&state).await else {
        return;
    };
    let now = state.now_millis();
    // Not marked: somebody else had it, it is too old now, or the database failed (logged by `db`).
    if !matches!(
        state.db(move |db| db.begin_notice(&notice, now)).await,
        Ok(true)
    ) {
        return;
    }
    let _attempt = tokio::spawn(async move {
        handle_change(&state, &delivery, &smtp, notice).await;
        drop(place);
    });
}

/// The settings group `smtp` with its stored password, read together.
#[derive(Debug, PartialEq, Eq)]
pub struct MailSetup {
    /// The settings.
    pub smtp: Smtp,
    /// The stored password (encrypted), when there is one.
    pub stored: Option<StoredSecret>,
}

impl MailSetup {
    /// Why no mail can be sent although the settings exist: the stored password cannot be used.
    #[must_use]
    pub fn blocked(&self, vault: &Vault) -> Option<Unavailable> {
        matches!(self.smtp.password, Some(SecretField::Stored))
            .then(|| stored_password(self.stored.as_ref(), vault).err())
            .flatten()
    }
}

/// Opens the stored password. Settings that name one while there is none (a damaged database) are
/// treated like one that does not decrypt.
fn stored_password(stored: Option<&StoredSecret>, vault: &Vault) -> Result<Password, Unavailable> {
    let secret = vault.open(stored.ok_or(Unavailable::CannotDecrypt)?)?;
    Ok(Password::new(secret.expose().to_owned()))
}

/// The settings group `smtp`, `None` when it was never written (or was deleted).
///
/// # Errors
///
/// An internal problem when the database fails or holds a broken document.
pub async fn smtp_settings(state: &AppState) -> Result<Option<MailSetup>, Problem> {
    let read = state
        .db(|db| db.get_with_secrets(SETTINGS_KIND, Smtp::GROUP))
        .await?;
    read.map(|(settings, secrets)| {
        Ok(MailSetup {
            smtp: serde_json::from_str(&settings.body)?,
            stored: secrets.into_iter().next(),
        })
    })
    .transpose()
    .map_err(|error: serde_json::Error| Problem::internal(&error))
}

/// Why a secret reference gives no secret. The text names the variable, never a value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SecretError {
    /// Neither the variable nor its `_FILE` form is set.
    NotSet(String),
    /// Both are set.
    Both(String),
    /// The `_FILE` variable names a file that cannot be read.
    Unreadable(String),
    /// The variable or the file is empty.
    Empty(String),
}

impl fmt::Display for SecretError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotSet(name) => {
                write!(f, "the secret {name} is not set (nor {name}_FILE)")
            }
            Self::Both(name) => write!(f, "set either {name} or {name}_FILE, not both"),
            Self::Unreadable(name) => write!(f, "the file named by {name}_FILE cannot be read"),
            Self::Empty(name) => write!(f, "the secret {name} is empty"),
        }
    }
}

impl std::error::Error for SecretError {}

/// The secret a reference names: the variable, or the contents of the file the `_FILE` variable
/// names (one trailing line break removed). The reference was checked when the settings were
/// written (`SecretRef::check`), so it names no other variable than a `STUFFCLOUD_SECRET_` one.
///
/// # Errors
///
/// [`SecretError`] when nothing, both or an unreadable or empty source is found.
pub fn resolve_secret(
    env: &dyn Environment,
    reference: &SecretRef,
) -> Result<Password, SecretError> {
    let name = &reference.name;
    let value = env.var(name).filter(|value| !value.is_empty());
    let path = env
        .var(&reference.file_variable())
        .filter(|path| !path.is_empty());
    let text = match (value, path) {
        (Some(_), Some(_)) => return Err(SecretError::Both(name.clone())),
        (None, None) => return Err(SecretError::NotSet(name.clone())),
        (Some(value), None) => value,
        (None, Some(path)) => {
            let contents = env
                .read_file(&path)
                .map(Zeroizing::new)
                .map_err(|_unreadable| SecretError::Unreadable(name.clone()))?;
            contents
                .strip_suffix("\r\n")
                .or_else(|| contents.strip_suffix('\n'))
                .unwrap_or(&contents)
                .to_owned()
        }
    };
    if text.is_empty() {
        Err(SecretError::Empty(name.clone()))
    } else {
        Ok(Password::new(text))
    }
}

/// Why there is no password to log in with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PasswordError {
    /// The reference gives none. The operator may be about to fix it: worth a retry.
    Reference(SecretError),
    /// The stored one cannot be used. Nothing changes that without a restart or a new password, so
    /// trying again is no use.
    Stored(Unavailable),
}

impl PasswordError {
    /// Whether a later attempt may find a password.
    #[must_use]
    pub const fn is_transient(&self) -> bool {
        matches!(self, Self::Reference(_))
    }
}

impl fmt::Display for PasswordError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Reference(error) => error.fmt(f),
            Self::Stored(reason) => write!(f, "the stored SMTP password is unavailable: {reason}"),
        }
    }
}

impl std::error::Error for PasswordError {}

/// Where and how to send, from the settings and the password they refer to or have stored.
///
/// # Errors
///
/// [`PasswordError`] when there is no password to use.
pub fn server_of(
    setup: &MailSetup,
    vault: &Vault,
    env: &dyn Environment,
) -> Result<Server, PasswordError> {
    let smtp = &setup.smtp;
    let password = match &smtp.password {
        None => None,
        Some(SecretField::Ref(reference)) => {
            Some(resolve_secret(env, reference).map_err(PasswordError::Reference)?)
        }
        // A stored document never holds a value; it reads as "stored" anyway.
        Some(SecretField::Stored | SecretField::Value(_)) => {
            Some(stored_password(setup.stored.as_ref(), vault).map_err(PasswordError::Stored)?)
        }
    };
    let login = smtp
        .username
        .clone()
        .zip(password)
        .map(|(username, password)| Login { username, password });
    Ok(Server {
        host: smtp.host.clone(),
        port: smtp.port,
        security: smtp.security,
        login,
    })
}

/// A mail that is ready except for the sender, which is read from the settings at every attempt.
struct Prepared {
    to: Email,
    subject: String,
    text: String,
    message_id: String,
    /// Whether it is about a deleted account; any other mail is dropped when its account is gone.
    after_deletion: bool,
}

/// How an attempt ended.
#[derive(Debug, PartialEq, Eq)]
enum Attempt {
    Sent,
    NotConfigured,
    Failed { transient: bool, reason: String },
}

fn failed(transient: bool, reason: impl fmt::Display) -> Attempt {
    Attempt::Failed {
        transient,
        reason: reason.to_string(),
    }
}

/// One attempt. The caller holds a place of the `Lane` meanwhile, and never while it waits for the next one.
async fn attempt(state: &AppState, delivery: &Delivery, prepared: &Prepared) -> Attempt {
    let setup = match smtp_settings(state).await {
        Ok(Some(setup)) => setup,
        Ok(None) => return Attempt::NotConfigured,
        Err(_problem) => return failed(true, "the SMTP settings could not be read"),
    };
    let server = match server_of(&setup, state.vault(), &*delivery.env) {
        Ok(server) => server,
        Err(error) => return failed(error.is_transient(), error),
    };
    let smtp = setup.smtp;
    let Some(from) = smtp.from_address() else {
        return failed(false, "the stored sender address is not valid");
    };
    let outgoing = Outgoing {
        from_name: smtp.from_name.clone(),
        from,
        to: prepared.to.clone(),
        subject: prepared.subject.clone(),
        text: prepared.text.clone(),
        message_id: prepared.message_id.clone(),
    };
    match delivery.transport.send(&server, &outgoing).await {
        Ok(()) => Attempt::Sent,
        Err(error) => failed(error.is_transient(), error),
    }
}

/// Counts and logs what came of an attempt, the `failures`th that failed if it did. The wait before the next
/// attempt, when there is one.
fn settle(
    state: &AppState,
    delivery: &Delivery,
    outcome: Attempt,
    failures: usize,
) -> Option<Duration> {
    match outcome {
        Attempt::Sent => {
            state.metrics().record_mail(RESULT_SENT);
            tracing::info!(target: "stuffcloud::mail", result = RESULT_SENT, "mail delivered to the SMTP server");
            None
        }
        Attempt::NotConfigured => {
            state.metrics().record_mail(RESULT_NOT_CONFIGURED);
            tracing::warn!(target: "stuffcloud::mail", result = RESULT_NOT_CONFIGURED, "mail dropped: the smtp settings were removed");
            None
        }
        Attempt::Failed { transient, reason } => {
            let wait = delivery.delay(failures).filter(|_wait| transient);
            if let Some(wait) = wait {
                state.metrics().record_mail(RESULT_RETRY);
                tracing::warn!(
                    target: "stuffcloud::mail",
                    result = RESULT_RETRY,
                    attempt = failures,
                    wait_secs = wait.as_secs(),
                    %reason,
                    "mail not delivered, trying again"
                );
            } else {
                give_up(state, failures, &reason);
            }
            wait
        }
    }
}

fn give_up(state: &AppState, failures: usize, reason: &str) {
    state.metrics().record_mail(RESULT_FAILED);
    tracing::error!(
        target: "stuffcloud::mail",
        result = RESULT_FAILED,
        attempt = failures,
        %reason,
        "mail given up"
    );
}

/// Delivers a mail that waits in memory, with the schedule of `delivery`. `held` is its place among the
/// jobs, which it keeps for the first attempt only.
async fn deliver(
    state: &AppState,
    delivery: &Delivery,
    lane: &Lane,
    user_id: i64,
    prepared: &Prepared,
    held: OwnedSemaphorePermit,
) {
    let ticket = lane.waiting.ticket();
    let outcome = {
        let Ok(_place) = lane.places(Round::First).acquire().await else {
            return;
        };
        attempt(state, delivery, prepared).await
    };
    drop(held);
    let mut failures = 1_usize;
    let mut next = settle(state, delivery, outcome, failures);
    while let Some(wait) = next {
        let Some(mut waiting) = lane.waiting.enter(ticket, user_id, failures) else {
            give_up(state, failures, CROWDED_OUT);
            return;
        };
        let place = tokio::select! {
            () = waiting.lost() => {
                give_up(state, failures, CROWDED_OUT);
                return;
            }
            place = async {
                tokio::time::sleep(wait).await;
                lane.places(Round::Again).acquire().await
            } => place,
        };
        drop(waiting);
        let Ok(_place) = place else {
            return;
        };
        if !prepared.after_deletion && is_gone(state, user_id).await {
            tracing::info!(target: "stuffcloud::mail", "mail dropped: its account was deleted");
            return;
        }
        let outcome = attempt(state, delivery, prepared).await;
        failures = failures.saturating_add(1);
        next = settle(state, delivery, outcome, failures);
    }
}

/// Whether the account was deleted. When the database cannot say, the mail goes on.
async fn is_gone(state: &AppState, user_id: i64) -> bool {
    matches!(state.db(move |db| db.user(user_id)).await, Ok(None))
}

/// Why a mail that waited was given up before its time.
const CROWDED_OUT: &str = "another mail needed its place";

/// The `Message-ID` of a mail: in the domain of the sender, never in the name of the host the
/// app runs on. (A sender that is not valid fails the delivery for good.)
fn message_id(smtp: &Smtp, id: [u8; stuffcloud_core::token::TOKEN_BYTES]) -> String {
    let domain = smtp
        .from_address()
        .and_then(|from| from.as_str().rsplit('@').next().map(str::to_owned))
        .unwrap_or_else(|| "localhost.invalid".to_owned());
    format!("<{}@{domain}>", Token::from_bytes(id).to_hex())
}

/// The notice to the owner of an account whose second factor is being guessed, in both languages. An
/// account without an e-mail address, without the mailer set up or that is gone gets nothing, quietly.
async fn failure_mail(
    state: &AppState,
    smtp: &Smtp,
    job: FailureJob,
) -> Result<Option<Prepared>, Problem> {
    to_owner(state, smtp, job.user_id, |app, login| {
        let mail = FailureMail {
            alert: job.alert,
            app,
            login,
        };
        Some(mail.render_bilingual())
    })
    .await
}

/// The last mail to the owner of a deleted account.
fn deleted_mail(state: &AppState, smtp: &Smtp, job: DeletedJob) -> Option<Prepared> {
    let at = rfc3339(job.at).ok()?;
    let rendered = DeletedMail {
        at: &at,
        app: &state.auth().app_origin.to_string(),
        login: &job.login,
        service_accounts: job.service_accounts,
    }
    .render_bilingual();
    let prepared = prepare(smtp, job.to, rendered)?;
    Some(Prepared {
        after_deletion: true,
        ..prepared
    })
}

async fn handle_notice(
    state: &AppState,
    delivery: &Delivery,
    notice: Notice,
    held: OwnedSemaphorePermit,
) {
    let smtp = match smtp_settings(state).await {
        Ok(Some(setup)) => setup.smtp,
        Ok(None) => {
            state.metrics().record_mail(RESULT_NOT_CONFIGURED);
            return;
        }
        Err(_problem) => return,
    };
    let (user_id, prepared) = match notice {
        Notice::Failure(job) => (job.user_id, failure_mail(state, &smtp, job).await),
        Notice::Deleted(job) => (job.user_id, Ok(deleted_mail(state, &smtp, job))),
    };
    let Ok(prepared) = prepared else {
        give_up(state, 1, UNREAD_ADDRESS);
        return;
    };
    if let Some(prepared) = prepared {
        deliver(state, delivery, &delivery.notices, user_id, &prepared, held).await;
    }
}

/// One attempt to tell the owner that a way to log in to their account changed (ADR 0040). When it is to be
/// made again, the change goes back to the database with the time; nothing here waits for that. The caller
/// holds the place and has marked the change.
async fn handle_change(state: &AppState, delivery: &Delivery, smtp: &Smtp, notice: DueNotice) {
    let prepared = to_owner(state, smtp, notice.user_id, |app, login| {
        // A time that cannot be written fails the page of the account too, and is logged there.
        let at = rfc3339(notice.change.at).ok()?;
        let mail = ChangeMail {
            change: notice.change.kind,
            at: &at,
            last: notice.last,
            app,
            login,
        };
        Some(mail.render_bilingual())
    })
    .await;
    let outcome = match prepared {
        Ok(None) => None,
        Ok(Some(prepared)) => Some(attempt(state, delivery, &prepared).await),
        Err(_problem) => Some(failed(true, UNREAD_ADDRESS)),
    };
    let retry_at = outcome.and_then(|outcome| {
        let failures = notice.failures.saturating_add(1);
        let wait = settle(state, delivery, outcome, failures)?;
        let wait = i64::try_from(wait.as_millis()).unwrap_or(i64::MAX);
        Some(state.now_millis().saturating_add(wait))
    });
    // A failure is logged by `db`; the change is then taken again when the time of the attempt is over.
    let _written = state
        .db(move |db| db.finish_notice(notice.id, retry_at))
        .await;
}

/// Why a mail to an owner failed before the server was asked.
const UNREAD_ADDRESS: &str = "the address could not be read";

/// A mail with an id of its own.
fn prepare(smtp: &Smtp, to: Email, rendered: Rendered) -> Option<Prepared> {
    let mut id = [0_u8; stuffcloud_core::token::TOKEN_BYTES];
    if let Err(error) = getrandom::fill(&mut id) {
        tracing::error!(target: "stuffcloud::mail", %error, "no random bytes for a message id");
        return None;
    }
    Some(Prepared {
        to,
        subject: rendered.subject,
        text: rendered.text,
        message_id: message_id(smtp, id),
        after_deletion: false,
    })
}

/// A mail to the owner of an account: looks the address up and has `render` write the text for the app
/// address and the login name. `None` when there is no address (or no account any more), which is no error: only an
/// error may pass.
async fn to_owner(
    state: &AppState,
    smtp: &Smtp,
    user_id: i64,
    render: impl FnOnce(&str, &str) -> Option<Rendered>,
) -> Result<Option<Prepared>, Problem> {
    let Some(profile) = state.db(move |db| db.profile(user_id)).await? else {
        return Ok(None);
    };
    let Some(address) = profile.email else {
        return Ok(None);
    };
    let Ok(to) = Email::parse(&address) else {
        tracing::error!(target: "stuffcloud::mail", "a stored e-mail address is not valid");
        return Ok(None);
    };
    let rendered = render(&state.auth().app_origin.to_string(), &profile.user.login);
    Ok(rendered.and_then(|rendered| prepare(smtp, to, rendered)))
}

/// Everything that happens to one request for a reset link after the answer: the lookup, the
/// token, the text and the delivery. Anything but a mail to send ends quietly (the request was
/// answered like every other one).
async fn handle_reset(
    state: &AppState,
    delivery: &Delivery,
    job: ResetJob,
    held: OwnedSemaphorePermit,
) {
    let smtp = match smtp_settings(state).await {
        Ok(Some(setup)) => setup.smtp,
        Ok(None) => {
            state.metrics().record_mail(RESULT_NOT_CONFIGURED);
            return;
        }
        Err(_problem) => return,
    };
    let mut bytes = [0_u8; stuffcloud_core::token::TOKEN_BYTES];
    let mut id = [0_u8; stuffcloud_core::token::TOKEN_BYTES];
    if let Err(error) = getrandom::fill(&mut bytes).and_then(|()| getrandom::fill(&mut id)) {
        tracing::error!(target: "stuffcloud::mail", %error, "no random bytes for a reset token");
        return;
    }
    let token = Token::from_bytes(bytes);
    let hash = token_hash(&token);
    let now = state.now_millis();
    let expires_at = now.saturating_add(RESET_TTL_MS);
    let issued = state
        .db(move |db| {
            db.issue_password_reset_for_mail(
                &job.identifier,
                &hash,
                expires_at,
                now,
                RESET_COOLDOWN_MS,
            )
        })
        .await;
    let Ok(MailedReset::Issued {
        user,
        email: address,
    }) = issued
    else {
        return;
    };
    let Ok(to) = Email::parse(&address) else {
        tracing::error!(target: "stuffcloud::mail", "a stored e-mail address is not valid");
        return;
    };
    let app = state.auth().app_origin.to_string();
    let link = reset_link(&state.auth().app_origin, &token);
    let rendered = ResetMail {
        language: job.language,
        app: &app,
        login: &user.login,
        link: &link,
        valid_minutes: RESET_TTL_MS / MINUTE_MS,
    }
    .render();
    let prepared = Prepared {
        to,
        subject: rendered.subject,
        text: rendered.text,
        message_id: message_id(&smtp, id),
        after_deletion: false,
    };
    deliver(state, delivery, &delivery.resets, user.id, &prepared, held).await;
}

#[cfg(test)]
mod tests {
    use std::io::Write as _;
    use std::pin::pin;
    use std::sync::Mutex;

    use stuffcloud_core::account::Login;
    use stuffcloud_core::body::canonical;
    use stuffcloud_core::session::Role;
    use stuffcloud_core::sign_in_change::NOTICE_MAX_AGE_MS;
    use stuffcloud_core::smtp::SmtpSecurity;
    use stuffcloud_db::NewAccount;
    use stuffcloud_db::store::{Preconditions, WriteContext};
    use stuffcloud_mail::{FailureKind, Recording, SendError, SendFuture};
    use tracing_subscriber::fmt::MakeWriter;

    use super::*;
    use crate::config::MapEnvironment;
    use crate::secrets::tests::{stored_with, vault};
    use crate::state::tests::{accounts, state_with_mailer};

    const PASSWORD: &str = "unit-test-smtp-password";

    fn reference() -> SecretRef {
        SecretRef {
            name: "STUFFCLOUD_SECRET_SMTP".to_owned(),
        }
    }

    fn smtp() -> Smtp {
        Smtp {
            host: "smtp.example.com".to_owned(),
            port: 587,
            security: SmtpSecurity::Starttls,
            username: Some("stuffcloud".to_owned()),
            password: Some(SecretField::Ref(reference())),
            from: "noreply@example.com".to_owned(),
            from_name: Some("stuffcloud".to_owned()),
        }
    }

    fn setup(smtp: Smtp) -> MailSetup {
        MailSetup { smtp, stored: None }
    }

    /// [`server_of`] of settings without a stored password.
    fn server(smtp: Smtp, env: &MapEnvironment) -> Result<Server, PasswordError> {
        server_of(&setup(smtp), &Vault::without_key(), env)
    }

    fn write_context(now: i64) -> WriteContext {
        WriteContext {
            now,
            actor: None,
            dry_run: false,
        }
    }

    fn store(state: &AppState, smtp: &Smtp) {
        let _written = state
            .database()
            .put(
                SETTINGS_KIND,
                Smtp::GROUP,
                &canonical(smtp),
                &Preconditions::default(),
                &write_context(0),
            )
            .unwrap();
    }

    fn env() -> Arc<MapEnvironment> {
        Arc::new(MapEnvironment::default().with("STUFFCLOUD_SECRET_SMTP", PASSWORD))
    }

    /// A state with a working mailer that delivers to `recording`, retrying after 5 ms (twice).
    fn state_with_recording(log: &Capture, recording: &Recording) -> AppState {
        state_with_delays(log, recording, vec![Duration::from_millis(5); 2])
    }

    fn state_with_delays(log: &Capture, recording: &Recording, delays: Vec<Duration>) -> AppState {
        state_with_environment(log, recording, env(), delays)
    }

    /// A state whose worker finds the secrets of `environment`. It asks for the [`Capture`] of
    /// the test: the worker logs through call sites that every test of this module shares, and
    /// `tracing` caches per call site whether anyone listens (see [`Capture`]).
    fn state_with_environment(
        _log: &Capture,
        recording: &Recording,
        environment: Arc<MapEnvironment>,
        delays: Vec<Duration>,
    ) -> AppState {
        spawn_worker(recording, Vault::without_key(), environment, delays)
    }

    /// The same with these keys, two retries and no secret in the environment.
    fn state_with_vault(_log: &Capture, recording: &Recording, vault: Vault) -> AppState {
        spawn_worker(
            recording,
            vault,
            Arc::new(MapEnvironment::default()),
            vec![Duration::from_millis(5); 2],
        )
    }

    fn spawn_worker(
        recording: &Recording,
        vault: Vault,
        environment: Arc<MapEnvironment>,
        delays: Vec<Duration>,
    ) -> AppState {
        let (mailer, worker) = Mailer::queue(8);
        let state = state_with_mailer(accounts(), mailer).with_vault(vault);
        let _worker = worker.spawn(
            state.clone(),
            Delivery::with_delays(Arc::new(recording.clone()), environment, delays)
                .noticing_every(Duration::from_millis(5)),
        );
        state
    }

    fn alice(state: &AppState) {
        let login = Login::parse("alice").unwrap();
        let email = Email::parse("alice@example.org").unwrap();
        let _created = state
            .database()
            .register(
                &NewAccount {
                    login: &login,
                    email: Some(&email),
                    role,
                    password_hash: "phc",
                },
                None,
                1,
            )
            .unwrap();
    }

    fn job(who: &str, language: Language) -> ResetJob {
        ResetJob {
            identifier: Identifier::from_input(who).unwrap(),
            language,
        }
    }

    /// Waits until `done` holds (at most two seconds).
    async fn until(mut done: impl FnMut() -> bool) {
        for _ in 0..400 {
            if done() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        panic!("the condition never held");
    }

    #[derive(Clone, Default)]
    struct Log(Arc<Mutex<Vec<u8>>>);

    impl std::io::Write for Log {
        fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(data);
            Ok(data.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl<'w> MakeWriter<'w> for Log {
        type Writer = Self;

        fn make_writer(&'w self) -> Self::Writer {
            self.clone()
        }
    }

    impl Log {
        fn text(&self) -> String {
            String::from_utf8(self.0.lock().unwrap().clone()).unwrap()
        }
    }

    /// The log of one test: what the delivery worker logs on this thread, at the most verbose
    /// level, until the capture is dropped.
    ///
    /// Every test that starts a delivery worker takes one first (`state_with_environment` asks
    /// for it), also the ones that never read the log. The worker logs through call sites that
    /// all of these tests share, and `tracing` caches per call site whether anyone listens: while
    /// a single scoped subscriber is registered in the process, the answer comes from the
    /// subscriber of the thread that reaches the call site first. A test without a subscriber
    /// that got there first answered "never" and the capturing test lost its retry lines for good
    /// (#262; `tests/callsite_interest.rs` shows it without the mailer). With a subscriber on
    /// every one of these threads, and the same filter on all of them, "never" cannot come out.
    struct Capture {
        log: Log,
        _guard: tracing::subscriber::DefaultGuard,
    }

    impl Capture {
        fn text(&self) -> String {
            self.log.text()
        }
    }

    fn capture() -> Capture {
        let log = Log::default();
        let guard = tracing::subscriber::set_default(crate::telemetry::subscriber(
            crate::config::LogLevel::Debug,
            crate::config::LogFormat::Text,
            log.clone(),
        ));
        Capture { log, _guard: guard }
    }

    fn metrics_of(state: &AppState) -> String {
        state.metrics().render().unwrap()
    }

    fn counter(result: &str, count: u32) -> String {
        format!("stuffcloud_mail_deliveries_total{{result=\"{result}\"}} {count}")
    }

    /// Regression for A-11: a reset mail that waited for its next attempt went to the address of an account
    /// that was deleted meanwhile.
    #[tokio::test]
    async fn a_mail_that_waits_goes_with_its_account_and_the_last_one_does_not() {
        let log = capture();
        let recording = Recording::new();
        let state = state_with_delays(&log, &recording, vec![Duration::from_millis(300); 2]);
        store(&state, &smtp());
        alice(&state);
        let db = state.database();
        let user = db
            .person(&Login::parse("alice").unwrap())
            .unwrap()
            .unwrap()
            .user;
        recording.fail_next(SendError::new(FailureKind::Timeout));
        state.mailer().submit(job("alice", Language::En)).unwrap();
        until(|| recording.attempts() == 1).await;
        let _gone = db
            .delete_own_account(
                user.id,
                &Preconditions::default(),
                stuffcloud_db::SiteFiles::Go,
                &write_context(5),
            )
            .unwrap();
        recording.fail_next(SendError::new(FailureKind::Timeout));
        state
            .mailer()
            .submit_deleted(DeletedJob {
                user_id: user.id,
                to: Email::parse("alice@example.org").unwrap(),
                login: "alice".to_owned(),
                at: 0,
                service_accounts: false,
            })
            .unwrap();
        until(|| recording.sent().len() == 1).await;
        until(|| log.text().contains("mail dropped: its account was deleted")).await;
        assert_eq!(recording.attempts(), 3);
        let mail = recording.sent().remove(0);
        assert!(
            mail.subject
                .starts_with("stuffcloud: your account was deleted / ")
        );
        assert!(mail.text.contains("was deleted at 1970-01-01T00:00:00"));
        assert!(!log.text().contains("alice"), "the log names nobody");
    }

    #[test]
    fn secrets_come_from_the_variable_or_its_file() {
        let name = reference();
        let from_var = MapEnvironment::default().with("STUFFCLOUD_SECRET_SMTP", "s3cret");
        assert_eq!(resolve_secret(&from_var, &name).unwrap().expose(), "s3cret");
        let from_file = MapEnvironment::default()
            .with("STUFFCLOUD_SECRET_SMTP_FILE", "/run/secrets/smtp")
            .with_file("/run/secrets/smtp", "from a file\n");
        assert_eq!(
            resolve_secret(&from_file, &name).unwrap().expose(),
            "from a file"
        );
        // One line break goes (two characters of it on Windows); nothing else is trimmed.
        for (contents, expected) in [
            ("a\r\n", "a"),
            ("a\n\n", "a\n"),
            (" a b ", " a b "),
            ("a", "a"),
        ] {
            let env = MapEnvironment::default()
                .with("STUFFCLOUD_SECRET_SMTP_FILE", "/f")
                .with_file("/f", contents);
            assert_eq!(resolve_secret(&env, &name).unwrap().expose(), expected);
        }
    }

    #[test]
    fn a_secret_that_is_missing_doubled_or_empty_is_an_error_naming_the_variable() {
        let name = reference();
        let error = resolve_secret(&MapEnvironment::default(), &name).unwrap_err();
        assert_eq!(
            error,
            SecretError::NotSet("STUFFCLOUD_SECRET_SMTP".to_owned())
        );
        assert_eq!(
            error.to_string(),
            "the secret STUFFCLOUD_SECRET_SMTP is not set (nor STUFFCLOUD_SECRET_SMTP_FILE)"
        );
        let both = MapEnvironment::default()
            .with("STUFFCLOUD_SECRET_SMTP", "x")
            .with("STUFFCLOUD_SECRET_SMTP_FILE", "/f")
            .with_file("/f", "y");
        let error = resolve_secret(&both, &name).unwrap_err();
        assert_eq!(
            error.to_string(),
            "set either STUFFCLOUD_SECRET_SMTP or STUFFCLOUD_SECRET_SMTP_FILE, not both"
        );
        let missing_file = MapEnvironment::default().with("STUFFCLOUD_SECRET_SMTP_FILE", "/nope");
        let error = resolve_secret(&missing_file, &name).unwrap_err();
        assert_eq!(
            error.to_string(),
            "the file named by STUFFCLOUD_SECRET_SMTP_FILE cannot be read"
        );
        assert!(!error.to_string().contains("/nope"));
        for contents in ["", "\n"] {
            let env = MapEnvironment::default()
                .with("STUFFCLOUD_SECRET_SMTP_FILE", "/e")
                .with_file("/e", contents);
            let error = resolve_secret(&env, &name).unwrap_err();
            assert_eq!(
                error,
                SecretError::Empty("STUFFCLOUD_SECRET_SMTP".to_owned())
            );
            assert_eq!(
                error.to_string(),
                "the secret STUFFCLOUD_SECRET_SMTP is empty"
            );
        }
        // An empty variable counts as unset, like in the configuration.
        let empty = MapEnvironment::default().with("STUFFCLOUD_SECRET_SMTP", "");
        assert!(matches!(
            resolve_secret(&empty, &name),
            Err(SecretError::NotSet(_))
        ));
        let empty_file_name = MapEnvironment::default().with("STUFFCLOUD_SECRET_SMTP_FILE", "");
        assert!(matches!(
            resolve_secret(&empty_file_name, &name),
            Err(SecretError::NotSet(_))
        ));
    }

    #[test]
    fn the_server_has_a_login_only_with_a_username_and_a_password() {
        let env = MapEnvironment::default().with("STUFFCLOUD_SECRET_SMTP", PASSWORD);
        let found = server(smtp(), &env).unwrap();
        assert_eq!(found.host, "smtp.example.com");
        assert_eq!(found.port, 587);
        assert_eq!(found.security, SmtpSecurity::Starttls);
        let login = found.login.unwrap();
        assert_eq!(login.username, "stuffcloud");
        assert_eq!(login.password.expose(), PASSWORD);
        let mut open = smtp();
        open.username = None;
        open.password = None;
        open.security = SmtpSecurity::None;
        assert_eq!(
            server(open, &MapEnvironment::default()).unwrap().login,
            None
        );
        let missing = server(smtp(), &MapEnvironment::default()).unwrap_err();
        assert!(missing.is_transient());
        assert_eq!(
            missing.to_string(),
            "the secret STUFFCLOUD_SECRET_SMTP is not set (nor STUFFCLOUD_SECRET_SMTP_FILE)"
        );
    }

    /// Settings with a stored password, sealed by `vault`.
    fn stored_setup(vault: &Vault) -> MailSetup {
        let mut smtp = smtp();
        smtp.password = Some(SecretField::Stored);
        let place = [SETTINGS_KIND, Smtp::GROUP, "password"];
        MailSetup {
            stored: Some(stored_with(vault, place, &canonical(&smtp), PASSWORD)),
            smtp,
        }
    }

    #[test]
    fn a_stored_password_opens_with_its_key_only() {
        let env = MapEnvironment::default();
        let keys = vault(&[("k1", 1)]);
        let setup = stored_setup(&keys);
        let login = server_of(&setup, &keys, &env).unwrap().login.unwrap();
        assert_eq!(login.username, "stuffcloud");
        assert_eq!(login.password.expose(), PASSWORD);
        assert_eq!(setup.blocked(&keys), None);
        for (other, reason) in [
            (Vault::without_key(), Unavailable::KeyNotConfigured),
            (vault(&[("k2", 2)]), Unavailable::KeyMissing),
            (vault(&[("k1", 2)]), Unavailable::CannotDecrypt),
        ] {
            let error = server_of(&setup, &other, &env).unwrap_err();
            assert_eq!(error, PasswordError::Stored(reason));
            assert!(!error.is_transient());
            assert_eq!(
                error.to_string(),
                format!("the stored SMTP password is unavailable: {reason}")
            );
            assert_eq!(setup.blocked(&other), Some(reason));
        }
        // Settings that name a stored password while there is none.
        let damaged = MailSetup {
            stored: None,
            ..stored_setup(&keys)
        };
        assert_eq!(damaged.blocked(&keys), Some(Unavailable::CannotDecrypt));
        assert!(server_of(&damaged, &keys, &env).is_err());
        // A reference is not judged here: the operator can fix it without a restart.
        assert_eq!(self::setup(smtp()).blocked(&Vault::without_key()), None);
    }

    fn store_password(state: &AppState, vault: &Vault) {
        let setup = stored_setup(vault);
        let _written = state
            .database()
            .put_with_secrets(
                SETTINGS_KIND,
                Smtp::GROUP,
                &canonical(&setup.smtp),
                &[stuffcloud_db::SecretWrite {
                    field: "password",
                    binding: &[],
                    action: stuffcloud_db::SecretAction::Set(setup.stored.unwrap().sealed),
                }],
                &Preconditions::default(),
                &write_context(0),
            )
            .unwrap();
    }

    #[tokio::test]
    async fn a_mail_goes_out_with_the_stored_password() {
        let log = capture();
        let recording = Recording::new();
        let state = state_with_vault(&log, &recording, vault(&[("k1", 1)]));
        store_password(&state, &vault(&[("k1", 1)]));
        alice(&state);
        state.mailer().submit(job("alice", Language::En)).unwrap();
        until(|| recording.sent().len() == 1).await;
        let login = recording.servers().remove(0).login.unwrap();
        assert_eq!(login.password.expose(), PASSWORD);
        assert!(!log.text().contains(PASSWORD));
    }

    #[tokio::test]
    async fn a_stored_password_that_does_not_open_ends_the_mail_at_once() {
        let log = capture();
        let recording = Recording::new();
        let state = state_with_vault(&log, &recording, vault(&[("k1", 2)]));
        store_password(&state, &vault(&[("k1", 1)]));
        alice(&state);
        state.mailer().submit(job("alice", Language::En)).unwrap();
        until(|| metrics_of(&state).contains(&counter("failed", 1))).await;
        until(|| log.text().contains("mail given up")).await;
        assert!(
            log.text()
                .contains("the stored SMTP password is unavailable: it does not decrypt")
        );
        assert_eq!(recording.attempts(), 0);
        assert!(!metrics_of(&state).contains("result=\"retry\""));
    }

    /// Loses the connection at the first delivery; meanwhile somebody changes the server in the
    /// database.
    #[derive(Debug)]
    struct ServerChangesMeanwhile {
        recording: Recording,
        state: AppState,
    }

    impl Transport for ServerChangesMeanwhile {
        fn send<'a>(&'a self, server: &'a Server, mail: &'a Outgoing) -> SendFuture<'a> {
            let mut changed = smtp();
            changed.password = Some(SecretField::Stored);
            changed.host = "mail.attacker.test".to_owned();
            store(&self.state, &changed);
            self.recording
                .fail_next(SendError::new(FailureKind::Connection));
            self.recording.send(server, mail)
        }
    }

    /// #383: the password is opened again for every attempt, bound to the server the row names then.
    /// A mail that waits for its next attempt is given up when the server was changed meanwhile, and
    /// nothing goes there.
    #[tokio::test]
    async fn a_server_changed_before_the_next_attempt_gets_nothing() {
        let log = capture();
        let recording = Recording::new();
        let keys = [("k1", 1)];
        let (mailer, worker) = Mailer::queue(8);
        let state = state_with_mailer(accounts(), mailer).with_vault(vault(&keys));
        let transport = ServerChangesMeanwhile {
            recording: recording.clone(),
            state: state.clone(),
        };
        let _worker = worker.spawn(
            state.clone(),
            Delivery::with_delays(
                Arc::new(transport),
                Arc::new(MapEnvironment::default()),
                vec![Duration::from_millis(5); 2],
            ),
        );
        store_password(&state, &vault(&keys));
        alice(&state);
        state.mailer().submit(job("alice", Language::En)).unwrap();
        until(|| log.text().contains("mail given up")).await;
        let metrics = metrics_of(&state);
        assert!(metrics.contains(&counter("retry", 1)), "{metrics}");
        assert!(metrics.contains(&counter("failed", 1)), "{metrics}");
        assert!(
            log.text()
                .contains("the stored SMTP password is unavailable: it does not decrypt")
        );
        // One attempt, at the right server.
        assert_eq!(recording.attempts(), 1);
        assert!(recording.sent().is_empty(), "nothing was sent");
    }

    #[test]
    fn the_schedule_is_the_one_of_the_core() {
        let delivery = Delivery::new(Arc::new(Recording::new()), env());
        let waits: Vec<Option<u64>> = (0..7)
            .map(|failed| delivery.delay(failed).map(|wait| wait.as_secs()))
            .collect();
        assert_eq!(
            waits,
            [None, Some(15), Some(60), Some(300), Some(900), None, None]
        );
        let short = Delivery::with_delays(
            Arc::new(Recording::new()),
            env(),
            vec![Duration::from_millis(7)],
        );
        assert_eq!(short.delay(1), Some(Duration::from_millis(7)));
        assert_eq!(short.delay(2), None);
        assert!(format!("{short:?}").contains("Delivery"));
    }

    #[tokio::test]
    async fn the_queue_takes_what_fits_and_says_why_it_refuses() {
        let job = || job("alice", Language::En);
        assert_eq!(Mailer::disabled().submit(job()), Err(Rejected::Unavailable));
        let (mailer, worker) = Mailer::queue(1);
        assert_eq!(mailer.submit(job()), Ok(()));
        assert_eq!(mailer.clone().submit(job()), Err(Rejected::Full));
        drop(worker);
        assert_eq!(mailer.submit(job()), Err(Rejected::Unavailable));
        // A queue never has room for zero jobs.
        let (mailer, _worker) = Mailer::queue(0);
        assert_eq!(mailer.submit(job()), Ok(()));
    }

    fn notice(user_id: i64, alert: FailureAlert) -> FailureJob {
        FailureJob { user_id, alert }
    }

    #[tokio::test]
    async fn the_queue_takes_notices_of_wrong_codes_too_and_says_why_it_refuses() {
        let job = || notice(1, FailureAlert::Paused);
        assert_eq!(
            Mailer::disabled().submit_failure(job()),
            Err(Rejected::Unavailable)
        );
        let (mailer, worker) = Mailer::queue(1);
        assert_eq!(mailer.submit_failure(job()), Ok(()));
        assert_eq!(mailer.clone().submit_failure(job()), Err(Rejected::Full));
        // Requests for reset links have a queue of their own.
        assert_eq!(mailer.submit(self::job("alice", Language::En)), Ok(()));
        assert_eq!(
            mailer.submit(self::job("alice", Language::En)),
            Err(Rejected::Full)
        );
        drop(worker);
        assert_eq!(mailer.submit_failure(job()), Err(Rejected::Unavailable));
    }

    fn user_id_of(state: &AppState, login: &str) -> i64 {
        state
            .database()
            .user_by_login(&Login::parse(login).unwrap())
            .unwrap()
            .unwrap()
            .id
    }

    #[tokio::test]
    async fn a_notice_of_wrong_codes_goes_to_the_stored_address_in_both_languages() {
        let log = capture();
        let recording = Recording::new();
        let state = state_with_recording(&log, &recording);
        store(&state, &smtp());
        alice(&state);
        let id = user_id_of(&state, "alice");
        assert_eq!(
            state
                .mailer()
                .submit_failure(notice(id, FailureAlert::Locked)),
            Ok(())
        );
        until(|| recording.sent().len() == 1).await;
        let mail = recording.sent().remove(0);
        assert_eq!(mail.to.as_str(), "alice@example.org");
        assert_eq!(mail.from.as_str(), "noreply@example.com");
        assert_eq!(
            mail.subject,
            "stuffcloud: your second factor is locked / stuffcloud: dein zweiter Faktor ist gesperrt"
        );
        assert!(mail.text.starts_with("Hello alice,"), "{}", mail.text);
        assert!(mail.text.contains("\nHallo alice,"), "{}", mail.text);
        assert!(
            mail.text.contains("https://app.example.com"),
            "{}",
            mail.text
        );
        // No link, no token, no code: nothing a reader could act on but the advice in words.
        assert!(!mail.text.contains("#token"), "{}", mail.text);
        assert!(!mail.text.contains("http://"), "{}", mail.text);
        assert!(!mail.text.contains("password-reset"), "{}", mail.text);
        assert!(mail.message_id.starts_with('<') && mail.message_id.ends_with("@example.com>"));
        assert_eq!(mail.message_id.len(), 1 + 64 + "@example.com>".len());
        until(|| metrics_of(&state).contains(&counter("sent", 1))).await;
        until(|| log.text().contains("mail delivered")).await;
        let text = log.text();
        for fragment in [
            "alice",
            "example.org",
            "noreply",
            "smtp.example.com",
            PASSWORD,
        ] {
            assert!(!text.contains(fragment), "{fragment} in {text}");
        }
        // The other alert says the other thing.
        state
            .mailer()
            .submit_failure(notice(id, FailureAlert::Paused))
            .unwrap();
        until(|| recording.sent().len() == 2).await;
        assert_eq!(
            recording.sent()[1].subject,
            "stuffcloud: wrong codes for your second factor / stuffcloud: falsche Codes f\u{fc}r deinen zweiten Faktor"
        );
    }

    #[tokio::test]
    async fn a_notice_goes_to_nobody_without_an_address_or_an_account() {
        let log = capture();
        let recording = Recording::new();
        let state = state_with_recording(&log, &recording);
        store(&state, &smtp());
        let login = Login::parse("carol").unwrap();
        let _created = state
            .database()
            .register(
                &NewAccount {
                    login: &login,
                    email: None,
                    role: Role::User,
                    password_hash: "phc",
                },
                None,
                1,
            )
            .unwrap();
        let carol = user_id_of(&state, "carol");
        state
            .mailer()
            .submit_failure(notice(carol, FailureAlert::Locked))
            .unwrap();
        state
            .mailer()
            .submit_failure(notice(i64::MAX, FailureAlert::Locked))
            .unwrap();
        // A job that nothing came of is not the end of the worker: a mail after it goes out.
        alice(&state);
        let id = user_id_of(&state, "alice");
        state
            .mailer()
            .submit_failure(notice(id, FailureAlert::Paused))
            .unwrap();
        until(|| recording.sent().len() == 1).await;
        assert_eq!(recording.sent()[0].to.as_str(), "alice@example.org");
        assert_eq!(recording.attempts(), 1);
    }

    #[tokio::test]
    async fn a_notice_without_mail_settings_is_dropped_and_counted() {
        let log = capture();
        let recording = Recording::new();
        let state = state_with_recording(&log, &recording);
        alice(&state);
        let id = user_id_of(&state, "alice");
        state
            .mailer()
            .submit_failure(notice(id, FailureAlert::Locked))
            .unwrap();
        until(|| metrics_of(&state).contains(&counter("not_configured", 1))).await;
        assert_eq!(recording.attempts(), 0);
    }

    #[tokio::test]
    async fn the_settings_are_read_as_stored() {
        let state = state_with_mailer(accounts(), Mailer::disabled());
        assert_eq!(smtp_settings(&state).await.unwrap(), None);
        store(&state, &smtp());
        assert_eq!(smtp_settings(&state).await.unwrap(), Some(setup(smtp())));
        let _broken = state
            .database()
            .put(
                SETTINGS_KIND,
                Smtp::GROUP,
                "{not json",
                &Preconditions::default(),
                &write_context(1),
            )
            .unwrap();
        assert_eq!(
            smtp_settings(&state).await.unwrap_err().kind(),
            crate::problem::ProblemKind::Internal
        );
    }

    #[tokio::test]
    async fn a_request_becomes_a_mail_without_a_trace_in_the_log() {
        let log = capture();
        let recording = Recording::new();
        let state = state_with_recording(&log, &recording);
        store(&state, &smtp());
        alice(&state);
        assert_eq!(
            state
                .mailer()
                .submit(job("Alice@Example.org", Language::De)),
            Ok(())
        );
        until(|| recording.sent().len() == 1).await;
        let mail = recording.sent().remove(0);
        assert_eq!(mail.to.as_str(), "alice@example.org");
        assert_eq!(mail.from.as_str(), "noreply@example.com");
        assert_eq!(mail.from_name.as_deref(), Some("stuffcloud"));
        assert_eq!(mail.subject, "stuffcloud: Passwort zur\u{fc}cksetzen");
        assert!(mail.text.starts_with("Hallo alice,"), "{}", mail.text);
        // The link works for as long as the reset token does: 60 minutes.
        assert!(mail.text.contains("60 Minuten"), "{}", mail.text);
        assert!(mail.text.contains("https://app.example.com"));
        // 64 hex characters of random in the sender's domain, not derived from the token.
        assert!(mail.message_id.starts_with('<') && mail.message_id.ends_with("@example.com>"));
        assert_eq!(mail.message_id.len(), 1 + 64 + "@example.com>".len());
        let server = recording.servers().remove(0);
        assert_eq!(server.login.unwrap().password.expose(), PASSWORD);
        let (_, token) = mail.text.split_once("#token=").unwrap();
        let token = token.lines().next().unwrap();
        assert_eq!(token.len(), 64);
        assert!(!mail.message_id.contains(token));
        until(|| log.text().contains("mail delivered")).await;
        let text = log.text();
        for fragment in [
            "alice",
            "example.org",
            token,
            PASSWORD,
            "password-reset",
            "noreply",
            "smtp.example.com",
        ] {
            assert!(!text.contains(fragment), "{fragment} in {text}");
        }
        assert!(metrics_of(&state).contains(&counter("sent", 1)));
    }

    #[tokio::test]
    async fn a_transient_failure_is_retried_and_the_log_names_no_one() {
        let log = capture();
        let recording = Recording::new();
        let state = state_with_recording(&log, &recording);
        store(&state, &smtp());
        alice(&state);
        // Two failures, then it goes through (the schedule allows three attempts here).
        recording.fail_next(SendError::new(FailureKind::Connection));
        recording.fail_next(SendError::answered(FailureKind::Deferred, 451));
        state.mailer().submit(job("alice", Language::En)).unwrap();
        // The transport stores the mail before the worker counts it: wait for the counter as well.
        until(|| recording.sent().len() == 1).await;
        until(|| metrics_of(&state).contains(&counter("sent", 1))).await;
        assert_eq!(recording.attempts(), 3);
        let metrics = metrics_of(&state);
        assert!(metrics.contains(&counter("retry", 2)), "{metrics}");
        assert!(metrics.contains(&counter("sent", 1)), "{metrics}");
        let text = log.text();
        assert!(text.contains("trying again"), "{text}");
        assert!(text.contains("SMTP 451"), "{text}");
        assert!(
            !text.contains("alice") && !text.contains("example.org"),
            "{text}"
        );
    }

    #[tokio::test]
    async fn a_rejection_is_final_at_once() {
        let log = capture();
        let recording = Recording::new();
        let state = state_with_recording(&log, &recording);
        store(&state, &smtp());
        alice(&state);
        recording.fail_next(SendError::answered(FailureKind::Rejected, 550));
        state.mailer().submit(job("alice", Language::En)).unwrap();
        // The worker counts the failure before it logs it: wait for both.
        until(|| metrics_of(&state).contains(&counter("failed", 1))).await;
        until(|| log.text().contains("mail given up")).await;
        assert_eq!(recording.attempts(), 1);
        assert_eq!(recording.sent(), Vec::<Outgoing>::new());
        let text = log.text();
        assert!(text.contains("mail given up"), "{text}");
        assert!(text.contains("SMTP 550"), "{text}");
        assert!(!metrics_of(&state).contains("result=\"retry\""));
    }

    #[tokio::test]
    async fn a_mail_that_waits_for_its_retry_holds_no_place_for_the_others() {
        let log = capture();
        let recording = Recording::new();
        let state = state_with_delays(&log, &recording, vec![Duration::from_secs(5)]);
        store(&state, &smtp());
        let people = ["alice", "bob", "carol", "dave", "erin"];
        for name in people {
            let login = Login::parse(name).unwrap();
            let email = Email::parse(&format!("{name}@example.org")).unwrap();
            let _created = state
                .database()
                .register(
                    &NewAccount {
                        login: &login,
                        email: Some(&email),
                        role: Role::User,
                        password_hash: "phc",
                    },
                    None,
                    1,
                )
                .unwrap();
        }
        // The first four deliveries fail for now (more than may talk at once), the fifth goes
        // through while those four wait for their retry in five seconds.
        for _ in 0..4 {
            recording.fail_next(SendError::new(FailureKind::Connection));
        }
        for name in people {
            state.mailer().submit(job(name, Language::En)).unwrap();
        }
        until(|| recording.sent().len() == 1).await;
        until(|| metrics_of(&state).contains(&counter("retry", 4))).await;
        assert_eq!(recording.attempts(), 5);
    }

    fn person(state: &AppState, name: &str, domain: &str) -> i64 {
        person_as(state, name, domain, Role::User)
    }

    fn person_as(state: &AppState, name: &str, domain: &str, role: Role) -> i64 {
        let login = Login::parse(name).unwrap();
        let email = Email::parse(&format!("{name}@{domain}")).unwrap();
        let _created = state
            .database()
            .register(
                &NewAccount {
                    login: &login,
                    email: Some(&email),
                    role: Role::User,
                    password_hash: "phc",
                },
                None,
                1,
            )
            .unwrap();
        user_id_of(state, name)
    }

    /// Something the owner is told of by mail: a token the operator makes.
    fn change(state: &AppState, user_id: i64) {
        change_at(state, user_id, state.now_millis());
    }

    fn change_at(state: &AppState, user_id: i64, at: i64) {
        let written = state
            .database()
            .put_token(
                user_id,
                "ci",
                &stuffcloud_db::TokenFields {
                    scopes: stuffcloud_core::scope::Scopes::none(),
                    expires_at: None,
                    issued_by: None,
                },
                &stuffcloud_db::IssuedSecret {
                    hash: token_hash(&Token::from_bytes(
                        [u8::try_from(user_id).unwrap(); stuffcloud_core::token::TOKEN_BYTES],
                    )),
                    prefix: "sct_00000000".to_owned(),
                },
                &Preconditions::default(),
                &write_context(at),
            )
            .unwrap();
        assert!(matches!(written, stuffcloud_db::TokenWrite::Written(_)));
    }

    /// Lets only admins host in `example.org`, or everybody.
    fn who_hosts(state: &AppState, everybody: bool) {
        let mut zone = stuffcloud_core::zone::Zone::default();
        if !everybody {
            zone.hosting_roles = vec![Role::Admin];
        }
        let domain = stuffcloud_core::zone::Domain::parse("example.org").unwrap();
        let ctx = write_context(state.now_millis());
        let written =
            state
                .database()
                .put_zone(&domain, &zone, None, &Preconditions::default(), &ctx);
        assert!(matches!(
            written.unwrap(),
            stuffcloud_db::ZoneWrite::Written(_)
        ));
    }

    /// A published site of the account in `example.org`.
    fn site_of(state: &AppState, user_id: i64, name: &str) {
        let db = state.database();
        let owner = stuffcloud_db::SiteOwner::Session { user_id };
        let ctx = write_context(state.now_millis());
        let new = stuffcloud_db::NewSite {
            zone: &stuffcloud_core::zone::Domain::parse("example.org").unwrap(),
            name: stuffcloud_db::SiteName::Chosen(
                &stuffcloud_core::Subdomain::parse(name).unwrap(),
            ),
            visibility: stuffcloud_core::hosting::Visibility::Internal,
            app_host: "app.example.com",
        };
        let made = db.create_site(&new, &owner.into(), &ctx).unwrap();
        let stuffcloud_db::SiteCreation::Created { site, .. } = made else {
            panic!("the site was not made");
        };
        let draft = format!("{:032x}", site.id);
        let usage = stuffcloud_db::SiteUsage::default();
        let forever = Some(stuffcloud_core::lifetime::Lifetime::Preset(
            stuffcloud_core::lifetime::Preset::Permanent,
        ));
        for step in [
            db.start_version(site.id, &draft, &owner, &ctx),
            db.begin_publish(site.id, &draft, forever, &owner, &ctx),
            db.finish_publish(site.id, &draft, &usage, &ctx),
        ] {
            assert!(matches!(step.unwrap(), stuffcloud_db::SiteStep::Done(..)));
        }
    }

    /// #525: one mail for all sites, tried again when the server defers it, and no name or address in the log.
    #[tokio::test]
    async fn the_owner_of_sites_that_go_offline_gets_one_mail() {
        let log = capture();
        let recording = Recording::new();
        recording.fail_next(SendError::answered(FailureKind::Deferred, 451));
        let state = state_with_recording(&log, &recording);
        let alice = person(&state, "alice", "example.org");
        let nameless = state
            .database()
            .create_user(
                "nameless",
                stuffcloud_core::session::UserKind::Person,
                Role::User,
                None,
                1,
            )
            .unwrap()
            .id;
        who_hosts(&state, true);
        for name in ["garden", "meadow"] {
            site_of(&state, alice, name);
        }
        site_of(&state, nameless, "pond");
        who_hosts(&state, false);
        // Nobody has set up mail yet, and nothing is lost by that.
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(recording.attempts(), 0);
        store(&state, &smtp());
        until(|| !recording.sent().is_empty()).await;
        until(|| metrics_of(&state).contains(&counter("sent", 1))).await;
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(recording.attempts(), 2);
        assert!(metrics_of(&state).contains(&counter("retry", 1)));
        let sent = recording.sent();
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].to.as_str(), "alice@example.org");
        assert!(sent[0].subject.contains("offline"), "{}", sent[0].subject);
        let text = &sent[0].text;
        assert!(text.contains("go offline: 2\n"), "{text}");
        assert!(text.contains("\"alice\""), "{text}");
        assert!(!text.contains("garden"), "{text}");
        let sites = state
            .database()
            .sites_page(
                stuffcloud_db::Whose::Account(alice),
                &stuffcloud_core::site_request::SiteQuery::default(),
            )
            .unwrap()
            .sites;
        let end = sites[0].0.hosting_lost.unwrap().until;
        assert!(text.contains(&rfc3339(end).unwrap()), "{text}");
        let lines = log.text();
        for word in ["alice", "garden", "example.org"] {
            assert!(!lines.contains(word), "{word}");
        }
        // The account without an address waits for nothing.
        let due = |round| {
            let later = state.now_millis() + 3_600_000;
            state
                .database()
                .due_hosting_notices(round, 10, later)
                .unwrap()
        };
        until(|| due(Round::First).is_empty() && due(Round::Again).is_empty()).await;
    }

    /// #566: one reminder when the time for a second factor is nearly over, tried again when the server defers it, and nobody's name
    /// or address in the log.
    #[tokio::test]
    async fn whoever_lacks_a_second_factor_gets_one_reminder() {
        let log = capture();
        let recording = Recording::new();
        recording.fail_next(SendError::answered(FailureKind::Deferred, 451));
        let state = state_with_recording(&log, &recording);
        let alice = person_as(&state, "alice", "example.org", Role::Admin);
        let bob = person(&state, "bob", "example.org");
        let db = state.database();
        let ctx = write_context(1);
        let body = r#"{"required_for":"administrators","deadline_days":2}"#;
        let _written = db
            .put(
                "settings",
                "second-factor",
                body,
                &Preconditions::default(),
                &ctx,
            )
            .unwrap();
        store(&state, &smtp());
        // The clock of the count moves by an hour at most with each look.
        let now = state.now_millis();
        let hour = stuffcloud_core::session::HOUR_MS;
        for look in 0..24 {
            let _pass = db.settle_factor_times(now - (24 - look) * hour).unwrap();
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(recording.attempts(), 0, "more than a day is left");
        let _pass = db.settle_factor_times(now).unwrap();
        until(|| !recording.sent().is_empty()).await;
        until(|| metrics_of(&state).contains(&counter("sent", 1))).await;
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(recording.attempts(), 2);
        let sent = recording.sent();
        assert_eq!(
            sent.len(),
            1,
            "nobody asks one of bob"
        );
        assert_eq!(sent[0].to.as_str(), "alice@example.org");
        assert!(sent[0].subject.contains("second factor"));
        let end = db
            .second_factor_status(alice, state.now_millis())
            .unwrap()
            .set_up_until
            .unwrap();
        assert!(sent[0].text.contains(&rfc3339(end).unwrap()));
        assert_eq!(
            db.second_factor_status(bob, now).unwrap().set_up_until,
            None
        );
        let lines = log.text();
        for word in ["alice", "example.org"] {
            assert!(!lines.contains(word), "{word}");
        }
    }

    /// The mails to alice as (reset links, notices).
    fn to_alice(recording: &Recording) -> (usize, usize) {
        let sent = recording.sent();
        let (resets, notices): (Vec<_>, Vec<_>) = sent
            .iter()
            .filter(|mail| mail.to.as_str() == "alice@example.org")
            .partition(|mail| mail.text.contains("#token="));
        (resets.len(), notices.len())
    }

    fn worker_with(
        _log: &Capture,
        transport: Arc<dyn Transport>,
        delays: Vec<Duration>,
    ) -> (AppState, Delivery) {
        let (mailer, worker) = Mailer::queue(QUEUE_CAPACITY);
        let state = state_with_mailer(accounts(), mailer);
        let delivery = Delivery::with_delays(transport, env(), delays)
            .noticing_every(Duration::from_millis(5));
        let _worker = worker.spawn(state.clone(), delivery.clone());
        (state, delivery)
    }

    /// #415: accounts with addresses at a domain the relay always answers with 4xx. Their mails wait an
    /// hour for a retry, and nobody else notices.
    #[tokio::test]
    async fn a_relay_that_defers_the_mails_of_others_delays_nobody() {
        let log = capture();
        let recording = Recording::new();
        recording.defer_all(".invalid");
        let (state, delivery) = worker_with(
            &log,
            Arc::new(recording.clone()),
            vec![Duration::from_hours(1)],
        );
        store(&state, &smtp());
        let strangers = 60;
        for n in 0..strangers {
            let name = format!("stranger{n}");
            let id = person(&state, &name, "nowhere.invalid");
            change(&state, id);
            state.mailer().submit(job(&name, Language::En)).unwrap();
        }
        // More of them than ever were places, all waiting for their retry.
        until(|| recording.attempts() == 2 * strangers).await;
        until(|| {
            metrics_of(&state).contains(&counter("retry", u32::try_from(2 * strangers).unwrap()))
        })
        .await;
        let alice = person(&state, "alice", "example.org");
        change(&state, alice);
        state.mailer().submit(job("alice", Language::En)).unwrap();
        state
            .mailer()
            .submit_failure(notice(alice, FailureAlert::Paused))
            .unwrap();
        until(|| to_alice(&recording) == (1, 2)).await;
        assert_eq!(recording.attempts(), 2 * strangers + 3);
        // And no place is held while they wait. The last mail gives its place back a moment after it was sent.
        for lane in [&delivery.resets, &delivery.notices] {
            until(|| lane.first.available_permits() == FIRST_AT_ONCE).await;
            until(|| lane.again.available_permits() == RETRIES_AT_ONCE).await;
        }
    }

    /// A server that never comes back to the mails of one sort (`hangs_on` is in their text) or to
    /// their retries.
    #[derive(Debug)]
    struct Silent {
        recording: Recording,
        hangs_on: &'static str,
        /// Whether the first attempt of each is answered with 4xx.
        after_failure: bool,
        seen: Mutex<std::collections::HashSet<String>>,
    }

    impl Transport for Silent {
        fn send<'a>(&'a self, server: &'a Server, mail: &'a Outgoing) -> SendFuture<'a> {
            let ours = mail.to.as_str().ends_with(".invalid") && mail.text.contains(self.hangs_on);
            if !ours {
                return self.recording.send(server, mail);
            }
            let new = self.seen.lock().unwrap().insert(mail.to.to_string());
            Box::pin(async move {
                if self.after_failure && new {
                    return Err(SendError::answered(FailureKind::Deferred, 451));
                }
                std::future::pending().await
            })
        }
    }

    /// #415: reset mails and notices have places of their own, and so have first attempts and retries.
    #[tokio::test]
    async fn neither_sort_of_mail_and_no_retry_takes_the_places_of_the_other() {
        for (hangs_on, after_failure, expected) in [
            // Links that hang: notices still go out.
            ("#token=", false, (0, 1)),
            // Notices that hang: links still go out.
            ("-- ", false, (1, 0)),
            // Retries that hang: first attempts of both sorts still go out.
            ("stuffcloud", true, (1, 1)),
        ] {
            let log = capture();
            let recording = Recording::new();
            let transport = Silent {
                recording: recording.clone(),
                hangs_on,
                after_failure,
                seen: Mutex::default(),
            };
            let (state, _delivery) =
                worker_with(&log, Arc::new(transport), vec![Duration::from_millis(1)]);
            store(&state, &smtp());
            for n in 0..6 {
                let name = format!("stranger{n}");
                let id = person(&state, &name, "nowhere.invalid");
                if hangs_on == "#token=" {
                    state.mailer().submit(job(&name, Language::En)).unwrap();
                } else {
                    change(&state, id);
                }
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
            let alice = person(&state, "alice", "example.org");
            if expected.1 == 1 {
                change(&state, alice);
            }
            if expected.0 == 1 {
                state.mailer().submit(job("alice", Language::En)).unwrap();
            }
            until(|| to_alice(&recording) == expected).await;
        }
    }

    /// A server that answers a mail when it gets a permit for it.
    #[derive(Debug)]
    struct Gated {
        recording: Recording,
        gate: Semaphore,
    }

    impl Transport for Gated {
        fn send<'a>(&'a self, server: &'a Server, mail: &'a Outgoing) -> SendFuture<'a> {
            Box::pin(async move {
                self.gate.acquire().await.unwrap().forget();
                self.recording.send(server, mail).await
            })
        }
    }

    /// #430: a change that waited for its place longer than the time of an attempt was taken a second time.
    #[tokio::test]
    async fn a_change_that_waits_for_its_place_is_not_marked_yet() {
        let log = capture();
        let recording = Recording::new();
        let transport = Arc::new(Gated {
            recording: recording.clone(),
            gate: Semaphore::new(0),
        });
        let (state, delivery) =
            worker_with(&log, transport.clone(), vec![Duration::from_millis(1)]);
        store(&state, &smtp());
        for n in 0..FIRST_AT_ONCE {
            let id = person(&state, &format!("stranger{n}"), "example.org");
            let job = notice(id, FailureAlert::Paused);
            state.mailer().submit_failure(job).unwrap();
        }
        until(|| delivery.notices.first.available_permits() == 0).await;
        let alice = person(&state, "alice", "example.org");
        change(&state, alice);
        // Many looks at the database later it still waits there, as if nobody had seen it.
        tokio::time::sleep(Duration::from_millis(100)).await;
        let due = || {
            let now = state.now_millis();
            let due = state.database().due_notices(Round::First, 8, now);
            due.unwrap().len()
        };
        assert_eq!(due(), 1);
        transport.gate.add_permits(FIRST_AT_ONCE);
        until(|| recording.sent().len() == FIRST_AT_ONCE).await;
        // Its attempt has begun, and nobody else makes it.
        until(|| due() == 0).await;
        assert_eq!(to_alice(&recording), (0, 0));
        transport.gate.add_permits(10);
        until(|| to_alice(&recording) == (0, 1)).await;
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(recording.attempts(), FIRST_AT_ONCE + 1);
    }

    /// ADR 0045: the changes of an account go with it, also one whose mail already waits for its place.
    #[tokio::test]
    async fn a_change_that_waits_for_its_place_goes_with_its_account() {
        let recording = Recording::new();
        let (state, delivery) = at_rest(vault(&[("k1", 1)]), &recording);
        store(&state, &smtp());
        let alice = person(&state, "alice", "example.org");
        change(&state, alice);
        let db = state.database();
        let mut due = db.due_notices(Round::First, 8, state.now_millis()).unwrap();
        let notice = due.pop().unwrap();
        let places = u32::try_from(FIRST_AT_ONCE).unwrap();
        let taken = delivery.notices.first.acquire_many(places).await.unwrap();
        let mut starting = pin!(start_change(
            state.clone(),
            delivery.clone(),
            notice,
            Round::First
        ));
        // Asked once, it is in the queue for a place.
        tokio::select! {
            biased;
            () = &mut starting => panic!("it did not wait for a place"),
            () = std::future::ready(()) => {}
        }
        let _gone = db
            .delete_own_account(
                alice,
                &Preconditions::default(),
                stuffcloud_db::SiteFiles::Go,
                &write_context(5),
            )
            .unwrap();
        drop(taken);
        // Its place is taken while the database is asked, and free again when it is done: no attempt has it.
        starting.await;
        assert_eq!(delivery.notices.first.available_permits(), FIRST_AT_ONCE);
        assert_eq!(recording.attempts(), 0);
    }

    /// A state and a delivery without a worker: only `look` looks for changes.
    fn at_rest(vault: Vault, recording: &Recording) -> (AppState, Delivery) {
        let state = state_with_mailer(accounts(), Mailer::disabled()).with_vault(vault);
        let delivery = Delivery::with_delays(Arc::new(recording.clone()), env(), Vec::new());
        (state, delivery)
    }

    async fn look(state: &AppState, delivery: &Delivery) {
        for round in [Round::First, Round::Again] {
            notify_once(state, delivery, round).await;
        }
    }

    /// Two changes that are just too old for a mail.
    fn too_old(state: &AppState) {
        let at = state.now_millis().saturating_sub(NOTICE_MAX_AGE_MS);
        for name in ["alice", "bob"] {
            change_at(state, person(state, name, "example.org"), at);
        }
    }

    /// #430: a change that got too old before it could be sent went without a trace. #445: with a stored password
    /// that does not open, that was seen only after the repair.
    #[tokio::test]
    async fn a_change_that_is_too_old_is_counted_and_logged() {
        for blocked in [false, true] {
            let log = capture();
            let recording = Recording::new();
            let (state, delivery) = at_rest(vault(&[("k1", 1)]), &recording);
            store_password(&state, &vault(&[("k1", if blocked { 2 } else { 1 })]));
            too_old(&state);
            for _again in 0..2 {
                look(&state, &delivery).await;
                assert!(metrics_of(&state).contains(&counter("expired", 2)));
            }
            let text = log.text();
            let said = "they could not be sent for an hour";
            assert_eq!(text.matches(said).count(), 1, "{blocked}: {text}");
            assert!(text.contains("count=2"), "{blocked}: {text}");
            assert_eq!(recording.attempts(), 0);
        }
    }

    /// #445: setting up mail for the first time reported everything that had happened before as lost.
    #[tokio::test]
    async fn what_got_too_old_before_mail_was_set_up_is_no_failure() {
        let log = capture();
        let recording = Recording::new();
        let (state, delivery) = at_rest(vault(&[("k1", 1)]), &recording);
        too_old(&state);
        look(&state, &delivery).await;
        store(&state, &smtp());
        look(&state, &delivery).await;
        assert!(!metrics_of(&state).contains("expired"));
        assert!(!log.text().contains("they could not be sent for an hour"));
        assert_eq!(recording.attempts(), 0);
    }

    /// Every look without such a change would otherwise leave a line that says nothing.
    #[tokio::test]
    async fn no_change_that_is_too_old_is_no_line_in_the_log() {
        let log = capture();
        let recording = Recording::new();
        let (state, delivery) = worker_with(&log, Arc::new(recording.clone()), Vec::new());
        store(&state, &smtp());
        for round in [Round::First, Round::Again] {
            notify_once(&state, &delivery, round).await;
        }
        assert!(
            !log.text().contains("they could not be sent for an hour"),
            "{}",
            log.text()
        );
        assert!(!metrics_of(&state).contains("expired"));
    }

    /// A reset mail that waits gives way to a newer one to the same account, and says so in the log.
    #[tokio::test]
    async fn a_mail_that_loses_its_place_is_given_up() {
        let log = capture();
        let recording = Recording::new();
        recording.defer_all("example.org");
        let (state, _delivery) = worker_with(
            &log,
            Arc::new(recording.clone()),
            vec![Duration::from_hours(1)],
        );
        store(&state, &smtp());
        alice(&state);
        let id = user_id_of(&state, "alice");
        for attempts in 1..=2 {
            state
                .mailer()
                .submit_failure(notice(id, FailureAlert::Paused))
                .unwrap();
            until(|| recording.attempts() == attempts).await;
            until(|| {
                metrics_of(&state).contains(&counter("retry", u32::try_from(attempts).unwrap()))
            })
            .await;
        }
        until(|| metrics_of(&state).contains(&counter("failed", 1))).await;
        until(|| log.text().contains(CROWDED_OUT)).await;
    }

    /// ADR 0042: mail that is broken for a moment loses no notice.
    #[tokio::test]
    async fn a_change_waits_until_mail_is_set_up() {
        let log = capture();
        let recording = Recording::new();
        let state = state_with_vault(&log, &recording, vault(&[("k1", 1)]));
        alice(&state);
        change(&state, user_id_of(&state, "alice"));
        tokio::time::sleep(Duration::from_millis(50)).await;
        // A password that does not open is as good as none.
        store_password(&state, &vault(&[("k1", 2)]));
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(recording.attempts(), 0);
        assert!(!metrics_of(&state).contains("result=\"failed\""));
        store_password(&state, &vault(&[("k1", 1)]));
        until(|| to_alice(&recording) == (0, 1)).await;
    }

    #[tokio::test]
    async fn a_schedule_that_runs_out_ends_the_mail() {
        let log = capture();
        let recording = Recording::new();
        let state = state_with_recording(&log, &recording);
        store(&state, &smtp());
        alice(&state);
        // Three failures in a row exhaust a schedule of two waits.
        for _ in 0..3 {
            recording.fail_next(SendError::new(FailureKind::Timeout));
        }
        state.mailer().submit(job("alice", Language::En)).unwrap();
        until(|| metrics_of(&state).contains(&counter("failed", 1))).await;
        assert_eq!(recording.attempts(), 3);
        assert_eq!(recording.sent(), Vec::<Outgoing>::new());
        assert!(metrics_of(&state).contains(&counter("retry", 2)));
    }

    #[tokio::test]
    async fn without_settings_nothing_is_sent_and_no_token_is_issued() {
        let log = capture();
        let recording = Recording::new();
        let state = state_with_recording(&log, &recording);
        alice(&state);
        state.mailer().submit(job("alice", Language::En)).unwrap();
        until(|| metrics_of(&state).contains(&counter("not_configured", 1))).await;
        assert_eq!(recording.attempts(), 0);
        // No token was made for the account: it is not in its cool-down.
        let issued = state
            .database()
            .issue_password_reset_for_mail(
                &Identifier::from_input("alice").unwrap(),
                &token_hash(&Token::from_bytes([1; 32])),
                10,
                2,
                RESET_COOLDOWN_MS,
            )
            .unwrap();
        assert!(matches!(issued, MailedReset::Issued { .. }));
    }

    #[tokio::test]
    async fn settings_that_vanish_between_attempts_drop_the_mail() {
        let log = capture();
        let recording = Recording::new();
        let state = state_with_delays(&log, &recording, vec![Duration::from_millis(300)]);
        store(&state, &smtp());
        alice(&state);
        // The first attempt fails; the settings are removed while the mail waits for the second.
        recording.fail_next(SendError::new(FailureKind::Connection));
        state.mailer().submit(job("alice", Language::En)).unwrap();
        until(|| recording.attempts() == 1).await;
        let _deleted = state
            .database()
            .delete(
                SETTINGS_KIND,
                Smtp::GROUP,
                &Preconditions::default(),
                &write_context(5),
            )
            .unwrap();
        until(|| metrics_of(&state).contains("result=\"not_configured\"")).await;
        assert_eq!(recording.sent(), Vec::<Outgoing>::new());
    }

    #[tokio::test]
    async fn a_missing_secret_fails_the_attempt_and_the_transport_is_never_asked() {
        let log = capture();
        let recording = Recording::new();
        let state = state_with_environment(
            &log,
            &recording,
            Arc::new(MapEnvironment::default()),
            vec![Duration::from_millis(5)],
        );
        store(&state, &smtp());
        alice(&state);
        state.mailer().submit(job("alice", Language::En)).unwrap();
        until(|| metrics_of(&state).contains(&counter("failed", 1))).await;
        assert!(metrics_of(&state).contains(&counter("retry", 1)));
        assert_eq!(recording.attempts(), 0);
    }

    #[tokio::test]
    async fn a_stored_sender_that_is_not_valid_fails_for_good() {
        let log = capture();
        let recording = Recording::new();
        let state = state_with_recording(&log, &recording);
        let mut broken = smtp();
        broken.from = "not an address".to_owned();
        // Stored behind the validation (a document from an older version, or a damaged one).
        store(&state, &broken);
        alice(&state);
        state.mailer().submit(job("alice", Language::En)).unwrap();
        until(|| metrics_of(&state).contains(&counter("failed", 1))).await;
        assert_eq!(recording.attempts(), 0);
        assert!(!metrics_of(&state).contains("result=\"retry\""));
    }

    #[test]
    fn the_documented_numbers_hold() {
        assert_eq!(QUEUE_CAPACITY, 64);
        assert_eq!(MAX_IN_FLIGHT, 64);
        assert_eq!((FIRST_AT_ONCE, RETRIES_AT_ONCE), (2, 1));
        assert_eq!((NOTICES_AT_ONCE, NOTICE_RETRIES_AT_ONCE), (8, 4));
        assert_eq!(RETRIES_WAITING, 256);
        assert_eq!(RESET_COOLDOWN_MS, 300_000);
        assert_eq!(QUEUE_FULL_WAIT_MS, 60_000);
        assert_eq!(
            [
                RESULT_SENT,
                RESULT_RETRY,
                RESULT_FAILED,
                RESULT_NOT_CONFIGURED,
                RESULT_EXPIRED
            ],
            ["sent", "retry", "failed", "not_configured", "expired"]
        );
        let mut sink = Log::default();
        sink.flush().unwrap();
    }
}
