//! `edge`: the only process of stuffcloud that the internet can reach (H-19, ADR 0006, ADR 0060).
//!
//! It does one thing so far: it asks visitors for the password of a site. Caddy asks it before each request to such a site
//! (`forward_auth`) and passes the form of the password on to it. Reports and burn-after-reading come later; until
//! then their paths are unknown here.
//!
//! - [`config`]: the environment.
//! - [`server`]: one TCP listener per listener of Caddy, with limits of time, size and connections.
//! - [`service`]: what a request gets. The path counts as it arrives, nothing is cleaned or decoded.
//! - [`answer`]: the answers, each with a header set of `docs/security/hosting.md`; the only place that sets a cookie.
//! - [`limits`]: how often somebody may try a password, and how many checks run at once.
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
pub mod server;
pub mod service;
