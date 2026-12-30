//! Configuration from the environment, validated at startup (SPEC 11, ADR 0010 decision 8).
//!
//! Every variable is read once, every problem is collected, and the process refuses to start
//! with the full list, so an operator fixes everything in one go. Secrets come from a
//! variable or, with the `_FILE` suffix, from a file (Docker secrets, SOPS, Ansible
//! templates) of at most [`MAX_SECRET_FILE_BYTES`]; setting both is an error. A secret is wrapped
//! in [`Secret`], whose `Debug` output is redacted, and no error message ever contains a secret
//! value.
//!
//! | Variable | Default | Meaning |
//! |---|---|---|
//! | `STUFFCLOUD_APP_URL` | required | the app address (`http(s)://host[:port]`); passkeys are bound to its host, so another host makes them unusable (ADR 0031) |
//! | `STUFFCLOUD_DATA_DIR` | required | directory of the database (must exist) |
//! | `STUFFCLOUD_ROUTES_DIR` | unset | directory of the files that tell the web server which sites there are (must exist, writable for the app and read-only for the web server, neither the data directory nor a directory inside or around it; [`crate::site_routes`], ADR 0050). Unset, no site is served, and a host command that changes a zone or a site warns; unsetting it later leaves the files as they are, so empty the directory then |
//! | `STUFFCLOUD_SITES_DIR` | unset | directory of the files of hosted sites (must exist, writable for the app alone and readable for the web server, nothing else belongs there, neither the data directory nor that of the routes nor a directory inside or around one of them; [`crate::hosting`], ADR 0057). One app process at a time uses it. Unset, nobody can host; existing sites can still be taken offline and deleted, but no account that has files of sites (ADR 0045) |
//! | `STUFFCLOUD_EDGE_DIR` | unset | directory of the file that tells `edge` which sites have a password (must exist, writable for the app and read-only for `edge`, nothing else belongs there, no directory inside or around one of the others; needs `STUFFCLOUD_ROUTES_DIR`; [`crate::edge_file`], ADR 0063). Unset, no site can get a password; a site that has one asks for it all the same, so nobody gets in |
//! | `STUFFCLOUD_EDGE_MARKS_DIR` | unset | directory in which `edge` notes that a text was read that can be read once (must exist, writable for `edge` and the app, on a disk that outlasts a restart, no directory inside or around one of the others; needs `STUFFCLOUD_EDGE_DIR`; [`crate::text_reads`], ADR 0074). Unset, no text can be read once, and nobody can read one that is there |
//! | `STUFFCLOUD_EDGE_REPORTS_DIR` | unset | directory in which `edge` leaves the reports about sites (must exist, writable for `edge` and the app, on a disk that outlasts a restart, nothing else belongs there, no directory inside or around one of the others; needs `STUFFCLOUD_ROUTES_DIR`; [`crate::report_files`], ADR 0082). Unset, nobody can report a site here |
//! | `STUFFCLOUD_SITES_RESERVE_MB` | `1000` | megabytes (a million bytes each) that stay free on the disk of `STUFFCLOUD_SITES_DIR` (0 to 1000000): with less, uploads are answered with 503, while publishing and deleting go on. The database is often on the same disk and cannot write when it is full. `0`: nobody looks |
//! | `STUFFCLOUD_LISTEN` | `127.0.0.1:8000` | address the API listens on; with port 0 the system chooses a free port, and the log line `listening` names it |
//! | `STUFFCLOUD_LOG_LEVEL` | `info` | `error`, `warn`, `info`, `debug` or `trace` |
//! | `STUFFCLOUD_LOG_FORMAT` | `json` | `json` or `text` |
//! | `STUFFCLOUD_MAX_BODY_BYTES` | `1048576` | most bytes of a JSON body (1 KiB to 64 MiB). Every route has a limit of its own, which this can only lower ([`crate::request_body`], `docs/api/permissions.md`); files, archives and texts of sites have others |
//! | `STUFFCLOUD_REQUEST_TIMEOUT_SECS` | `30` | time limit per request (1 to 600). An upload has limits of its own, and a text above 2 MB has this time once for each 2 MB (ADR 0067) |
//! | `STUFFCLOUD_SESSION_IDLE_MINUTES` | `480` | a session unused this long ends (5 to 10080) |
//! | `STUFFCLOUD_SESSION_ABSOLUTE_HOURS` | `168` | a session ends this long after login (1 to 2160, at least the idle timeout) |
//! | `STUFFCLOUD_SESSION_MAX_PER_USER` | `10` | sessions per account; a login beyond it ends the oldest (1 to 1000) |
//! | `STUFFCLOUD_AUDIT_RETENTION_DAYS` | `365` | rows of the audit log are removed after this many days (90 to 3650). It is no setting of the API on purpose: nobody with an admin session can shorten it (ADR 0035) |
//! | `STUFFCLOUD_ARGON2_MEMORY_KIB` | `19456` | Argon2id memory per hash in KiB (7168 to 1048576, and at least OWASP's minimum for the iterations: 47104 x 1, 19456 x 2, 12288 x 3, 9216 x 4, 7168 x 5 or more) |
//! | `STUFFCLOUD_ARGON2_ITERATIONS` | `2` | Argon2id iterations (1 to 10) |
//! | `STUFFCLOUD_ARGON2_PARALLELISM` | `1` | Argon2id lanes (1 to 16) |
//! | `STUFFCLOUD_PASSWORD_MIN_LENGTH` | `12` | shortest new password in characters (8 to 128) |
//! | `STUFFCLOUD_PASSWORD_BLOCKLIST_FILE` | unset | offline list of breached passwords, one per line |
//! | `STUFFCLOUD_TRUSTED_PROXIES` | unset | reverse proxies whose `X-Forwarded-For` is believed (addresses or CIDR blocks, comma-separated); set it whenever a proxy is in front (unset, every client shares the proxy's login throttle and the app warns) |
//! | `STUFFCLOUD_BOOTSTRAP_CONFIG` | unset | configuration file applied on the first start |
//! | `STUFFCLOUD_BOOTSTRAP_ADMIN_LOGIN`, `_EMAIL`, `_PASSWORD[_FILE]` | unset | the first admin, created on the first start (login and password required, e-mail optional; prefer `_PASSWORD_FILE` and remove the variables after the first start) |
//! | `STUFFCLOUD_BOOTSTRAP_TOKEN_FILE` | unset | the secret of the first API token (`sct_` and 64 hex digits of 32 random bytes; only as a file), created on the first start for a service account with the role `admin` (SPEC 10.7, ADR 0023). A missing file stops only the first start, so remove it afterwards, or the variable too; a file that group or others can access is warned about |
//! | `STUFFCLOUD_BOOTSTRAP_TOKEN_LOGIN` | `automation` | login name of that service account |
//! | `STUFFCLOUD_BOOTSTRAP_TOKEN_SCOPES` | every `<area>:write` | its scopes, space-separated |
//! | `STUFFCLOUD_BOOTSTRAP_TOKEN_DAYS` | `90` | it expires this many days after the first start (1 to 365, at most the `tokens` group's maximum when it has an admin scope) |
//! | `STUFFCLOUD_SECRETS_KEY_FILE` | unset | the keys of the write-only secrets (#152): lines `<key id>:<32 random bytes, base64>`, the first one encrypts (`stuffcloud-app secrets generate-key <id>` prints a line). Unset, no secret can be entered through the API; not usable, the app starts and says so in the log ([`crate::secrets`]). Keep the file apart from the database and its backups |
//! | `STUFFCLOUD_SECRETS_KEY` | unset | the same lines in the variable itself (discouraged) |
//! | `STUFFCLOUD_SECRET_<NAME>[_FILE]` | unset | secrets that settings refer to by name (`{"ref": ...}`, [`crate::mail::resolve_secret`]) |

use std::fmt;
use std::io::Read;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::time::Duration;

use axum::http::Uri;
use stuffcloud_core::account::{
    DEFAULT_MIN_PASSWORD_CHARS, Email, Login, MAX_MIN_PASSWORD_CHARS, MIN_PASSWORD_FLOOR,
    PasswordContext, PasswordPolicy,
};
use stuffcloud_core::api_token::ApiSecret;
use stuffcloud_core::audit::{DEFAULT_RETENTION_DAYS, MAX_RETENTION_DAYS, MIN_RETENTION_DAYS};
use stuffcloud_core::client_ip::ProxyList;
use stuffcloud_core::csrf::Origin;
use stuffcloud_core::scope::{Level, Permission, Scopes};
use stuffcloud_core::session::{HOUR_MS, MINUTE_MS, Timeouts};
use stuffcloud_core::settings::{DEFAULT_ADMIN_TOKEN_DAYS, MAX_ADMIN_TOKEN_DAYS};

use crate::edge_file::EdgeFile;
use crate::password::{
    Argon2Settings, DEFAULT_ITERATIONS, DEFAULT_MEMORY_KIB, DEFAULT_PARALLELISM, MAX_ITERATIONS,
    MAX_MEMORY_KIB, MAX_PARALLELISM, MIN_MEMORY_KIB, owasp_min_memory_kib,
};
use crate::site_routes::SiteRoutes;

/// Default listen address: loopback only. The container sets `0.0.0.0:8000`.
pub const DEFAULT_LISTEN: &str = "127.0.0.1:8000";
/// Default body limit (1 MiB).
pub const DEFAULT_MAX_BODY_BYTES: usize = 1024 * 1024;
/// Smallest accepted body limit.
pub const MIN_BODY_BYTES: usize = 1024;
/// Largest accepted body limit (uploads get their own streaming path, H-04).
pub const MAX_BODY_BYTES: usize = 64 * 1024 * 1024;
/// Default of `STUFFCLOUD_SITES_RESERVE_MB`.
pub const DEFAULT_RESERVE_MEGABYTES: u64 = 1000;
/// Largest value of `STUFFCLOUD_SITES_RESERVE_MB`: a terabyte.
pub const MAX_RESERVE_MEGABYTES: u64 = 1_000_000;
/// Default request time limit in seconds.
pub const DEFAULT_TIMEOUT_SECS: u64 = 30;
/// Largest accepted request time limit in seconds.
pub const MAX_TIMEOUT_SECS: u64 = 600;
/// Default session idle timeout in minutes (8 hours).
pub const DEFAULT_SESSION_IDLE_MINUTES: i64 = 480;
/// Shortest accepted session idle timeout in minutes.
pub const MIN_SESSION_IDLE_MINUTES: i64 = 5;
/// Longest accepted session idle timeout in minutes (7 days).
pub const MAX_SESSION_IDLE_MINUTES: i64 = 10_080;
/// Default absolute session lifetime in hours (7 days).
pub const DEFAULT_SESSION_ABSOLUTE_HOURS: i64 = 168;
/// Longest accepted absolute session lifetime in hours (90 days).
pub const MAX_SESSION_ABSOLUTE_HOURS: i64 = 2160;
/// Default number of sessions per account.
pub const DEFAULT_SESSIONS_PER_USER: usize = 10;
/// Largest accepted number of sessions per account.
pub const MAX_SESSIONS_PER_USER: usize = 1000;

/// Largest secret file in bytes (every `_FILE` variable of a secret): far more than any password
/// or token, and little enough that a wrong path (a log, a device) does no harm.
pub const MAX_SECRET_FILE_BYTES: u64 = 4096;

/// Where configuration values come from: the process environment in production, a map in
/// tests.
pub trait Environment {
    /// The value of a variable, `None` when unset.
    fn var(&self, name: &str) -> Option<String>;
    /// The contents of a file (for the `_FILE` variants of secrets).
    ///
    /// # Errors
    ///
    /// Whatever reading the file reports; [`std::io::ErrorKind::FileTooLarge`] for more than
    /// [`MAX_SECRET_FILE_BYTES`].
    fn read_file(&self, path: &str) -> std::io::Result<String>;
}

