#!/usr/bin/env python3
"""Put one platform's packages on the release of a tag, without waiting for the others.

    python3 publish.py v0.47.0 dist/WispStudy-v0.47.0-linux-x64.tar.gz

Every package job of release.yml runs this at its end, so up to four of them
may be at it at the same moment. The first makes the release; each uploads its
own files; and two things are everybody's: `SHA256SUMS`, which the app holds a
download against, and a line at the top of the notes on the packages that are
not there yet. Neither is added to: both are worked out from what the release
holds (GitHub keeps every file's sha256), written where they differ, and read
again until they stand. So whoever writes last has seen every package that was
there before, and a job run again puts right what it finds.

The notes are .github/release-notes/<tag>.md of the folder it is run in, the
checkout of the tag. The tests are publish_test.py, run in CI.
"""

import hashlib
import json
import os
import random
import subprocess
import sys
import tempfile
import time

SUMS = "SHA256SUMS"

# What a whole release holds, by the end of the file's name, and what a person calls it.
PACKAGES = [
    ("-windows-x64-setup.exe", "Windows"),
    ("-macos-arm64.dmg", "macOS（Apple 芯片）"),
    ("-macos-x64.dmg", "macOS（Intel）"),
    ("-linux-x64.tar.gz", "Linux"),
]

# The line on what is missing ends in this, by which it is found again.
MARK = "<!-- packages on their way -->"


class Failed(Exception):
    """A `gh` command that did not succeed."""


def run_gh(*args):
    # Its JSON plain, also where a person's settings have it in colour.
    env = {k: v for k, v in os.environ.items() if k not in ("CLICOLOR_FORCE", "GH_FORCE_TTY")} | {"NO_COLOR": "1"}
    done = subprocess.run(["gh", *args], capture_output=True, text=True, encoding="utf-8", env=env)
    if done.returncode != 0:
        raise Failed(f"gh {' '.join(args[:3])}: {done.stderr.strip() or done.stdout.strip()}")
    return done.stdout


def sums(assets):
    """`SHA256SUMS` of the packages in `assets` (name to sha256), as sha256sum writes it."""
    return "".join(f"{assets[name]}  {name}\n" for name in sorted(assets))


def notes_with(body, names):
    """The notes `body` with the line on the packages `names` lacks: put first, changed, or taken away."""
    lines = body.replace("\r\n", "\n").split("\n")
    rest = [line for line in lines if MARK not in line]
    if len(rest) != len(lines) and rest and not rest[0]:
        rest = rest[1:]
    missing = [label for end, label in PACKAGES if not any(name.endswith(end) for name in names)]
    if not missing:
        return "\n".join(rest)
    line = f"> **还在路上的安装包：{'、'.join(missing)}。**哪个平台先打包好就先传上来，没看到的请过一会儿再来。 {MARK}"
    return "\n".join([line, "", *rest])


class Release:
    def __init__(self, tag, gh=run_gh, wait=time.sleep):
        self.tag, self.gh, self.wait = tag, gh, wait

    def read(self):
        """The release as it stands: its notes, its packages (name to sha256) and the sha256 of its SHA256SUMS."""
        found = json.loads(self.gh("api", f"repos/{{owner}}/{{repo}}/releases/tags/{self.tag}"))
        # A file still on its way up is not there yet.
        assets = {}
        for asset in found["assets"]:
            if asset.get("state") != "uploaded":
                continue
            digest = asset.get("digest") or ""
            if not digest.startswith("sha256:"):
                raise Failed(f"no sha256 yet for {asset['name']}")
            assets[asset["name"]] = digest[len("sha256:"):]
        held = assets.pop(SUMS, None)
        return (found.get("body") or "").replace("\r\n", "\n"), assets, held

    def patiently(self, what, tries=6):
        """`what()`, again after a little while when it fails: another job is at the same release, or GitHub is slow."""
        for left in reversed(range(tries)):
            try:
                return what()
            except Failed as err:
                if not left:
                    raise
                print(f"{err}; once more", flush=True)
                self.wait(3 + random.random() * 5)

    def make(self):
        """The release, made when it is not there. Without files: made with some it would be a draft until they are
        up, and another job would make a second one."""
        try:
            return self.read()
        except Failed:
            pass
        notes = f".github/release-notes/{self.tag}.md"
        how = ["--notes-file", notes] if os.path.isfile(notes) else ["--generate-notes"]
        try:
            self.gh("release", "create", self.tag, "--verify-tag", "--title", f"Wisp Study {self.tag}", *how)
        except Failed as err:
            # Another job was first; if not, the reading below fails and says why.
            print(err, flush=True)
        return self.patiently(self.read)

    def upload(self, files):
        def missing():
            _, assets, _ = self.read()
            return [f for f in files if assets.get(os.path.basename(f)) != file_sha256(f)]

        def go():
            for file in missing():
                self.gh("release", "upload", self.tag, file, "--clobber")
            left = missing()
            if left:
                raise Failed(f"not on the release yet: {', '.join(map(os.path.basename, left))}")

        self.patiently(go)

    def settle(self):
        """`SHA256SUMS` and the notes brought in line with the packages, until a reading finds nothing to change."""
        def go():
            body, assets, held = self.read()
            text, notes = sums(assets), notes_with(body, assets)
            right = held == hashlib.sha256(text.encode()).hexdigest()
            if right and notes == body:
                return
            with tempfile.TemporaryDirectory() as folder:
                if not right:
                    self.gh("release", "upload", self.tag, write(folder, SUMS, text), "--clobber")
                if notes != body:
                    self.gh("release", "edit", self.tag, "--notes-file", write(folder, "notes.md", notes))
            raise Failed("SHA256SUMS or the notes were behind and have been written")

        self.patiently(go, tries=12)


def write(folder, name, text):
    path = os.path.join(folder, name)
    with open(path, "w", encoding="utf-8", newline="\n") as out:
        out.write(text)
    return path


def file_sha256(path):
    with open(path, "rb") as file:
        return hashlib.file_digest(file, "sha256").hexdigest() if hasattr(hashlib, "file_digest") else hashlib.sha256(file.read()).hexdigest()


def publish(tag, files, gh=run_gh, wait=time.sleep):
    release = Release(tag, gh, wait)
    release.make()
    release.upload(files)
    release.settle()


def main(argv):
    # A Windows runner's own encoding cannot say 芯片.
    sys.stdout.reconfigure(encoding="utf-8")
    if len(argv) < 3:
        print(__doc__, file=sys.stderr)
        return 2
    try:
        publish(argv[1], argv[2:])
    except Failed as err:
        print(f"::error::{err}")
        return 1
    print(f"On {argv[1]}: {', '.join(map(os.path.basename, argv[2:]))}")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
