# syntax=docker/dockerfile:1

# 1. Build the web interface. It is embedded into the Rust binary.
FROM node:22-alpine AS web
WORKDIR /src/web
COPY web/package.json web/package-lock.json ./
RUN npm ci --no-audit --no-fund
COPY web/ ./
RUN npm run build

# 2. Build the single self-contained Lantern binary (agent + relay + CLI).
FROM rust:1-bookworm AS rust
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
COPY --from=web /src/web/dist ./web/dist
RUN cargo build --release --locked -p lantern-cli

# 3. Small runtime image.
FROM debian:bookworm-slim
RUN apt-get update \
    && apt-get install -y --no-install-recommends \
        ca-certificates \
        iproute2 \
        iputils-ping \
        traceroute \
        iw \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --system --uid 10001 --home-dir /data --shell /usr/sbin/nologin lantern \
    && mkdir -p /data \
    && chown lantern:lantern /data

COPY --from=rust /src/target/release/lantern /usr/local/bin/lantern

ENV LANTERN_DATA_DIR=/data
USER lantern
EXPOSE 9000 9100
VOLUME ["/data"]

ENTRYPOINT ["lantern"]
# Default: self-hosted agent. Override with:
#   docker run ... lantern relay --bind 0.0.0.0 --port 9100
CMD ["serve", "--bind", "0.0.0.0", "--port", "9000"]
