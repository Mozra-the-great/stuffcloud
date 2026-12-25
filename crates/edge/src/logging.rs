//! The log of `edge`: lines on standard output, JSON by default.
//!
//! What is logged about a request is decided in [`crate::service`]: the side, what was asked for, the status and
//! the time it took. Dependencies log warnings only, because their details could hold parts of a request.

use tracing::Subscriber;
use tracing_subscriber::filter::{LevelFilter, Targets};
use tracing_subscriber::fmt::MakeWriter;
use tracing_subscriber::layer::SubscriberExt as _;
use tracing_subscriber::{Layer as _, Registry, fmt};

/// The target of every line of this crate.
pub const TARGET: &str = "stuffcloud_edge";

/// A subscriber that writes to `writer`.
pub fn subscriber<W>(level: LevelFilter, json: bool, writer: W) -> impl Subscriber + Send + Sync
where
    W: for<'w> MakeWriter<'w> + Send + Sync + 'static,
{
    let targets = Targets::new()
        .with_default(LevelFilter::WARN.min(level))
        .with_target(TARGET, level);
    let layer = if json {
        fmt::layer()
            .json()
            .with_current_span(false)
            .with_span_list(false)
            .with_writer(writer)
            .boxed()
    } else {
        fmt::layer().with_writer(writer).boxed()
    };
    Registry::default().with(layer.with_filter(targets))
}

/// Logs to standard output from now on.
pub fn init(level: LevelFilter, json: bool) {
    let _already_set =
        tracing::subscriber::set_global_default(subscriber(level, json, std::io::stdout));
}