/// The real process environment and file system.
#[derive(Debug, Clone, Copy, Default)]
pub struct ProcessEnvironment;

impl Environment for ProcessEnvironment {
    fn var(&self, name: &str) -> Option<String> {
        std::env::var(name).ok()
    }

    fn read_file(&self, path: &str) -> std::io::Result<String> {
        let mut contents = String::new();
        // One byte more than allowed tells a file that is too large from one that just fits.
        let read = std::fs::File::open(path)?
            .take(MAX_SECRET_FILE_BYTES.saturating_add(1))
            .read_to_string(&mut contents)?;
        if u64::try_from(read).is_ok_and(|read| read <= MAX_SECRET_FILE_BYTES) {
            Ok(contents)
        } else {
            Err(std::io::ErrorKind::FileTooLarge.into())
        }
    }
}

/// A secret value. `Debug` never shows it; use [`Secret::expose`] where it is needed.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    /// The value.
    #[must_use]
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(<redacted>)")
    }
}

/// Log verbosity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogLevel {
    /// Errors only.
    Error,
    /// Warnings and errors.
    Warn,
    /// The default.
    Info,
    /// Verbose.
    Debug,
    /// Very verbose.
    Trace,
}

/// Log line format.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogFormat {
    /// One JSON object per line (for log shippers).
    Json,
    /// Human-readable lines.
    Text,
}

/// The validated app address.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppUrl {
    text: String,
    origin: Origin,
}

impl AppUrl {
    /// Validates an app address: `http` or `https`, a host, optionally a port, nothing else
    /// (no user info, path, query or fragment).
    ///
    /// # Errors
    ///
    /// A sentence describing the problem.
    pub fn parse(text: &str) -> Result<Self, String> {
        if text.contains('#') {
            return Err("must not have a path, query or fragment".to_owned());
        }
        let uri: Uri = text
            .parse()
            .map_err(|_invalid| "is not a valid URL".to_owned())?;
        match uri.scheme_str() {
            Some("http" | "https") => {}
            _ => return Err("must start with http:// or https://".to_owned()),
        }
        let authority = uri.authority().ok_or_else(|| "has no host".to_owned())?;
        if authority.as_str().contains('@') {
            return Err("must not contain user information".to_owned());
        }
        if authority.host().is_empty() {
            return Err("has no host".to_owned());
        }
        if !matches!(uri.path(), "" | "/") || uri.query().is_some() {
            return Err("must not have a path, query or fragment".to_owned());
        }
        let text = format!(
            "{}://{}",
            uri.scheme_str().unwrap_or_default(),
            authority.as_str().to_ascii_lowercase()
        );
        // The browser's `Origin` header is compared with this origin (CSRF, SPEC 5.5).
        let origin = Origin::parse(text.as_bytes())
            .map_err(|error| format!("is not a valid web origin: {error}"))?;
        Ok(Self { text, origin })
    }

    /// The address, normalised (lowercase host, no trailing slash).
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.text
    }

    /// The origin of the address, which every state-changing request must name in its
    /// `Origin` header.
    #[must_use]
    pub fn origin(&self) -> &Origin {
        &self.origin
    }
}

/// Request limits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Largest request body in bytes.
    pub max_body_bytes: usize,
    /// Time limit per request.
    pub request_timeout: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_body_bytes: DEFAULT_MAX_BODY_BYTES,
            request_timeout: Duration::from_secs(DEFAULT_TIMEOUT_SECS),
        }
    }
}

/// The first admin, created on the first start with an empty database (SPEC 10.7).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BootstrapAdmin {
    /// Login name.
    pub login: Login,
    /// E-mail address.
    pub email: Option<Email>,
    /// The password (checked against the password policy).
    pub password: Secret,
}

/// Default login name of the bootstrap token's service account.
pub const DEFAULT_BOOTSTRAP_TOKEN_LOGIN: &str = "automation";

/// The name of the bootstrap token.
pub const BOOTSTRAP_TOKEN_NAME: &str = "bootstrap";

/// The bootstrap token (SPEC 10.7): a service account with the role `admin` and its token,
/// whose secret the operator supplies in a file. `Debug` never shows the secret.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BootstrapToken {
    /// Login name of the service account.
    pub login: Login,
    /// The token's scopes.
    pub scopes: Scopes,
    /// It expires this many days after the first start.
    pub days: u32,
    /// The secret.
    pub secret: ApiSecret,
}

/// The settings of local accounts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountSettings {
    /// Argon2id parameters.
    pub argon2: Argon2Settings,
    /// The password policy.
    pub policy: PasswordPolicy,
    /// The offline list of breached passwords (read at start).
    pub blocklist: Option<PathBuf>,
    /// Sessions per account.
    pub max_sessions: usize,
    /// Reverse proxies whose `X-Forwarded-For` is believed.
    pub trusted_proxies: ProxyList,
    /// The first admin.
    pub bootstrap_admin: Option<BootstrapAdmin>,
}

/// The complete configuration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    /// Where the API listens.
    pub listen: SocketAddr,
    /// Directory holding the database.
    pub data_dir: PathBuf,
    /// Directory of the route files of the sites; `None`: this instance serves none.
    pub routes_dir: Option<PathBuf>,
    /// Directory of the file for `edge`; `None`: no site gets a password.
    pub edge_dir: Option<PathBuf>,
    /// Directory in which `edge` notes which texts were read; `None`: no text can be read once.
    pub edge_marks_dir: Option<PathBuf>,
    /// Directory in which `edge` leaves the reports about sites; `None`: nobody can report one.
    pub edge_reports_dir: Option<PathBuf>,
    /// Directory of the files of the sites; `None`: nobody hosts here.
    pub sites_dir: Option<PathBuf>,
    /// The free space on the disk of the sites that uploads leave alone, in bytes; 0: none.
    pub sites_reserve_bytes: u64,
    /// The app address.
    pub app_url: AppUrl,
    /// Log verbosity.
    pub log_level: LogLevel,
    /// Log format.
    pub log_format: LogFormat,
    /// Request limits.
    pub limits: Limits,
    /// Session lifetimes.
    pub session: Timeouts,
    /// How long a row of the audit log is kept, in days.
    pub audit_retention_days: i64,
    /// Bootstrap configuration file, applied on the first start (SPEC 10.7).
    pub bootstrap_config: Option<PathBuf>,
    /// Local accounts.
    pub accounts: AccountSettings,
    /// The bootstrap token (`None` also when its file is of no use,
    /// [`Config::bootstrap_token_problem`]).
    pub bootstrap_token: Option<BootstrapToken>,
    /// Why the file named for the bootstrap token gives no secret. That is wrong only on the first
    /// start; later nothing needs the file (#300, #337), so [`crate::bootstrap::run_with`] decides.
    pub bootstrap_token_problem: Option<TokenFileProblem>,
    /// The file that `STUFFCLOUD_BOOTSTRAP_TOKEN_FILE` names.
    pub bootstrap_token_file: Option<PathBuf>,
}

impl Config {
    /// Path of the database file inside the data directory.
    #[must_use]
    pub fn database_path(&self) -> PathBuf {
        self.data_dir.join("stuffcloud.sqlite3")
    }

    /// The route files of this instance. Every process that writes to the database makes its own.
    #[must_use]
    pub fn site_routes(&self) -> SiteRoutes {
        SiteRoutes::new(
            self.routes_dir.clone(),
            self.data_dir.join("stuffcloud-routes.lock"),
        )
        .with_edge(
            self.edge_dir
                .clone()
                .map(|edge| EdgeFile::new(edge).with_marks(self.edge_marks_dir.clone())),
        )
    }
}

/// Why the file of `STUFFCLOUD_BOOTSTRAP_TOKEN_FILE` gives no secret. The texts never contain what
/// the file holds, nor the value of the variable: that may be the secret itself (#366).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TokenFileProblem {
    /// It does not exist, as it should be after the first start.
    Missing,
    /// It cannot be read, is empty or too large, or holds no random secret: the reason.
    Unusable(String),
}

impl fmt::Display for TokenFileProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing => f.write_str("the file it names does not exist"),
            Self::Unusable(reason) => f.write_str(reason),
        }
    }
}

/// One configuration problem.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigError {
    /// The variable concerned.
    pub variable: String,
    /// What is wrong (never contains a secret value).
    pub message: String,
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.variable, self.message)
    }
}

/// Every configuration problem found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigErrors(pub Vec<ConfigError>);

impl fmt::Display for ConfigErrors {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("invalid configuration:")?;
        for error in &self.0 {
            write!(f, "\n  {error}")?;
        }
        Ok(())
    }
}

impl std::error::Error for ConfigErrors {}

/// Collects values and errors while reading the environment.
struct Reader<'a, E: Environment + ?Sized> {
    env: &'a E,
    errors: Vec<ConfigError>,
}

impl<E: Environment + ?Sized> Reader<'_, E> {
    fn fail(&mut self, variable: &str, message: impl Into<String>) {
        self.errors.push(ConfigError {
            variable: variable.to_owned(),
            message: message.into(),
        });
    }

    /// A plain variable; an empty value counts as unset.
    fn var(&self, name: &str) -> Option<String> {
        self.env.var(name).filter(|value| !value.is_empty())
    }

    fn required(&mut self, name: &str) -> Option<String> {
        let value = self.var(name);
        if value.is_none() {
            self.fail(name, "is required");
        }
        value
    }

    /// A secret from `name` or from the file named by `name_FILE` (one trailing line break
    /// is removed from the file).
    fn secret(&mut self, name: &str) -> Option<Secret> {
        let file_variable = format!("{name}_FILE");
        match (self.var(name), self.var(&file_variable)) {
            (Some(_), Some(_)) => {
                self.fail(
                    name,
                    format!("set either {name} or {file_variable}, not both"),
                );
                None
            }
            (Some(value), None) => Some(Secret(value)),
            (None, Some(path)) => {
                let contents = self.env.read_file(&path);
                self.secret_in(&file_variable, contents)
            }
            (None, None) => None,
        }
    }

    /// The secret in the `contents` of the file that `file_variable` names.
    fn secret_in(
        &mut self,
        file_variable: &str,
        contents: std::io::Result<String>,
    ) -> Option<Secret> {
        match file_secret(contents) {
            Ok(secret) => Some(secret),
            Err(problem) => {
                self.fail(file_variable, problem);
                None
            }
        }
    }

    fn number<T: std::str::FromStr + PartialOrd + fmt::Display + Copy>(
        &mut self,
        name: &str,
        default: T,
        min: T,
        max: T,
    ) -> T {
        let Some(text) = self.var(name) else {
            return default;
        };
        match text.parse::<T>() {
            Ok(value) if value >= min && value <= max => value,
            _ => {
                self.fail(name, format!("must be a whole number from {min} to {max}"));
                default
            }
        }
    }
}

/// Parses a listen address (`host:port`, IPv6 in brackets).
///
/// # Errors
///
/// A sentence describing the problem.
pub fn parse_listen(text: &str) -> Result<SocketAddr, String> {
    text.parse()
        .map_err(|_invalid| "must be an IP address and port, such as 127.0.0.1:8000".to_owned())
}

/// The listen address from the environment (used by the health check, which must not
/// depend on the rest of the configuration).
#[must_use]
pub fn listen_from<E: Environment + ?Sized>(env: &E) -> Option<SocketAddr> {
    let text = env
        .var("STUFFCLOUD_LISTEN")
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| DEFAULT_LISTEN.to_owned());
    parse_listen(&text).ok()
}

