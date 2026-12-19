# syntax=docker/dockerfile:1@sha256:572cebbc2b15e6f84c077742952674889cb63cd5e9b80abdffcbe587b6f19183

# The frontend is built outside the image and passed in as the `frontend`
# build context, which replaces this stage:
#   pnpm build && docker buildx build --build-context frontend=dist .
# Release uploads that same build to OSS, so the image embeds the uploaded files.
FROM debian:13-slim@sha256:353279db7fe205451ab3aaf24621c31ce51c344b72fc8a1e9e8003dc03833747 AS frontend
RUN echo 'Build the frontend with `pnpm build`, then pass --build-context frontend=dist' >&2 \
    && exit 1

FROM lukemathwalker/cargo-chef:0.1.78-rust-1.100.1-trixie@sha256:885f118718e924b191b9e413a1607351f9d15d94f37ac06e8c26bf8c27708ad6 AS chef
ENV RUSTUP_AUTO_INSTALL=0
WORKDIR /app

FROM chef AS planner
COPY . .
RUN cargo chef prepare --recipe-path recipe.json

FROM chef AS build-stage
ENV SQLX_OFFLINE=true
# Line tables and function names are enough for Sentry symbolication. Set here,
# not in Cargo.toml, so other release builds keep Cargo's default stripping.
ENV CARGO_PROFILE_RELEASE_DEBUG=line-tables-only
COPY --from=planner /app/recipe.json recipe.json
RUN cargo chef cook --release --locked --recipe-path recipe.json
COPY . .
COPY --from=frontend / /app/dist
ARG BUILD_SHA=dev
RUN BUILD_SHA=${BUILD_SHA} cargo build --release --locked --bin ak-asset-storage

# Split the debug info from the binary the runtime image ships. Workflows check
# the exported file against that binary with .github/scripts/check-sentry-debug-file.sh.
RUN mkdir -p /debug \
    && objcopy --only-keep-debug target/release/ak-asset-storage /debug/ak-asset-storage.debug \
    && objcopy --strip-debug target/release/ak-asset-storage \
    && objcopy --add-gnu-debuglink=/debug/ak-asset-storage.debug target/release/ak-asset-storage

FROM scratch AS debug-files
COPY --from=build-stage /debug/ /

FROM debian:13-slim@sha256:353279db7fe205451ab3aaf24621c31ce51c344b72fc8a1e9e8003dc03833747
# plocate provides `updatedb`/`plocate` for the asset search index
# Its postinst skips the initial full-filesystem scan if plocate.db exists.
# Remove the temporary placeholder: the app builds its own index elsewhere.
RUN mkdir -p /var/lib/plocate \
    && touch /var/lib/plocate/plocate.db \
    && apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates libssl3t64 plocate \
    && rm -f /var/lib/plocate/plocate.db \
    && rm -rf /var/lib/apt/lists/*
WORKDIR /app
COPY --from=build-stage /app/target/release/ak-asset-storage /app
