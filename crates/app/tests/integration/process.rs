//! The `stuffcloud-app` binary as a process: commands, exit codes, the committed OpenAPI
//! document, startup, bootstrap and graceful shutdown.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

const BIN: &str = env!("CARGO_BIN_EXE_stuffcloud-app");
const PASSWORD: &str = "hunter2-but-much-longer-9c8b7a";

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// A command for the binary without any `STUFFCLOUD_*` variable of the test environment
/// (other variables, such as the coverage profile path, stay).
fn command() -> Command {
    let mut command = Command::new(BIN);
    for (name, _) in std::env::vars_os() {
        if name.to_string_lossy().starts_with("STUFFCLOUD_") {
            let _ = command.env_remove(name);
        }
    }
    command
}

/// How long a command that must finish may run. A mutation that makes `serve` start instead
/// of refusing would otherwise run forever; this makes it a failed test (and a caught mutant)
/// instead of a timeout of the whole test run.
const RUN_LIMIT: Duration = Duration::from_secs(10);

/// Runs the binary with `vars` on top of a clean `STUFFCLOUD_*` environment, and fails the
/// test when it has not exited after [`RUN_LIMIT`].
fn run(args: &[&str], vars: &[(&str, &str)]) -> Output {
    let mut command = command();
    let _ = command.args(args);
    for (name, value) in vars {
        let _ = command.env(name, value);
    }
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdout = child.stdout.take().unwrap();
    let mut stderr = child.stderr.take().unwrap();
    let stdout = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = stdout.read_to_end(&mut bytes);
        bytes
    });
    let stderr = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = stderr.read_to_end(&mut bytes);
        bytes
    });
    let deadline = Instant::now() + RUN_LIMIT;
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!(
                "`stuffcloud-app {}` did not exit within {RUN_LIMIT:?}",
                args.join(" ")
            );
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    Output {
        status,
        stdout: stdout.join().unwrap(),
        stderr: stderr.join().unwrap(),
    }
}

#[test]
fn the_committed_openapi_document_is_current() {
    let output = run(&["openapi"], &[]);
    assert!(output.status.success());
    let generated = String::from_utf8(output.stdout).unwrap();
    let committed = std::fs::read_to_string(repo_root().join("docs/api/openapi.json"))
        .unwrap_or_default()
        .replace("\r\n", "\n");
    assert!(
        generated == committed,
        "docs/api/openapi.json is stale: run `cargo run -p stuffcloud-app -- openapi > docs/api/openapi.json`, \
         then `pnpm --filter @stuffcloud/api-client generate -- --input ../../../docs/api/openapi.json` in web/"
    );
    let document: serde_json::Value = serde_json::from_str(&generated).unwrap();
    assert!(document["openapi"].as_str().unwrap().starts_with("3.1"));
}

#[test]
fn exit_codes() {
    let version = run(&["version"], &[]);
    assert_eq!(version.status.code(), Some(0));
    assert_eq!(
        String::from_utf8(version.stdout).unwrap(),
        format!("stuffcloud-app {}\n", env!("CARGO_PKG_VERSION"))
    );
    let usage = run(&["frobnicate"], &[]);
    assert_eq!(usage.status.code(), Some(2));
    let config = run(&["serve"], &[]);
    assert_eq!(config.status.code(), Some(1));
    let stderr = String::from_utf8(config.stderr).unwrap();
    assert!(
        stderr.contains("STUFFCLOUD_APP_URL: is required"),
        "{stderr}"
    );
    let (closed, _open) = crate::common::closed_port();
    let unhealthy = run(
        &["healthcheck"],
        &[(
            "STUFFCLOUD_LISTEN",
            &closed.local_addr().unwrap().to_string(),
        )],
    );
    assert_eq!(unhealthy.status.code(), Some(1));
}

