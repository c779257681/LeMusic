FROM node:24-bookworm-slim AS ui
WORKDIR /src
COPY apps/web-app/package.json apps/web-app/package-lock.json apps/web-app/
RUN npm --prefix apps/web-app ci --no-audit --no-fund
COPY packages/ packages/
COPY apps/web-app/ apps/web-app/
RUN npm --prefix apps/web-app run build

FROM rust:bookworm AS server
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY crates/ crates/
COPY platforms/ platforms/
COPY apps/headless-cli/ apps/headless-cli/
COPY apps/desktop-tauri/src-tauri/ apps/desktop-tauri/src-tauri/
COPY apps/web-server/ apps/web-server/
RUN cargo build --locked --release -p lemusic-server

FROM debian:bookworm-slim
ARG LEMUSIC_UID=1000
ARG LEMUSIC_GID=1000
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates curl && rm -rf /var/lib/apt/lists/*
RUN groupadd --gid "${LEMUSIC_GID}" lemusic \
    && useradd --uid "${LEMUSIC_UID}" --gid "${LEMUSIC_GID}" --create-home --home-dir /app --shell /usr/sbin/nologin lemusic \
    && chmod 755 /app \
    && mkdir -p /data \
    && chown "${LEMUSIC_UID}:${LEMUSIC_GID}" /data
WORKDIR /app
ENV HOST=0.0.0.0 \
    PORT=8080 \
    LEMUSIC_DATA_DIR=/data \
    LEMUSIC_WEB_DIST=/app/web-app/dist
COPY --from=server /src/target/release/lemusic-server /usr/local/bin/lemusic-server
COPY --from=ui /src/apps/web-app/dist/ /app/web-app/dist/
USER lemusic
EXPOSE 8080
HEALTHCHECK --interval=30s --timeout=5s --start-period=5s --retries=3 CMD ["curl", "-fsS", "http://127.0.0.1:8080/healthz"]
CMD ["lemusic-server"]
