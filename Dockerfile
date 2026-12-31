# syntax=docker/dockerfile:1
# Multi-stage: Vite SPA + Rust archhive-serve + yt-dlp/ffmpeg runtime.
# See DOCKER.md.
#
# Note: archhive-serve still links the Tauri app lib, so Linux GTK/WebKit
# system packages are required at build and runtime until a GUI-free feature
# split lands.

# Tauri 2.13 needs rustc >= 1.92; tauri-plugin-dialog 2.9 needs >= 1.94;
# cargo-platform 0.3.5 in the current lock needs >= 1.97. 1.92 is insufficient.
ARG RUST_VERSION=1.97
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
# Tauri Linux prerequisites (gdk-3.0 / webkit2gtk-4.1) + usual build tools.
# https://v2.tauri.app/start/prerequisites/
RUN apt-get update && apt-get install -y --no-install-recommends \
    build-essential \
    pkg-config \
    clang \
    cmake \
    curl \
    wget \
    file \
    xz-utils \
    libssl-dev \
    libgtk-3-dev \
    libwebkit2gtk-4.1-dev \
    libayatana-appindicator3-dev \
    librsvg2-dev \
    libxdo-dev \
    patchelf \
    && rm -rf /var/lib/apt/lists/*

COPY --from=frontend /src/dist ./dist
COPY scripts/setup-binaries.sh ./scripts/setup-binaries.sh
COPY src-tauri ./src-tauri
# tauri_build externalBin requires host-triple sidecars under binaries/.
# Strip CRLF (Windows checkouts) so the bash shebang works in Linux containers.
RUN sed -i 's/\r$//' scripts/setup-binaries.sh \
    && chmod +x scripts/setup-binaries.sh \
    && bash scripts/setup-binaries.sh "$(rustc -vV | awk '/^host:/ {print $2}')"
WORKDIR /src/src-tauri
RUN cargo build --release --bin archhive-serve --bin archhive-db

# ---------- Runtime ----------
FROM debian:bookworm-slim AS runtime
# Shared libs for the Tauri-linked binary + download tools.
RUN apt-get update && apt-get install -y --no-install-recommends \
    ca-certificates \
    curl \
    ffmpeg \
    python3 \
    libgtk-3-0 \
    libwebkit2gtk-4.1-0 \
    libayatana-appindicator3-1 \
    librsvg2-2 \
    libxdo3 \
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
