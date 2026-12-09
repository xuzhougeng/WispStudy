#!/usr/bin/env python3
"""The cases parts.py is held to: changed paths in, the parts that run out. Run in CI before anything is decided,
and printed there as a table. `python3 .github/ci/parts_test.py`"""

import sys
from parts import parts, TABLES

ALL_CI = {"desktop", "tutorials", "android", "local", "worker", "docs", "packaging", "rule"}
ALL_REHEARSAL = {"macos", "windows", "linux"}

# (table, changed paths, the parts that run)
CASES = [
    ("ci", ["src/app.rs"], {"desktop"}),
    ("ci", ["crates/core/src/store.rs", "Cargo.lock"], {"desktop"}),
    ("ci", ["vendor/gpui/src/window.rs"], {"desktop"}),
    ("ci", ["locales/en.json"], {"desktop"}),
    # The tutorials: their own tests, not the desktop's three builds.
    ("ci", ["site/tutorials/read.html"], {"tutorials", "docs"}),
    ("ci", ["site/en/tutorials/read.html", "docs/images/tutorials/read-15-textbox.jpg"], {"tutorials", "docs"}),
    # A new page is also an entry in wisp_core::tutorial::PAGES: Rust, so the desktop.
    ("ci", ["site/tutorials/notes.html", "crates/core/src/tutorial.rs"], {"tutorials", "docs", "desktop"}),
    ("ci", ["site/index.html", "site/style.css"], {"docs"}),
    ("ci", ["docs/dev/app.md", "README.md", "README.zh-CN.md"], {"docs"}),
    ("ci", ["deploy/relay/Dockerfile"], {"docs"}),
    ("ci", ["android/app/src/main/kotlin/com/wisp/study/android/ui/Welcome.kt"], {"android"}),
    ("ci", ["android/README.md"], {"android", "docs"}),
    # The iPhone app has no job ("local"): tested on a Mac before it is pushed.
    ("ci", ["ios/WispStudy/Views/Shelf.swift"], {"local"}),
    ("ci", ["ios/project.yml", "ios/WispStudy/Localizable.xcstrings", "ios/README.md"], {"local", "docs"}),
    ("ci", ["ios/WispStudy/Peer/RelayPeer.swift", "ios/scripts/archive.sh"], {"local"}),
    ("ci", ["ios/WispStudy/Web/answer.css"], {"local", "android"}),
    ("ci", ["ios/Demo/fixtures/papers.json"], {"local", "android"}),
    ("ci", ["crates/core/data/remote_vectors.json"], {"desktop", "android"}),
    ("ci", ["assets/branding/app-icon.png"], {"desktop", "android"}),
    ("ci", ["Cargo.toml"], {"desktop"}),
    ("ci", ["relay-worker/src/relay.ts", "relay-worker/package-lock.json"], {"worker"}),
    ("ci", ["scripts/linux-build-deps.sh"], {"desktop"}),
    ("ci", ["android/build.gradle.kts", "relay-worker/src/index.ts"], {"android", "worker"}),
    # The workflows run everything; so does a path in no table.
    ("ci", ["docs/x.md", ".github/workflows/ci.yml"], ALL_CI),
    # The rule is held by these tests, which run for every change: no job.
    ("ci", [".github/ci/parts.py", ".github/ci/parts_test.py"], {"rule"}),
    ("ci", [".github/ci/parts.py", "src/app.rs"], {"rule", "desktop"}),
    ("ci", [".github/workflows/pages.yml"], ALL_CI),
    ("ci", [".github/release-notes/v0.34.0.md"], {"docs"}),
    ("ci", [".github/dependabot.yml"], ALL_CI),
    ("ci", ["crates/core/plugins/execute_code/README.md"], {"desktop", "docs"}),
    ("ci", ["scripts/package-macos.sh", "scripts/wisp-study.iss"], {"packaging"}),
    ("ci", ["scripts/new-script.sh"], ALL_CI),
    ("ci", ["somewhere-new/file.txt"], ALL_CI),
    ("ci", ["Makefile"], ALL_CI),
    # No paths (a diff that failed, a first push): everything.
    ("ci", [], ALL_CI),
    ("rehearsal", ["scripts/package-macos.sh"], {"macos"}),
    ("rehearsal", ["scripts/package-windows.ps1", "scripts/wisp-study.iss"], {"windows"}),
    ("rehearsal", ["scripts/sign-windows-esigner.ps1"], {"windows"}),
    ("rehearsal", ["scripts/package-linux.sh"], {"linux"}),
    ("rehearsal", ["scripts/linux-build-deps.sh", "src/app.rs", "docs/dev/app.md"], {"linux"}),
    ("rehearsal", ["scripts/package-macos.sh", "scripts/package-linux.sh"], {"macos", "linux"}),
    ("rehearsal", [".github/workflows/release.yml"], ALL_REHEARSAL),
    ("rehearsal", [".github/ci/parts.py", "scripts/package-macos.sh"], {"macos"}),
    # The rule alone is CI's to test (its cases): no package.
    ("rehearsal", [".github/ci/parts.py"], set()),
    ("rehearsal", ["src/app.rs", "docs/dev/app.md"], set()),
    ("rehearsal", ["scripts/new-script.sh"], ALL_REHEARSAL),
    # Only scripts/ and the workflow are the rehearsal's: CI's workflow alone is not.
    ("rehearsal", [".github/workflows/ci.yml", "scripts/package-linux.sh"], {"linux"}),
    ("rehearsal", [], ALL_REHEARSAL),
]


def main():
    failed = 0
    width = max(len(", ".join(paths)) for _, paths, _ in CASES)
    for kind, paths, want in CASES:
        got = {name for name, runs in parts(kind, paths).items() if runs}
        ok = got == want
        failed += not ok
        shown = ", ".join(paths) or "(none)"
        print(f"{'ok  ' if ok else 'FAIL'} {kind:<9} {shown:<{width}}  ->  {', '.join(sorted(got))}" + ("" if ok else f"   (wanted {', '.join(sorted(want))})"))
    # Every part is reached by some case, so none is dead.
    for kind, (table, _, _) in TABLES.items():
        for name in table:
            if not any(k == kind and name in want and want != (ALL_CI if kind == "ci" else ALL_REHEARSAL) for k, _, want in CASES) and table[name]:
                print(f"FAIL {kind}: no case reaches {name} alone")
                failed += 1
    print(f"{len(CASES)} cases, {failed} failed")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
