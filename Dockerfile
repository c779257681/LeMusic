FROM node:24-bookworm-slim AS ui
WORKDIR /ui
COPY apps/web-ui/package*.json ./
RUN npm ci --no-audit --no-fund
COPY apps/web-ui/ ./
RUN npm run build

FROM rust:bookworm AS provider
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY crates/ crates/
COPY platforms/ platforms/
COPY apps/headless-cli/ apps/headless-cli/
COPY apps/desktop-tauri/src-tauri/ apps/desktop-tauri/src-tauri/
COPY apps/web-server/ apps/web-server/
RUN cargo build --locked --release -p lemusic-web-provider

FROM node:24-bookworm-slim
WORKDIR /app
ENV HOST=0.0.0.0 PORT=8080 DATA_DIR=/data PROVIDER_BIN=/usr/local/bin/lemusic-web-provider
COPY --from=provider /src/target/release/lemusic-web-provider /usr/local/bin/
COPY --from=ui /ui/dist/ web-ui/dist/
COPY apps/web-server/server.mjs apps/web-server/provider.mjs apps/web-server/library.mjs web-server/
RUN mkdir -p /data && chown node:node /data
USER node
EXPOSE 8080
HEALTHCHECK --interval=30s --timeout=5s --start-period=5s --retries=3 CMD ["node","-e","fetch('http://127.0.0.1:8080/healthz').then(r=>process.exit(r.ok?0:1)).catch(()=>process.exit(1))"]
CMD ["node","web-server/server.mjs"]
