#!/usr/bin/env python3
"""publish.py against a stand-in of GitHub: jobs one after the other, all at once, and one that never came."""

import hashlib
import json
import os
import random
import tempfile
import threading
import time
import unittest

import publish

TAG = "v9.8.7"
NAMES = [f"WispStudy-{TAG}-{end}" for end in ("linux-x64.tar.gz", "windows-x64.zip", "windows-x64-setup.exe", "macos-x64.dmg", "macos-arm64.dmg")]
JOBS = [NAMES[:1], NAMES[1:3], NAMES[3:4], NAMES[4:]]


class GitHub:
    """A release as GitHub keeps it. `--clobber` is what it is there: the old file is deleted, then the new one goes
    up, with other jobs' requests in between."""

    def __init__(self, slow=False):
        self.lock, self.release, self.slow, self.edits = threading.Lock(), None, slow, 0

    def pause(self):
        if self.slow:
            time.sleep(random.random() * 0.004)

    def __call__(self, *args):
        self.pause()
        if args[0] == "api":
            with self.lock:
                if self.release is None:
                    raise publish.Failed("HTTP 404")
                assets = [{"name": n, "state": s, "digest": d and "sha256:" + d} for n, (s, d) in self.release["assets"].items()]
                answer = json.dumps({"body": self.release["body"], "assets": assets})
            self.pause()
            return answer
        assert args[0] == "release" and args[2] == TAG, args
        if args[1] == "create":
            with self.lock:
                if self.release is not None:
                    raise publish.Failed("a release with the same tag name already exists")
                self.release = {"body": "# What is new\r\n\r\n- A thing", "assets": {}}
        elif args[1] == "upload":
            name = os.path.basename(args[3])
            with open(args[3], "rb") as file:
                digest = hashlib.sha256(file.read()).hexdigest()
            with self.lock:
                self.release["assets"].pop(name, None)
            self.pause()
            with self.lock:
                if name in self.release["assets"]:
                    raise publish.Failed("already_exists")
                self.release["assets"][name] = ("starter", None)
            self.pause()
            with self.lock:
                self.release["assets"][name] = ("uploaded", digest)
        elif args[1] == "edit":
            with open(args[4], encoding="utf-8") as file:
                body = file.read()
            with self.lock:
                self.release["body"], self.edits = body, self.edits + 1
        return ""


class Publish(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.folder = folder.name
        for name in NAMES:
            self.package(name, name)

    def package(self, name, text):
        with open(os.path.join(self.folder, name), "w", encoding="utf-8") as file:
            file.write(text)

    def job(self, github, names):
        publish.publish(TAG, [os.path.join(self.folder, n) for n in names], github, lambda _: time.sleep(random.random() * 0.01))

    def holds(self, github, names):
        assets = github.release["assets"]
        self.assertEqual(set(assets), {*names, publish.SUMS})
        digests = {n: assets[n][1] for n in names}
        self.assertEqual(assets[publish.SUMS][1], hashlib.sha256(publish.sums(digests).encode()).hexdigest())

    def test_one_after_the_other(self):
        github, there = GitHub(), []
        for names in JOBS:
            self.job(github, names)
            there += names
            self.holds(github, there)
            body = github.release["body"]
            for end, label in publish.PACKAGES:
                self.assertEqual(label in body, not any(n.endswith(end) for n in there), (label, there))
        # Whole: the line is gone and the notes are what they were.
        self.assertEqual(body, "# What is new\n\n- A thing")

    def test_all_at_once(self):
        for _ in range(60):
            github, failed = GitHub(slow=True), []

            def go(names):
                try:
                    self.job(github, names)
                except Exception as err:  # noqa: BLE001 - told below, from the test's own thread
                    failed.append(err)

            jobs = [threading.Thread(target=go, args=(names,)) for names in JOBS]
            for job in jobs:
                job.start()
            for job in jobs:
                job.join()
            self.assertEqual(failed, [])
            self.holds(github, NAMES)
            self.assertNotIn(publish.MARK, github.release["body"])

    def test_one_that_comes_later(self):
        github = GitHub()
        for names in JOBS[:3]:
            self.job(github, names)
        self.assertTrue(github.release["body"].startswith("> **还在路上的安装包：macOS（Apple 芯片）。**"))
        self.job(github, JOBS[3])
        self.holds(github, NAMES)
        self.assertNotIn(publish.MARK, github.release["body"])
        # Run again with nothing new, it writes nothing; built anew, its package and its line are replaced.
        edits, before = github.edits, dict(github.release["assets"])
        self.job(github, JOBS[3])
        self.assertEqual((github.edits, github.release["assets"]), (edits, before))
        self.package(NAMES[4], "built again")
        self.job(github, JOBS[3])
        self.assertNotEqual(github.release["assets"][NAMES[4]], before[NAMES[4]])
        self.holds(github, NAMES)

    def test_sums_read_as_sha256sum_writes_them(self):
        self.assertEqual(publish.sums({"b.zip": "22", "a.dmg": "11"}), "11  a.dmg\n22  b.zip\n")

    def test_a_release_that_cannot_be_made(self):
        def refuses(*_):
            raise publish.Failed("HTTP 403")
        with self.assertRaises(publish.Failed):
            publish.publish(TAG, [], refuses, lambda _: None)


if __name__ == "__main__":
    unittest.main()