#[test]
fn bootstrap_secrets_never_reach_the_output_or_the_disk() {
    let dir = tempfile::tempdir().unwrap();
    let secret_file = dir.path().join("admin-password");
    std::fs::write(&secret_file, PASSWORD).unwrap();
    let data = dir.path().join("data");
    std::fs::create_dir(&data).unwrap();
    for vars in [
        vec![("STUFFCLOUD_BOOTSTRAP_ADMIN_PASSWORD", PASSWORD)],
        vec![(
            "STUFFCLOUD_BOOTSTRAP_ADMIN_PASSWORD_FILE",
            secret_file.to_str().unwrap(),
        )],
        vec![(
            "STUFFCLOUD_BOOTSTRAP_TOKEN_FILE",
            secret_file.to_str().unwrap(),
        )],
    ] {
        let mut all = vec![
            ("STUFFCLOUD_APP_URL", "http://stuff.localhost"),
            ("STUFFCLOUD_DATA_DIR", data.to_str().unwrap()),
        ];
        all.extend(vars);
        let output = run(&["serve"], &all);
        assert_eq!(output.status.code(), Some(1));
        let printed = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(printed.contains("STUFFCLOUD_BOOTSTRAP_"), "{printed}");
        assert!(!printed.contains(PASSWORD), "the secret leaked: {printed}");
    }
    // The token file is judged by the bootstrap, so there is a database by then: without it.
    for entry in std::fs::read_dir(&data).unwrap() {
        let bytes = std::fs::read(entry.unwrap().path()).unwrap();
        let secret = PASSWORD.as_bytes();
        assert!(!bytes.windows(secret.len()).any(|part| part == secret));
    }
}

/// #300: only the first start needs the file with the bootstrap token's secret.
#[test]
fn a_first_start_without_its_token_file_fails() {
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("token");
    let output = run(
        &["serve"],
        &[
            ("STUFFCLOUD_APP_URL", "http://stuff.localhost"),
            ("STUFFCLOUD_DATA_DIR", dir.path().to_str().unwrap()),
            ("STUFFCLOUD_BOOTSTRAP_TOKEN_FILE", missing.to_str().unwrap()),
        ],
    );
    assert_eq!(output.status.code(), Some(1));
    let printed = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        printed.contains("does not exist (the first start needs the secret)"),
        "{printed}"
    );
}

#[test]
fn the_dockerfile_builds_with_the_pinned_toolchain() {
    let toolchain = std::fs::read_to_string(repo_root().join("rust-toolchain.toml")).unwrap();
    let channel = toolchain
        .lines()
        .find_map(|line| line.strip_prefix("channel = "))
        .unwrap()
        .trim_matches('"')
        .to_owned();
    let dockerfile = std::fs::read_to_string(repo_root().join("docker/app/Dockerfile")).unwrap();
    let from = format!("FROM rust:{channel}-");
    assert!(
        dockerfile.lines().any(|line| line.starts_with(&from)),
        "docker/app/Dockerfile must build with rust:{channel} (rust-toolchain.toml)"
    );
}

#[cfg(unix)]
mod lifecycle {
    use std::io::{BufRead, BufReader};
    use std::net::SocketAddr;
    use std::process::Child;
    use std::sync::mpsc;
    use std::thread::JoinHandle;

    use super::*;
    use crate::common::raw_http;

    /// The first admin's password in the lifecycle test.
    const ADMIN_PASSWORD: &str = "a root passphrase for the test";

    /// How long the app may take to listen and to answer `/readyz` (well below the time the
    /// mutation tests allow a test run).
    const START_LIMIT: Duration = Duration::from_secs(8);

    /// A running app and the log lines it writes.
    struct App {
        child: Child,
        address: SocketAddr,
        log: JoinHandle<Vec<serde_json::Value>>,
        /// The messages of these lines, as they come.
        said: mpsc::Receiver<String>,
    }

    /// Waits until the app has logged `message`.
    fn wait_for(app: &App, message: &str) {
        while app.said.recv_timeout(START_LIMIT).unwrap() != message {}
    }

