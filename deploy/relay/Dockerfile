# syntax=docker/dockerfile:1
# `wisp relay` in a container: the relay between Wisp Study's phones and computers (docs/dev/mobile.md, "The
# relay's wire"). Only the windowless crates are built (`-p wisp_cli`); the window and its libraries are not.
# Built from the repository's root: docker compose does that (docker-compose.yml), or by hand
#   docker build -f deploy/relay/Dockerfile -t wisp-study-relay .
# What is left out of the context is in Dockerfile.dockerignore beside this file.

# The toolchain of rust-toolchain.toml; RUSTUP_TOOLCHAIN keeps rustup from fetching its components (clippy).
ARG RUST=1.99.1
FROM rust:${RUST}-bookworm AS build
ARG RUST
ENV RUSTUP_TOOLCHAIN=${RUST}
WORKDIR /src
COPY . .
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    cargo build --release --locked -p wisp_cli && cp target/release/wisp /wisp

FROM debian:bookworm-slim
RUN useradd --system --uid 10001 --no-create-home relay
COPY --from=build /wisp /usr/local/bin/wisp
USER relay
# It reads no data folder and writes nothing to disk: no volume.
ENTRYPOINT ["wisp", "relay"]
# Inside the container, on loopback only: Caddy, in the same network namespace (docker-compose.yml), is the one
# that reaches it, and from loopback its `X-Real-IP` is believed.
CMD ["--bind", "127.0.0.1:4879"]
