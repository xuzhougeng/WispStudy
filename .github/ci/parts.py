#!/usr/bin/env python3
"""Which parts of the repository a change touches, and so which CI jobs run.

    git diff --name-only BASE...HEAD | python3 .github/ci/parts.py ci
    git diff --name-only BASE...HEAD | python3 .github/ci/parts.py rehearsal
    python3 .github/ci/parts.py ci --all
    python3 .github/ci/parts.py ci --none

Reads the changed paths, one per line, on stdin and prints one line per part,
`name=true` or `name=false`, as GitHub's step outputs are written. `--all` (or
no path at all, which is what a failed diff gives) runs every part; `--none`
runs none (a push to main that brought only what passed CI already).

The tables below are the whole rule. A path runs every part whose table has a
pattern for it. A path in no table runs everything: a new folder is tested by
everything until it is given a row. When in doubt a path runs more, never less.
The tests are parts_test.py, run in CI before anything is decided.
"""

import fnmatch
import sys

# CI (.github/workflows/ci.yml). Patterns are fnmatch's, matched against the
# whole path: `*` crosses `/`, so "android/*" is everything under android/.
CI = {
    # The three Rust jobs (Windows, macOS, Linux). What the Rust build reads from
    # outside crates/ and src/ is here too: assets/ by build.rs, the locales by
    # i18n, and Linux's job runs scripts/linux-build-deps.sh.
    "desktop": [
        "crates/*", "src/*", "vendor/*", "assets/*", "locales/*",
        "Cargo.toml", "Cargo.lock", "build.rs", "rust-toolchain.toml", ".cargo/*",
        "scripts/linux-build-deps.sh", "plugins/obsidian/*",
    ],
    # The tutorials: compiled into the app as text (include_str! in
    # wisp_core::tutorial) and read there at run time, so what can break is
    # what wisp_core's tutorial tests hold them to (every page in PAGES, the
    # shelf, sections and links), on any system alike. One Linux job runs those
    # tests, without the window; when the desktop runs, it runs them too.
    "tutorials": [
        "site/tutorials/*", "site/en/tutorials/*",
    ],
    # The Android app: android/, and what its Gradle build takes from elsewhere
    # (android/app/build.gradle.kts, android/remote/build.gradle.kts): the page
    # an answer is drawn in, the demo's fixtures, the icon, and the test vectors
    # shared with the desktop. Its version is its own (android/RELEASE.md).
    "android": [
        "android/*",
        "ios/WispStudy/Web/*", "ios/Demo/fixtures/*",
        "assets/branding/app-icon.png",
        "crates/core/data/remote_vectors.json",
    ],
    # The iPhone app: no job. Tested on a Mac by whoever changes it, in the
    # simulator, before it is pushed (ios/README.md), and ios/scripts/archive.sh
    # runs its unit tests before every TestFlight upload. A runner with Xcode
    # costs ten times a Linux one and its simulator failed tests at random; the
    # protocol is held to the shared vectors by the Rust and Android tests. What
    # the Android build takes from ios/ is in "android" above, so that still runs.
    "local": [
        "ios/*",
    ],
    # The relay as a Cloudflare Worker: a package of its own.
    "worker": [
        "relay-worker/*",
    ],
    # Read by people only, or by nothing CI runs: no job. The tutorials are
    # under site/ too, and also in their own table above; deploy/ is the relay's
    # Docker files, which no job builds; the release notes are read by the
    # release's publisher (publish.py) only. A Markdown file a build reads (a plugin's
    # README in crates/) is also in that build's table, so it still runs it.
    "docs": [
        "docs/*", "site/*", "*.md", "LICENSE", ".gitignore", ".gitattributes",
        "deploy/*", ".github/release-notes/*",
    ],
    # The packaging scripts: built by the release rehearsal (below), which a
    # pull request touching them starts; no CI job.
    "packaging": [
        "scripts/package-*", "scripts/sign-*", "scripts/*.iss",
    ],
    # This rule: its tests (parts_test.py) run in 「What changed」 for every
    # change, and they are what holds it, so a change to it alone runs no job.
    # A rule that leaves a path out shows there as a failed case.
    "rule": [
        ".github/ci/*",
    ],
}

# The release rehearsal (.github/workflows/release.yml on a pull request that
# touches it, .github/ci/ or scripts/): which desktop packages are built
# unsigned. A script belongs to the package it builds; a change to the
# workflow or to a script not named here rehearses every package. Only those
# paths are looked at (the rest of a pull request is CI's): a change to this
# rule is held by its tests in CI, and builds nothing.
# A tag or a manual run builds all without asking this rule. The APK is not
# here: it has its own release and rehearsal (android-release.yml).
REHEARSAL = {
    "macos": ["scripts/package-macos.sh"],
    "windows": ["scripts/package-windows.ps1", "scripts/sign-windows-esigner.ps1", "scripts/wisp-study.iss"],
    "linux": ["scripts/package-linux.sh", "scripts/linux-build-deps.sh"],
}

# Each table: its parts, the paths that run all of them (the workflows), and
# the paths it looks at (None: every path). Anything else under .github/ is in
# no table, so it runs everything too.
TABLES = {
    "ci": (CI, [".github/workflows/*"], None),
    "rehearsal": (REHEARSAL, [".github/workflows/release.yml"], ["scripts/*", ".github/workflows/release.yml"]),
}


def matches(path, patterns):
    return any(fnmatch.fnmatchcase(path, pattern) for pattern in patterns)


def parts(kind, paths):
    """The parts `paths` touch: a dict of every part of the table `kind` to whether it runs."""
    table, everything, scope = TABLES[kind]
    paths = [p.strip() for p in paths if p.strip()]
    run = {name: False for name in table}
    # No path at all is a diff that failed: everything. Paths that are all
    # outside the table's scope are none of its business: nothing.
    if not paths:
        return {name: True for name in table}
    if scope is not None:
        paths = [p for p in paths if matches(p, scope)]
    for path in paths:
        if matches(path, everything):
            return {name: True for name in table}
        hit = [name for name, patterns in table.items() if matches(path, patterns)]
        if not hit:
            return {name: True for name in table}
        for name in hit:
            run[name] = True
    return run


def main(argv):
    if len(argv) < 2 or argv[1] not in TABLES:
        print(__doc__, file=sys.stderr)
        return 2
    if "--none" in argv[2:]:
        run = {name: False for name in TABLES[argv[1]][0]}
    else:
        run = parts(argv[1], [] if "--all" in argv[2:] else sys.stdin.read().splitlines())
    for name, runs in run.items():
        print(f"{name}={'true' if runs else 'false'}")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
