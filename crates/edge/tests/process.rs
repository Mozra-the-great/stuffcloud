//! The real program: its arguments, its start and its end, and the image that holds it.

#![expect(
    clippy::unwrap_used,
    reason = "clippy.toml allows these inside #[test] functions; the helpers here are only called from tests"
)]

use std::path::Path;
use std::process::{Command, Output, Stdio};

fn command() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_stuffcloud-edge"));
    let _same = command.env_clear().stdin(Stdio::null());
    command
}

fn run(arguments: &[&str], variables: &[(&str, &str)]) -> (Option<i32>, String) {
    let Output { status, stderr, .. } = command()
        .args(arguments)
        .envs(variables.iter().copied())
        .output()
        .unwrap();
    (status.code(), String::from_utf8(stderr).unwrap())
}

#[test]
fn wrong_arguments_and_a_wrong_environment_are_explained() {
    let (code, said) = run(&["dance"], &[]);
    assert_eq!(
        (code, said.trim()),
        (Some(2), "usage: stuffcloud-edge [serve | healthcheck]")
    );
    for arguments in [&[][..], &["serve"]] {
        let (code, said) = run(arguments, &[("STUFFCLOUD_LOG_LEVEL", "loud")]);
        assert_eq!(code, Some(1));
        let lines: Vec<&str> = said.lines().collect();
        assert_eq!(
            lines,
            [
                "stuffcloud-edge: STUFFCLOUD_EDGE_DIR must be a directory that exists",
                "stuffcloud-edge: STUFFCLOUD_LOG_LEVEL must be error, warn, info or debug",
            ]
        );
    }
}

#[test]
fn the_health_check_fails_when_nobody_listens() {
    // The port belongs to this test, and nobody accepts there after it is closed.
    let address = {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.local_addr().unwrap().to_string()
    };
    for listen in [address.as_str(), "nowhere"] {
        let (code, said) = run(&["healthcheck"], &[("STUFFCLOUD_EDGE_LAN_LISTEN", listen)]);
        assert_eq!(
            (code, said.trim()),
            (Some(1), "healthcheck: edge is not ready")
        );
    }
}

#[test]
fn a_port_that_is_taken_stops_the_start() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap().to_string();
    let (code, said) = run(
        &["serve"],
        &[
            ("STUFFCLOUD_EDGE_DIR", env!("CARGO_MANIFEST_DIR")),
            ("STUFFCLOUD_EDGE_LAN_LISTEN", &address),
        ],
    );
    assert_eq!(code, Some(1));
    assert!(said.starts_with("stuffcloud-edge: "), "{said}");
}

#[test]
fn the_dockerfile_builds_with_the_pinned_toolchain() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let read = |name: &str| std::fs::read_to_string(root.join(name)).unwrap();
    let toolchain = read("rust-toolchain.toml");
    let channel = toolchain
        .lines()
        .find_map(|line| line.strip_prefix("channel = "))
        .unwrap()
        .trim_matches('"')
        .to_owned();
    let from = format!("FROM rust:{channel}-");
    assert!(
        read("docker/edge/Dockerfile")
            .lines()
            .any(|line| line.starts_with(&from))
    );
}

/// #104: `edge` has a user and a group of its own, and `app` makes the directory for that group.
#[test]
fn the_images_give_edge_a_group_of_its_own() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let has = |name: &str, line: &str| {
        let text = std::fs::read_to_string(root.join(name)).unwrap();
        assert!(text.lines().any(|found| found.trim() == line), "{line}");
    };
    has("docker/edge/Dockerfile", "USER 65531:65531");
    // That of root: a new volume that `edge` starts with first must not become its own.
    has(
        "docker/edge/Dockerfile",
        "COPY --from=build /out/edge /edge",
    );
    has("docker/app/Dockerfile", "USER 65532:65532");
    has(
        "docker/app/Dockerfile",
        "COPY --from=build --chown=65532:65531 /out/for-edge/ /",
    );
    // What `edge` writes to belongs to `edge` (ADR 0074).
    has(
        "docker/app/Dockerfile",
        "COPY --from=build --chown=65531:65531 /out/of-edge/ /",
    );
}

#[cfg(unix)]
mod lifecycle {
    use std::collections::HashMap;
    use std::io::{BufRead as _, BufReader, Read as _, Write as _};
    use std::net::TcpStream;
    use std::process::Child;
    use std::sync::mpsc;
    use std::time::Duration;

    use stuffcloud_core::site_pass::{PassKey, PasswordVersion};
    use stuffcloud_edge_db::{Contents, DatedKey, FILE_NAME, Mark, Password, ProtectedSite, write};

    use super::*;

    const SOON: Duration = Duration::from_secs(8);

    /// Kills the process when a test fails before its end.
    struct Running(Child);

    impl Running {
        /// The lines of the log as they come, so that nobody waits for ever for one that does not.
        fn log(&mut self) -> mpsc::Receiver<serde_json::Value> {
            let output = BufReader::new(self.0.stdout.take().unwrap());
            let (send, lines) = mpsc::channel();
            let _reader = std::thread::spawn(move || {
                for line in output.lines() {
                    let line = serde_json::from_str(&line.unwrap()).unwrap();
                    let _nobody_listens = send.send(line);
                }
            });
            lines
        }
    }

