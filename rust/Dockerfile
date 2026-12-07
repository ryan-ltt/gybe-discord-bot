# Rust bot image for Railway, which uses it when the service variable
# RAILWAY_DOCKERFILE_PATH is rust/Dockerfile. Build context is the repo root:
#   docker build -f rust/Dockerfile .

FROM rust:1-slim-bookworm AS build
WORKDIR /app

# Dependencies first, so code changes don't rebuild them
COPY rust/Cargo.toml rust/Cargo.lock rust/
RUN mkdir rust/src && echo "fn main() {}" > rust/src/main.rs \
    && cargo build --release --manifest-path rust/Cargo.toml \
    && rm -rf rust/src

COPY rust/src rust/src
# Make sure cargo sees the real main.rs as newer than the placeholder build
RUN touch rust/src/main.rs && cargo build --release --manifest-path rust/Cargo.toml

FROM debian:bookworm-slim
# TLS certificates for Discord, the setlist site and Supabase
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/*
WORKDIR /app
COPY --from=build /app/rust/target/release/gybe-bot /app/gybe-bot
# The bot reads src/data relative to its working directory: the committed
# history scan lives here, and so do live files unless DATA_DIR points at a volume
COPY src/data/clueless-history.json src/data/clueless-history.json

CMD ["/app/gybe-bot"]