/// The session timeouts; the absolute one may not be shorter than the idle one.
fn session_timeouts<E: Environment + ?Sized>(reader: &mut Reader<'_, E>) -> Timeouts {
    let errors_before = reader.errors.len();
    let idle_minutes = reader.number(
        "STUFFCLOUD_SESSION_IDLE_MINUTES",
        DEFAULT_SESSION_IDLE_MINUTES,
        MIN_SESSION_IDLE_MINUTES,
        MAX_SESSION_IDLE_MINUTES,
    );
    let absolute_hours = reader.number(
        "STUFFCLOUD_SESSION_ABSOLUTE_HOURS",
        DEFAULT_SESSION_ABSOLUTE_HOURS,
        1,
        MAX_SESSION_ABSOLUTE_HOURS,
    );
    // Both values are bounded above, so the products cannot overflow.
    let session = Timeouts {
        idle_ms: idle_minutes.saturating_mul(MINUTE_MS),
        absolute_ms: absolute_hours.saturating_mul(HOUR_MS),
    };
    // Compared only when both values are valid, so a bad value is reported once.
    if reader.errors.len() == errors_before && session.absolute_ms < session.idle_ms {
        reader.fail(
            "STUFFCLOUD_SESSION_ABSOLUTE_HOURS",
            "must not be shorter than STUFFCLOUD_SESSION_IDLE_MINUTES",
        );
    }
    session
}

/// The Argon2id parameters; the memory must reach OWASP's minimum for the iterations (checked
/// only when both are valid, so a bad value is reported once).
fn argon2_settings<E: Environment + ?Sized>(reader: &mut Reader<'_, E>) -> Argon2Settings {
    let errors_before = reader.errors.len();
    let settings = Argon2Settings {
        memory_kib: reader.number(
            "STUFFCLOUD_ARGON2_MEMORY_KIB",
            DEFAULT_MEMORY_KIB,
            MIN_MEMORY_KIB,
            MAX_MEMORY_KIB,
        ),
        iterations: reader.number(
            "STUFFCLOUD_ARGON2_ITERATIONS",
            DEFAULT_ITERATIONS,
            1,
            MAX_ITERATIONS,
        ),
        parallelism: reader.number(
            "STUFFCLOUD_ARGON2_PARALLELISM",
            DEFAULT_PARALLELISM,
            1,
            MAX_PARALLELISM,
        ),
    };
    let floor = owasp_min_memory_kib(settings.iterations);
    if reader.errors.len() == errors_before && settings.memory_kib < floor {
        reader.fail(
            "STUFFCLOUD_ARGON2_MEMORY_KIB",
            format!(
                "must be at least {floor} with {} iteration{} (OWASP's minimum Argon2id pairs: 47104 x 1, 19456 x 2, 12288 x 3, 9216 x 4, 7168 x 5 or more)",
                settings.iterations,
                if settings.iterations == 1 { "" } else { "s" }
            ),
        );
    }
    settings
}

/// The secret in the `contents` of the file that a `_FILE` variable names, without its line end.
///
/// # Errors
///
/// What is wrong with the file, never what it holds, and never its path: somebody may have put the
/// secret itself into the variable (#366). The caller names the variable.
fn file_secret(contents: std::io::Result<String>) -> Result<Secret, String> {
    let contents = contents.map_err(|error| {
        if error.kind() == std::io::ErrorKind::FileTooLarge {
            format!("the file it names is larger than {MAX_SECRET_FILE_BYTES} bytes")
        } else {
            format!("cannot read the file it names: {}", error.kind())
        }
    })?;
    let value = contents
        .strip_suffix("\r\n")
        .or_else(|| contents.strip_suffix('\n'))
        .unwrap_or(&contents);
    if value.is_empty() {
        return Err("the file it names is empty".to_owned());
    }
    Ok(Secret(value.to_owned()))
}

/// The first admin: login name and password are required once any of the variables is set;
/// every problem is reported, never the password itself.
fn bootstrap_admin<E: Environment + ?Sized>(
    reader: &mut Reader<'_, E>,
    policy: PasswordPolicy,
) -> Option<BootstrapAdmin> {
    const LOGIN: &str = "STUFFCLOUD_BOOTSTRAP_ADMIN_LOGIN";
    const EMAIL: &str = "STUFFCLOUD_BOOTSTRAP_ADMIN_EMAIL";
    const PASSWORD: &str = "STUFFCLOUD_BOOTSTRAP_ADMIN_PASSWORD";
    let login_text = reader.var(LOGIN);
    let email_text = reader.var(EMAIL);
    let password = reader.secret(PASSWORD);
    if login_text.is_none() && email_text.is_none() && password.is_none() {
        return None;
    }
    let login = match login_text.as_deref().map(Login::parse) {
        None => {
            reader.fail(LOGIN, "is required to create the first admin");
            None
        }
        Some(Err(error)) => {
            reader.fail(LOGIN, error.to_string());
            None
        }
        Some(Ok(login)) => Some(login),
    };
    let email = match email_text.as_deref().map(Email::parse) {
        None => None,
        Some(Err(error)) => {
            reader.fail(EMAIL, error.to_string());
            None
        }
        Some(Ok(email)) => Some(email),
    };
    if password.is_none()
        && !reader
            .errors
            .iter()
            .any(|error| error.variable.starts_with(PASSWORD))
    {
        reader.fail(
            PASSWORD,
            format!("(or {PASSWORD}_FILE) is required to create the first admin"),
        );
    }
    if let (Some(login), Some(password)) = (&login, &password) {
        let problems = policy.check(
            password.expose(),
            &PasswordContext {
                login: login.as_str(),
                email: email.as_ref().map(Email::as_str),
            },
            // Whether it is easy to guess matters only to an account that is still to be made (`cli::start`).
            false,
        );
        for problem in problems {
            reader.fail(PASSWORD, problem.to_string());
        }
    }
    Some(BootstrapAdmin {
        login: login?,
        email,
        password: password?,
    })
}

/// The bootstrap token: the secret only from a file, checked to be one; login, scopes and
/// lifetime with defaults. Every problem is reported, never the secret; one of the file itself is
/// left to the bootstrap ([`Config::bootstrap_token_problem`]).
fn bootstrap_token<E: Environment + ?Sized>(
    reader: &mut Reader<'_, E>,
) -> (Option<BootstrapToken>, Option<TokenFileProblem>) {
    const PLAIN: &str = "STUFFCLOUD_BOOTSTRAP_TOKEN";
    const FILE: &str = "STUFFCLOUD_BOOTSTRAP_TOKEN_FILE";
    const LOGIN: &str = "STUFFCLOUD_BOOTSTRAP_TOKEN_LOGIN";
    const SCOPES: &str = "STUFFCLOUD_BOOTSTRAP_TOKEN_SCOPES";
    const DAYS: &str = "STUFFCLOUD_BOOTSTRAP_TOKEN_DAYS";
    if reader.var(PLAIN).is_some() {
        reader.fail(
            PLAIN,
            format!("a token secret is read only from a file: set {FILE} instead"),
        );
        return (None, None);
    }
    let Some(path) = reader.var(FILE) else {
        if [LOGIN, SCOPES, DAYS]
            .iter()
            .any(|name| reader.var(name).is_some())
        {
            reader.fail(
                FILE,
                format!("is required for {LOGIN}, {SCOPES} and {DAYS}"),
            );
        }
        return (None, None);
    };
    let (secret, problem) = match token_secret(reader.env.read_file(&path)) {
        Ok(secret) => (Some(secret), None),
        Err(problem) => (None, Some(problem)),
    };
    let login_text = reader
        .var(LOGIN)
        .unwrap_or_else(|| DEFAULT_BOOTSTRAP_TOKEN_LOGIN.to_owned());
    let login = match Login::parse(&login_text) {
        Ok(login) => Some(login),
        Err(error) => {
            reader.fail(LOGIN, error.to_string());
            None
        }
    };
    let scopes = match reader.var(SCOPES) {
        None => Some(Scopes::of(
            Permission::all().filter(|permission| permission.level == Level::Write),
        )),
        Some(text) => match Scopes::parse(text.split_whitespace()) {
            Ok(scopes) if scopes.is_empty() => {
                reader.fail(SCOPES, "names no scope");
                None
            }
            Ok(scopes) => Some(scopes),
            Err(error) => {
                reader.fail(SCOPES, error.to_string());
                None
            }
        },
    };
    let days = reader.number(DAYS, DEFAULT_ADMIN_TOKEN_DAYS, 1, MAX_ADMIN_TOKEN_DAYS);
    let token = match (login, scopes, secret) {
        (Some(login), Some(scopes), Some(secret)) => Some(BootstrapToken {
            login,
            scopes,
            days,
            secret,
        }),
        _ => None,
    };
    (token, problem)
}

/// The token secret in the `contents` of its file.
fn token_secret(contents: std::io::Result<String>) -> Result<ApiSecret, TokenFileProblem> {
    if let Err(error) = &contents
        && error.kind() == std::io::ErrorKind::NotFound
    {
        return Err(TokenFileProblem::Missing);
    }
    let text = file_secret(contents).map_err(TokenFileProblem::Unusable)?;
    let secret = ApiSecret::parse(text.expose().as_bytes()).map_err(|error| {
        TokenFileProblem::Unusable(format!("the file holds no API token secret: {error}"))
    })?;
    if secret.looks_random() {
        Ok(secret)
    } else {
        Err(TokenFileProblem::Unusable(
            "the secret does not look random (or is the example of the documentation); make it from 32 random bytes".to_owned(),
        ))
    }
}

/// Where `path` is without links and `..`. What is not there yet is taken as it is written.
fn resolved(path: &Path) -> PathBuf {
    let path = std::path::absolute(path).unwrap_or_else(|_unknown| path.to_owned());
    path.ancestors()
        .find_map(|there| {
            let rest = path.strip_prefix(there).ok()?;
            Some(there.canonicalize().ok()?.join(rest))
        })
        .unwrap_or(path.clone())
}

/// Whether one of the directories is the other one or has it inside.
fn share_files(one: &Path, other: &Path) -> bool {
    let (one, other) = (resolved(one), resolved(other));
    one.starts_with(&other) || other.starts_with(&one)
}

/// The settings of local accounts.
fn account_settings<E: Environment + ?Sized>(reader: &mut Reader<'_, E>) -> AccountSettings {
    let argon2 = argon2_settings(reader);
    let policy = PasswordPolicy::new(reader.number(
        "STUFFCLOUD_PASSWORD_MIN_LENGTH",
        DEFAULT_MIN_PASSWORD_CHARS,
        MIN_PASSWORD_FLOOR,
        MAX_MIN_PASSWORD_CHARS,
    ))
    .unwrap_or_default();
    let blocklist = reader
        .var("STUFFCLOUD_PASSWORD_BLOCKLIST_FILE")
        .map(PathBuf::from);
    let max_sessions = reader.number(
        "STUFFCLOUD_SESSION_MAX_PER_USER",
        DEFAULT_SESSIONS_PER_USER,
        1,
        MAX_SESSIONS_PER_USER,
    );
    let trusted_proxies =
        match ProxyList::parse(&reader.var("STUFFCLOUD_TRUSTED_PROXIES").unwrap_or_default()) {
            Ok(list) => list,
            Err(error) => {
                reader.fail("STUFFCLOUD_TRUSTED_PROXIES", error.to_string());
                ProxyList::default()
            }
        };
    // The first admin (the break-glass admin, SPEC 10.7); the password is checked against the
    // policy here, so a weak one stops the start instead of creating the account.
    let bootstrap_admin = bootstrap_admin(reader, policy);
    AccountSettings {
        argon2,
        policy,
        blocklist,
        max_sessions,
        trusted_proxies,
        bootstrap_admin,
    }
}

