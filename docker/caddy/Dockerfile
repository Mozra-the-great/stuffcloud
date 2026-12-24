# Caddy with the static web build baked in, for the local development stack (compose.dev.yml).
#
# Build context: the repository root (`docker compose` sets it). The web build needs `web/` only
# (the pixel art comes from the kern package); `.dockerignore` lets nothing else in.
#
# Every base image is pinned by tag and digest (CI: scripts/ci/check_container_hardening.py);
# Dependabot proposes updates for both. The runtime stage runs as an unprivileged user; the
# compose service adds the read-only root filesystem, `cap_drop: ALL` and `no-new-privileges`.

# ── Stage 1: build the web app (Node and pnpm are not part of the final image) ─────────────
FROM node:24.24.0-trixie-slim@sha256:dba4ec110a0d6a2f5c030319586a231e634325e344b80577e25f9cbf303aa6f7 AS web-build

ENV COREPACK_ENABLE_DOWNLOAD_PROMPT=0 \
    CI=true

WORKDIR /repo/web
# The version of pnpm comes from `packageManager` in web/package.json.
RUN corepack enable

COPY web/ /repo/web/

# --ignore-scripts: no dependency runs code at install time; --frozen-lockfile: the lockfile
# decides. The filter builds the app and the workspace packages it depends on.
RUN pnpm install --frozen-lockfile --ignore-scripts \
 && pnpm --filter "@stuffcloud/web..." build

# ── Stage 2: Caddy ─────────────────────────────────────────────────────────────────────────
# Alone it is the proxy of compose.authentik.yml, which needs no web build.
FROM caddy:2.11.9-alpine@sha256:003a97808e781aa9f7e75cc2f43d34d461099031faf5e20faefb9f61126836f0 AS proxy

# The image gives the binary the right to bind ports below 1024 (a file capability). The
# stack listens on 8080/8090 only, so remove it: a process that has dropped every capability
# then cannot gain one back through the file either.
RUN setcap -r /usr/bin/caddy

# A new volume takes over the owner of the directory it is mounted on.
RUN mkdir -p /data && chown -R 65532:65532 /data

USER 65532:65532

# ── Stage 3: Caddy with the web build ──────────────────────────────────────────────────────
FROM proxy

COPY --from=web-build /repo/web/apps/web/dist/ /srv/app/

USER 65532:65532
