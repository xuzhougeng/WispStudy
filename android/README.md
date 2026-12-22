# Wisp Study for Android

The Android client of Wisp Study's phone protocol (`docs/dev/mobile.md`, "Another client" and "The Android app"): the libraries, papers, PDFs and assistant of a paired computer, and a demo that needs none. Kotlin, Jetpack Compose, minSdk 28 (Android 9), target 36. Nothing in it needs Google Play services.

Two Gradle modules:

| Module | What it is |
|---|---|
| `remote` | The protocol with no Android in it: keys and sealing, pairing and citation links, the relay's requests, frames and parts, `RelayPeer`, the PDF cache, the PDF reader's outline, remembered pages and word selection, the update check, and the demo (`DemoPeer`). Tested on the JVM, against `crates/core/data/remote_vectors.json` read in place and an in-memory relay. |
| `app` | The screens (Compose), the pairing kept under the Android Keystore, the QR scanner (CameraX and ZXing), the answer drawn in a WebView (Markdown, formulas and Mermaid diagrams, from the iPhone's page), the local reading list and system sharing, signing a copy with PDFBox-Android (Apache-2.0), the screen's folds from Jetpack WindowManager (`androidx.window`, Apache-2.0; `Fold.kt`), the papers opened lately as the launcher's shortcuts (`PaperShortcuts`). |

The app takes three things from the rest of the repository at build time, without copying them into `android/`: the pages `ios/WispStudy/Web` an answer (markdown-it, KaTeX) and an EPUB (`book.html`) are drawn in into its assets as `web/`, the demo's fixtures `ios/Demo/fixtures` as `demo/`, and the icon from `assets/branding/app-icon.png`. Its version is the desktop's, read from `Cargo.toml`.

## Commands

Run from `android/`. A JDK 17 or newer and the Android SDK (platform 36, build tools) are needed; `local.properties` with `sdk.dir=…` or `ANDROID_HOME` says where the SDK is. The Gradle wrapper fetches Gradle itself.

```sh
./gradlew :remote:test                 # the protocol's tests (JVM, no device)
./gradlew assembleDebug                # app/build/outputs/apk/debug/WispStudy-<version>-debug.apk
./gradlew assembleRelease              # signed when a key is given (RELEASE.md), else unsigned
./gradlew installDebug                 # onto the running emulator or a phone with USB debugging
```

## Trying it

- The demo: 看看演示 on the welcome screen, or `adb shell am start -n com.wisp.study.android/.MainActivity --es demo fast` (the answers come at once). It works with the network off.
- Against a computer without a window: from the repository root, `cargo +stable build -p wisp_cli -p wisp_net --examples`, then `target/debug/wisp relay --bind 127.0.0.1:<port>` and `target/debug/examples/remote_desk --relay http://127.0.0.1:<port> --mock-ask` with `WISP_STUDY_HOME` on a folder made by the `seed` example. It prints a pairing link; on the emulator the computer is `10.0.2.2`, so write that host into the link and paste it under 粘贴配对链接 (or `adb shell am start -a android.intent.action.VIEW -d '<link>'`).
- Two relays (step 5): add `--near <this computer's address>:<port> --near-host <the same address>` to `remote_desk`. The desk reaches its own relay by that address too, so it must be one both the computer and the emulator reach (its address on the local network, not `10.0.2.2`). On the emulator's Wi-Fi the phone takes it; `adb shell svc wifi disable` leaves mobile data and the far relay. 设置 says which way the computer is reached.
- 待读与签名 is on the welcome screen and the shelf. Share a PDF to another phone with the system chooser, scan a signature or pick a photo, and open a PDF to place it. `./gradlew :app:connectedDebugAndroidTest` checks stamp placement with the platform renderer at all four page rotations.
- 待发箱 (`Outbox` in `remote`, `OutboxWorker` in the app): share a page from the browser, or a PDF with `adb push some.pdf /sdcard/Download/` and the Files app's 分享 or 打开方式; `adb shell cmd clipboard` has no setter, so copy an address in the browser to see the clipboard's row. To watch items wait, stop `remote_desk` (the shelf says the computer is away), add, and start it again: they go once the presence comes back. With the app closed, the job runs when a network is there (`adb shell cmd jobscheduler run -f com.wisp.study.android <id>` from `dumpsys jobscheduler | grep outbox` runs it at once).
- 播客: a `seed` folder has none; one with a podcast made in the window shows 播客 on the shelf, in its library's bar and on the paper. The sound plays while it comes (`Sound`, `PodcastCache` in `remote`; the player, Media3's ExoPlayer in a `MediaSessionService`, in `Listening.kt` and `PodcastService.kt`). To see it come slower than it plays, put a throttling TCP proxy between the emulator and the relay and write the proxy's port into the pairing link.
- Plain `http` is taken only for a relay on the local network (a private address, `.local`, the emulator's `10.0.2.2`); anywhere else the relay must be `https`.
