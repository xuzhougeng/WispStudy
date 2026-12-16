#!/bin/bash
# Makes the demo's fixtures: what the real tools answer for the seed example's libraries.
#
#     ios/Demo/make.sh
#
# 1. typesets the sample article (article/typeset.swift) into fixtures/demo-article.pdf;
# 2. runs the `seed` example into a scratch WISP_STUDY_HOME (with the library halfway through its
#    screening, for 筛选), and adds the demo's paper with
#    that PDF, its reading marks and a conversation (paper/, a helper outside the workspace);
# 3. gives that paper the demo's podcast: its sound and script, kept in fixtures/ as
#    「播客 - …」 (made once with DeepSeek's two voices from the article, as the desktop's 播客
#    makes one, and kept: making it again costs a script and speech);
# 4. calls the tools of `remote::ALLOWED` the phone shows through `wisp`, and keeps each
#    answer as fixtures/calls/<n>.json, listed with its arguments in fixtures/calls.json.
#
# The ids in the fixtures change with every run (they carry the time); the app reads them
# from the fixtures and hard-codes none. Check the result in: the app is built from it.
set -euo pipefail
cd "$(dirname "$0")/../.."
root=$(pwd)
demo="$root/ios/Demo"
out="$demo/fixtures"
# A fixed scratch folder, so the folders the tools name are the same on every machine.
home=/tmp/wisp-study-demo
rm -rf "$home" && mkdir -p "$home"

xcrun swift "$demo/article/typeset.swift" "$out/demo-article.pdf"

cargo +stable build -p wisp_cli
cargo +stable build -p wisp_core --example seed
"$root/target/debug/examples/seed" "$home" --screening
# The helper uses the workspace's lock, so it builds what the workspace builds.
cp "$root/Cargo.lock" "$demo/paper/Cargo.lock"
added=$(CARGO_TARGET_DIR="$root/target/demo-paper" cargo +stable run --release --manifest-path "$demo/paper/Cargo.toml" -- "$home" 植物根尖单细胞 "$out/demo-article.pdf")
echo "$added"
paper=$(echo "$added" | sed -n 's/^added \([^ ]*\) .*/\1/p')
# The podcast's files are attached under their own names, which are what the demo finds them by.
python3 - "$out" > "$home/podcast.json" <<'PY'
import glob, json, sys
print(json.dumps([{"path": path, "kind": "other"} for path in sorted(glob.glob(sys.argv[1] + "/播客 - *"))]))
PY
"$root/target/debug/wisp" add_files --data-dir "$home" -l 植物根尖单细胞 --paper-id "$paper" --files "$(cat "$home/podcast.json")" > /dev/null

rm -rf "$out/calls" && mkdir -p "$out/calls"
WISP_STUDY_HOME="$home" python3 - "$root/target/debug/wisp" "$out" <<'PY'
import json, subprocess, sys, os, re
wisp, out = sys.argv[1], sys.argv[2]
index = []

def call(tool, args):
    """Runs one tool as `wisp <tool> --flag value …` and keeps its answer."""
    argv = [wisp, tool]
    for key, value in args.items():
        # The arguments are kept as the phone sends them (the schema's names); the flags are those names in kebab case.
        flag = "--" + re.sub(r"([A-Z])", lambda m: "-" + m.group(1).lower(), key)
        argv += [flag, value if isinstance(value, str) else json.dumps(value)]
    done = subprocess.run(argv, capture_output=True, text=True)
    if done.returncode != 0:
        sys.exit(f"{' '.join(argv)} failed: {done.stderr or done.stdout}")
    answer = json.loads(done.stdout)
    name = f"calls/{len(index) + 1:03d}-{tool}.json"
    with open(os.path.join(out, name), "w") as f:
        json.dump(answer, f, ensure_ascii=False, indent=1)
    index.append({"tool": tool, "args": args, "file": name})
    return answer

libraries = call("list_libraries", {})["libraries"]
for library in libraries:
    lib = library["id"]
    call("library_status", {"library": lib})
    papers = call("list_papers", {"library": lib, "limit": 200})["papers"]
    conversations = [c["id"] for c in call("list_note_sources", {"library": lib})["conversations"]]
    for paper in papers:
        record = call("get_paper", {"library": lib, "paperId": paper["id"]})
        call("list_pdf_annotations", {"library": lib, "paperId": paper["id"], "limit": 200})
        conversations += [c["id"] for c in call("list_note_sources", {"library": lib, "paperId": paper["id"]})["conversations"]]
        if any(f.get("format") == "pdf" for f in record.get("files", [])):
            call("list_references", {"library": lib, "paperId": paper["id"], "limit": 200})
            call("read_fulltext", {"library": lib, "paperId": paper["id"], "page": 1, "pages": 8})
    # 筛选's queue, whole: the demo works out its parts and pages from it, and keeps the decisions made in memory.
    call("screening_queue", {"library": lib, "limit": 50})
    for podcast in call("list_podcasts", {"library": lib})["podcasts"]:
        call("read_podcast", {"library": lib, "paperId": podcast["paperId"]})
    for conversation in conversations:
        answer = call("read_conversation", {"library": lib, "id": conversation, "maxChars": 100000})
        # `shown` is what remote::shown makes of an answer: its citation labels as links. These
        # answers carry no labels, so it is the text itself.
        for message in answer["messages"]:
            if message["role"] == "assistant":
                message["shown"] = message["text"]
        with open(os.path.join(out, index[-1]["file"]), "w") as f:
            json.dump(answer, f, ensure_ascii=False, indent=1)

with open(os.path.join(out, "calls.json"), "w") as f:
    json.dump({"about": "Made by ios/Demo/make.sh from the seed example through the real tools; do not edit by hand.", "calls": index}, f, ensure_ascii=False, indent=1)
print(f"{len(index)} calls kept in {out}")
PY
