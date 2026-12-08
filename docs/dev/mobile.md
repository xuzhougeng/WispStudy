# 手机: the iOS app, the relay and the desktop's side

Status: step 1 (the relay and the desk's engine, no window) is built and is described below as it is; the window (step 3), asking from the phone (step 4) and the phone (step 2, in `ios/`) are still a plan. Each part is rewritten as what was built when it lands; what a part left out is said in `roadmap.md`. Where building step 1 found the plan wrong or open, the page was changed to what was built; those changes are listed in "What step 1 changed" at the end.

## What it is

The computer is where everything is worked out. The libraries, the full texts, the assistant, the model keys and the tools stay on the computer, in the app that already has them. The phone is a window onto them for when the person is away from the desk: look a paper up, read its PDF, read an earlier conversation, ask the assistant a question. It holds nothing but what it was shown (a cache it may lose), no model key, no account.

Three parts:

| Part | Where | What it does |
|---|---|---|
| The relay | `wisp relay`: engine `crates/core/src/relay.rs`, listener `crates/net/src/relay.rs` | A mailbox between a phone and a computer that cannot reach each other. Carries sealed frames it cannot read, keeps them in memory until they are fetched, nothing on disk. |
| The desk | engine `crates/core/src/remote.rs`, link `crates/net/src/remote.rs`, window `src/remote.rs` | Pairs phones (设置 › 手机), answers what a paired phone asks out of the libraries (`tools::call`), and runs a phone's question in the window's own assistant. |
| The phone | `ios/` (SwiftUI, iPhone, iOS 17+) | Pairs by a QR code, shows libraries, papers, PDFs and conversations, asks. A demo (演示) with a library built in, for trying it without a computer and for App Review. |

Why a relay: a computer at home or behind a university's network takes no connections from outside; both sides can make requests outward. Why the relay reads nothing: it is run by the developer for everyone, and what passes is a person's library and unpublished manuscripts. Why the demo is in the app and not on the server: a reviewer has no computer with Wisp Study, and a review must not fail because a server could not be reached from where the reviewer sits.

## Pairing and keys

设置 › 手机 › 配对新手机 makes a secret of 32 random bytes and shows it as a QR code holding this link (also offered as text to copy, which is how a simulator without a camera pairs):

```
wisp-study://pair?relay=<https URL of the relay, percent-encoded>&secret=<base64url, no padding, of the 32 bytes>&name=<the computer's name, percent-encoded>
```

Percent-encoded means every byte but `A-Z a-z 0-9 - . _ ~` as `%XX` (UTF-8, upper-case hex), so `:` and `/` of the relay's URL are encoded too. A reader decodes `%XX` and takes `+` as itself. The relay's URL is `https://` but for one on this computer, which may be `http://` (`remote_desk`, the Simulator). `remote::Link` makes and reads it (`Link::new`, `url`, `parse`).

Everything else comes from the secret by HKDF-SHA256 with the salt `wisp-study-remote-v1` (ASCII) and these `info` strings:

| info | bytes | is |
|---|---|---|
| `room` | 16 | the room's id on the relay, as 32 lowercase hex digits |
| `relay-token` | 32 | the bearer token both sides show the relay, base64url without padding |
| `to-desk` | 32 | the key of frames the phone sends |
| `to-phone` | 32 | the key of frames the computer sends |

A frame is sealed with ChaCha20-Poly1305 (RFC 8439): 12 random bytes of nonce, then the ciphertext, then the 16 bytes of tag (CryptoKit's `ChaChaPoly.SealedBox.combined`). The associated data is `<room id>:<to>` in ASCII, `to` being `desk` or `phone`. A frame that does not open is dropped and counted, never answered.

`crates/core/data/remote_vectors.json` holds two secrets with what they derive and two sealed frames each (made with CryptoKit, the derivation checked against a second implementation). The Rust tests and the Swift tests both read that file; it is not regenerated, since a change in it is a change of the protocol.

One QR code pairs one phone. The secret is kept by the computer in `settings.json` (`Settings::phones`, a list of `remote::Phone`: `device`, `name`, `secret` in base64url, `relay`, `pairedAt`, `seenAt`; left out of the file while empty, so a file of an earlier build reads as it did) and by the phone in its Keychain (`kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly`). A pairing waits ten minutes (`remote::PAIRING_SECS`) for the phone's `hello`; a pairing still without one then is ended by the computer, which deletes its room. After the first `hello` the computer keeps the phone's `device` id and refuses a `hello` from another (`refused`); only `hello` carries `device`.

取消配对 on either side: that side posts the note `{"v": 1, "note": {"kind": "unpaired"}}` to the other and forgets the secret. It does not delete the room, which would take the note with it. The side that reads the note deletes the room and forgets the secret. A side away while the other unpaired reads the note when it comes back (a frame waits 24 hours); a 404 never means unpaired, only that the relay no longer knows the room (below).

## The relay's wire

HTTP/1.1, read with `wisp_net::serve`'s way of reading a request (bounded head, strict), one thread a connection, one request a connection (`Connection: close`). Behind nginx or Caddy for TLS, as `wisp serve` is (`docs/CLI.md` has nginx's settings). Every request carries `Wisp-Relay: 1` (none or another number is a 426 with a sentence) and `Authorization: Bearer <relay-token>` (none, or not the room's, is a 401). `<room>` is the 32 hex digits, `<side>` is `desk` or `phone`. `GET /` alone needs neither and answers `{"relay": "wisp-study", "version": 1}`, to see that a relay is there. Errors are `{"error": "<a Chinese sentence>"}`; a 429 or 503 adds `"retryAfter": <seconds>` and the header `Retry-After`.

| Request | Does | Answers |
|---|---|---|
| `PUT /v1/rooms/<room>` | Opens the room if there is none, keeping the SHA-256 of the token; with one, checks the token (in constant time) | 200 `{"room": …}`; 401 on another token; 429 when the address opened `OPENED_AN_HOUR` = 10 this hour; 503 at `ROOMS_MOST` = 20 000 rooms |
| `POST /v1/rooms/<room>/<side>` | Appends the body (one sealed frame, at most `FRAME_MOST` = 512 KB) to the frames waiting for `<side>` | 200 `{"seq": n}`; 413; 429 when more than `QUEUE_MOST` = 32 MB wait for that side, or the room carried `DAY_MOST` = 2 GB today; 503 when `HELD_MOST` = 2 GB wait in all rooms |
| `GET /v1/rooms/<room>/<side>?after=<n>&wait=<secs>` | Forgets the frames for `<side>` up to `n` (they were received), marks `<side>` as seen now, and answers the frames after `n`, waiting up to `wait` (at most `WAIT_MOST` = 25) seconds for one | 200 `application/octet-stream`: for each frame `u64` seq, `u32` length (both big-endian), the bytes; at most `ANSWER_MOST` = 1 MB or one frame; 204 when none came; 503 when `WAITING_MOST` = 2 000 already wait |
| `GET /v1/rooms/<room>` | | 200 `{"desk": <seconds since seen, 0 while it waits now, or null>, "phone": …}` |
| `DELETE /v1/rooms/<room>` | The room and what waits in it are gone; a `GET` waiting in it is answered 404 | 204 |

A room unknown to the relay is a 404 to all but `PUT` (the relay was restarted, or the room was deleted): a side that still holds the secret `PUT`s it again and goes on, its `after` starting at 0. Sequence numbers are opaque and increasing within a room and a side, below 2^53: the first is the second the room was opened times 2^20, plus 1 (`SEQ_BITS`), so an `after` kept from before a restart is below every seq of the room opened anew and acknowledges none of its frames. A frame not fetched in 24 hours (`FRAME_KEPT`) and a room nobody asked about for 30 days (`IDLE`) are dropped. The relay logs a line a request (method, the path with the room cut to 6 digits, status), never a token or a body; the address a bound counts by is the peer's, or `X-Real-IP` when the peer is this computer (a proxy in front).

The engine (`wisp_core::relay::Relay`: `admit` reads the head before the body is read, `handle` answers) answers a request without a socket, as `serve::Server` does, and is tested so, each bound with a test. The listener (`wisp_net::relay`: `bind`, `listen`, `start` for tests and examples) holds at most `CONNECTIONS_MOST` connections and does the waiting of a `GET` on a condition variable a room; `wisp_net::relay::Client` is both sides' end of it, with `Backoff` (1 s doubling to 60 s) for when the relay is not there.

## What passes: frames

Opened, a frame is: a `u32` (big-endian) length of its head, the head (UTF-8 JSON), then a body of raw bytes (empty except for a part of a file). Every head has `"v": 1`. A side that reads a `v` above its own answers `{"error": …, "code": "too_new"}` (the computer) or says the app needs updating (the phone). Within one `v` the protocol only grows: an unknown field, event or note is passed over.

### The phone asks

Each request has an `id` of 32 random hex digits; every answer names it in `re`. The computer keeps the last 256 ids of a pairing and passes a repeated one over (the relay delivers a frame again when the answer to a `GET` was lost).

| `do` | With | Answered |
|---|---|---|
| `hello` | `device: {id, name, app}` | `ok: {name, app, contract, libraries: <as list_libraries>}`: the computer's name, the app's version, `extension::CONTRACT` |
| `call` | `tool`, `args` | `ok: <the tool's result>` or `error`. Only the tools of `remote::ALLOWED`. An answer whose frame is more than `PART_MOST` = 256 KB comes in parts, as a file does: the bytes of the parts together are the whole answer's frame (`Frame::to_bytes`), to be read as one |
| `file` | `library`, `paper`, `file` (the id `get_paper` gives a file), `from` (a byte offset, to go on after a break) | Parts in order, each a frame with `part: {from, size, total, sha256, last}` and the bytes as its body, at most 256 KB a part; `sha256` is of the whole file and in every part, so a phone that goes on from the middle checks against what it began with |
| `ask` | `library`, `paper` (or null: the library's assistant), `conversation` (or null: a new one), `text` | Events, below |
| `stop` | `ask` (the id of the `ask`) | `ok: {}`; the `ask` ends with `done` and `stopped: true` |

`remote::ALLOWED` is the tools that read and show: `list_libraries`, `library_status`, `list_papers`, `get_paper`, `search_fulltext`, `read_fulltext`, `list_pdf_annotations`, `list_figures`, `view_figure`, `view_page`, `list_references`, `list_note_sources`, `read_conversation`, `search_conversations`. A test holds it against `ToolDef::writes` and `ToolDef::confirm`: none of either. Their parameters and results are those of `docs/CLI.md` and `docs/EXTENSIONS.md`; a picture (`tools::IMAGE`) is taken out of the JSON and sent as the frame's body, the head saying `image: {mimeType}`. In what `read_conversation` answers, every answer of the assistant gains `shown`: its text as the phone draws it (next section).

An error is `{"re": id, "error": "<a sentence for the person, in Chinese as the tools' are>", "code": …}`; codes (constants in `remote`): `refused` (not allowed, a tool not in the list, a `hello` from another device, an `ask` to a computer that does not take questions), `not_found`, `busy` (more than `WORKERS_MOST` = 4 requests at work), `too_new`, `failed`.

### An answer as the phone draws it

The window's answers cite by labels (`[P3 p.5 "…"]`, read by `ai::citation_spans`) that mean something only beside the conversation's sources. The phone is not taught them: `remote::shown(text, sources, library, attachment)` rewrites each label as a Markdown link, `[P3（库名） S2 p.5 “…”](wisp-study://open?library=…&paper=…&page=5&file=…&quote=…)`, the same link the tools give agents outside (`openlink::paper`), `file` and `quote` added. The words are what the label says, with the paper's library after it as the window's chip has it; Markdown's own characters in them are escaped. A label not among the sources is left as it was written. It is a pure function with one more property, tested: of a text still being written (`shown_so_far`, `settled`, and `Showing` which gives what is new each time) it gives the part that will not change (up to an unclosed `[`), so that what was sent is always the beginning of what is sent next.

### Events of an `ask`

All `{"re": id, "event": {…}}`, in order:

| `kind` | With | When |
|---|---|---|
| `started` | `conversation` (may be empty until the first save), `model` | the question was taken |
| `text` | `add`: more of the answer, as `remote::shown` gives it | as it is written, a frame every 150 ms at most |
| `tool` | `call` (an id), `name`, `title`, `state`: `running`, `done`, `failed`, `refused` | a tool begins and ends |
| `done` | `conversation`, `stopped`, `shown` (the whole answer once more) | the turn ended |
| `failed` | `message` | the turn ended in an error |

### The computer says by itself

`{"v": 1, "note": {"kind": "unpaired"}}` when it ends the pairing (the phone sends the same to the computer). A note of another `kind`, and a frame with no `id`, are passed over; a `do` the computer does not know is answered `refused` with a sentence that says to update it.

## The desk

### Reading (the first step, built)

`wisp_core::remote` is pure: the keys from a secret (`Keys::of`), sealing and opening (`seal`, `open`, `seal_frame`, `open_frame`), a head and a body to and from bytes (`Frame`), the pairing link (`Link`), `Phone`, a head read as a `Request` (`request`, which answers a `v` too new and a `do` it does not know by itself), the ids a pairing has seen (`Seen`, `IDS_KEPT` = 256), and `remote::answer(request, desk, send)` for `hello`, `call`, `file` (and `stop` and `ask` where nobody takes questions), which ends in `tools::call_with` as every front end does and hands each frame to `send` as it is made, so a file in parts is never whole in memory. Tested against `remote_vectors.json` (both secrets, all four frames, opened and sealed again with their nonces).

`wisp_net::remote` is the link. `Desk::start(Config { root, name, app, around })` gives a `Desk` and the receiving end of an `async_channel` of `Heard`; `desk.pair(&phone)` starts a pairing's thread (also for one still waiting for its `hello`), `unpair(secret)` sends the note and stops it, `leave(secret)` stops it and says nothing, `paired()` lists them, `set_root` follows the data folder; dropping the `Desk` stops them all within a `GET`'s wait. A pairing's thread `GET`s with `wait=25`, opens what comes, passes a repeated id over, hands `hello`, `call` and `file` to the engine on a worker thread (at most four at once) inside `around` (the window's `nap::awake`), and a thread of its own `POST`s the answers in order; it backs off when the relay is not there (1 s doubling to 60 s), `PUT`s the room again on a 404, and goes through the proxy setting. What the window is told is `Heard`: `Hello` (with `first` on the pairing's first), `Seen`, `Ask` (with a `Reply` to send events through: `event`, `error`, `stopped`; it never waits), `Stop`, `Unpaired` and `Expired`. With nobody to take an `Ask` (the channel full or closed) the engine refuses it. `PhoneSide` is the phone's end, for the examples and the test: `open`, `hello`, `call`, `file`, `ask`, `unpair`, `desk_seen`, and `seal` / `post` / `next` to send a frame by hand. `play_mock` is the fixed answer of `--mock-ask`.

设置 › 手机 (a page of its own; `src/remote.rs`, drawn with the helpers of `settings.rs`): 手机连接 (a switch; off, nothing is sent anywhere), 中转服务器 (the address; `remote::RELAY` by default, one's own `wisp relay` allowed), the paired phones (name, when last seen, 取消配对), 配对新手机 (a dialog with the QR code, the link to copy, and what the phone may do in one sentence; it closes by itself when the phone said `hello`). The QR code is drawn from `theme` colours with the `qrcode` crate's modules. Requests are answered inside `nap::awake`, as the MCP server's are.

Two examples in `crates/net/examples`, listed in `debugging.md`: `remote_desk` (a computer without a window: runs a relay of its own on `127.0.0.1:4879` unless `--relay` names one, prints a pairing link alone on the first line of standard output, keeps the pairing in `WISP_STUDY_HOME`'s settings so a phone stays paired from one run to the next (`--new` for another link), answers `hello`, `call` and `file` from that data folder, and with `--mock-ask` plays an `ask` as a fixed answer: `started`, a tool running then done, the text in eight `text` events, two citations into a paper of the data folder, a table and a formula, `done`) and `remote_phone` (a phone in a terminal: takes a pairing link, then one command a line: `hello`, `call <tool> <json>`, `file <library> <paper> <file> [from] [path]`, `ask <library> <text>`, `seen`, `unpair`). The iOS app is tried against `remote_desk`.

`crates/net/tests/remote.rs` runs a relay on a free port, a desk on a library made in the test and a phone, in one process: `hello` (and another device refused), `list_papers`, `get_paper`, a writing tool refused, `read_conversation` with `shown`, a figure larger than a part as an answer in parts, a PDF of 700 KB in three parts with its hash and again from the middle, a missing file, a request posted twice answered once, the relay dropped and started again on the same port in between, a mock `ask` with its events and `stop`, and the phone unpairing. It takes about 5 s, most of it the mock's 150 ms between text events and the backoff after the restart.

Run by hand on 2026-12-08 (`wisp relay`, `remote_desk --relay http://127.0.0.1:4879 --mock-ask` on a folder made by `seed` with a PDF of two pages, `remote_phone` with the link): `hello` gave the computer's name, version and two libraries; `call list_papers` the library's papers; `file` 989 of 989 bytes with a matching hash, and from byte 500 the rest with the same hash, written out identical to the original; `import_pdf` refused with its sentence; `ask` `started`, the tool, seven `text` events and `done` with two `wisp-study://open` links; the relay killed and started again, the next `hello` answered after the desk's backoff. The relay's log was lines like `2026-12-08T12:19:50.687Z POST /v1/rooms/4f9497…/phone 200`.

### Asking (the second step)

A phone's question is run by the window's assistant, as a conversation of the library like any other: it is saved, it is in 历史, and the person goes on with it at the desk. There is no second assistant.

- The library need not be on show. `open_library` builds a `Library` inline and needs a window; that construction is split so that a library can be loaded for the background and put among `Workspace::parked`, where a conversation that is answering already lives after its library was left. It stays there while it is at work and is let go when idle, as now.
- The question is started as `cite_check.rs` starts one, through `send_question`'s `again`, in a conversation of its own (`chat_aside`), never in the one the person has on show. Its scope is given, not read off the window: the whole library, or the one paper named. A text that begins with `/` is a question, not a command.
- A conversation the phone names (`conversation`) is opened in the background and gone on with; one that is answering is `busy`.
- A tool that waits for a yes (`ToolDef::confirm`) is refused by itself with a sentence of its own, 「这个问题是从手机上问的，那里不能同意这一步；回到电脑上可以接着这次对话做。」, and the phone is told `refused`. A yes from the phone is a later step.
- Mirroring hooks three places, since there is no one bus: the closure in `chat_step` every `ChatEvent` passes through, `run_tools` / `execute_tools`, and where a run ends (`stop_chat`, `send_direct`, the `ended` check). Each is one call to a method of `src/remote.rs` that does nothing for a conversation no phone asked in.

Before the mirror or the refusal changes what a request holds, `cache_probe` is run on both sides, as for every change of the conversation's wire.

## The phone

`ios/` (built in step 2): an Xcode project made by XcodeGen from `ios/project.yml` (the `.xcodeproj` is not checked in), bundle id `com.wisp.study.ios`, iPhone only, iOS 17, Swift 6 with strict concurrency, no Swift package. Chinese is the source language and English comes from the String Catalog (`Localizable.xcstrings`, `InfoPlist.xcstrings`); `ios/scripts/strings.py` lists, after a build, the texts with no English. How to build and test it, and where each part is: `ios/README.md`.

- `Peer` (`ios/WispStudy/Peer/Peer.swift`) is what every screen talks to: `hello`, `call`, `file` (an `AsyncThrowingStream` of parts, resumed from an offset), `ask` (a stream of events), `stop`, and whether the computer is there. `RelayPeer` is this page's protocol over `URLSession`; `DemoPeer` answers from files in the bundle. The demo is the app itself with another peer, and the UI test walks it.
- `RelayPeer` as built: the keys and sealing (`Seal.swift`, CryptoKit's HKDF-SHA256 and ChaChaPoly) are held against `crates/core/data/remote_vectors.json`, which the unit tests read from the repository as it is. One long poll per peer (`GET …/phone?after=`, 25 s) hands frames to the waiting request by `re`; seqs are kept as opaque `UInt64`s and a frame seen twice is passed over; a 404 means the room is gone and is PUT again (`after` starts over at 0); a 429 or 503 waits its `retryAfter`; a relay not there is tried again after 1 s doubling to 60 s, at once when the network comes back. A file is fetched in parts and kept in Caches (`PDFCache`); a file broken off resumes from what was kept, and its `sha256` is checked against the whole. An answer to `call` that comes in parts is read as the file is, the parts' bytes making its frame. 取消配对 seals the `unpaired` note to the desk and forgets the secret; a note from the desk ends the pairing on the phone, which then DELETEs the room. Whether the computer is there is the room's `seen.desk` under 60 s, asked every 15 s while a screen shows it. The secret is in the Keychain (this device only, after first unlock). A relay over plain `http` is taken by debug builds only, so `try-relay.sh` can use one on the Mac. The pairing link's `+` is read as itself, an `open` link's as a space (as `openlink::decode` reads it); the computer writes neither bare.
- Pairing: the camera reads the QR code (VisionKit's `DataScannerViewController`), or a `wisp-study://pair?…` link is pasted or opened; the app asks before pairing and says the computer's name once `hello` came back.
- Screens (`ios/WispStudy/Screens`): 欢迎 (扫码配对, 粘贴配对链接, 看看演示); the shelf of libraries, with whether the computer is there; a library's papers, searched by `list_papers`; a paper (the record, the journal's metrics as the desktop's `journals::summary` shows them, abstract, notes, tags, files, its conversations, its marks); the PDF (PDFKit, fetched with progress, opened at a page with the quotation of a citation found and marked); the assistant (the question in a grey bubble, tool lines folded under one line, one composer, 停止); 历史 of a library or a paper and an earlier conversation; 设置 (the computer paired, 取消配对, the cache and clearing it, 关于, privacy).
- An answer is drawn in a `WKWebView` from files in the bundle: markdown-it 14.1.0 and KaTeX 0.16.11, vendored with their checksums (`ios/WispStudy/Web/VENDOR.md`); it loads nothing from the network. While an answer comes in, an unclosed `$`/`$$` or link is held back until it closes. Dynamic Type and dark mode are passed to the page, and a link of `wisp-study://open` (a citation) opens the paper's PDF at its page. A Mermaid diagram is shown as its source under a line saying the phone does not draw diagrams yet.
- The demo (演示): `ios/Demo/make.sh` makes `ios/Demo/fixtures` from the `seed` example's libraries through the real `wisp` tools, with a sample article it typesets itself (four pages, written for the project and saying so; `ios/Demo/LICENSES.md` says how to put a CC BY paper in its place). The scripted assistant (`DemoScript.swift`) knows a few questions, offered as buttons, each answered with tool lines, a table or a formula and citations into the article that the tests find on their pages; any other question gets one answer saying this is the demo. A banner says 演示 on every screen with 离开 beside it. It needs no network.
- Nothing is collected: no account, no analytics, no SDK. `PrivacyInfo.xcprivacy` declares no data collected and the one required-reason API (file timestamps, for the cache); the camera's purpose string says it reads the pairing code. `ios/REVIEW.md` is what App Review is told.
- `ios/scripts/try-relay.sh` runs the phone against a computer on the Mac: `remote_desk --mock-ask` with a relay of its own over a seeded scratch folder, the app built for the booted simulator and handed the pairing link.

Run by hand on 2026-12-08 in the iPhone 17 simulator against `wisp relay` and `remote_desk --relay http://127.0.0.1:4879 --mock-ask` on a `seed` folder with the demo's article attached (`ios/Demo/paper`): paired by the link, the shelf with the computer there, a library, a paper, its PDF in parts, an earlier conversation, a question whose citations opened the PDF at their pages, and 取消配对 (the desk read the note, deleted the room and said the pairing ended). The relay was killed twice with the phone on a screen. The first time, after the phone's retries, the shelf said 连不上, and 再试一次 after the restart read the libraries once the desk had PUT the room again (its `GET …/desk 404`, `PUT 200`). The second time the phone came first: it PUT the room on the new relay and posted its call before the desk was back, and the desk read that call with its old `after`, because seqs go up across a restart. The phone cannot tell a lost network from a relay that is down, so the screen says 连不上 and gives both reasons; it said 「没有网络」 before this run.

What the protocol left open and the phone settled (each a closest reading of this page, to be confirmed or changed on the desk's side): `hello`'s `device` carries `id`, `name`, `app` and `platform` (`"ios"`; optional in the protocol, for an Android app later, and passed over by a desk that does not know it); the device name sent in `hello` is `UIDevice.current.name`, which on a phone without Apple's user-assigned-name entitlement is the plain 「iPhone」; `call` and `hello` give up after 40 s with no answer, `ask` and `file` after 180 s with no frame; `stop` is sent and not waited on; a citation with no `file` opens the paper's first PDF, asked for with `get_paper` before the answer is left, and one into a paper with no PDF is said over the answer (no page of its own, no 再试一次: that is kept for failures that can pass, the computer or the relay away, busy or garbled); `hello` is said once a connection (a launch, a pairing) and again only on a pull of the shelf or 再试一次; `paper` and `conversation` are sent as JSON `null` when not given.

## Left out of the first version

Agreeing to a tool from the phone; writing anything from the phone (a star, a reading state, a note); a direct connection on the same network; notifications when an answer is done; 写作's conversation; diagrams drawn; marks drawn on the PDF's pages; an iPad layout; Android; a computer whose app is not running (the computer must be awake with Wisp Study open: the window is the assistant).

## Order of work

1. The relay and the desk's engine: `relay.rs`, `remote.rs` in core and net, `wisp relay`, the two examples, their tests against the vectors. No window. Built.
2. The phone against this page and the vectors: the demo first, then `RelayPeer`, tried against `remote_desk` once step 1 has it. Built.
3. The window: 设置 › 手机 and the link (reading), after step 1.
4. Asking from the phone, after step 3.

The owner's part, which no step can do: a domain and a server for the relay (`remote::RELAY`), the Apple Developer team and the app's record in App Store Connect, the ICP filing a listing in mainland China asks for, and the choice of the demo's PDFs.

## What step 1 changed

What building the relay and the desk found wrong or open on the plan, decided and written into the sections above (the phone keeps to these):

- Seqs do not start at 1: the first of a room is the second it was opened times 2^20, plus 1. A phone keeps them as opaque increasing numbers (below 2^53, so a `Double` holds them). Why: an `after` from before a relay's restart would otherwise acknowledge frames of the room opened anew.
- Unpairing is a note, `{"v": 1, "note": {"kind": "unpaired"}}`, posted to the other side; the side unpairing does not `DELETE` the room (that would drop the note), the side reading the note does. A 404 means only "`PUT` again". The computer deletes the room of a pairing that had no `hello` in ten minutes.
- A `call` answer larger than 256 KB comes in parts like a file; the parts' bytes together are the answer's frame.
- `part.sha256` is in every part (the second frame of the vectors, a part, has none: the vectors test sealing, not the fields).
- The room's status says 0 for a side waiting now.
- `GET /` answers without a token or the header, to see a relay is there.
- More bounds: `HELD_MOST`, `FRAME_KEPT`, `WAITING_MOST` (503); 429 and 503 carry `retryAfter` and `Retry-After`. A missing `Wisp-Relay` is a 426, as another number is.
- `X-Real-IP` counts only when the peer is this computer.
- Only `hello` carries `device`; a `hello` from another device is `refused`.
- Error sentences are Chinese, as the tools' are.
- An `ask` to a computer that does not take questions is answered `refused`.
- `Phone` keeps the relay it was paired through; a link may name an `http://` relay (one on this computer); the link percent-encodes every byte but `A-Z a-z 0-9 - . _ ~`.
- One request a connection. A picture: the head says `image: {mimeType}`, the bytes are the body.
- The words of a citation's link are the label as the answer wrote it, with the library: `P3（库名） S2 p.5 “…”`.
