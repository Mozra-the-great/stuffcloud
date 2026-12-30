//! `edge`: the only process of stuffcloud that the internet can reach (H-19, ADR 0006, ADR 0060).
//!
//! It does three things. It asks visitors for the password of a site: Caddy asks it before each request to such a site
//! (`forward_auth`) and passes the form of the password on to it. And it hands a text that can be read once to the first
//! visitor who confirms (ADR 0074): Caddy gets the page that asks from it, passes the form on, and sends the text only
//! after its yes. It takes reports about sites from anybody and leaves each as a file for `app` (ADR 0082).
//!
//! - [`config`]: the environment.
//! - [`server`]: one TCP listener per listener of Caddy, with limits of time, size and connections.
//! - [`service`]: what a request gets. The path counts as it arrives, nothing is cleaned or decoded.
//! - [`answer`]: the answers, each with a header set of `docs/security/hosting.md`; the only place that sets a cookie.
//! - [`limits`]: how often somebody may try a password, and how many checks run at once.
//! - [`report_limits`]: how often somebody may report a site.
//! - [`logging`]: the log. It never has the name of a site, an address, a path or a cookie.
//! - [`cli`]: `serve` and `healthcheck`.
//!
//! What a visitor sends is parsed in `stuffcloud-core`, where the fuzz targets reach it. The review checklist is
//! `docs/security/edge-review.md`. This crate never depends on `stuffcloud-app` or `stuffcloud-db`
//! (`scripts/ci/check_edge_dependencies.py`).

pub mod answer;
pub mod cli;
pub mod config;
pub mod limits;
pub mod logging;
pub mod report_limits;
pub mod server;
pub mod service;
