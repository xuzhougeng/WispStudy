# Wisp Study for iPhone

The phone's window onto Wisp Study on a computer: look a paper up, read its PDF, read an earlier conversation, ask
the computer's assistant. The libraries, the full texts, the assistant and the model keys stay on the computer; the
phone talks to it through a relay that carries sealed frames it cannot read. How it works, the protocol and what is
left out: `docs/dev/mobile.md`.

## Building and testing

Built with Xcode 27.2 (iOS 17 and later as targets) and [XcodeGen](https://github.com/yonaskolb/XcodeGen) (`brew install xcodegen`). The Xcode
project is made from `project.yml` and not checked in.

```sh
cd ios
xcodegen generate
xcodebuild test -project WispStudy.xcodeproj -scheme WispStudy \
  -destination 'platform=iOS Simulator,name=iPhone 17' -derivedDataPath build
open WispStudy.xcodeproj           # to run it from Xcode
```

The scheme runs the unit tests (`WispStudyTests`: the protocol against `crates/core/data/remote_vectors.json`, the
relay client against a relay played in memory with lost answers, repeated frames and a restart, the links, the demo's
quotations against its PDF) and the UI test (`WispStudyUITests`: the demo from the welcome screen to a citation opening
the PDF at its page). None of them needs the network.

Run them before pushing a change here: CI does not run them for a change to `ios/` alone (only when the desktop changes
the test vectors, `.github/ci/parts.py`). A run of `scripts/strings.py` after the build lists any text without English.

There is no Apple Developer team in the project (`DEVELOPMENT_TEAM` is empty): it builds and tests for the simulator.
To run it on a phone, set the team in Xcode's Signing & Capabilities, or `DEVELOPMENT_TEAM` in `project.yml`.

Launch arguments: `-demo` opens the demo at once, and with it `-fast` makes the demo's assistant answer with
shorter pauses. In a debug build `-podcastPartPause <ms>` waits that long after each part of a podcast's sound, a slow
way to the computer for seeing it play while it comes and wait where it has not come yet (6000 is a little slower than
the sound plays).

## Trying it against a computer

`scripts/try-relay.sh` builds `remote_desk` (a computer without a window, `crates/net/examples/remote_desk.rs`),
seeds a scratch data folder, runs it with a relay of its own on `127.0.0.1:4879`, builds the app, opens it in a
booted simulator and hands it the pairing link. A relay over plain `http` is taken only on the local network (a private address or a `.local` name), and on this Mac in a debug build, for this. A Release build refuses `http://127.0.0.1`: to try one, run the relays on the Mac's LAN address.

## Where things are

| | |
|---|---|
| `WispStudy/App` | The app, its state (`AppModel`: welcome, demo or paired), the PDF cache, the titles given to Spotlight (`Spotlight`) |
| `WispStudy/Podcast` | 播客: the list's rows and the script (`Podcast`), the sound fetched while it plays (`PodcastFetch`, `GrowingFile`, `PodcastCache`), read by AVPlayer through a loader of its own (`PodcastLoader`), and the one player the app owns (`PodcastPlayer`: background, lock screen, where it was left) |
| `WispStudy/Peer` | `Peer`, what every screen talks to; `RelayPeer` and its HTTP (`RelayClient`), the keys and sealing (`Seal`), the Keychain, links |
| `WispStudy/Demo` | `DemoPeer`: answers from `Demo/fixtures`, and the scripted assistant (`DemoScript`) |
| `WispStudy/Screens` | The screens, SwiftUI |
| `WispStudy/Web` | The page an answer is drawn in: markdown-it, KaTeX and Mermaid, vendored (`Web/VENDOR.md`); and the page an EPUB is read in (`book.html`). Android takes both from here |
| `Demo/` | `make.sh`, which makes `Demo/fixtures` from the `seed` example through the real `wisp` tools; the sample article and the record of it (`Demo/LICENSES.md`) |
| `scripts/strings.py` | After a build, lists the texts the String Catalog has no English for |
| `scripts/archive.sh` | The unit tests, then Release archived and exported for App Store Connect (`WISP_IOS_TEAM`, `--upload`, `--unsigned`, `--skip-tests`) |
| `REVIEW.md` | What App Review is told |
| `TESTFLIGHT.md` | The owner's steps to TestFlight, and what testers and Beta App Review are told |

Texts are written in Chinese in the code, as the desktop's are, and translated in `WispStudy/Localizable.xcstrings`
(the source language is `zh-Hans`). After adding one, build and run `python3 scripts/strings.py`.
