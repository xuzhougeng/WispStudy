# For App Review

What to put in App Store Connect's review notes, and what a reviewer needs to know.

## Review notes (paste as they are)

> Wisp Study for iPhone is a companion to Wisp Study, a free desktop app (macOS and Windows) for keeping a library of
> research papers. The phone shows the libraries kept on the person's own computer: their papers, the papers' PDFs and
> earlier conversations with the desktop's assistant, and it can send a question to that assistant. Nothing is kept on
> any server of ours: the phone and the computer exchange end-to-end encrypted messages through a relay that cannot
> read them.
>
> No account and no sign-in. To see every screen without a computer, tap **看看演示 / Try the Demo** on the first
> screen. The demo holds a sample library and a sample article, and an assistant that answers a few questions
> (offered as buttons on its screen) with the tool steps, a table, a formula and citations that open the PDF at the
> cited page; any other question gets an answer saying it is the demo. The demo works without a network connection.
> **离开 / Leave** in the banner at the top returns to the first screen.
>
> Pairing with a computer (扫码配对 / Scan to Pair) needs the desktop app, which shows a QR code under
> Settings › Phone › Pair a New Phone. The camera can also scan handwritten signatures. Once paired, the app may ask for
> local network access: on the same Wi-Fi as the computer it reaches the computer directly, without the relay.

## What the app does and does not do

- No account, no in-app purchase, no advertising, no analytics, no third-party SDK. `WispStudy/PrivacyInfo.xcprivacy`
  declares no data collected and no tracking; the only required-reason API used is file timestamps (C617.1: the
  PDF cache, by when a file was last read).
- Network: only the relay addresses the computer gives: the relay its QR code names (HTTPS), and, when the desktop's
  本机网络 is on, the computer's own relay on the local network (plain `http`, taken only for a private address or a
  `.local` name; the frames are sealed either way, `NSAllowsLocalNetworking` in `project.yml`). Nothing in the demo.
  Answers are drawn in a web view that loads only files inside the app.
- Encryption: ChaCha20-Poly1305 with keys derived by HKDF-SHA256 (CryptoKit), to protect the person's own data in
  transit; standard algorithms through the system's framework, so `ITSAppUsesNonExemptEncryption` is `NO` in
  `project.yml` (App Store Connect then asks no export question for each build). Whether the app's distribution in a given country also needs an export filing is the owner's to
  confirm (App Store Connect's export compliance questions).
- Camera: `NSCameraUsageDescription` covers pairing and optional signature scans. The app keeps only confirmed ink and sends it to the paired computer on request. `NSPhotoLibraryAddUsageDescription` is for saving the signature image to Photos from the share sheet; photos are never read through it (the picker runs outside the app). The system share sheet can share a PDF with another device or app.
- Microphone and speech recognition: `NSMicrophoneUsageDescription` and `NSSpeechRecognitionUsageDescription` say
  that holding the ask button turns what is said into the question's words, with the system's speech recognition (on the
  device when the device supports it; otherwise the system sends the sound to Apple's recognition, as its own prompt
  says). Both are asked for on the first hold, not at launch. The app keeps none of the sound and sends none of it
  itself: only the words, as the question, to the person's own computer. The demo needs neither.
- Notifications and background refresh: when the person's computer tells the app that something finished there (an
  answer, a run through a library), the app shows a local notification; there is no push and no server of ours. The
  permission is asked from a card on the first screen the first time there is something to show, not at launch.
  `UIBackgroundModes` `fetch` with one `BGAppRefreshTask` (`com.wisp.study.ios.notices`) looks once at the person's own
  relay for such a note while the app is not open. The demo has neither.
- Background audio: `UIBackgroundModes` `audio` plays a podcast on with the app in the background or the phone locked,
  with the lock screen's controls. A podcast is a conversation about a paper that the person made with the desktop app
  and kept with the paper on their computer; the phone fetches its sound from there and plays it (it keeps none of it
  anywhere but its own cache). Nothing plays unless the person opens a podcast and it plays. The demo has one, so a
  reviewer can hear it without a computer: 看看演示 › 播客 (on the shelf) › the one paper, then lock the phone.
- User-generated content: the questions the person asks go to their own computer only; nothing is shared with other
  people, so there is no reporting or blocking to offer.

## Before submitting (the owner's part)

- The Apple Developer team, the app's record (bundle id `com.wisp.study.ios`), the App Store icon (from
  `assets/branding/app-icon.png`, already in the asset catalog) and screenshots for iPhone and for iPad, which the app
  runs on natively with the list and what it opened side by side (the demo shows every screen).
- The relay's public address (`remote::RELAY` on the desk), served over HTTPS.
- A listing in mainland China needs an ICP filing number for the app.
- The demo's article is a sample written for the project (`Demo/LICENSES.md`); replace it with a CC BY paper if a
  real one is wanted.
