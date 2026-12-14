# syntax=docker/dockerfile:1
# Multi-stage: Vite SPA + Rust archhive-serve + yt-dlp/ffmpeg runtime.
# See DOCKER.md.

# Tauri 2.12+ / rusqlite 0.41 / zip 9 need rustc >= 1.90 (1.85 fails resolve).
ARG RUST_VERSION=1.90
ARG BUN_VERSION=1.2.5

# ---------- Frontend (lan-ui) ----------
FROM oven/bun:${BUN_VERSION}-debian AS frontend
WORKDIR /src
COPY package.json bun.lock ./
COPY scripts ./scripts
COPY plugins ./plugins
RUN bun install --frozen-lockfile
COPY index.html vite.config.ts tsconfig.json tsconfig.node.json ./
COPY public ./public
COPY src ./src
COPY eslint.config.js .prettierrc ./
RUN bun run build

# ---------- Rust server ----------
FROM rust:${RUST_VERSION}-bookworm AS backend
WORKDIR /src
RUN apt-get update && apt-get install -y --no-install-recommends \
    pkg-config libssl-dev clang cmake \
    && rm -rf /var/lib/apt/lists/*

COPY --from=frontend /src/dist ./dist
COPY src-tauri ./src-tauri
WORKDIR /src/src-tauri
RUN cargo build --release --bin archhive-serve --bin archhive-db

# ---------- Runtime ----------
FROM debian:bookworm-slim AS runtime
RUN apt-get update && apt-get install -y --no-install-recommends \
    ca-certificates curl ffmpeg python3 \
    && rm -rf /var/lib/apt/lists/* \
    && curl -fsSL https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp \
      -o /usr/local/bin/yt-dlp \
    && chmod a+rx /usr/local/bin/yt-dlp \
    && curl -fsSL https://github.com/mikf/gallery-dl/releases/latest/download/gallery-dl.bin \
      -o /usr/local/bin/gallery-dl \
    && chmod a+rx /usr/local/bin/gallery-dl || true

WORKDIR /app
COPY --from=backend /src/src-tauri/target/release/archhive-serve /usr/local/bin/archhive-serve
COPY --from=backend /src/src-tauri/target/release/archhive-db /usr/local/bin/archhive-db
COPY --from=frontend /src/dist /app/lan-ui

ENV ARCHHIVE_DATA_DIR=/data \
    ARCHHIVE_LIBRARY_PATH=/library \
    ARCHHIVE_LAN_PORT=8787 \
    ARCHHIVE_LAN_AUTH=true \
    ARCHHIVE_STATIC_UI_DIR=/app/lan-ui \
    RUST_LOG=info

VOLUME ["/data", "/library"]
EXPOSE 8787

HEALTHCHECK --interval=30s --timeout=5s --start-period=20s --retries=3 \
  CMD curl -fsS "http://127.0.0.1:8787/api/health" || exit 1

ENTRYPOINT ["/usr/local/bin/archhive-serve"]