/// Where the sites are, see [`Config`].
struct SiteDirectories {
    routes: Option<PathBuf>,
    edge: Option<PathBuf>,
    marks: Option<PathBuf>,
    reports: Option<PathBuf>,
    sites: Option<PathBuf>,
    reserve_bytes: u64,
}

/// Where `edge` notes which texts were read. It writes there, so nothing else may lie in it.
fn marks_directory<E: Environment + ?Sized>(
    reader: &mut Reader<'_, E>,
    edge: Option<&Path>,
    others: [Option<&Path>; 3],
) -> Option<PathBuf> {
    const NAME: &str = "STUFFCLOUD_EDGE_MARKS_DIR";
    let marks = reader.var(NAME).map(PathBuf::from)?;
    let mut others = others.into_iter().chain([edge]).flatten();
    if others.any(|other| share_files(&marks, other)) {
        reader.fail(
            NAME,
            "must be none of STUFFCLOUD_DATA_DIR, STUFFCLOUD_ROUTES_DIR, STUFFCLOUD_SITES_DIR and STUFFCLOUD_EDGE_DIR, nor inside one of them nor around it: edge can be reached from the internet and writes there",
        );
    }
    if edge.is_none() {
        reader.fail(
            NAME,
            "needs STUFFCLOUD_EDGE_DIR: edge has to know which texts can be read once",
        );
    }
    Some(marks)
}

/// Where `edge` leaves the reports about sites. It writes there, so nothing else may lie in it. `others` are the other directories, that of the routes
/// first.
fn reports_directory<E: Environment + ?Sized>(
    reader: &mut Reader<'_, E>,
    others: [Option<&Path>; 5],
) -> Option<PathBuf> {
    const NAME: &str = "STUFFCLOUD_EDGE_REPORTS_DIR";
    let reports = reader.var(NAME).map(PathBuf::from)?;
    if others
        .iter()
        .flatten()
        .any(|other| share_files(&reports, other))
    {
        reader.fail(
            NAME,
            "must be none of STUFFCLOUD_DATA_DIR, STUFFCLOUD_ROUTES_DIR, STUFFCLOUD_SITES_DIR, STUFFCLOUD_EDGE_DIR and STUFFCLOUD_EDGE_MARKS_DIR, nor inside one of them nor around it: edge can be reached from the internet and writes there",
        );
    }
    let [routes, ..] = others;
    if routes.is_none() {
        reader.fail(
            NAME,
            "needs STUFFCLOUD_ROUTES_DIR: without it there are no sites to report",
        );
    }
    Some(reports)
}

fn site_directories<E: Environment + ?Sized>(
    reader: &mut Reader<'_, E>,
    data_dir: Option<&Path>,
) -> SiteDirectories {
    // Not checked here: a directory that is missing is no reason to refuse the start, but one not to be ready
    // (ADR 0050).
    let routes_dir = reader.var("STUFFCLOUD_ROUTES_DIR").map(PathBuf::from);
    if let (Some(routes), Some(data)) = (&routes_dir, data_dir)
        && share_files(routes, data)
    {
        reader.fail(
            "STUFFCLOUD_ROUTES_DIR",
            "must be neither STUFFCLOUD_DATA_DIR nor inside it nor around it: the web server reads the route files, and would have the database",
        );
    }
    // Nor here: the app tries again until it can be opened (ADR 0057). But the web server gets this directory to read, so
    // the database must not be in it.
    let sites_dir = reader.var("STUFFCLOUD_SITES_DIR").map(PathBuf::from);
    if let (Some(sites), Some(data)) = (&sites_dir, data_dir)
        && share_files(sites, data)
    {
        reader.fail(
            "STUFFCLOUD_SITES_DIR",
            "must be neither STUFFCLOUD_DATA_DIR nor inside it nor around it: the web server reads the files of the sites, and would have the database",
        );
    }
    if let (Some(sites), Some(routes)) = (&sites_dir, &routes_dir)
        && share_files(sites, routes)
    {
        reader.fail(
            "STUFFCLOUD_SITES_DIR",
            "must be neither STUFFCLOUD_ROUTES_DIR nor inside it nor around it: a file that somebody uploads could decide what is served",
        );
    }
    let edge_dir = reader.var("STUFFCLOUD_EDGE_DIR").map(PathBuf::from);
    if let Some(edge) = &edge_dir {
        let others = [data_dir, routes_dir.as_deref(), sites_dir.as_deref()];
        if others
            .into_iter()
            .flatten()
            .any(|other| share_files(edge, other))
        {
            reader.fail(
                "STUFFCLOUD_EDGE_DIR",
                "must be none of STUFFCLOUD_DATA_DIR, STUFFCLOUD_ROUTES_DIR and STUFFCLOUD_SITES_DIR, nor inside one of them nor around it: edge can be reached from the internet and gets this directory only",
            );
        }
        if routes_dir.is_none() {
            reader.fail(
                "STUFFCLOUD_EDGE_DIR",
                "needs STUFFCLOUD_ROUTES_DIR: without the routes no site is served, with or without a password",
            );
        }
    }
    let marks_dir = marks_directory(
        reader,
        edge_dir.as_deref(),
        [data_dir, routes_dir.as_deref(), sites_dir.as_deref()],
    );
    let reports_dir = reports_directory(
        reader,
        [
            routes_dir.as_deref(),
            data_dir,
            sites_dir.as_deref(),
            edge_dir.as_deref(),
            marks_dir.as_deref(),
        ],
    );
    let sites_reserve_megabytes = reader.number(
        "STUFFCLOUD_SITES_RESERVE_MB",
        DEFAULT_RESERVE_MEGABYTES,
        0,
        MAX_RESERVE_MEGABYTES,
    );
    SiteDirectories {
        routes: routes_dir,
        edge: edge_dir,
        marks: marks_dir,
        reports: reports_dir,
        sites: sites_dir,
        reserve_bytes: sites_reserve_megabytes.saturating_mul(1_000_000),
    }
}

/// Reads and validates the whole configuration.
///
/// # Errors
///
/// Every problem found, see [`ConfigErrors`].
pub fn from_env<E: Environment + ?Sized>(env: &E) -> Result<Config, ConfigErrors> {
    let mut reader = Reader {
        env,
        errors: Vec::new(),
    };

    let listen_text = reader
        .var("STUFFCLOUD_LISTEN")
        .unwrap_or_else(|| DEFAULT_LISTEN.to_owned());
    let listen =
        parse_listen(&listen_text).map_err(|message| reader.fail("STUFFCLOUD_LISTEN", message));

    let app_url = reader.required("STUFFCLOUD_APP_URL").map(|text| {
        AppUrl::parse(&text).map_err(|message| reader.fail("STUFFCLOUD_APP_URL", message))
    });

    let data_dir = reader.required("STUFFCLOUD_DATA_DIR").map(PathBuf::from);
    if let Some(dir) = data_dir.as_ref().filter(|dir| !dir.is_dir()) {
        reader.fail(
            "STUFFCLOUD_DATA_DIR",
            format!("{} is not an existing directory", dir.display()),
        );
    }

    let SiteDirectories {
        routes: routes_dir,
        edge: edge_dir,
        marks: edge_marks_dir,
        reports: edge_reports_dir,
        sites: sites_dir,
        reserve_bytes: sites_reserve_bytes,
    } = site_directories(&mut reader, data_dir.as_deref());

    let log_level = match reader.var("STUFFCLOUD_LOG_LEVEL").as_deref() {
        None | Some("info") => LogLevel::Info,
        Some("error") => LogLevel::Error,
        Some("warn") => LogLevel::Warn,
        Some("debug") => LogLevel::Debug,
        Some("trace") => LogLevel::Trace,
        Some(_) => {
            reader.fail(
                "STUFFCLOUD_LOG_LEVEL",
                "must be error, warn, info, debug or trace",
            );
            LogLevel::Info
        }
    };
    let log_format = match reader.var("STUFFCLOUD_LOG_FORMAT").as_deref() {
        None | Some("json") => LogFormat::Json,
        Some("text") => LogFormat::Text,
        Some(_) => {
            reader.fail("STUFFCLOUD_LOG_FORMAT", "must be json or text");
            LogFormat::Json
        }
    };

    let limits = Limits {
        max_body_bytes: reader.number(
            "STUFFCLOUD_MAX_BODY_BYTES",
            DEFAULT_MAX_BODY_BYTES,
            MIN_BODY_BYTES,
            MAX_BODY_BYTES,
        ),
        request_timeout: Duration::from_secs(reader.number(
            "STUFFCLOUD_REQUEST_TIMEOUT_SECS",
            DEFAULT_TIMEOUT_SECS,
            1,
            MAX_TIMEOUT_SECS,
        )),
    };

    let session = session_timeouts(&mut reader);
    let audit_retention_days = reader.number(
        "STUFFCLOUD_AUDIT_RETENTION_DAYS",
        DEFAULT_RETENTION_DAYS,
        MIN_RETENTION_DAYS,
        MAX_RETENTION_DAYS,
    );

    let bootstrap_config = reader.var("STUFFCLOUD_BOOTSTRAP_CONFIG").map(PathBuf::from);

    let accounts = account_settings(&mut reader);
    let (bootstrap_token, bootstrap_token_problem) = bootstrap_token(&mut reader);
    let bootstrap_token_file = reader
        .var("STUFFCLOUD_BOOTSTRAP_TOKEN_FILE")
        .map(PathBuf::from);

    match (listen, app_url, data_dir) {
        (Ok(listen), Some(Ok(app_url)), Some(data_dir)) if reader.errors.is_empty() => Ok(Config {
            listen,
            data_dir,
            routes_dir,
            edge_dir,
            edge_marks_dir,
            edge_reports_dir,
            sites_dir,
            sites_reserve_bytes,
            app_url,
            log_level,
            log_format,
            limits,
            session,
            audit_retention_days,
            bootstrap_config,
            accounts,
            bootstrap_token,
            bootstrap_token_problem,
            bootstrap_token_file,
        }),
        _ => Err(ConfigErrors(reader.errors)),
    }
}

/// A map-backed environment for tests (here and in the integration tests).
#[derive(Debug, Clone, Default)]
pub struct MapEnvironment {
    /// Variables.
    pub vars: std::collections::BTreeMap<String, String>,
    /// Files by path.
    pub files: std::collections::BTreeMap<String, String>,
}

impl MapEnvironment {
    /// Sets a variable.
    #[must_use]
    pub fn with(mut self, name: &str, value: &str) -> Self {
        let _previous = self.vars.insert(name.to_owned(), value.to_owned());
        self
    }

    /// Adds a file.
    #[must_use]
    pub fn with_file(mut self, path: &str, contents: &str) -> Self {
        let _previous = self.files.insert(path.to_owned(), contents.to_owned());
        self
    }
}

impl Environment for MapEnvironment {
    fn var(&self, name: &str) -> Option<String> {
        self.vars.get(name).cloned()
    }

    fn read_file(&self, path: &str) -> std::io::Result<String> {
        self.files
            .get(path)
            .cloned()
            .ok_or_else(|| std::io::Error::from(std::io::ErrorKind::NotFound))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base(dir: &Path) -> MapEnvironment {
        MapEnvironment::default()
            .with("STUFFCLOUD_APP_URL", "http://stuff.localhost:8080")
            .with("STUFFCLOUD_DATA_DIR", dir.to_str().unwrap())
    }

    fn errors(env: &MapEnvironment) -> Vec<String> {
        match from_env(env) {
            Err(ConfigErrors(errors)) => errors.iter().map(ToString::to_string).collect(),
            Ok(config) => panic!("{config:?}"),
        }
    }

    #[test]
    fn minimal_configuration_uses_the_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let config = from_env(&base(dir.path())).unwrap();
        assert_eq!(config.listen, DEFAULT_LISTEN.parse().unwrap());
        assert_eq!(config.app_url.as_str(), "http://stuff.localhost:8080");
        assert_eq!(config.data_dir, dir.path());
        assert_eq!(
            config.database_path(),
            dir.path().join("stuffcloud.sqlite3")
        );
        assert_eq!(config.log_level, LogLevel::Info);
        assert_eq!(config.log_format, LogFormat::Json);
        assert_eq!(config.limits, Limits::default());
        assert_eq!(config.limits.max_body_bytes, 1_048_576);
        assert_eq!(config.limits.request_timeout, Duration::from_secs(30));
        assert_eq!(config.bootstrap_config, None);
        assert_eq!(config.session, Timeouts::default());
        assert_eq!(
            config.app_url.origin(),
            &Origin::parse(b"http://stuff.localhost:8080").unwrap()
        );
    }