    /// Starts the app and waits until it is ready. It listens on port 0 and names the port the
    /// system chose in its log, so no other process can take the port in between (#381).
    fn start(data: &Path, bootstrap: &Path, extra: &[(&str, &str)]) -> App {
        let mut child = command()
            .arg("serve")
            .env("STUFFCLOUD_APP_URL", "http://stuff.localhost:8080")
            .env("STUFFCLOUD_DATA_DIR", data)
            .env("STUFFCLOUD_LISTEN", "127.0.0.1:0")
            .env("STUFFCLOUD_BOOTSTRAP_CONFIG", bootstrap)
            .env("STUFFCLOUD_BOOTSTRAP_ADMIN_LOGIN", "root")
            .env("STUFFCLOUD_BOOTSTRAP_ADMIN_PASSWORD", ADMIN_PASSWORD)
            // The cheapest pair the configuration allows (OWASP's 7 MiB x 5): the test is about
            // the process.
            .env("STUFFCLOUD_ARGON2_MEMORY_KIB", "7168")
            .env("STUFFCLOUD_ARGON2_ITERATIONS", "5")
            .envs(extra.iter().copied())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let stdout = BufReader::new(child.stdout.take().unwrap());
        let (listening, addresses) = mpsc::channel();
        let (saying, said) = mpsc::channel();
        let log = std::thread::spawn(move || {
            let mut lines = Vec::new();
            for line in stdout.lines() {
                let line: serde_json::Value = serde_json::from_str(&line.unwrap()).unwrap();
                if line["fields"]["message"] == "listening" {
                    let address = line["fields"]["listen"].as_str().unwrap();
                    let _ = listening.send(address.parse::<SocketAddr>().unwrap());
                }
                let message = line["fields"]["message"].as_str().unwrap_or_default();
                let _ = saying.send(message.to_owned());
                lines.push(line);
            }
            lines
        });
        let deadline = Instant::now() + START_LIMIT;
        // The channel closes when the process exits, so that fails at once.
        let address = match addresses.recv_timeout(START_LIMIT) {
            Ok(address) => address,
            Err(error) => {
                let _ = child.kill();
                let status = child.wait().unwrap();
                panic!("the app did not listen ({error}): {status}");
            }
        };
        assert_ne!(address.port(), 0, "the log names the port that was chosen");
        wait_ready(&mut child, address, deadline);
        App {
            child,
            address,
            log,
            said,
        }
    }

