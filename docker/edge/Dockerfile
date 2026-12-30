# `edge` (crates/edge, H-19, ADR 0060): the only process of stuffcloud that the internet can reach.
#
# Build context: the repository root. Built and hardened like docker/app/Dockerfile: every base image is pinned by tag and
# digest, the Rust image is the channel of rust-toolchain.toml (a test in crates/edge checks it), the runtime image is distroless
# and runs as 65531 with a group of its own (65531).
#
# It writes to two directories only: empty files into that of STUFFCLOUD_EDGE_MARKS_DIR (ADR 0074), and reports about sites into that of
# STUFFCLOUD_EDGE_REPORTS_DIR (ADR 0082). Neither is in this image on purpose: without its volume no text can be read, instead of one being read again after
# the next update, and nobody can report a site, instead of a report being lost. A deployment mounts the directory that `app` writes for it read-only at /edge, with a read-only root file
# system, `cap_drop: ALL`, `no-new-privileges` and a network that reaches only Caddy. No other volume belongs here, least of all
# the data directory of `app`. Neither the user nor the group is one of `app`: it cannot change its file even where the
# mount would let it, and it reads it because `app` gives the file to this group (0640, ADR 0072, docs/EDGE.md).

# ── Stage 1: build ─────────────────────────────────────────────────────────────────────────
FROM rust:1.97.0-slim-trixie@sha256:686a437ead83701e8f871e66e838c3ec55f46b5fc235b025756396ac823bdc51 AS build

ENV RUSTUP_TOOLCHAIN=1.97.0 \
    CARGO_TERM_COLOR=never

WORKDIR /src
COPY Cargo.toml Cargo.lock rust-toolchain.toml ./
COPY crates/ crates/

RUN cargo build --release --locked -p stuffcloud-edge --bin stuffcloud-edge \
 && mkdir -p /out/edge \
 && cp target/release/stuffcloud-edge /out/stuffcloud-edge

# ── Stage 2: runtime ───────────────────────────────────────────────────────────────────────
FROM gcr.io/distroless/cc-debian13:nonroot@sha256:147226966a55b5d45e282d5c504872f2b0abcc2ef2a3a7eba44f8e175f872bdd

COPY --from=build /out/stuffcloud-edge /usr/local/bin/stuffcloud-edge
# Empty: without a mount every site with a password stays closed, and the health check fails.
COPY --from=build /out/edge /edge

# Port 8001 for the LAN listener of Caddy. The one for the tunnel listener is off until STUFFCLOUD_EDGE_TUNNEL_LISTEN is set.
ENV STUFFCLOUD_EDGE_LAN_LISTEN=0.0.0.0:8001 \
    STUFFCLOUD_EDGE_DIR=/edge

EXPOSE 8001
USER 65531:65531

HEALTHCHECK --interval=10s --timeout=5s --start-period=5s --retries=5 \
    CMD ["/usr/local/bin/stuffcloud-edge", "healthcheck"]

ENTRYPOINT ["/usr/local/bin/stuffcloud-edge"]
CMD ["serve"]