    #[test]
    fn session_timeouts() {
        let dir = tempfile::tempdir().unwrap();
        let read = |idle: &str, absolute: &str| {
            from_env(
                &base(dir.path())
                    .with("STUFFCLOUD_SESSION_IDLE_MINUTES", idle)
                    .with("STUFFCLOUD_SESSION_ABSOLUTE_HOURS", absolute),
            )
        };
        assert_eq!(
            read("5", "1").unwrap().session,
            Timeouts {
                idle_ms: 300_000,
                absolute_ms: 3_600_000
            }
        );
        assert_eq!(
            read("60", "1").unwrap().session,
            Timeouts {
                idle_ms: 3_600_000,
                absolute_ms: 3_600_000
            }
        );
        assert_eq!(
            read("10080", "2160").unwrap().session,
            Timeouts {
                idle_ms: 604_800_000,
                absolute_ms: 7_776_000_000
            }
        );
        let message = |idle: &str, absolute: &str| match read(idle, absolute) {
            Err(ConfigErrors(errors)) => errors.iter().map(ToString::to_string).collect::<Vec<_>>(),
            Ok(config) => panic!("{config:?}"),
        };
        assert_eq!(
            message("4", "1"),
            vec!["STUFFCLOUD_SESSION_IDLE_MINUTES: must be a whole number from 5 to 10080"]
        );
        assert_eq!(
            message("10081", "2160"),
            vec!["STUFFCLOUD_SESSION_IDLE_MINUTES: must be a whole number from 5 to 10080"]
        );
        assert_eq!(
            message("5", "0"),
            vec!["STUFFCLOUD_SESSION_ABSOLUTE_HOURS: must be a whole number from 1 to 2160"]
        );
        assert_eq!(
            message("5", "2161"),
            vec!["STUFFCLOUD_SESSION_ABSOLUTE_HOURS: must be a whole number from 1 to 2160"]
        );
        assert_eq!(
            message("61", "1"),
            vec![
                "STUFFCLOUD_SESSION_ABSOLUTE_HOURS: must not be shorter than STUFFCLOUD_SESSION_IDLE_MINUTES"
            ]
        );
    }

