#!/usr/bin/env bash
# The Worker run on this computer by `wrangler dev`, in the background: no Cloudflare account, nothing deployed.
#
#   scripts/dev.sh start | stop | restart   the relay at http://127.0.0.1:$WISP_RELAY_PORT (4898 unless set)
#   scripts/dev.sh across                   the Rust desk and phone (crates/net/tests/remote.rs) through it, the
#                                           relay stopped and started again in the middle
#
# `npm install` first. Its log is .wrangler/relay-dev/log.
set -euo pipefail
cd "$(dirname "$0")/.."
PORT="${WISP_RELAY_PORT:-4898}"
STATE=.wrangler/relay-dev
URL="http://127.0.0.1:$PORT"
mkdir -p "$STATE"

up() { curl -s --noproxy '*' --max-time 2 "$URL/" 2>/dev/null | grep -q '"relay":"wisp-study"'; }

start() {
	if up; then echo "a relay already answers at $URL" >&2; exit 1; fi
	# A process group of its own, so that stopping it stops workerd under it too.
	set -m
	node_modules/.bin/wrangler dev --port "$PORT" --ip 127.0.0.1 >>"$STATE/log" 2>&1 &
	echo $! >"$STATE/pid"
	set +m
	for _ in $(seq 1 120); do
		if up; then echo "relay at $URL"; return; fi
		sleep 0.5
	done
	echo "wrangler dev did not answer in 60 s; see $STATE/log" >&2
	exit 1
}

stop() {
	[ -f "$STATE/pid" ] || return 0
	kill -TERM -- "-$(cat "$STATE/pid")" 2>/dev/null || true
	rm -f "$STATE/pid"
	for _ in $(seq 1 40); do up || return 0; sleep 0.25; done
}

case "${1:-}" in
start) start ;;
stop) stop ;;
restart) stop; start ;;
across)
	start
	trap stop EXIT
	(cd .. && env -u HTTPS_PROXY -u https_proxy -u HTTP_PROXY -u http_proxy -u ALL_PROXY -u all_proxy \
		WISP_TEST_RELAY="$URL" WISP_TEST_RELAY_RESTART="$PWD/relay-worker/scripts/dev.sh restart" \
		cargo +stable test -p wisp_net --test remote -- --test-threads=1 --nocapture)
	;;
*) sed -n '2,9p' "$0"; exit 2 ;;
esac
