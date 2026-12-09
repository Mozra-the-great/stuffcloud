//! Why a test that asserts on a captured log line has its subscriber on every thread that can
//! reach that line (issue 262).
//!
//! `tracing` decides once per call site whether anyone listens and caches the answer. While one
//! scoped subscriber is the only one registered in the process, the registry takes the answer
//! from the subscriber of the thread that happens to reach the call site first. A thread
//! without a subscriber says "never", and the thread that does capture loses that line for good,
//! at most until the next subscriber is registered. That is how a retry test that captured its
//! log lost the retry lines when another test, which did not capture, reached the same call
//! sites first. A thread whose subscriber is interested says "sometimes", whatever else it
//! does, and nothing is lost.
//!
//! A test binary of its own: the precondition (exactly one registered subscriber) holds only in
//! a process where nothing else registers one, and the registry never forgets what an earlier
//! test did to a call site.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;

use tracing::span::{Attributes, Id, Record};
use tracing::{Event, Metadata, Subscriber};

/// Counts the events it sees and is interested in everything.
struct Counter(Arc<AtomicUsize>);

impl Subscriber for Counter {
    fn enabled(&self, _metadata: &Metadata<'_>) -> bool {
        true
    }

    fn new_span(&self, _span: &Attributes<'_>) -> Id {
        Id::from_u64(1)
    }

    fn record(&self, _span: &Id, _values: &Record<'_>) {}

    fn record_follows_from(&self, _span: &Id, _follows: &Id) {}

    fn event(&self, _event: &Event<'_>) {
        let _before = self.0.fetch_add(1, Ordering::SeqCst);
    }

    fn enter(&self, _span: &Id) {}

    fn exit(&self, _span: &Id) {}
}

/// One call site; the first thread to log through it decides what the others see.
fn lost_line() {
    tracing::warn!(target: "stuffcloud::mail", "mail not delivered, trying again");
}

/// A second call site, for the case where the first thread has a subscriber too.
fn kept_line() {
    tracing::warn!(target: "stuffcloud::mail", "mail not delivered, trying again");
}

#[test]
fn a_thread_without_a_subscriber_hides_a_line_unless_the_other_thread_listens_too() {
    let mine = Arc::new(AtomicUsize::new(0));
    let _guard = tracing::subscriber::set_default(Counter(Arc::clone(&mine)));

    // A thread with no subscriber reaches the call site first and caches "never" for it.
    thread::spawn(lost_line).join().unwrap();
    lost_line();
    assert_eq!(
        mine.load(Ordering::SeqCst),
        0,
        "tracing no longer lets a thread without a subscriber hide a line from another thread's \
         subscriber: the rule \"every test that reaches a log line captures it\" can go, and so \
         can this test"
    );

    // The same, but the thread that gets there first has an interested subscriber as well.
    let theirs = Arc::new(AtomicUsize::new(0));
    let theirs_in_thread = Arc::clone(&theirs);
    thread::spawn(move || {
        let _guard = tracing::subscriber::set_default(Counter(theirs_in_thread));
        kept_line();
    })
    .join()
    .unwrap();
    kept_line();
    assert_eq!(theirs.load(Ordering::SeqCst), 1);
    assert_eq!(mine.load(Ordering::SeqCst), 1);
}