    #[test]
    fn a_missing_sites_directory_does_not_stop_the_start() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        std::fs::create_dir(&data).unwrap();
        assert_eq!(from_env(&base(&data)).unwrap().sites_dir, None);
        let missing = dir.path().join("missing");
        let env = base(&data).with("STUFFCLOUD_SITES_DIR", missing.to_str().unwrap());
        assert_eq!(from_env(&env).unwrap().sites_dir, Some(missing));
    }

    /// Review of #500: whoever mounts the directory of the sites into the web server would mount the database with it.
    #[test]
    fn the_sites_and_the_database_have_directories_of_their_own() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        std::fs::create_dir_all(data.join("sites")).unwrap();
        std::fs::create_dir(dir.path().join("data-sites")).unwrap();
        let with = |sites: PathBuf| {
            let sites = sites.to_str().unwrap().to_owned();
            from_env(&base(&data).with("STUFFCLOUD_SITES_DIR", &sites))
        };
        for sites in [
            data.clone(),
            data.join("sites"),
            data.join("not-yet").join("there"),
            dir.path().to_owned(),
            data.join("sites").join("..").join("..").join("data"),
        ] {
            let refused = with(sites.clone()).unwrap_err().to_string();
            assert!(
                refused.contains("STUFFCLOUD_SITES_DIR: must be neither"),
                "{sites:?}: {refused}"
            );
        }
        for sites in ["data-sites", "sites", "dat"] {
            assert!(with(dir.path().join(sites)).is_ok(), "{sites}");
        }
    }

    /// #503: the web server reads the route files too, and what somebody uploads must not become one.
    #[test]
    fn the_routes_have_a_directory_of_their_own() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        std::fs::create_dir(&data).unwrap();
        let with = |routes: &Path, sites: &Path| {
            let env = base(&data)
                .with("STUFFCLOUD_ROUTES_DIR", routes.to_str().unwrap())
                .with("STUFFCLOUD_SITES_DIR", sites.to_str().unwrap());
            from_env(&env).map_err(|error| error.to_string())
        };
        let (routes, sites) = (dir.path().join("routes"), dir.path().join("sites"));
        assert!(with(&routes, &sites).is_ok());
        assert!(with(&dir.path().join("data-routes"), &sites).is_ok());
        for wrong in [&data, &data.join("routes"), dir.path()] {
            let refused = with(wrong, &sites).unwrap_err();
            let said = "STUFFCLOUD_ROUTES_DIR: must be neither STUFFCLOUD_DATA_DIR";
            assert!(refused.contains(said), "{wrong:?}: {refused}");
        }
        for (routes, sites) in [
            (&sites, &sites),
            (&sites.join("x"), &sites),
            (&routes, &routes.join("x")),
        ] {
            let refused = with(routes, sites).unwrap_err();
            let said = "STUFFCLOUD_SITES_DIR: must be neither STUFFCLOUD_ROUTES_DIR";
            assert!(refused.contains(said), "{routes:?} {sites:?}: {refused}");
        }
    }

    /// `edge` can be reached from the internet, and gets its directory only.
    #[test]
    fn the_file_of_edge_has_a_directory_of_its_own() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        std::fs::create_dir(&data).unwrap();
        let (routes, sites) = (dir.path().join("routes"), dir.path().join("sites"));
        let with = |edge: &Path| {
            base(&data)
                .with("STUFFCLOUD_ROUTES_DIR", routes.to_str().unwrap())
                .with("STUFFCLOUD_SITES_DIR", sites.to_str().unwrap())
                .with("STUFFCLOUD_EDGE_DIR", edge.to_str().unwrap())
        };
        let edge = dir.path().join("edge");
        let config = from_env(&with(&edge)).unwrap();
        assert_eq!(config.edge_dir.as_ref(), Some(&edge));
        assert!(config.site_routes().can_protect());
        for wrong in [
            &data,
            &data.join("edge"),
            &routes,
            &routes.join("edge"),
            &sites,
            &sites.join("edge"),
            dir.path(),
        ] {
            let refused = from_env(&with(wrong)).unwrap_err().to_string();
            assert!(
                refused.contains("STUFFCLOUD_EDGE_DIR: must be none of STUFFCLOUD_DATA_DIR"),
                "{wrong:?}: {refused}"
            );
        }
        let alone = base(&data).with("STUFFCLOUD_EDGE_DIR", edge.to_str().unwrap());
        let refused = from_env(&alone).unwrap_err().to_string();
        assert!(refused.contains("STUFFCLOUD_EDGE_DIR: needs STUFFCLOUD_ROUTES_DIR"));
        let without = base(&data).with("STUFFCLOUD_ROUTES_DIR", routes.to_str().unwrap());
        let config = from_env(&without).unwrap();
        assert_eq!(config.edge_dir, None);
        assert!(config.site_routes().enabled() && !config.site_routes().can_protect());
    }

    /// `edge` writes there.
    #[test]
    fn the_marks_of_edge_have_a_directory_of_their_own() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        std::fs::create_dir(&data).unwrap();
        let [routes, sites, edge, marks] =
            ["routes", "sites", "edge", "marks"].map(|name| dir.path().join(name));
        let with = |marks: &Path| {
            base(&data)
                .with("STUFFCLOUD_ROUTES_DIR", routes.to_str().unwrap())
                .with("STUFFCLOUD_SITES_DIR", sites.to_str().unwrap())
                .with("STUFFCLOUD_EDGE_DIR", edge.to_str().unwrap())
                .with("STUFFCLOUD_EDGE_MARKS_DIR", marks.to_str().unwrap())
        };
        let config = from_env(&with(&marks)).unwrap();
        assert_eq!(config.edge_marks_dir.as_ref(), Some(&marks));
        assert!(config.site_routes().can_read_once());
        for wrong in [
            &data,
            &data.join("marks"),
            &routes,
            &routes.join("marks"),
            &sites,
            &sites.join("marks"),
            &edge,
            &edge.join("marks"),
            dir.path(),
        ] {
            let refused = from_env(&with(wrong)).unwrap_err().to_string();
            assert!(
                refused.contains("STUFFCLOUD_EDGE_MARKS_DIR: must be none of STUFFCLOUD_DATA_DIR"),
                "{wrong:?}: {refused}"
            );
        }
        let alone = base(&data)
            .with("STUFFCLOUD_ROUTES_DIR", routes.to_str().unwrap())
            .with("STUFFCLOUD_EDGE_MARKS_DIR", marks.to_str().unwrap());
        let refused = from_env(&alone).unwrap_err().to_string();
        assert!(refused.contains("STUFFCLOUD_EDGE_MARKS_DIR: needs STUFFCLOUD_EDGE_DIR"));
        let without = base(&data)
            .with("STUFFCLOUD_ROUTES_DIR", routes.to_str().unwrap())
            .with("STUFFCLOUD_EDGE_DIR", edge.to_str().unwrap());
        let config = from_env(&without).unwrap();
        assert_eq!(config.edge_marks_dir, None);
        assert!(config.site_routes().can_protect() && !config.site_routes().can_read_once());
    }

    /// `edge` writes there too.
    #[test]
    fn the_reports_of_edge_have_a_directory_of_their_own() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        std::fs::create_dir(&data).unwrap();
        let [routes, sites, edge, marks, reports] =
            ["routes", "sites", "edge", "marks", "reports"].map(|name| dir.path().join(name));
        let with = |reports: &Path| {
            base(&data)
                .with("STUFFCLOUD_ROUTES_DIR", routes.to_str().unwrap())
                .with("STUFFCLOUD_SITES_DIR", sites.to_str().unwrap())
                .with("STUFFCLOUD_EDGE_DIR", edge.to_str().unwrap())
                .with("STUFFCLOUD_EDGE_MARKS_DIR", marks.to_str().unwrap())
                .with("STUFFCLOUD_EDGE_REPORTS_DIR", reports.to_str().unwrap())
        };
        let config = from_env(&with(&reports)).unwrap();
        assert_eq!(config.edge_reports_dir.as_ref(), Some(&reports));
        for other in [&data, &routes, &sites, &edge, &marks] {
            for wrong in [other, &other.join("reports")] {
                let refused = from_env(&with(wrong)).unwrap_err().to_string();
                assert!(
                    refused.contains(
                        "STUFFCLOUD_EDGE_REPORTS_DIR: must be none of STUFFCLOUD_DATA_DIR"
                    ),
                    "{wrong:?}: {refused}"
                );
            }
        }
        assert!(from_env(&with(dir.path())).is_err());
        let alone = base(&data).with("STUFFCLOUD_EDGE_REPORTS_DIR", reports.to_str().unwrap());
        let refused = from_env(&alone).unwrap_err().to_string();
        assert!(
            refused.contains("STUFFCLOUD_EDGE_REPORTS_DIR: needs STUFFCLOUD_ROUTES_DIR"),
            "{refused}"
        );
        // Sites can be reported where none has a password.
        let without = base(&data)
            .with("STUFFCLOUD_ROUTES_DIR", routes.to_str().unwrap())
            .with("STUFFCLOUD_EDGE_REPORTS_DIR", reports.to_str().unwrap());
        assert_eq!(
            from_env(&without).unwrap().edge_reports_dir,
            Some(reports.clone())
        );
        let none = base(&data).with("STUFFCLOUD_ROUTES_DIR", routes.to_str().unwrap());
        assert_eq!(from_env(&none).unwrap().edge_reports_dir, None);
    }

    #[test]
    fn the_reserve_is_in_megabytes() {
        const NAME: &str = "STUFFCLOUD_SITES_RESERVE_MB";
        let dir = tempfile::tempdir().unwrap();
        let reserve = |value: Option<&str>| {
            let env = base(dir.path());
            let env = match value {
                Some(value) => env.with(NAME, value),
                None => env,
            };
            from_env(&env).ok().map(|config| config.sites_reserve_bytes)
        };
        assert_eq!(reserve(None), Some(1_000_000_000));
        assert_eq!(reserve(Some("0")), Some(0));
        assert_eq!(reserve(Some("3")), Some(3_000_000));
        assert_eq!(reserve(Some("1000000")), Some(1_000_000_000_000));
        assert_eq!(reserve(Some("1000001")), None);
        assert_eq!(reserve(Some("-1")), None);
    }

    #[cfg(unix)]
    #[test]
    fn a_link_does_not_hide_that_the_directories_are_the_same() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        std::fs::create_dir(&data).unwrap();
        let link = dir.path().join("sites");
        std::os::unix::fs::symlink(&data, &link).unwrap();
        for sites in [link.clone(), link.join("missing")] {
            let env = base(&data).with("STUFFCLOUD_SITES_DIR", sites.to_str().unwrap());
            assert!(from_env(&env).is_err(), "{sites:?}");
        }
    }

    #[test]
    fn a_missing_routes_directory_does_not_stop_the_start() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        std::fs::create_dir(&data).unwrap();
        let config = from_env(&base(&data)).unwrap();
        assert_eq!(config.routes_dir, None);
        assert!(!config.site_routes().enabled());
        let missing = dir.path().join("missing");
        let env = base(&data).with("STUFFCLOUD_ROUTES_DIR", missing.to_str().unwrap());
        let config = from_env(&env).unwrap();
        assert_eq!(config.routes_dir, Some(missing));
        assert!(config.site_routes().enabled());
    }

    #[test]
    fn the_retention_of_the_audit_log_has_bounds() {
        const NAME: &str = "STUFFCLOUD_AUDIT_RETENTION_DAYS";
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            from_env(&base(dir.path())).unwrap().audit_retention_days,
            365
        );
        for (text, days) in [("90", 90), ("3650", 3650)] {
            let config = from_env(&base(dir.path()).with(NAME, text)).unwrap();
            assert_eq!(config.audit_retention_days, days);
        }
        for text in ["89", "3651", "0", "-1", "year"] {
            assert_eq!(
                errors(&base(dir.path()).with(NAME, text)),
                vec!["STUFFCLOUD_AUDIT_RETENTION_DAYS: must be a whole number from 90 to 3650"]
            );
        }
    }

    #[test]
    fn every_setting_is_read() {
        let dir = tempfile::tempdir().unwrap();
        let env = base(dir.path())
            .with("STUFFCLOUD_LISTEN", "[::1]:9000")
            .with("STUFFCLOUD_LOG_LEVEL", "debug")
            .with("STUFFCLOUD_LOG_FORMAT", "text")
            .with("STUFFCLOUD_MAX_BODY_BYTES", "2048")
            .with("STUFFCLOUD_REQUEST_TIMEOUT_SECS", "5")
            .with(
                "STUFFCLOUD_BOOTSTRAP_CONFIG",
                "/etc/stuffcloud/bootstrap.json",
            );
        let config = from_env(&env).unwrap();
        assert_eq!(config.listen, "[::1]:9000".parse().unwrap());
        assert_eq!(config.log_level, LogLevel::Debug);
        assert_eq!(config.log_format, LogFormat::Text);
        assert_eq!(
            config.limits,
            Limits {
                max_body_bytes: 2048,
                request_timeout: Duration::from_secs(5)
            }
        );
        assert_eq!(
            config.bootstrap_config,
            Some(PathBuf::from("/etc/stuffcloud/bootstrap.json"))
        );
    }

    #[test]
    fn log_levels_and_formats() {
        let dir = tempfile::tempdir().unwrap();
        for (text, level) in [
            ("error", LogLevel::Error),
            ("warn", LogLevel::Warn),
            ("info", LogLevel::Info),
            ("debug", LogLevel::Debug),
            ("trace", LogLevel::Trace),
        ] {
            let env = base(dir.path()).with("STUFFCLOUD_LOG_LEVEL", text);
            assert_eq!(from_env(&env).unwrap().log_level, level);
        }
        let env = base(dir.path()).with("STUFFCLOUD_LOG_FORMAT", "json");
        assert_eq!(from_env(&env).unwrap().log_format, LogFormat::Json);
    }

    #[test]
    fn empty_values_count_as_unset() {
        let dir = tempfile::tempdir().unwrap();
        let env = base(dir.path())
            .with("STUFFCLOUD_LISTEN", "")
            .with("STUFFCLOUD_LOG_LEVEL", "");
        let config = from_env(&env).unwrap();
        assert_eq!(config.listen, DEFAULT_LISTEN.parse().unwrap());
        assert_eq!(config.log_level, LogLevel::Info);
    }

    #[test]
    fn reports_every_problem_at_once() {
        let env = MapEnvironment::default()
            .with("STUFFCLOUD_LISTEN", "localhost")
            .with("STUFFCLOUD_LOG_LEVEL", "loud")
            .with("STUFFCLOUD_LOG_FORMAT", "xml")
            .with("STUFFCLOUD_MAX_BODY_BYTES", "lots")
            .with("STUFFCLOUD_REQUEST_TIMEOUT_SECS", "0");
        assert_eq!(
            errors(&env),
            vec![
                "STUFFCLOUD_LISTEN: must be an IP address and port, such as 127.0.0.1:8000",
                "STUFFCLOUD_APP_URL: is required",
                "STUFFCLOUD_DATA_DIR: is required",
                "STUFFCLOUD_LOG_LEVEL: must be error, warn, info, debug or trace",
                "STUFFCLOUD_LOG_FORMAT: must be json or text",
                "STUFFCLOUD_MAX_BODY_BYTES: must be a whole number from 1024 to 67108864",
                "STUFFCLOUD_REQUEST_TIMEOUT_SECS: must be a whole number from 1 to 600",
            ]
        );
    }

    #[test]
    fn number_boundaries() {
        let dir = tempfile::tempdir().unwrap();
        let body =
            |value: &str| from_env(&base(dir.path()).with("STUFFCLOUD_MAX_BODY_BYTES", value));
        assert_eq!(body("1024").unwrap().limits.max_body_bytes, 1024);
        assert!(body("1023").is_err());
        assert_eq!(
            body("67108864").unwrap().limits.max_body_bytes,
            MAX_BODY_BYTES
        );
        assert!(body("67108865").is_err());
        assert!(body("-1").is_err());
        let timeout = |value: &str| {
            from_env(&base(dir.path()).with("STUFFCLOUD_REQUEST_TIMEOUT_SECS", value))
        };
        assert_eq!(
            timeout("1").unwrap().limits.request_timeout,
            Duration::from_secs(1)
        );
        assert_eq!(
            timeout("600").unwrap().limits.request_timeout,
            Duration::from_mins(10)
        );
        assert!(timeout("601").is_err());
    }

    #[test]
    fn data_dir_must_exist() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("missing");
        let env = base(dir.path()).with("STUFFCLOUD_DATA_DIR", missing.to_str().unwrap());
        assert_eq!(
            errors(&env),
            vec![format!(
                "STUFFCLOUD_DATA_DIR: {} is not an existing directory",
                missing.display()
            )]
        );
    }

    #[test]
    fn app_url_rules() {
        for (text, expected) in [
            ("http://stuff.localhost", "http://stuff.localhost"),
            ("https://Stuff.Example:8443/", "https://stuff.example:8443"),
            ("http://192.0.2.1:8080", "http://192.0.2.1:8080"),
            ("http://[2001:db8::1]", "http://[2001:db8::1]"),
        ] {
            let url = AppUrl::parse(text).unwrap();
            assert_eq!(url.as_str(), expected, "{text}");
            assert_eq!(
                url.origin().to_string(),
                expected.replace(":443", ""),
                "{text}"
            );
        }
        for (text, message) in [
            ("not a url", "is not a valid URL"),
            ("ftp://stuff.example", "must start with http:// or https://"),
            ("stuff.example", "must start with http:// or https://"),
            ("/path", "must start with http:// or https://"),
            (
                "http://user@stuff.example",
                "must not contain user information",
            ),
            (
                "http://stuff.example/app",
                "must not have a path, query or fragment",
            ),
            (
                "http://stuff.example/?x=1",
                "must not have a path, query or fragment",
            ),
            (
                "http://stuff.example/#x",
                "must not have a path, query or fragment",
            ),
            ("http://:8080", "has no host"),
            (
                "http://stuff_host.example",
                "is not a valid web origin: the origin has no valid host",
            ),
        ] {
            assert_eq!(AppUrl::parse(text), Err(message.to_owned()), "{text}");
        }
    }

    #[test]
    fn listen_from_falls_back_to_the_default() {
        let empty = MapEnvironment::default();
        assert_eq!(listen_from(&empty), Some(DEFAULT_LISTEN.parse().unwrap()));
        let set = MapEnvironment::default().with("STUFFCLOUD_LISTEN", "0.0.0.0:8000");
        assert_eq!(listen_from(&set), Some("0.0.0.0:8000".parse().unwrap()));
        let blank = MapEnvironment::default().with("STUFFCLOUD_LISTEN", "");
        assert_eq!(listen_from(&blank), Some(DEFAULT_LISTEN.parse().unwrap()));
        let bad = MapEnvironment::default().with("STUFFCLOUD_LISTEN", "x");
        assert_eq!(listen_from(&bad), None);
    }

    const PASSWORD: &str = "correct horse battery staple";

    #[test]
    fn the_bootstrap_admin_is_read() {
        let dir = tempfile::tempdir().unwrap();
        let config = from_env(
            &base(dir.path())
                .with("STUFFCLOUD_BOOTSTRAP_ADMIN_LOGIN", "root")
                .with("STUFFCLOUD_BOOTSTRAP_ADMIN_EMAIL", "Root@Example.com")
                .with(
                    "STUFFCLOUD_BOOTSTRAP_ADMIN_PASSWORD_FILE",
                    "/run/secrets/admin",
                )
                .with_file("/run/secrets/admin", &format!("{PASSWORD}\n")),
        )
        .unwrap();
        let admin = config.accounts.bootstrap_admin.unwrap();
        assert_eq!(admin.login.as_str(), "root");
        assert_eq!(admin.email.unwrap().as_str(), "root@example.com");
        assert_eq!(admin.password.expose(), PASSWORD);
        let without_email = from_env(
            &base(dir.path())
                .with("STUFFCLOUD_BOOTSTRAP_ADMIN_LOGIN", "root")
                .with("STUFFCLOUD_BOOTSTRAP_ADMIN_PASSWORD", PASSWORD),
        )
        .unwrap();
        assert_eq!(without_email.accounts.bootstrap_admin.unwrap().email, None);
        assert_eq!(
            from_env(&base(dir.path()))
                .unwrap()
                .accounts
                .bootstrap_admin,
            None
        );
    }

    #[test]
    fn bootstrap_admin_problems_never_show_the_password() {
        let dir = tempfile::tempdir().unwrap();
        let cases = [
            (
                base(dir.path()).with("STUFFCLOUD_BOOTSTRAP_ADMIN_PASSWORD", PASSWORD),
                vec!["STUFFCLOUD_BOOTSTRAP_ADMIN_LOGIN: is required to create the first admin"],
            ),
            (
                base(dir.path()).with("STUFFCLOUD_BOOTSTRAP_ADMIN_LOGIN", "root"),
                vec![
                    "STUFFCLOUD_BOOTSTRAP_ADMIN_PASSWORD: (or STUFFCLOUD_BOOTSTRAP_ADMIN_PASSWORD_FILE) is required to create the first admin",
                ],
            ),
            (
                base(dir.path()).with("STUFFCLOUD_BOOTSTRAP_ADMIN_EMAIL", "nope"),
                vec![
                    "STUFFCLOUD_BOOTSTRAP_ADMIN_LOGIN: is required to create the first admin",
                    "STUFFCLOUD_BOOTSTRAP_ADMIN_EMAIL: an e-mail address has exactly one '@'",
                    "STUFFCLOUD_BOOTSTRAP_ADMIN_PASSWORD: (or STUFFCLOUD_BOOTSTRAP_ADMIN_PASSWORD_FILE) is required to create the first admin",
                ],
            ),
            (
                base(dir.path())
                    .with("STUFFCLOUD_BOOTSTRAP_ADMIN_LOGIN", "Root")
                    .with("STUFFCLOUD_BOOTSTRAP_ADMIN_PASSWORD", PASSWORD),
                vec![
                    "STUFFCLOUD_BOOTSTRAP_ADMIN_LOGIN: character 0 is not one of a-z, 0-9, '.', '_' or '-' (lowercase only)",
                ],
            ),
            (
                base(dir.path())
                    .with("STUFFCLOUD_BOOTSTRAP_ADMIN_LOGIN", "root")
                    .with("STUFFCLOUD_BOOTSTRAP_ADMIN_PASSWORD", "short"),
                vec![
                    "STUFFCLOUD_BOOTSTRAP_ADMIN_PASSWORD: the password has 5 characters; it needs at least 12",
                ],
            ),
            (
                base(dir.path())
                    .with("STUFFCLOUD_BOOTSTRAP_ADMIN_LOGIN", "rootrootroot")
                    .with("STUFFCLOUD_BOOTSTRAP_ADMIN_PASSWORD", "RootRootRoot"),
                vec![
                    "STUFFCLOUD_BOOTSTRAP_ADMIN_PASSWORD: the password must not be the login name",
                ],
            ),
            (
                base(dir.path())
                    .with("STUFFCLOUD_BOOTSTRAP_ADMIN_LOGIN", "root")
                    .with("STUFFCLOUD_BOOTSTRAP_ADMIN_PASSWORD_FILE", "/missing"),
                vec![
                    "STUFFCLOUD_BOOTSTRAP_ADMIN_PASSWORD_FILE: cannot read the file it names: entity not found",
                ],
            ),
        ];
        for (env, expected) in cases {
            let found = errors(&env);
            assert_eq!(found, expected);
            assert!(!format!("{found:?}").contains(PASSWORD));
        }
    }

    #[test]
    fn account_settings() {
        let dir = tempfile::tempdir().unwrap();
        let defaults = from_env(&base(dir.path())).unwrap().accounts;
        assert_eq!(defaults.argon2, Argon2Settings::default());
        assert_eq!(defaults.policy, PasswordPolicy::default());
        assert_eq!(defaults.blocklist, None);
        assert_eq!(defaults.max_sessions, 10);
        assert!(defaults.trusted_proxies.is_empty());
        let set = from_env(
            &base(dir.path())
                .with("STUFFCLOUD_ARGON2_MEMORY_KIB", "7168")
                .with("STUFFCLOUD_ARGON2_ITERATIONS", "10")
                .with("STUFFCLOUD_ARGON2_PARALLELISM", "16")
                .with("STUFFCLOUD_PASSWORD_MIN_LENGTH", "8")
                .with("STUFFCLOUD_PASSWORD_BLOCKLIST_FILE", "/srv/breached.txt")
                .with("STUFFCLOUD_SESSION_MAX_PER_USER", "1")
                .with("STUFFCLOUD_TRUSTED_PROXIES", "192.0.2.10, 2001:db8::/32"),
        )
        .unwrap()
        .accounts;
        assert_eq!(
            set.argon2,
            Argon2Settings {
                memory_kib: 7168,
                iterations: 10,
                parallelism: 16
            }
        );
        assert_eq!(set.policy.min_chars(), 8);
        assert_eq!(set.blocklist, Some(PathBuf::from("/srv/breached.txt")));
        assert_eq!(set.max_sessions, 1);
        assert!(set.trusted_proxies.contains("2001:db8::5".parse().unwrap()));
        let upper = from_env(
            &base(dir.path())
                .with("STUFFCLOUD_ARGON2_MEMORY_KIB", "1048576")
                .with("STUFFCLOUD_PASSWORD_MIN_LENGTH", "128")
                .with("STUFFCLOUD_SESSION_MAX_PER_USER", "1000"),
        )
        .unwrap()
        .accounts;
        assert_eq!(upper.argon2.memory_kib, 1_048_576);
        assert_eq!(upper.policy.min_chars(), 128);
        assert_eq!(upper.max_sessions, 1000);
        assert_eq!(
            errors(
                &base(dir.path())
                    .with("STUFFCLOUD_ARGON2_MEMORY_KIB", "7167")
                    .with("STUFFCLOUD_ARGON2_ITERATIONS", "11")
                    .with("STUFFCLOUD_ARGON2_PARALLELISM", "0")
                    .with("STUFFCLOUD_PASSWORD_MIN_LENGTH", "7")
                    .with("STUFFCLOUD_SESSION_MAX_PER_USER", "1001")
                    .with("STUFFCLOUD_TRUSTED_PROXIES", "proxy.example")
            ),
            vec![
                "STUFFCLOUD_ARGON2_MEMORY_KIB: must be a whole number from 7168 to 1048576",
                "STUFFCLOUD_ARGON2_ITERATIONS: must be a whole number from 1 to 10",
                "STUFFCLOUD_ARGON2_PARALLELISM: must be a whole number from 1 to 16",
                "STUFFCLOUD_PASSWORD_MIN_LENGTH: must be a whole number from 8 to 128",
                "STUFFCLOUD_SESSION_MAX_PER_USER: must be a whole number from 1 to 1000",
                "STUFFCLOUD_TRUSTED_PROXIES: \"proxy.example\" is not an IP address or a CIDR block (such as 192.0.2.10 or 198.51.100.0/24)",
            ]
        );
        assert_eq!(
            errors(&base(dir.path()).with("STUFFCLOUD_ARGON2_MEMORY_KIB", "1048577")),
            vec!["STUFFCLOUD_ARGON2_MEMORY_KIB: must be a whole number from 7168 to 1048576"]
        );
    }

    #[test]
    fn argon2_parameters_keep_the_owasp_floor() {
        let dir = tempfile::tempdir().unwrap();
        let with = |memory: &str, iterations: &str| {
            base(dir.path())
                .with("STUFFCLOUD_ARGON2_MEMORY_KIB", memory)
                .with("STUFFCLOUD_ARGON2_ITERATIONS", iterations)
        };
        // Each of OWASP's pairs is accepted exactly at its floor and refused just below it.
        for (memory, iterations, floor) in [
            (47_104_u32, 1_u32, "must be at least 47104 with 1 iteration"),
            (19_456, 2, "must be at least 19456 with 2 iterations"),
            (12_288, 3, "must be at least 12288 with 3 iterations"),
            (9_216, 4, "must be at least 9216 with 4 iterations"),
        ] {
            let accepted = from_env(&with(&memory.to_string(), &iterations.to_string()))
                .unwrap()
                .accounts
                .argon2;
            assert_eq!(
                (accepted.memory_kib, accepted.iterations),
                (memory, iterations)
            );
            assert_eq!(
                errors(&with(
                    &memory.saturating_sub(1).to_string(),
                    &iterations.to_string()
                )),
                vec![format!(
                    "STUFFCLOUD_ARGON2_MEMORY_KIB: {floor} (OWASP's minimum Argon2id pairs: 47104 x 1, 19456 x 2, 12288 x 3, 9216 x 4, 7168 x 5 or more)"
                )]
            );
        }
        assert!(from_env(&with("7168", "5")).is_ok());
        // The default memory with a single iteration is too weak.
        assert_eq!(
            errors(&base(dir.path()).with("STUFFCLOUD_ARGON2_ITERATIONS", "1")).len(),
            1
        );
        // An invalid value is reported once, without the floor on top.
        assert_eq!(
            errors(&with("7168", "0")),
            vec!["STUFFCLOUD_ARGON2_ITERATIONS: must be a whole number from 1 to 10"]
        );
    }

    /// An environment whose files all fail to read with one error.
    struct FailingFile(MapEnvironment, std::io::ErrorKind);

    impl Environment for FailingFile {
        fn var(&self, name: &str) -> Option<String> {
            self.0.var(name)
        }

        fn read_file(&self, _path: &str) -> std::io::Result<String> {
            Err(self.1.into())
        }
    }

    /// A secret that looks random, though it is always the same: the squares of 0 to 31.
    fn boot_secret() -> String {
        let mut next = 0_u8;
        let squares = [(); 32].map(|()| {
            let square = next.wrapping_mul(next);
            next = next.wrapping_add(1);
            square
        });
        stuffcloud_core::api_token::secret_from(squares).expose()
    }

    /// What is wrong with the token file of `env`, which has no other problem.
    fn token_file_problem<E: Environment>(env: &E) -> TokenFileProblem {
        let config = from_env(env).unwrap();
        assert_eq!(config.bootstrap_token, None);
        config.bootstrap_token_problem.unwrap()
    }

    fn unusable(reason: &str) -> TokenFileProblem {
        TokenFileProblem::Unusable(reason.to_owned())
    }

    #[test]
    fn the_bootstrap_token_comes_from_a_file() {
        let boot_secret = boot_secret();
        let dir = tempfile::tempdir().unwrap();
        let with_file = |contents: &str| {
            base(dir.path())
                .with("STUFFCLOUD_BOOTSTRAP_TOKEN_FILE", "/run/secrets/token")
                .with_file("/run/secrets/token", contents)
        };
        let config = from_env(&with_file(&format!("{boot_secret}\n"))).unwrap();
        assert_eq!(
            config.bootstrap_token_file.as_deref(),
            Some(Path::new("/run/secrets/token"))
        );
        assert_eq!(config.bootstrap_token_problem, None);
        let token = config.bootstrap_token.unwrap();
        assert_eq!(token.login.as_str(), DEFAULT_BOOTSTRAP_TOKEN_LOGIN);
        assert_eq!(token.days, DEFAULT_ADMIN_TOKEN_DAYS);
        assert_eq!(token.secret.expose(), boot_secret);
        assert_eq!(token.scopes.len(), 10);
        assert!(token.scopes.iter().all(|scope| scope.level == Level::Write));
        assert!(!format!("{token:?}").contains(boot_secret.strip_prefix("sct_").unwrap()));
        // Without the file there is none.
        let without = from_env(&base(dir.path())).unwrap();
        assert_eq!(without.bootstrap_token, None);
        assert_eq!(without.bootstrap_token_file, None);
        assert_eq!(without.bootstrap_token_problem, None);
        // Login, scopes and lifetime.
        let config = from_env(
            &with_file(&boot_secret)
                .with("STUFFCLOUD_BOOTSTRAP_TOKEN_LOGIN", "deployer")
                .with(
                    "STUFFCLOUD_BOOTSTRAP_TOKEN_SCOPES",
                    "sites:write  admin:zones:read",
                )
                .with("STUFFCLOUD_BOOTSTRAP_TOKEN_DAYS", "365"),
        )
        .unwrap();
        let token = config.bootstrap_token.unwrap();
        assert_eq!(token.login.as_str(), "deployer");
        assert_eq!(token.days, 365);
        assert_eq!(
            token.scopes,
            Scopes::parse(["sites:write", "admin:zones:read"]).unwrap()
        );
    }

    #[test]
    fn a_useless_bootstrap_token_file_is_left_to_the_bootstrap() {
        let dir = tempfile::tempdir().unwrap();
        let missing = base(dir.path()).with("STUFFCLOUD_BOOTSTRAP_TOKEN_FILE", "/missing");
        let problem = token_file_problem(&missing);
        assert_eq!(problem, TokenFileProblem::Missing);
        assert_eq!(problem.to_string(), "the file it names does not exist");
        assert_eq!(unusable("the reason").to_string(), "the reason");
        // The other variables are checked all the same.
        assert_eq!(
            errors(&missing.with("STUFFCLOUD_BOOTSTRAP_TOKEN_DAYS", "0")),
            vec!["STUFFCLOUD_BOOTSTRAP_TOKEN_DAYS: must be a whole number from 1 to 365"]
        );
        // A path that exists and is no readable file is another problem than a missing one.
        let unreadable = FailingFile(
            base(dir.path()).with("STUFFCLOUD_BOOTSTRAP_TOKEN_FILE", "/run/secrets/token"),
            std::io::ErrorKind::PermissionDenied,
        );
        assert_eq!(
            token_file_problem(&unreadable),
            unusable("cannot read the file it names: permission denied")
        );
    }

    /// Somebody who puts the secret itself into a `_FILE` variable does not find it in the log (#366).
    #[test]
    fn a_secret_in_place_of_a_path_is_never_repeated() {
        const CANARY: &str = "canary-in-place-of-a-path";
        let dir = tempfile::tempdir().unwrap();
        let password = "STUFFCLOUD_BOOTSTRAP_ADMIN_PASSWORD_FILE";
        let token = "STUFFCLOUD_BOOTSTRAP_TOKEN_FILE";
        let failures = [
            std::io::ErrorKind::NotFound,
            std::io::ErrorKind::PermissionDenied,
            std::io::ErrorKind::FileTooLarge,
        ];
        for kind in failures {
            let env = |name: &str| FailingFile(base(dir.path()).with(name, CANARY), kind);
            let error = from_env(&env(password)).unwrap_err().to_string();
            assert!(error.contains(password), "the variable is named");
            assert!(!error.contains(CANARY), "the error repeats the value");
            let problem = token_file_problem(&env(token));
            assert!(!format!("{problem} {problem:?}").contains(CANARY));
        }
        let empty = |name: &str| base(dir.path()).with(name, CANARY).with_file(CANARY, "");
        assert!(!errors(&empty(password)).concat().contains(CANARY));
        assert!(
            !token_file_problem(&empty(token))
                .to_string()
                .contains(CANARY)
        );
    }

    #[test]
    fn a_secret_file_has_a_largest_size() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("secret");
        let name = path.to_str().unwrap();
        for (size, fits) in [
            (0, true),
            (4095, true),
            (4096, true),
            (4097, false),
            (100_000, false),
        ] {
            std::fs::write(&path, "x".repeat(size)).unwrap();
            let read = ProcessEnvironment.read_file(name);
            if fits {
                assert_eq!(read.unwrap().len(), size);
            } else {
                assert_eq!(read.unwrap_err().kind(), std::io::ErrorKind::FileTooLarge);
            }
        }
        std::fs::remove_file(&path).unwrap();
        assert_eq!(
            ProcessEnvironment.read_file(name).unwrap_err().kind(),
            std::io::ErrorKind::NotFound
        );
        // The message names the limit, neither the path nor the contents.
        let large = FailingFile(
            base(dir.path()).with("STUFFCLOUD_BOOTSTRAP_TOKEN_FILE", "/f"),
            std::io::ErrorKind::FileTooLarge,
        );
        assert_eq!(
            token_file_problem(&large),
            unusable("the file it names is larger than 4096 bytes")
        );
    }

    #[test]
    fn a_bad_bootstrap_token_is_refused_without_its_value() {
        let boot_secret = boot_secret();
        let dir = tempfile::tempdir().unwrap();
        let with_file = |contents: &str| {
            base(dir.path())
                .with("STUFFCLOUD_BOOTSTRAP_TOKEN_FILE", "/run/secrets/token")
                .with_file("/run/secrets/token", contents)
        };
        assert_eq!(
            errors(&base(dir.path()).with("STUFFCLOUD_BOOTSTRAP_TOKEN", &boot_secret)),
            vec![
                "STUFFCLOUD_BOOTSTRAP_TOKEN: a token secret is read only from a file: set STUFFCLOUD_BOOTSTRAP_TOKEN_FILE instead"
            ]
        );
        assert_eq!(
            errors(&base(dir.path()).with("STUFFCLOUD_BOOTSTRAP_TOKEN_DAYS", "30")),
            vec![
                "STUFFCLOUD_BOOTSTRAP_TOKEN_FILE: is required for STUFFCLOUD_BOOTSTRAP_TOKEN_LOGIN, STUFFCLOUD_BOOTSTRAP_TOKEN_SCOPES and STUFFCLOUD_BOOTSTRAP_TOKEN_DAYS"
            ]
        );
        for variable in [
            "STUFFCLOUD_BOOTSTRAP_TOKEN_LOGIN",
            "STUFFCLOUD_BOOTSTRAP_TOKEN_SCOPES",
        ] {
            assert_eq!(
                errors(&base(dir.path()).with(variable, "x")).len(),
                1,
                "{variable}"
            );
        }
        let not_a_secret = "sct_not-a-secret-at-all";
        assert_eq!(
            token_file_problem(&with_file(not_a_secret)),
            unusable(
                "the file holds no API token secret: a token secret has 68 characters, not 23"
            )
        );
        let zeros = format!("sct_{}", "0".repeat(64));
        // The example that everybody can read in the documentation is no secret either (#300).
        for known in [&zeros, &ApiSecret::documented_example().expose()] {
            assert_eq!(
                token_file_problem(&with_file(known)),
                unusable(
                    "the secret does not look random (or is the example of the documentation); make it from 32 random bytes"
                )
            );
        }
        assert_eq!(
            token_file_problem(&with_file("\n")),
            unusable("the file it names is empty")
        );
        assert_eq!(
            errors(
                &with_file(&boot_secret)
                    .with("STUFFCLOUD_BOOTSTRAP_TOKEN_LOGIN", "-bad")
                    .with(
                        "STUFFCLOUD_BOOTSTRAP_TOKEN_SCOPES",
                        "sites:write root:write"
                    )
                    .with("STUFFCLOUD_BOOTSTRAP_TOKEN_DAYS", "366")
            ),
            vec![
                format!(
                    "STUFFCLOUD_BOOTSTRAP_TOKEN_LOGIN: {}",
                    Login::parse("-bad").unwrap_err()
                ),
                "STUFFCLOUD_BOOTSTRAP_TOKEN_SCOPES: this scope names no area".to_owned(),
                "STUFFCLOUD_BOOTSTRAP_TOKEN_DAYS: must be a whole number from 1 to 365".to_owned(),
            ]
        );
        assert_eq!(
            errors(&with_file(&boot_secret).with("STUFFCLOUD_BOOTSTRAP_TOKEN_SCOPES", " ")),
            vec!["STUFFCLOUD_BOOTSTRAP_TOKEN_SCOPES: names no scope"]
        );
        for days in ["0", "x"] {
            assert_eq!(
                errors(&with_file(&boot_secret).with("STUFFCLOUD_BOOTSTRAP_TOKEN_DAYS", days)),
                vec!["STUFFCLOUD_BOOTSTRAP_TOKEN_DAYS: must be a whole number from 1 to 365"]
            );
        }
        // Every message above is free of the secret.
        for message in errors(&with_file(&zeros).with("STUFFCLOUD_BOOTSTRAP_TOKEN_DAYS", "0")) {
            assert!(!message.contains(&"0".repeat(64)), "{message}");
        }
    }

    #[test]
    fn secret_rules() {
        let name = "STUFFCLOUD_X";
        let read = |env: &MapEnvironment| {
            let mut reader = Reader {
                env,
                errors: Vec::new(),
            };
            let value = reader.secret(name);
            (
                value,
                reader
                    .errors
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>(),
            )
        };
        let (value, errors) = read(&MapEnvironment::default().with(name, PASSWORD));
        assert_eq!(value.unwrap().expose(), PASSWORD);
        assert_eq!(errors, Vec::<String>::new());

        for contents in [
            PASSWORD.to_owned(),
            format!("{PASSWORD}\n"),
            format!("{PASSWORD}\r\n"),
        ] {
            let env = MapEnvironment::default()
                .with("STUFFCLOUD_X_FILE", "/s")
                .with_file("/s", &contents);
            assert_eq!(read(&env).0.unwrap().expose(), PASSWORD);
        }
        let two_lines = MapEnvironment::default()
            .with("STUFFCLOUD_X_FILE", "/s")
            .with_file("/s", "a\n\n");
        assert_eq!(
            read(&two_lines).0.unwrap().expose(),
            "a\n",
            "only one line break is removed"
        );

        let (value, errors) = read(&MapEnvironment::default());
        assert!(value.is_none() && errors.is_empty());

        let both = MapEnvironment::default()
            .with(name, PASSWORD)
            .with("STUFFCLOUD_X_FILE", "/s");
        let (value, errors) = read(&both);
        assert!(value.is_none());
        assert_eq!(
            errors,
            vec!["STUFFCLOUD_X: set either STUFFCLOUD_X or STUFFCLOUD_X_FILE, not both"]
        );

        let missing = MapEnvironment::default().with("STUFFCLOUD_X_FILE", "/nope");
        assert_eq!(
            read(&missing).1,
            vec!["STUFFCLOUD_X_FILE: cannot read the file it names: entity not found"]
        );
        let empty = MapEnvironment::default()
            .with("STUFFCLOUD_X_FILE", "/e")
            .with_file("/e", "\n");
        assert_eq!(
            read(&empty).1,
            vec!["STUFFCLOUD_X_FILE: the file it names is empty"]
        );
    }

    #[test]
    fn secret_debug_is_redacted() {
        let secret = Secret(PASSWORD.to_owned());
        assert_eq!(format!("{secret:?}"), "Secret(<redacted>)");
        assert_eq!(secret.expose(), PASSWORD);
    }

    #[test]
    fn errors_display() {
        let errors = ConfigErrors(vec![
            ConfigError {
                variable: "A".to_owned(),
                message: "x".to_owned(),
            },
            ConfigError {
                variable: "B".to_owned(),
                message: "y".to_owned(),
            },
        ]);
        assert_eq!(errors.to_string(), "invalid configuration:\n  A: x\n  B: y");
    }

    #[test]
    fn process_environment_reads_files_and_variables() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("f");
        std::fs::write(&path, "contents").unwrap();
        assert_eq!(
            ProcessEnvironment
                .read_file(path.to_str().unwrap())
                .unwrap(),
            "contents"
        );
        // PATH exists on every platform the tests run on; no variable is modified.
        assert!(ProcessEnvironment.var("PATH").is_some());
        assert!(
            ProcessEnvironment
                .var("STUFFCLOUD_TEST_SURELY_UNSET_9F2C")
                .is_none()
        );
    }
}
