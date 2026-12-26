//! The commands: `serve` (without arguments too) and `healthcheck`, for the health check of the container.

use std::io::{Read as _, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream};
use std::sync::Arc;
use std::time::Duration;

use stuffcloud_edge_db::Side;
use tokio::net::TcpListener;
use tokio::sync::watch;

use crate::config::{self, Config, Variables};
use crate::logging::{self, TARGET};
use crate::server::{LIMITS, serve};
use crate::service::Service;

const OK: u8 = 0;
const FAILURE: u8 = 1;
const USAGE: u8 = 2;

const HEALTH_TIMEOUT: Duration = Duration::from_secs(3);

fn say(err: &mut dyn Write, text: &str) {
    // Nobody is left to tell when this fails.
    let _ = writeln!(err, "{text}");
}

/// Runs a command and returns the exit code: 0, 1 for a failure, 2 for wrong arguments.
pub fn run(arguments: &[String], variables: Variables<'_>, err: &mut dyn Write) -> u8 {
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    match arguments.as_slice() {
        [] | ["serve"] => match config::read(variables) {
            Ok(config) => start(&config, err),
            Err(problems) => {
                for problem in problems {
                    say(err, &format!("stuffcloud-edge: {problem}"));
                }
                FAILURE
            }
        },
        ["healthcheck"] => match config::lan_listen(variables) {
            Some(listen) if is_healthy(listen) => OK,
            _ => {
                say(err, "healthcheck: edge is not ready");
                FAILURE
            }
        },
        _ => {
            say(err, "usage: stuffcloud-edge [serve | healthcheck]");
            USAGE
        }
    }
}

/// Whether the process that listens on `listen` answers its health check with 204.
#[must_use]
pub fn is_healthy(listen: SocketAddr) -> bool {
    ask(listen).is_ok_and(|status| &status == b"HTTP/1.1 204")
}

/// The address to connect to: an unspecified one (`0.0.0.0`) is only for listening, so the loopback address stands for it.
fn reachable(listen: SocketAddr) -> SocketAddr {
    let ip = match listen.ip() {
        IpAddr::V4(ip) if ip.is_unspecified() => IpAddr::V4(Ipv4Addr::LOCALHOST),
        IpAddr::V6(ip) if ip.is_unspecified() => IpAddr::V6(Ipv6Addr::LOCALHOST),
        other => other,
    };
    SocketAddr::new(ip, listen.port())
}

fn ask(listen: SocketAddr) -> std::io::Result<[u8; 12]> {
    let mut stream = TcpStream::connect_timeout(&reachable(listen), HEALTH_TIMEOUT)?;
    stream.set_read_timeout(Some(HEALTH_TIMEOUT))?;
    stream.write_all(b"GET /healthz HTTP/1.1\r\nHost: localhost\r\n\r\n")?;
    let mut status = [0_u8; 12];
    stream.read_exact(&mut status)?;
    Ok(status)
}

fn start(config: &Config, err: &mut dyn Write) -> u8 {
    logging::init(config.level, config.json);
    let done =
        tokio::runtime::Runtime::new().and_then(|runtime| runtime.block_on(run_sides(config)));
    match done {
        Ok(()) => OK,
        Err(error) => {
            say(err, &format!("stuffcloud-edge: {error}"));
            FAILURE
        }
    }
}

/// Listens on an address and says so in the log, with the port that the system chose for port 0.
async fn listen(service: &Service, address: SocketAddr) -> std::io::Result<TcpListener> {
    let listener = TcpListener::bind(address).await?;
    let listen = listener.local_addr()?;
    tracing::info!(target: TARGET, side = service.side_name(), %listen, "listening");
    Ok(listener)
}

async fn run_sides(config: &Config) -> std::io::Result<()> {
    let (stop, stopped) = watch::channel(false);
    let lan = Arc::new(Service::new(Side::Lan, config));
    let lan_listener = listen(&lan, config.lan).await?;
    let internet = Arc::new(Service::new(Side::Internet, config));
    let tunnel_listener = match config.tunnel {
        Some(address) => Some(listen(&internet, address).await?),
        None => None,
    };
    lan.look().await;
    let lan_side = serve(lan_listener, lan, LIMITS, stopped.clone());
    let internet_side = async {
        if let Some(listener) = tunnel_listener {
            serve(listener, internet, LIMITS, stopped).await;
        }
    };
    let signal = async {
        shutdown_signal().await;
        tracing::info!(target: TARGET, "stopping");
        stop.send_replace(true)
    };
    let ((), (), _before) = tokio::join!(lan_side, internet_side, signal);
    tracing::info!(target: TARGET, "stopped");
    Ok(())
}

/// Completes on SIGTERM (what `docker stop` sends) or Ctrl+C.
async fn shutdown_signal() {
    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut signal) => signal.recv().await,
            Err(_unsupported) => std::future::pending().await,
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<Option<()>>();
    tokio::select! {
        _received = tokio::signal::ctrl_c() => {},
        _received = terminate => {},
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_health_check_connects_to_an_address_that_exists() {
        for (listen, reached) in [
            ("0.0.0.0:81", "127.0.0.1:81"),
            ("[::]:82", "[::1]:82"),
            ("192.0.2.1:83", "192.0.2.1:83"),
            ("[2001:db8::1]:84", "[2001:db8::1]:84"),
        ] {
            assert_eq!(reachable(listen.parse().unwrap()), reached.parse().unwrap());
        }
    }
}
