//! The two listeners. Which one a connection came in on is all that `edge` knows about LAN and internet (ADR 0009): each has a
//! [`Service`] of its own, and no header changes that.
//!
//! A connection carries one request. It has to send its headers and be done in a limited time, and there is a limited number
//! of them for each side; more wait in the queue of the system until one is done.

use std::convert::Infallible;
use std::sync::Arc;
use std::time::Duration;

use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper_util::rt::{TokioIo, TokioTimer};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Semaphore, watch};

use crate::logging::TARGET;
use crate::service::Service;

/// What one listener puts up with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Connections at once.
    pub connections: u32,
    /// Time for the headers.
    pub header_time: Duration,
    /// Time for everything: headers, body, the check of a password, the answer.
    pub total_time: Duration,
    /// Bytes of the headers.
    pub header_bytes: usize,
    /// Time for open connections after the signal to stop.
    pub stop_time: Duration,
    /// How often what means nothing any more about who reported a site is forgotten.
    pub tidy_every: Duration,
}

/// The limits of the process. The total time is longer than the wait for a password check
/// ([`crate::limits::MAX_WAIT`]) after a slow body ([`crate::service::BODY_TIME`]), and shorter than the 20 seconds that Caddy waits
/// for an answer (`response_header_timeout` in serving.caddy).
pub const LIMITS: Limits = Limits {
    connections: 128,
    header_time: Duration::from_secs(5),
    total_time: Duration::from_secs(15),
    header_bytes: 65_536,
    stop_time: Duration::from_secs(8),
    tidy_every: Duration::from_mins(10),
};

/// The pause after a connection could not be taken, for example because there are no file handles left.
const ACCEPT_PAUSE: Duration = Duration::from_millis(100);

async fn connection(stream: TcpStream, service: Arc<Service>, limits: Limits) {
    let respond = service_fn(|request| {
        let service = Arc::clone(&service);
        async move { Ok::<_, Infallible>(service.handle(request).await) }
    });
    let serve = http1::Builder::new()
        .timer(TokioTimer::new())
        .header_read_timeout(limits.header_time)
        .max_header_size(limits.header_bytes)
        .max_buf_size(limits.header_bytes)
        .keep_alive(false)
        .serve_connection(TokioIo::new(stream), respond);
    // Whatever went wrong is the business of the other end; there is nobody to tell.
    let _ended = tokio::time::timeout(limits.total_time, serve).await;
}

/// Serves one side until `stop` changes, then lets the open connections finish.
pub async fn serve(
    listener: TcpListener,
    service: Arc<Service>,
    limits: Limits,
    mut stop: watch::Receiver<bool>,
) {
    let places = Arc::new(Semaphore::new(
        usize::try_from(limits.connections).unwrap_or(1),
    ));
    let mut tidy = tokio::time::interval(limits.tidy_every);
    loop {
        let next = async {
            let place = Arc::clone(&places).acquire_owned().await;
            (place, listener.accept().await)
        };
        let (place, accepted) = tokio::select! {
            _changed = stop.changed() => break,
            _tick = tidy.tick() => {
                service.tidy();
                continue;
            }
            next = next => next,
        };
        match accepted {
            Ok((stream, _caddy)) => {
                let service = Arc::clone(&service);
                let _task = tokio::spawn(async move {
                    let _place = place;
                    connection(stream, service, limits).await;
                });
            }
            Err(error) => {
                tracing::warn!(target: TARGET, side = service.side_name(), %error, "cannot take a connection");
                tokio::time::sleep(ACCEPT_PAUSE).await;
            }
        }
    }
    drop(listener);
    let all = places.acquire_many(limits.connections);
    let _done = tokio::time::timeout(limits.stop_time, all).await;
}