    /// Waits until the app answers `/readyz`; fails at once when the process exits.
    fn wait_ready(child: &mut Child, address: SocketAddr, deadline: Instant) {
        loop {
            let probe = run(
                &["healthcheck"],
                &[("STUFFCLOUD_LISTEN", &address.to_string())],
            );
            if probe.status.success() {
                return;
            }
            if let Some(status) = child.try_wait().unwrap() {
                panic!("the app exited before it was ready: {status}");
            }
            if Instant::now() >= deadline {
                let _ = child.kill();
                panic!("the app did not become ready");
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    /// Sends SIGTERM and returns the exit status and the log lines.
    fn stop(mut app: App) -> (Option<i32>, Vec<serde_json::Value>) {
        let killed = Command::new("kill")
            .args(["-TERM", &app.child.id().to_string()])
            .status()
            .unwrap();
        assert!(killed.success());
        let status = app.child.wait().unwrap();
        (status.code(), app.log.join().unwrap())
    }

    /// The first admin exists and logs in through the real socket, with the CSRF proof.
    fn login_through_the_socket(address: SocketAddr, cookie_line: &str) {
        let csrf = cookie_line
            .trim_start_matches("set-cookie: __Host-stuffcloud-csrf=")
            .split(';')
            .next()
            .unwrap()
            .to_owned();
        let body = format!(r#"{{"login":"root","password":"{ADMIN_PASSWORD}"}}"#);
        let login = raw_http(
            address,
            &format!(
                "POST /api/v1/auth/login HTTP/1.1
Host: stuff.localhost
Origin: http://stuff.localhost:8080
X-CSRF-Token: {csrf}
Cookie: __Host-stuffcloud-csrf={csrf}
Content-Type: application/json
Content-Length: {}
Connection: close

{body}",
                body.len()
            ),
        );
        assert!(login.starts_with("HTTP/1.1 200"), "{login}");
        assert!(login.contains(r#""role":"admin""#), "{login}");
        assert!(
            login
                .to_ascii_lowercase()
                .contains("set-cookie: __host-stuffcloud-session="),
            "{login}"
        );
    }

    fn messages(lines: &[serde_json::Value]) -> Vec<String> {
        lines
            .iter()
            .map(|line| {
                line["fields"]["message"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned()
            })
            .collect()
    }

    #[test]
    fn serves_bootstraps_once_and_shuts_down_gracefully() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        std::fs::create_dir(&data).unwrap();
        let bootstrap = dir.path().join("bootstrap.json");
        std::fs::write(
            &bootstrap,
            r#"{"version":1,"settings":{"reserved-names":{"names":["intranet","wiki"]}}}"#,
        )
        .unwrap();

        let app = start(&data, &bootstrap, &[]);
        let address = app.address;
        let answer = raw_http(
            address,
            "GET /api/v1/settings/reserved-names HTTP/1.1\r\nHost: stuff.localhost\r\nConnection: close\r\n\r\n",
        );
        assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
        assert!(
            answer.contains(r#""names":["intranet","wiki"]"#),
            "{answer}"
        );
        // The real binary refuses a write without Origin (CSRF, SPEC 5.5) and hands out a
        // `__Host-` CSRF cookie without a Domain attribute.
        let refused = raw_http(
            address,
            "PUT /api/v1/settings/reserved-names HTTP/1.1\r\nHost: stuff.localhost\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}",
        );
        assert!(refused.starts_with("HTTP/1.1 403"), "{refused}");
        assert!(refused.contains("csrf-rejected"), "{refused}");
        let session = raw_http(
            address,
            "GET /api/v1/auth/session HTTP/1.1\r\nHost: stuff.localhost\r\nConnection: close\r\n\r\n",
        );
        assert!(session.starts_with("HTTP/1.1 200"), "{session}");
        let cookie_line = session
            .lines()
            .find(|line| line.to_ascii_lowercase().starts_with("set-cookie:"))
            .unwrap_or_default()
            .to_owned();
        assert!(
            cookie_line.starts_with("set-cookie: __Host-stuffcloud-csrf="),
            "{cookie_line}"
        );
        assert!(
            !cookie_line.to_ascii_lowercase().contains("domain"),
            "{cookie_line}"
        );
        login_through_the_socket(address, &cookie_line);
        let (code, lines) = stop(app);
        assert_eq!(code, Some(0), "graceful shutdown exits with 0");
        let first = messages(&lines);
        for expected in [
            "password hashing ready (one Argon2id hash took hash_ms; keep it well below a second)",
            "database ready",
            "first start: bootstrap applied",
            "expired sessions purged",
            "listening",
            "stopped cleanly",
        ] {
            assert!(
                first.iter().any(|m| m == expected),
                "{expected:?} missing in {first:?}"
            );
        }
        // What holds for new passwords, also without a list of the operator.
        let hashing = lines
            .iter()
            .find(|line| !line["fields"]["easy_passwords"].is_null())
            .unwrap();
        assert_eq!(hashing["fields"]["easy_passwords"], "refused");
        assert_eq!(hashing["fields"]["breached_list"], "none");

        // Second start with a different file: ignored with a log line, data unchanged.
        std::fs::write(
            &bootstrap,
            r#"{"version":1,"settings":{"reserved-names":{"names":["other"]}}}"#,
        )
        .unwrap();
        // The first admin is there, so its password is not looked at any more: also one that no new account may have (#513).
        let easy = [("STUFFCLOUD_BOOTSTRAP_ADMIN_PASSWORD", "password1234")];
        let app = start(&data, &bootstrap, &easy);
        let address = app.address;
        let answer = raw_http(
            address,
            "GET /api/v1/settings/reserved-names HTTP/1.1\r\nHost: stuff.localhost\r\nConnection: close\r\n\r\n",
        );
        assert!(
            answer.contains(r#""names":["intranet","wiki"]"#),
            "{answer}"
        );
        let (code, lines) = stop(app);
        assert_eq!(code, Some(0));
        let second = messages(&lines);
        assert!(
            second
                .iter()
                .any(|m| m.starts_with("the instance is already bootstrapped")),
            "{second:?}"
        );
        assert!(!second.iter().any(|m| m == "first start: bootstrap applied"));
    }

    /// #457: the start holds the address of the app, and settings that cannot be read are in the log while the app
    /// serves all the same, so that an admin can replace them.
    #[test]
    fn a_start_holds_the_address_and_reports_unreadable_settings() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        std::fs::create_dir(&data).unwrap();
        let bootstrap = dir.path().join("bootstrap.json");
        std::fs::write(&bootstrap, r#"{"version":1}"#).unwrap();
        let about = |lines: &[serde_json::Value]| -> usize {
            let lines = messages(lines);
            lines
                .iter()
                .filter(|line| line.starts_with("until this settings group is replaced"))
                .count()
        };
        let (code, lines) = stop(start(&data, &bootstrap, &[]));
        assert_eq!((code, about(&lines)), (Some(0), 0));
        let path = data.join("stuffcloud.sqlite3");
        let db = stuffcloud_db::Database::open(&path).unwrap();
        assert_eq!(db.former_app_hosts("", 0).unwrap(), ["stuff.localhost"]);
        let ctx = stuffcloud_db::WriteContext {
            now: 1,
            actor: None,
            dry_run: false,
        };
        let _written = db
            .put(
                "settings",
                "reserved-names",
                r#"{"names":"canary"}"#,
                &stuffcloud_db::Preconditions::default(),
                &ctx,
            )
            .unwrap();
        drop(db);
        let app = start(&data, &bootstrap, &[]);
        let answer = raw_http(
            app.address,
            "GET /api/v1/settings/reserved-names HTTP/1.1\r\nHost: stuff.localhost\r\nConnection: close\r\n\r\n",
        );
        assert!(answer.contains("unreadable-document"), "{answer}");
        let (code, lines) = stop(app);
        assert_eq!((code, about(&lines)), (Some(0), 1));
        // #477: the log says where the document breaks, and nothing of what is in it.
        let line = lines
            .iter()
            .find(|line| line["fields"]["message"] == "a stored document cannot be read")
            .unwrap();
        let mut fields = line["fields"].clone();
        let _message = fields.as_object_mut().unwrap().remove("message");
        assert_eq!(
            fields,
            serde_json::json!({
                "kind": "settings",
                "key": "reserved-names",
                "line": 1,
                "column": 17,
                "cause": "Data",
            })
        );
        assert!(!format!("{lines:?}{answer}").contains("canary"));
    }

    /// #503: the variable reaches the running app, also the 0 that switches the reserve off.
    #[test]
    fn the_reserve_of_the_disk_is_the_one_of_the_operator() {
        const LINE: &str =
            "hosting is on; uploads leave this much of the disk free (0: nobody looks)";
        let dir = tempfile::tempdir().unwrap();
        let (data, sites) = (dir.path().join("data"), dir.path().join("sites"));
        std::fs::create_dir(&data).unwrap();
        std::fs::create_dir(&sites).unwrap();
        let bootstrap = dir.path().join("bootstrap.json");
        std::fs::write(&bootstrap, r#"{"version":1}"#).unwrap();
        let reserve = |extra: &[(&str, &str)]| {
            let (code, lines) = stop(start(&data, &bootstrap, extra));
            assert_eq!(code, Some(0));
            let mut lines = lines.iter();
            let line = lines.find(|line| line["fields"]["message"] == LINE);
            line.map(|line| line["fields"]["reserve_bytes"].as_u64().unwrap())
        };
        let hosting = ("STUFFCLOUD_SITES_DIR", sites.to_str().unwrap());
        assert_eq!(reserve(&[]), None);
        for (megabytes, bytes) in [("0", 0), ("7", 7_000_000)] {
            let set = [hosting, ("STUFFCLOUD_SITES_RESERVE_MB", megabytes)];
            assert_eq!(reserve(&set), Some(bytes));
        }
    }

    /// ADR 0081: a login from a clock that was ahead is forgotten before the first answer, not only with the first cleaning.
    #[test]
    fn a_start_forgets_logins_from_the_future() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        std::fs::create_dir(&data).unwrap();
        let bootstrap = dir.path().join("bootstrap.json");
        std::fs::write(&bootstrap, r#"{"version":1}"#).unwrap();
        assert_eq!(stop(start(&data, &bootstrap, &[])).0, Some(0));
        let path = data.join("stuffcloud.sqlite3");
        rusqlite::Connection::open(&path)
            .unwrap()
            .execute_batch(
                "INSERT INTO users (login, kind, role, created_at, updated_at, provider_seen_at)
                 VALUES ('alice', 'person', 'user', 1, 1, 5), ('bob', 'person', 'user', 1, 1, 9000000000000000);",
            )
            .unwrap();
        let (code, lines) = stop(start(&data, &bootstrap, &[]));
        assert_eq!(code, Some(0));
        let said =
            |line: &&String| line.starts_with("logins through the sign-in provider that lie");
        assert_eq!(messages(&lines).iter().filter(said).count(), 1);
        let database = rusqlite::Connection::open(&path).unwrap();
        let seen = |login: &str| -> Option<i64> {
            let sql = "SELECT provider_seen_at FROM users WHERE login = ?1";
            database.query_row(sql, [login], |row| row.get(0)).unwrap()
        };
        assert_eq!((seen("alice"), seen("bob")), (Some(5), None));
    }

    /// #477: a start that fails holds no address. Nobody was there, and the address may be a mistyped one.
    #[test]
    fn a_start_that_fails_holds_no_address() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        std::fs::create_dir(&data).unwrap();
        let bootstrap = dir.path().join("bootstrap.json");
        std::fs::write(&bootstrap, r#"{"version":1}"#).unwrap();
        let (code, _lines) = stop(start(&data, &bootstrap, &[]));
        assert_eq!(code, Some(0));
        let held = || {
            stuffcloud_db::Database::open(&data.join("stuffcloud.sqlite3"))
                .unwrap()
                .former_app_hosts("", 0)
                .unwrap()
        };
        assert_eq!(held(), ["stuff.localhost"]);
        // The port is taken, which the app finds out last.
        let taken = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let failed = run(
            &["serve"],
            &[
                ("STUFFCLOUD_APP_URL", "http://stuf.localhost:8080"),
                ("STUFFCLOUD_DATA_DIR", data.to_str().unwrap()),
                (
                    "STUFFCLOUD_LISTEN",
                    &taken.local_addr().unwrap().to_string(),
                ),
                ("STUFFCLOUD_BOOTSTRAP_CONFIG", bootstrap.to_str().unwrap()),
            ],
        );
        assert_eq!(failed.status.code(), Some(1));
        let said = String::from_utf8(failed.stderr).unwrap();
        assert!(said.contains("cannot listen on"), "{said}");
        assert_eq!(held(), ["stuff.localhost"]);
    }

    /// #152: with a wrong, a broken or no secrets key the app starts and serves, and its log says
    /// which secret is unavailable and never what was in the key.
    #[test]
    fn a_secrets_key_that_does_not_work_never_stops_the_app() {
        const CANARY: &str = "canary-in-a-broken-key-file";
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        std::fs::create_dir(&data).unwrap();
        let bootstrap = dir.path().join("bootstrap.json");
        std::fs::write(&bootstrap, r#"{"version":1,"settings":{}}"#).unwrap();
        {
            let db = stuffcloud_db::Database::open(&data.join("stuffcloud.sqlite3")).unwrap();
            let _ = db.migrate().unwrap();
            crate::secrets::store_smtp(&db, &crate::common::vault(&[("k0", 7)]));
        }
        let broken = dir.path().join("broken");
        std::fs::write(&broken, CANARY).unwrap();
        let other = dir.path().join("other");
        std::fs::write(&other, crate::common::key_file(&[("k0", 8)])).unwrap();
        let name = "STUFFCLOUD_SECRETS_KEY_FILE";
        for (extra, bad_key, reason) in [
            (vec![], false, "the instance has no secrets key"),
            (
                vec![(name, broken.to_str().unwrap())],
                true,
                "the secrets key of the instance is not valid",
            ),
            (
                vec![(name, other.to_str().unwrap())],
                false,
                "it does not decrypt (another key with the same id, stored bytes or a server changed in the database, or an older format)",
            ),
        ] {
            let app = start(&data, &bootstrap, &extra);
            let address = app.address;
            let answer = raw_http(
                address,
                "GET /api/v1/features HTTP/1.1\r\nHost: stuff.localhost\r\nConnection: close\r\n\r\n",
            );
            assert!(
                answer.contains(r#"{"mail":false,"password_min_length":12,"passkeys":true,"retention":{"audit_log_days":365,"session_idle_minutes":480,"session_max_minutes":10080}}"#),
                "{answer}"
            );
            let (code, lines) = stop(app);
            assert_eq!(code, Some(0));
            let log = messages(&lines);
            assert_eq!(
                log.iter()
                    .any(|line| line.starts_with("the secrets key is not usable")),
                bad_key,
                "{log:?}"
            );
            let unavailable: Vec<_> = lines
                .iter()
                .filter(|line| {
                    line["fields"]["message"]
                        .as_str()
                        .unwrap_or_default()
                        .starts_with("a stored secret is unavailable")
                })
                .collect();
            assert_eq!(unavailable.len(), 1, "{log:?}");
            assert_eq!(unavailable[0]["fields"]["reason"], reason);
            assert_eq!(unavailable[0]["fields"]["key"], "smtp");
            assert!(!format!("{lines:?}").contains(CANARY));
        }
    }

    /// ADR 0050: what changed while the app was down, or was cut off by a crash, is right before it listens.
    #[test]
    fn the_start_makes_the_routes_right() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        std::fs::create_dir(&data).unwrap();
        let bootstrap = dir.path().join("bootstrap.json");
        std::fs::write(&bootstrap, r#"{"version":1,"settings":{}}"#).unwrap();
        {
            let db = stuffcloud_db::Database::open(&data.join("stuffcloud.sqlite3")).unwrap();
            let _ = db.migrate().unwrap();
            let zone = stuffcloud_core::zone::Zone {
                interstitial: false,
                ..stuffcloud_core::zone::Zone::default()
            };
            let _ = db
                .put_zone(
                    &stuffcloud_core::zone::Domain::parse("example.org").unwrap(),
                    &zone,
                    None,
                    &stuffcloud_db::Preconditions::default(),
                    &stuffcloud_db::WriteContext {
                        now: 1,
                        actor: None,
                        dry_run: false,
                    },
                )
                .unwrap();
        }
        let warning = "there are zones, but STUFFCLOUD_ROUTES_DIR is not set";
        let warned = |lines: &[serde_json::Value]| {
            let log = messages(lines);
            log.iter().filter(|line| line.starts_with(warning)).count()
        };
        let (code, lines) = stop(start(&data, &bootstrap, &[]));
        assert_eq!((code, warned(&lines)), (Some(0), 1));

        let routes = dir.path().join("routes");
        let old = routes.join("example.net/gone.public-account");
        std::fs::create_dir_all(old.parent().unwrap()).unwrap();
        std::fs::write(&old, "").unwrap();
        let extra = [("STUFFCLOUD_ROUTES_DIR", routes.to_str().unwrap())];
        let app = start(&data, &bootstrap, &extra);
        assert!(!old.exists());
        assert!(routes.join("example.org/.no-interstitial").is_file());
        let (code, lines) = stop(app);
        assert_eq!((code, warned(&lines)), (Some(0), 0));
    }

    /// ADR 0057: `serve` opens the directory of the sites and gives it back when it stops; one that cannot be used is said and stops
    /// nothing.
    #[test]
    fn the_start_opens_the_storage_of_the_sites() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        let sites = dir.path().join("sites");
        std::fs::create_dir(&data).unwrap();
        std::fs::create_dir(&sites).unwrap();
        let bootstrap = dir.path().join("bootstrap.json");
        std::fs::write(&bootstrap, r#"{"version":1,"settings":{}}"#).unwrap();
        let extra = [("STUFFCLOUD_SITES_DIR", sites.to_str().unwrap())];
        let is_closed = |app: &App| {
            let answer = raw_http(
                app.address,
                "GET /metrics HTTP/1.1\r\nHost: stuff.localhost\r\nConnection: close\r\n\r\n",
            );
            answer.contains("stuffcloud_site_storage_closed 1\n")
        };
        // The app answers before it has opened the storage.
        let opens = |app: &App| {
            (0..200).any(|_try| {
                std::thread::sleep(Duration::from_millis(50));
                !is_closed(app)
            })
        };
        let app = start(&data, &bootstrap, &extra);
        assert!(opens(&app));
        assert!(sites.join(".work").is_dir());
        // The directory belongs to the first process.
        let second = dir.path().join("second");
        std::fs::create_dir(&second).unwrap();
        let other = start(&second, &bootstrap, &extra);
        wait_for(&other, "the storage of the sites failed");
        assert!(is_closed(&other));
        assert_eq!(stop(app).0, Some(0));
        let (code, lines) = stop(other);
        assert_eq!(code, Some(0));
        let log = messages(&lines).join("\n");
        let place = |line: &str| {
            let place = messages(&lines).iter().position(|said| said.contains(line));
            place.unwrap_or_else(|| panic!("{line} is not in {log}"))
        };
        // Whoever has many sites does not wait for them to be counted.
        assert!(
            place("listening") < place("the storage of the sites failed"),
            "{log}"
        );
        let again = start(&data, &bootstrap, &extra);
        assert!(opens(&again));
        assert_eq!(stop(again).0, Some(0));
    }

    /// #350: a start without a key warns that TOTP secrets are plain text, the next one with a key
    /// encrypts them, and the one without that key says how many accounts cannot use their app.
    #[test]
    fn a_start_with_a_key_encrypts_the_totp_secrets() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        std::fs::create_dir(&data).unwrap();
        let bootstrap = dir.path().join("bootstrap.json");
        std::fs::write(&bootstrap, r#"{"version":1,"settings":{}}"#).unwrap();
        let open = || stuffcloud_db::Database::open(&data.join("stuffcloud.sqlite3")).unwrap();
        {
            let db = open();
            let _ = db.migrate().unwrap();
            let kind = stuffcloud_core::session::UserKind::Person;
            let role = stuffcloud_core::session::Role::User;
            let user = db.create_user("alice", kind, role, None, 1).unwrap();
            let secret = stuffcloud_core::totp::Secret::from_bytes([5; 20]);
            let _started = db.begin_totp(user.id, &secret, None, 1).unwrap();
        }
        let keys = dir.path().join("keys");
        std::fs::write(&keys, crate::common::key_file(&[("k1", 1)])).unwrap();
        let name = "STUFFCLOUD_SECRETS_KEY_FILE";
        let plain = "no secrets key is configured, so the TOTP secrets";
        let lost = "the TOTP secrets of these accounts do not open";
        for (extra, warned, encrypted) in [
            (vec![], vec![plain], false),
            (vec![(name, keys.to_str().unwrap())], vec![], true),
            (vec![], vec![lost, plain], true),
        ] {
            let app = start(&data, &bootstrap, &extra);
            let (code, lines) = stop(app);
            assert_eq!(code, Some(0));
            let log = messages(&lines);
            for text in [plain, lost] {
                assert_eq!(
                    log.iter().any(|line| line.starts_with(text)),
                    warned.contains(&text)
                );
            }
            let stored = open().totp_secrets().unwrap();
            assert_eq!(stored.len(), 1);
            assert_eq!(stored[0].form != stuffcloud_db::TotpForm::Plain, encrypted);
            assert_eq!(open().has_plain_text().unwrap(), !encrypted);
        }
    }
}
