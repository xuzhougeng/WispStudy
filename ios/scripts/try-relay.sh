#!/bin/bash
# The phone against a computer on this Mac (docs/dev/mobile.md): `remote_desk` answers out of a seeded scratch data
# folder through a relay of its own on 127.0.0.1:4879, the app is built for a booted simulator and handed the pairing
# link. The simulator reaches the Mac at 127.0.0.1, and a debug build takes a relay there over plain http.
#
#   ios/scripts/try-relay.sh [--source <a checkout with crates/net/examples/remote_desk.rs>] [--keep]
#
# --source builds the desk from another checkout (the relay's branch before it is merged); by default this one.
# The data folder and the desk's log are under $TMPDIR/wisp-try-relay; --keep leaves an earlier pairing in place.
# Stop it with Ctrl-C: the desk and its relay end with it.
set -euo pipefail

ios="$(cd "$(dirname "$0")/.." && pwd)"
source="$(cd "$ios/.." && pwd)"
keep=0
while [ $# -gt 0 ]; do
  case "$1" in
    --source) source="$(cd "$2" && pwd)"; shift 2 ;;
    --keep) keep=1; shift ;;
    *) echo "unknown argument $1" >&2; exit 2 ;;
  esac
done
[ -f "$source/crates/net/examples/remote_desk.rs" ] || { echo "no crates/net/examples/remote_desk.rs in $source: give --source a checkout of the relay's branch" >&2; exit 1; }

scratch="${TMPDIR:-/tmp}/wisp-try-relay"
home="$scratch/home"
if [ $keep = 0 ]; then rm -rf "$scratch"; fi
mkdir -p "$home"

echo "› building the desk and the seed in $source" >&2
(cd "$source" && cargo +stable build -q -p wisp_net --example remote_desk -p wisp_core --example seed)
target="$(cd "$source" && cargo +stable metadata --format-version 1 --no-deps | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')"
if ! find "$home" -name library.json -print -quit | grep -q .; then
  echo "› seeding $home" >&2
  WISP_STUDY_HOME="$home" "$target/debug/examples/seed" "$home" >/dev/null
fi

echo "› starting the desk (log: $scratch/desk.log)" >&2
WISP_STUDY_HOME="$home" "$target/debug/examples/remote_desk" --mock-ask --name "try-relay" >"$scratch/link" 2>"$scratch/desk.log" &
desk=$!
trap 'kill $desk 2>/dev/null || true' EXIT
for _ in $(seq 1 50); do [ -s "$scratch/link" ] && break; sleep 0.2; done
link="$(head -n 1 "$scratch/link")"
[ -n "$link" ] || { echo "the desk printed no link:" >&2; cat "$scratch/desk.log" >&2; exit 1; }
echo "› pairing link: $link" >&2

udid="$(xcrun simctl list devices booted -j | python3 -c 'import json,sys; d=[x for v in json.load(sys.stdin)["devices"].values() for x in v if x["state"]=="Booted"]; print(d[0]["udid"] if d else "")')"
[ -n "$udid" ] || { echo "no simulator is booted: boot one (open -a Simulator) and run this again" >&2; exit 1; }

echo "› building the app for $udid" >&2
(cd "$ios" && xcodegen generate -q && xcodebuild build -project WispStudy.xcodeproj -scheme WispStudy -destination "id=$udid" -derivedDataPath build -quiet)
xcrun simctl install "$udid" "$ios/build/Build/Products/Debug-iphonesimulator/WispStudy.app"
xcrun simctl launch "$udid" com.wisp.study.ios >/dev/null
sleep 2
xcrun simctl openurl "$udid" "$link"
echo "› the app asks whether to pair with try-relay: say 配对. The desk's log follows; Ctrl-C ends it." >&2
tail -f "$scratch/desk.log"
