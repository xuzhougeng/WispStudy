# `wisp relay` in Docker, behind Caddy

Wisp Study's phone apps reach the computer through a relay (`docs/dev/mobile.md`, "The relay's wire"). This folder runs `wisp relay` on a server of your own with Docker: the relay in one container, [Caddy](https://caddyserver.com) in front of it for HTTPS, its certificate from Let's Encrypt and renewed by itself. The other ways are `wisp relay` behind nginx by hand (`docs/CLI.md`, 手机的中转服务器) and the Cloudflare Worker (`relay-worker/README.md`).

## What you need

- A server that stays on, reachable from the internet, with Docker and its `compose` plugin ([Install Docker Engine](https://docs.docker.com/engine/install/)).
- A domain name (or a name under one) whose DNS `A` record (and `AAAA`, for IPv6) points to the server.
- Ports 80 and 443 open to the server: Caddy answers Let's Encrypt's challenge on them.

## Run it

```sh
git clone https://github.com/xuzhougeng/WispStudy.git
cd WispStudy/deploy/relay
cp .env.example .env
# set DOMAIN in .env, for example DOMAIN=relay.example.com
docker compose up -d --build
```

The first build compiles `wisp` from the repository (the windowless crates only), which takes some minutes. Then check it:

```sh
curl https://relay.example.com/
```

A relay of Wisp Study answers `{"relay":"wisp-study","version":1}`. Put `https://relay.example.com` into Wisp Study at 设置 › 手机 › 中转服务器, then 配对新手机.

To update: `git pull`, then `docker compose up -d --build` again. The relay keeps nothing on disk: rooms are in memory, and after a restart the computer and the phones open them again by themselves. To stop it: `docker compose down` (add `-v` to forget Caddy's certificates too).

## How it is put together

- `Dockerfile` builds `wisp` (`cargo build --release --locked -p wisp_cli`, the toolchain of `rust-toolchain.toml`) and copies it into a small Debian image, run as an unprivileged user. Its context is the repository's root; `Dockerfile.dockerignore` leaves out what the build does not read.
- `docker-compose.yml` runs Caddy and the relay. The relay shares Caddy's network namespace (`network_mode: "service:caddy"`) and listens on its loopback, `127.0.0.1:4879`: nothing outside reaches it but through Caddy, and Caddy's requests come from loopback, which is the only place `wisp relay` believes `X-Real-IP` from. With the two on a Docker network instead, every phone would be counted as Caddy's address, and ten rooms an hour (`OPENED_AN_HOUR`) would be all the server opens.
- `Caddyfile` proxies `$DOMAIN` to the relay, sets `X-Real-IP` to the caller's address, and passes a frame on at once (`flush_interval -1`). Caddy holds a long poll (25 s at most) without any timeout to set.

## Trying it on one computer

`DOMAIN=http://localhost` in `.env` serves plain HTTP on port 80, with no certificate. The phones take plain `http` only for an address on the local network, so this is for trying the relay with `remote_desk` and `remote_phone` (`docs/dev/debugging.md`), or with the Rust tests:

```sh
WISP_TEST_RELAY=http://localhost WISP_TEST_RELAY_RESTART="docker compose -f deploy/relay/docker-compose.yml restart relay" \
    cargo test -p wisp_net --test remote -- --test-threads=1
```

(from the repository's root; the second variable has the test restart the relay midway, as it does its own).

Not tried: Docker was not installed on the Mac this folder was written on, so neither the image nor the compose file has been built or run, and the certificate path needs a real domain. What was checked is that the build's context (the repository less `Dockerfile.dockerignore`) builds `wisp` with `--locked`.

## A key

`docs/dev/mobile.md`, "A relay with a key": a relay may open rooms only for a computer that sends its key. Set `WISP_RELAY_KEY` in `.env` (any long random string, for example from `openssl rand -base64 32`) and `docker compose up -d` again; `wisp relay` reads it from the environment, so it is in no command line, and logs it nowhere. The same key goes into Wisp Study on the computer, under the relay's address. The phones need nothing. (A `wisp relay` from before the key passes the variable over and opens rooms for anyone: `GET /` then says no `"key": true`.)

The computer waits on a WebSocket where the relay offers one (`docs/dev/mobile.md`, "A socket for the side that waits"), which `wisp relay` does. Caddy's `reverse_proxy` passes the upgrade by itself; behind nginx it needs the lines in `docs/CLI.md`. Without them the upgrade fails and the computer long-polls as before.

## A published image (not set up)

The image is built where it runs. A published one would spare the server the compile: a job in `.github/workflows/release.yml` that, on a pushed tag `v<version>`, builds this `Dockerfile` for `linux/amd64` and `linux/arm64` (`docker/setup-qemu-action`, `docker/setup-buildx-action`, `docker/build-push-action`) and pushes it to the GitHub Container Registry as `ghcr.io/xuzhougeng/wisp-study-relay:<version>` and `:latest`, with `packages: write` permission and the workflow's `GITHUB_TOKEN` (no other secret). `docker-compose.yml` would then name that `image:` and keep `build:` for those who build it themselves. No workflow does this yet.
