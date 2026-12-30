//! The environment of `edge`. Every problem is reported at once, and the process does not start with one.
//!
//! | Variable | Default | Meaning |
//! |---|---|---|
//! | `STUFFCLOUD_EDGE_DIR` | required | directory of the file that `app` writes for `edge` (ADR 0060); mount it read-only |
//! | `STUFFCLOUD_EDGE_MARKS_DIR` | unset | directory in which `edge` notes that a text was read that can be read once (ADR 0074); writable for `edge` and `app`, and on a disk that outlasts a restart. Unset: nobody can read such a text |
//! | `STUFFCLOUD_EDGE_REPORTS_DIR` | unset | directory in which `edge` puts the reports about sites until `app` takes them over (ADR 0082); as the one above, and another one. Unset: nobody can report a site |
//! | `STUFFCLOUD_EDGE_LAN_LISTEN` | `127.0.0.1:8001` | address for the LAN listener of Caddy |
//! | `STUFFCLOUD_EDGE_TUNNEL_LISTEN` | unset | address for the tunnel listener of Caddy, another port. What arrives here is from the internet. Unset: there is no tunnel |
//! | `STUFFCLOUD_EDGE_SITE_SCHEME` | `https` | how visitors reach the sites; `http` for the dev stack only |
//! | `STUFFCLOUD_EDGE_PASSWORD_CHECKS` | `2` | password checks at once for each listener, 1 to 16; each needs the memory of one hash (19 MiB by default) |
//! | `STUFFCLOUD_LOG_LEVEL` | `info` | `error`, `warn`, `info` or `debug` |
//! | `STUFFCLOUD_LOG_FORMAT` | `json` | `json` or `text` |
//!
//! Only Caddy may reach the two ports: `edge` believes what it says about the address of the client.

use std::net::SocketAddr;
use std::path::PathBuf;

use stuffcloud_core::csrf::Scheme;
use tracing_subscriber::filter::LevelFilter;

/// Where the LAN side listens when nothing else is said.
pub const DEFAULT_LAN_LISTEN: &str = "127.0.0.1:8001";

/// The variable of the address of the LAN side.
pub const LAN_LISTEN: &str = "STUFFCLOUD_EDGE_LAN_LISTEN";

/// The configuration of the process.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    /// The directory of the file that `app` writes.
    pub directory: PathBuf,
    /// The directory of the marks of the texts that were read.
    pub marks: Option<PathBuf>,
    /// The directory of the reports that wait for `app`.
    pub reports: Option<PathBuf>,
    /// The address for the LAN listener.
    pub lan: SocketAddr,
    /// The address for the tunnel listener.
    pub tunnel: Option<SocketAddr>,
    /// The scheme of the sites.
    pub scheme: Scheme,
    /// Password checks at once, for each side.
    pub checks: usize,
    /// What is logged.
    pub level: LevelFilter,
    /// JSON lines instead of text.
    pub json: bool,
}

/// Reads a variable; an empty one counts as unset.
pub type Variables<'a> = &'a dyn Fn(&str) -> Option<String>;

/// The variables and what is wrong with them so far.
struct Reader<'a> {
    variables: Variables<'a>,
    problems: Vec<String>,
}

impl Reader<'_> {
    fn text(&self, name: &str) -> Option<String> {
        (self.variables)(name).filter(|value| !value.is_empty())
    }

    /// The value of a variable, as `parse` understands it; `rule` says what it has to be.
    fn value<T>(
        &mut self,
        name: &str,
        default: &str,
        rule: &str,
        parse: impl FnOnce(&str) -> Option<T>,
    ) -> Option<T> {
        let found = parse(&self.text(name).unwrap_or_else(|| default.to_owned()));
        if found.is_none() {
            self.problems.push(format!("{name} must be {rule}"));
        }
        found
    }

    fn directory(&mut self, name: &str) -> Option<PathBuf> {
        self.value(name, "", "a directory that exists", |text| {
            Some(PathBuf::from(text)).filter(|path| path.is_dir())
        })
    }

    fn address(&mut self, name: &str, default: &str) -> Option<SocketAddr> {
        self.value(
            name,
            default,
            "an address and a port, such as 0.0.0.0:8001",
            |text| text.parse().ok(),
        )
    }
}

const MARKS_DIR: &str = "STUFFCLOUD_EDGE_MARKS_DIR";

const REPORTS_DIR: &str = "STUFFCLOUD_EDGE_REPORTS_DIR";

const TUNNEL_LISTEN: &str = "STUFFCLOUD_EDGE_TUNNEL_LISTEN";

