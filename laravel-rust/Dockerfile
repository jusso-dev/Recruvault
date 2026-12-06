# Recruvault on Laravel for Rust. One image runs every role: the web server (default command),
# `migrate --force`, `queue:work`, and `schedule:work`, chosen by the container's command.

FROM node:22.23.4-alpine3.24@sha256:fe4f6d74e20370acb04ad889077d14d0f64a9c8ea6a42bc60cddf1e844699914 AS assets
WORKDIR /app
COPY package.json package-lock.json ./
RUN npm ci
COPY vite.config.ts tsconfig.json ./
COPY resources ./resources
COPY public ./public
RUN npm run build

FROM rust:1.100-bookworm AS build
WORKDIR /app
COPY Cargo.toml Cargo.lock build.rs ./
COPY src ./src
COPY database ./database
COPY tests ./tests
RUN cargo build --release --locked && cp target/release/laravel-rust /recruvault

FROM debian:bookworm-slim AS runtime
RUN apt-get update && apt-get upgrade -y && \
    apt-get install -y --no-install-recommends ca-certificates curl && \
    rm -rf /var/lib/apt/lists/* && \
    useradd --system --uid 10001 --home /app app
WORKDIR /app
COPY --from=build /recruvault /app/recruvault
COPY --from=assets /app/public ./public
COPY resources/views ./resources/views
# Application files stay root-owned and read-only; only storage/ is writable (tmpfs in production).
RUN mkdir -p storage/app storage/logs && chown -R app:app storage
USER app
ENV APP_ENV=production APP_DEBUG=false SERVER_HOST=0.0.0.0 SERVER_PORT=8000 LOG_CHANNEL=stderr
EXPOSE 8000
HEALTHCHECK --interval=30s --timeout=5s --start-period=20s --retries=3 \
  CMD ["curl", "-fsS", "http://127.0.0.1:8000/up"]
CMD ["/app/recruvault"]
