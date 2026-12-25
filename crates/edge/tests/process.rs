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

#[cfg(unix)]
mod lifecycle {
    use std::collections::HashMap;
    use std::io::{BufRead as _, BufReader, Read as _, Write as _};
    use std::net::TcpStream;
    use std::process::Child;
    use std::sync::mpsc;
    use std::time::Duration;

    use stuffcloud_core::site_pass::{PassKey, PasswordVersion};
    use stuffcloud_edge_db::{Contents, DatedKey, FILE_NAME, Mark, ProtectedSite, write};

    use super::*;

    const SOON: Duration = Duration::from_secs(8);

    /// Kills the process when a test fails before its end.
    struct Running(Child);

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

    #[test]
    fn both_sides_serve_until_the_signal() {
        let directory = tempfile::tempdir().unwrap();
        let contents = Contents {
            mark: Mark([1; 16]),
            sites: vec![ProtectedSite {
                host: "home.example.org".to_owned(),
                public: false,
                password_hash: String::new(),
                version: PasswordVersion([1; 16]),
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
        let output = BufReader::new(running.0.stdout.take().unwrap());
        let (send, lines) = mpsc::channel();
        let _reader = std::thread::spawn(move || {
            for line in output.lines() {
                let line: serde_json::Value = serde_json::from_str(&line.unwrap()).unwrap();
                let _nobody_listens = send.send(line["fields"].clone());
            }
        });
        let next = || lines.recv_timeout(SOON).unwrap();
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
            messages.push(line["message"].as_str().unwrap().to_owned());
        }
        assert_eq!(messages.last().unwrap(), "stopped");
        assert!(messages.contains(&"stopping".to_owned()));
        assert_eq!(running.0.wait().unwrap().code(), Some(0));
    }
}
