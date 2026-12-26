//! Who has kept the server waiting for the longest, for making room (#541, ADR 0070).
//!
//! When all places are taken, it is not the one who comes that is refused: the one who has been waited for the longest goes. An honest client has
//! sent what it has to say within moments, so whoever only holds places sends its own away.

use std::collections::BTreeMap;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};

use axum::body::{Body, Bytes, HttpBody};
use hyper::body::{Frame, SizeHint};
use tokio::sync::Notify;

/// A place in a [`Line`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Turn(u64);

/// Those the server waits for, in the order in which that began.
#[derive(Debug, Default)]
pub(crate) struct Line {
    next: u64,
    waiting: BTreeMap<Turn, Arc<Notify>>,
}

impl Line {
    /// Joins at the end. `signal` is what [`Line::send_first_away`] uses.
    pub(crate) fn join(&mut self, signal: Arc<Notify>) -> Turn {
        let turn = Turn(self.next);
        self.next = self.next.saturating_add(1);
        let _new = self.waiting.insert(turn, signal);
        turn
    }

    /// Leaves; `false`: it was sent away before.
    pub(crate) fn leave(&mut self, turn: Turn) -> bool {
        self.waiting.remove(&turn).is_some()
    }

    /// Tells the one who waits for the longest to go; `false`: there is nobody.
    pub(crate) fn send_first_away(&mut self) -> bool {
        self.waiting
            .pop_first()
            .map(|(_turn, signal)| signal.notify_one())
            .is_some()
    }

    /// How many there are.
    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.waiting.len()
    }
}

/// The body of an answer that keeps something until the client has it, or is gone.
struct Keeping<T> {
    body: Body,
    _kept: T,
}

/// `body`, which drops `kept` when it is over.
pub(crate) fn keeping<T: Send + Unpin + 'static>(body: Body, kept: T) -> Body {
    Body::new(Keeping { body, _kept: kept })
}

impl<T: Unpin> HttpBody for Keeping<T> {
    type Data = Bytes;
    type Error = axum::Error;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, axum::Error>>> {
        Pin::new(&mut self.body).poll_frame(cx)
    }

    fn is_end_stream(&self) -> bool {
        self.body.is_end_stream()
    }

    fn size_hint(&self) -> SizeHint {
        self.body.size_hint()
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    async fn told(signal: &Notify) -> bool {
        tokio::time::timeout(Duration::from_millis(20), signal.notified())
            .await
            .is_ok()
    }

    #[tokio::test]
    async fn the_first_one_goes() {
        let mut line = Line::default();
        assert!(!line.send_first_away());
        let signals: Vec<Arc<Notify>> = (0..3).map(|_| Arc::default()).collect();
        let turns: Vec<Turn> = signals
            .iter()
            .map(|signal| line.join(Arc::clone(signal)))
            .collect();
        assert!(line.leave(turns[0]));
        assert!(!line.leave(turns[0]));
        assert!(line.send_first_away());
        assert!(!line.leave(turns[1]), "it was sent away");
        assert!(!told(&signals[0]).await);
        assert!(told(&signals[1]).await);
        assert!(!told(&signals[2]).await);
        assert!(line.send_first_away());
        assert!(told(&signals[2]).await);
        assert!(!line.send_first_away());
    }

    #[tokio::test]
    async fn a_body_keeps_something_and_stays_what_it_is() {
        let kept = Arc::new(());
        let body = keeping(Body::from("0123456789"), Arc::clone(&kept));
        assert_eq!(body.size_hint().exact(), Some(10));
        assert!(!body.is_end_stream());
        assert_eq!(Arc::strong_count(&kept), 2);
        assert_eq!(axum::body::to_bytes(body, 10).await.unwrap(), "0123456789");
        assert_eq!(Arc::strong_count(&kept), 1);
        assert!(keeping(Body::empty(), ()).is_end_stream());
    }
}