    impl Drop for Running {
        fn drop(&mut self) {
            let _gone = self.0.kill();
            let _status = self.0.wait();
        }
    }

    fn status_of(address: &str, host: &str) -> String {
        let mut stream = TcpStream::connect(address).unwrap();
        stream.set_read_timeout(Some(SOON)).unwrap();
        write!(stream, "GET /authorize HTTP/1.1\r\nHost: {host}\r\n\r\n").unwrap();
        let mut status = [0_u8; 12];
        stream.read_exact(&mut status).unwrap();
        String::from_utf8(status.to_vec()).unwrap()
    }

    /// The first thing that `edge` says after its address, with a directory whose rights are `mode`.
    fn said_at_the_start(directory: &Path, mode: u32) -> serde_json::Value {
        use std::os::unix::fs::PermissionsExt as _;
        let rights = |mode| {
            std::fs::set_permissions(directory, std::fs::Permissions::from_mode(mode)).unwrap();
        };
        rights(mode);
        let mut running = Running(
            command()
                .env("STUFFCLOUD_EDGE_DIR", directory)
                .env("STUFFCLOUD_EDGE_LAN_LISTEN", "127.0.0.1:0")
                .stdout(Stdio::piped())
                .spawn()
                .unwrap(),
        );
        let lines = running.log();
        let next = || lines.recv_timeout(SOON).unwrap();
        let first = next();
        let message = first.pointer("/fields/message").unwrap();
        assert_eq!(message, "listening");
        let said = next();
        rights(0o700);
        said
    }

    /// Nobody has to ask first: an operator who forgot the group reads it in the log of the start.
    #[test]
    fn a_file_that_cannot_be_read_is_reported_at_the_start() {
        let directory = tempfile::tempdir().unwrap();
        let said = said_at_the_start(directory.path(), 0o700);
        assert_eq!(said["level"], "ERROR");
        assert_eq!(
            said["fields"]["message"],
            "the file of the app cannot be read: nobody gets into a site with a password"
        );
        assert_eq!(
            said["fields"]["error"],
            "there is no file; app writes it at its start"
        );
        let said = said_at_the_start(directory.path(), 0o050);
        let error = said["fields"]["error"].as_str().unwrap();
        assert!(
            error.starts_with("no permission to read it: the directory belongs to the group "),
            "{error}"
        );
    }

    #[test]
    fn both_sides_serve_until_the_signal() {
        let directory = tempfile::tempdir().unwrap();
        let contents = Contents {
            mark: Mark([1; 16]),
            sites: vec![ProtectedSite {
                host: "home.example.org".to_owned(),
                public: false,
                password: Some(Password {
                    hash: String::new(),
                    version: PasswordVersion([1; 16]),
                }),
                once: None,
            }],
            keys: vec![DatedKey {
                key: PassKey::new([1; 32]),
                made_at: 1,
            }],
        };
        write(directory.path(), &contents).unwrap();
        let mut running = Running(
            command()
                .env("STUFFCLOUD_EDGE_DIR", directory.path())
                .env("STUFFCLOUD_EDGE_LAN_LISTEN", "0.0.0.0:0")
                .env("STUFFCLOUD_EDGE_TUNNEL_LISTEN", "127.0.0.1:0")
                .stdout(Stdio::piped())
                .spawn()
                .unwrap(),
        );
        let lines = running.log();
        let next = || lines.recv_timeout(SOON).unwrap()["fields"].clone();
        let mut ports = HashMap::new();
        for _ in 0..2 {
            let line = next();
            assert_eq!(line["message"], "listening");
            let address = line["listen"]
                .as_str()
                .unwrap()
                .replace("0.0.0.0", "127.0.0.1");
            let _new = ports.insert(line["side"].as_str().unwrap().to_owned(), address);
        }
        assert_eq!(status_of(&ports["lan"], "home.example.org"), "HTTP/1.1 401");
        assert_eq!(
            status_of(&ports["internet"], "home.example.org"),
            "HTTP/1.1 404"
        );
        let port = ports["lan"].rsplit(':').next().unwrap();
        let healthy =
            |listen: &str| run(&["healthcheck"], &[("STUFFCLOUD_EDGE_LAN_LISTEN", listen)]).0;
        assert_eq!(healthy(&ports["lan"]), Some(0));
        assert_eq!(
            healthy(&format!("0.0.0.0:{port}")),
            Some(0),
            "an address to listen on"
        );
        assert_eq!(healthy(&ports["internet"]), Some(1), "404 is not healthy");
        std::fs::remove_file(directory.path().join(FILE_NAME)).unwrap();
        assert_eq!(healthy(&ports["lan"]), Some(1));

        let killed = Command::new("kill")
            .args(["-TERM", &running.0.id().to_string()])
            .status()
            .unwrap();
        assert!(killed.success());
        let mut messages = Vec::new();
        while let Ok(line) = lines.recv_timeout(SOON) {
            messages.push(line["fields"]["message"].as_str().unwrap().to_owned());
        }
        assert_eq!(messages.last().unwrap(), "stopped");
        assert!(messages.contains(&"stopping".to_owned()));
        assert_eq!(running.0.wait().unwrap().code(), Some(0));
    }
}
