//! The body of an upload as the store reads it: exactly as long as announced, and never endless.

use std::io;
use std::pin::Pin;
use std::task::{Context, Poll, ready};
use std::time::Duration;

use axum::body::{Body, Bytes};
use hyper::body::Body as _;
use tokio::io::{AsyncRead, ReadBuf};
use tokio::time::{Instant, Sleep, sleep};

/// Why a body did not arrive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Broken {
    /// The connection ended before all of it was there.
    Cut,
    /// It is longer than announced.
    TooLong,
    /// Nothing came for too long.
    Stalled,
    /// It took too long in all.
    TooSlow,
}

/// A body on its way in.
pub(crate) struct Incoming {
    body: Body,
    chunk: Bytes,
    /// How many bytes are still to come, those in `chunk` not among them.
    missing: u64,
    idle: Duration,
    /// When the wait for the next bytes is too long. Counted from the moment nothing was there: a slow disk is no fault of
    /// the client.
    stalled: Pin<Box<Sleep>>,
    waiting: bool,
    end: Pin<Box<Sleep>>,
    broken: Option<Broken>,
}

impl Incoming {
    /// A body of `length` bytes that waits for the next ones `idle` at most, and takes `longest` in all.
    pub(crate) fn new(body: Body, length: u64, idle: Duration, longest: Duration) -> Self {
        Self {
            body,
            chunk: Bytes::new(),
            missing: length,
            idle,
            stalled: Box::pin(sleep(idle)),
            waiting: false,
            end: Box::pin(sleep(longest)),
            broken: None,
        }
    }

    /// Why it did not arrive; `None`: it did, or nobody read it to the end.
    pub(crate) const fn broken(&self) -> Option<Broken> {
        self.broken
    }

    fn fail(&mut self, broken: Broken) -> io::Error {
        self.broken = Some(broken);
        io::Error::other("the body did not arrive")
    }

    /// Waits for the next bytes; an empty piece is the end.
    fn poll_chunk(&mut self, cx: &mut Context<'_>) -> Poll<Result<Bytes, Broken>> {
        loop {
            let frame = match Pin::new(&mut self.body).poll_frame(cx) {
                Poll::Ready(frame) => frame,
                Poll::Pending => {
                    if !self.waiting {
                        self.waiting = true;
                        self.stalled.set(sleep(self.idle));
                    }
                    if self.end.as_mut().poll(cx).is_ready() {
                        return Poll::Ready(Err(Broken::TooSlow));
                    }
                    ready!(self.stalled.as_mut().poll(cx));
                    return Poll::Ready(Err(Broken::Stalled));
                }
            };
            // One that always has a few bytes never waits.
            if Instant::now() >= self.end.deadline() {
                return Poll::Ready(Err(Broken::TooSlow));
            }
            let Some(frame) = frame else {
                let whole = self.missing == 0;
                return Poll::Ready(whole.then(Bytes::new).ok_or(Broken::Cut));
            };
            let Ok(data) = frame.map_err(|_cut| Broken::Cut)?.into_data() else {
                continue;
            };
            if data.is_empty() {
                continue;
            }
            self.waiting = false;
            let length = u64::try_from(data.len()).unwrap_or(u64::MAX);
            match self.missing.checked_sub(length) {
                Some(missing) => self.missing = missing,
                None => return Poll::Ready(Err(Broken::TooLong)),
            }
            return Poll::Ready(Ok(data));
        }
    }
}

impl AsyncRead for Incoming {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        if self.chunk.is_empty() {
            match ready!(self.poll_chunk(cx)) {
                Ok(chunk) => self.chunk = chunk,
                Err(broken) => return Poll::Ready(Err(self.fail(broken))),
            }
        }
        let length = self.chunk.len().min(buffer.remaining());
        let piece = self.chunk.split_to(length);
        buffer.put_slice(&piece);
        Poll::Ready(Ok(()))
    }
}

#[cfg(test)]
#[path = "incoming_tests.rs"]
mod tests;