/// The address for the LAN side alone, for the health check.
#[must_use]
pub fn lan_listen(variables: Variables<'_>) -> Option<SocketAddr> {
    let mut reader = Reader {
        variables,
        problems: Vec::new(),
    };
    reader.address(LAN_LISTEN, DEFAULT_LAN_LISTEN)
}

/// Reads the configuration.
///
/// # Errors
///
/// One sentence for each problem.
pub fn read(variables: Variables<'_>) -> Result<Config, Vec<String>> {
    let mut reader = Reader {
        variables,
        problems: Vec::new(),
    };
    let directory = reader.directory("STUFFCLOUD_EDGE_DIR");
    let marks = reader
        .text(MARKS_DIR)
        .and_then(|_set| reader.directory(MARKS_DIR));
    let reports = reader
        .text(REPORTS_DIR)
        .and_then(|_set| reader.directory(REPORTS_DIR));
    let lan = reader.address(LAN_LISTEN, DEFAULT_LAN_LISTEN);
    let tunnel = reader
        .text(TUNNEL_LISTEN)
        .and_then(|_set| reader.address(TUNNEL_LISTEN, ""));
    // Port 0 is a free one of the system, another one each time.
    if let (Some(lan), Some(tunnel)) = (lan, tunnel)
        && lan.port() == tunnel.port()
        && lan.port() != 0
    {
        reader.problems.push(format!(
            "{LAN_LISTEN} and {TUNNEL_LISTEN} must have different ports: the port says whether a request is from the internet"
        ));
    }
    let scheme = reader.value(
        "STUFFCLOUD_EDGE_SITE_SCHEME",
        "https",
        "https or http",
        |text| match text {
            "https" => Some(Scheme::Https),
            "http" => Some(Scheme::Http),
            _ => None,
        },
    );
    let checks = reader.value(
        "STUFFCLOUD_EDGE_PASSWORD_CHECKS",
        "2",
        "a number from 1 to 16",
        |text| text.parse().ok().filter(|checks| (1..=16).contains(checks)),
    );
    let level = reader.value(
        "STUFFCLOUD_LOG_LEVEL",
        "info",
        "error, warn, info or debug",
        |text| match text {
            "error" => Some(LevelFilter::ERROR),
            "warn" => Some(LevelFilter::WARN),
            "info" => Some(LevelFilter::INFO),
            "debug" => Some(LevelFilter::DEBUG),
            _ => None,
        },
    );
    let json = reader.value(
        "STUFFCLOUD_LOG_FORMAT",
        "json",
        "json or text",
        |text| match text {
            "json" => Some(true),
            "text" => Some(false),
            _ => None,
        },
    );
    match (directory, lan, scheme, checks, level, json) {
        (Some(directory), Some(lan), Some(scheme), Some(checks), Some(level), Some(json))
            if reader.problems.is_empty() =>
        {
            Ok(Config {
                directory,
                marks,
                reports,
                lan,
                tunnel,
                scheme,
                checks,
                level,
                json,
            })
        }
        _ => Err(reader.problems),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read_with(set: &[(&str, &str)]) -> Result<Config, Vec<String>> {
        read(&|name| {
            set.iter()
                .find(|(known, _)| *known == name)
                .map(|(_, value)| (*value).to_owned())
        })
    }

    /// A directory that exists on every machine.
    const DIRECTORY: (&str, &str) = ("STUFFCLOUD_EDGE_DIR", env!("CARGO_MANIFEST_DIR"));

    fn problems(name: &str, value: &str) -> Vec<String> {
        read_with(&[DIRECTORY, (name, value)]).unwrap_err()
    }

    #[test]
    fn the_defaults() {
        let expected = Config {
            directory: PathBuf::from(env!("CARGO_MANIFEST_DIR")),
            marks: None,
            reports: None,
            lan: "127.0.0.1:8001".parse().unwrap(),
            tunnel: None,
            scheme: Scheme::Https,
            checks: 2,
            level: LevelFilter::INFO,
            json: true,
        };
        assert_eq!(read_with(&[DIRECTORY]).unwrap(), expected);
        assert_eq!(
            read_with(&[DIRECTORY, (TUNNEL_LISTEN, ""), (LAN_LISTEN, "")]).unwrap(),
            expected
        );
    }

    #[test]
    fn every_variable_is_read() {
        let config = read_with(&[
            DIRECTORY,
            (MARKS_DIR, env!("CARGO_MANIFEST_DIR")),
            (REPORTS_DIR, concat!(env!("CARGO_MANIFEST_DIR"), "/src")),
            (LAN_LISTEN, "0.0.0.0:81"),
            (TUNNEL_LISTEN, "[::]:82"),
            ("STUFFCLOUD_EDGE_SITE_SCHEME", "http"),
            ("STUFFCLOUD_EDGE_PASSWORD_CHECKS", "16"),
            ("STUFFCLOUD_LOG_LEVEL", "debug"),
            ("STUFFCLOUD_LOG_FORMAT", "text"),
        ])
        .unwrap();
        assert_eq!(config.marks, Some(config.directory.clone()));
        assert_eq!(config.reports, Some(config.directory.join("src")));
        assert_eq!(config.lan, "0.0.0.0:81".parse().unwrap());
        assert_eq!(config.tunnel, Some("[::]:82".parse().unwrap()));
        assert_eq!((config.scheme, config.checks), (Scheme::Http, 16));
        assert_eq!((config.level, config.json), (LevelFilter::DEBUG, false));
        for (text, level) in [("error", LevelFilter::ERROR), ("warn", LevelFilter::WARN)] {
            let config = read_with(&[DIRECTORY, ("STUFFCLOUD_LOG_LEVEL", text)]).unwrap();
            assert_eq!(config.level, level);
        }
        let config = read_with(&[DIRECTORY, ("STUFFCLOUD_EDGE_PASSWORD_CHECKS", "1")]).unwrap();
        assert_eq!(config.checks, 1);
    }

    #[test]
    fn a_wrong_value_is_named_with_its_rule() {
        for (name, value, rule) in [
            ("STUFFCLOUD_EDGE_SITE_SCHEME", "ftp", "https or http"),
            (
                "STUFFCLOUD_EDGE_PASSWORD_CHECKS",
                "0",
                "a number from 1 to 16",
            ),
            (
                "STUFFCLOUD_EDGE_PASSWORD_CHECKS",
                "17",
                "a number from 1 to 16",
            ),
            (
                "STUFFCLOUD_EDGE_PASSWORD_CHECKS",
                "two",
                "a number from 1 to 16",
            ),
            (
                "STUFFCLOUD_LOG_LEVEL",
                "trace",
                "error, warn, info or debug",
            ),
            ("STUFFCLOUD_LOG_FORMAT", "xml", "json or text"),
            (
                LAN_LISTEN,
                "8001",
                "an address and a port, such as 0.0.0.0:8001",
            ),
            (
                TUNNEL_LISTEN,
                "tunnel",
                "an address and a port, such as 0.0.0.0:8001",
            ),
        ] {
            assert_eq!(problems(name, value), [format!("{name} must be {rule}")]);
        }
    }

    #[test]
    fn every_problem_is_reported_at_once() {
        let found = read_with(&[("STUFFCLOUD_LOG_FORMAT", "x"), (LAN_LISTEN, "x")]).unwrap_err();
        assert_eq!(found.len(), 3);
        assert_eq!(
            found[0],
            "STUFFCLOUD_EDGE_DIR must be a directory that exists"
        );
        let missing = concat!(env!("CARGO_MANIFEST_DIR"), "/missing");
        assert_eq!(
            read_with(&[("STUFFCLOUD_EDGE_DIR", missing)])
                .unwrap_err()
                .len(),
            1
        );
        assert_eq!(
            problems(REPORTS_DIR, missing),
            ["STUFFCLOUD_EDGE_REPORTS_DIR must be a directory that exists"]
        );
    }

    #[test]
    fn the_two_sides_have_ports_of_their_own() {
        let both =
            |lan, tunnel| read_with(&[DIRECTORY, (LAN_LISTEN, lan), (TUNNEL_LISTEN, tunnel)]);
        let refused = both("127.0.0.1:9000", "0.0.0.0:9000").unwrap_err();
        assert_eq!(refused.len(), 1);
        assert!(refused[0].contains("different ports"));
        assert!(both("127.0.0.1:9000", "127.0.0.1:9001").is_ok());
        assert!(both("127.0.0.1:0", "127.0.0.1:0").is_ok());
    }

    #[test]
    fn the_health_check_reads_the_address_alone() {
        assert_eq!(
            lan_listen(&|_| None),
            Some("127.0.0.1:8001".parse().unwrap())
        );
        assert_eq!(
            lan_listen(&|name| (name == LAN_LISTEN).then(|| "0.0.0.0:9".to_owned())),
            Some("0.0.0.0:9".parse().unwrap())
        );
        assert_eq!(lan_listen(&|_| Some("x".to_owned())), None);
    }
}
