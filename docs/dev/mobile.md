# 手机: the iOS app, the relay and the desktop's side

Status: a plan, written 2026-12-08, before any of it is built. Each part is rewritten as what was built when it lands; what a part left out is said in `roadmap.md`.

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

Everything else comes from the secret by HKDF-SHA256 with the salt `wisp-study-remote-v1` (ASCII) and these `info` strings:

| info | bytes | is |
|---|---|---|
| `room` | 16 | the room's id on the relay, as 32 lowercase hex digits |
| `relay-token` | 32 | the bearer token both sides show the relay, base64url without padding |
| `to-desk` | 32 | the key of frames the phone sends |
| `to-phone` | 32 | the key of frames the computer sends |

A frame is sealed with ChaCha20-Poly1305 (RFC 8439): 12 random bytes of nonce, then the ciphertext, then the 16 bytes of tag (CryptoKit's `ChaChaPoly.SealedBox.combined`). The associated data is `<room id>:<to>` in ASCII, `to` being `desk` or `phone`. A frame that does not open is dropped and counted, never answered.

`crates/core/data/remote_vectors.json` holds two secrets with what they derive and two sealed frames each (made with CryptoKit, the derivation checked against a second implementation). The Rust tests and the Swift tests both read that file; it is not regenerated, since a change in it is a change of the protocol.

One QR code pairs one phone. The secret is kept by the computer in `settings.json` (`Settings::phones`, beside the model keys, in plain text as they are) and by the phone in its Keychain (`kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly`). A pairing waits ten minutes for the phone's `hello`; after the first `hello` the computer keeps the phone's `device` id and answers no other in that room. 取消配对 on either side deletes the room and forgets the secret; the other side learns it from the relay's 404.

## The relay's wire

HTTP/1.1, read with `wisp_net::serve`'s way of reading a request (bounded head, strict), one thread a connection. Behind nginx or Caddy for TLS, as `wisp serve` is. Every request carries `Wisp-Relay: 1` (another number is a 426 with a sentence) and `Authorization: Bearer <relay-token>`. `<room>` is the 32 hex digits, `<side>` is `desk` or `phone`.

| Request | Does | Answers |
|---|---|---|
| `PUT /v1/rooms/<room>` | Opens the room if there is none, keeping the SHA-256 of the token; with one, checks the token | 200 `{"room": …}`; 401 on another token; 429 when the address opened too many |
| `POST /v1/rooms/<room>/<side>` | Appends the body (one sealed frame, at most `FRAME_MOST` = 512 KB) to the frames waiting for `<side>` | 200 `{"seq": n}`; 413; 429 `{"retryAfter": secs}` when more than `QUEUE_MOST` = 32 MB wait for that side |
| `GET /v1/rooms/<room>/<side>?after=<n>&wait=<secs>` | Forgets the frames for `<side>` up to `n` (they were received), marks `<side>` as seen now, and answers the frames after `n`, waiting up to `wait` (at most 25) seconds for one | 200 `application/octet-stream`: for each frame `u64` seq, `u32` length (both big-endian), the bytes; at most 1 MB or one frame; 204 when none came |
| `GET /v1/rooms/<room>` | | 200 `{"desk": <seconds since seen or null>, "phone": …}` |
| `DELETE /v1/rooms/<room>` | The room and what waits in it are gone | 204 |

A room unknown to the relay is a 404 to all but `PUT` (the relay was restarted, or the pairing was ended): a side that still holds the secret `PUT`s it again and goes on, its `after` starting at 0. Sequence numbers start at 1 a room and a side. A room nobody asked about for 30 days is dropped. Bounds, all constants in `relay.rs` with a test each: rooms in all, rooms opened an hour by one address, connections waiting, bytes a room carried a day. The relay logs a line a request (method, the path with the room cut to 6 digits, status), never a token or a body.

The engine (`relay::Relay`) answers a request without a socket, as `serve::Server` does, and is tested so; the waiting of a `GET` is the listener's (a condition variable a room).

## What passes: frames

Opened, a frame is: a `u32` (big-endian) length of its head, the head (UTF-8 JSON), then a body of raw bytes (empty except for a part of a file). Every head has `"v": 1`. A side that reads a `v` above its own answers `{"error": …, "code": "too_new"}` (the computer) or says the app needs updating (the phone). Within one `v` the protocol only grows: an unknown field, event or note is passed over.

### The phone asks

Each request has an `id` of 32 random hex digits; every answer names it in `re`. The computer keeps the last 256 ids of a pairing and passes a repeated one over (the relay delivers a frame again when the answer to a `GET` was lost).

| `do` | With | Answered |
|---|---|---|
| `hello` | `device: {id, name, app}` | `ok: {name, app, contract, libraries: <as list_libraries>}`: the computer's name, the app's version, `extension::CONTRACT` |
| `call` | `tool`, `args` | `ok: <the tool's result>` or `error`. Only the tools of `remote::ALLOWED`. |
| `file` | `library`, `paper`, `file` (the id `get_paper` gives a file), `from` (a byte offset, to go on after a break) | Parts in order, each a frame with `part: {from, size, total, sha256, last}` and the bytes as its body, at most 256 KB a part; the phone checks the hash of the whole |
| `ask` | `library`, `paper` (or null: the library's assistant), `conversation` (or null: a new one), `text` | Events, below |
| `stop` | `ask` (the id of the `ask`) | `ok: {}`; the `ask` ends with `done` and `stopped: true` |

`remote::ALLOWED` is the tools that read and show: `list_libraries`, `library_status`, `list_papers`, `get_paper`, `search_fulltext`, `read_fulltext`, `list_pdf_annotations`, `list_figures`, `view_figure`, `view_page`, `list_references`, `list_note_sources`, `read_conversation`, `search_conversations`. A test holds it against `ToolDef::writes` and `ToolDef::confirm`: none of either. Their parameters and results are those of `docs/CLI.md` and `docs/EXTENSIONS.md`; a picture (`tools::IMAGE`) is taken out of the JSON and sent as the frame's body, the head saying `image: {mimeType}`. In what `read_conversation` answers, every answer of the assistant gains `shown`: its text as the phone draws it (next section).

An error is `{"re": id, "error": "<a sentence for the person, in the app's language>", "code": …}`; codes: `refused` (not allowed, or a tool not in the list), `not_found`, `busy`, `too_new`, `failed`.

### An answer as the phone draws it

The window's answers cite by labels (`[P3 p.5 "…"]`, read by `ai::citation_spans`) that mean something only beside the conversation's sources. The phone is not taught them: `remote::shown(text, sources)` rewrites each label as a Markdown link, `[<what the window writes on the chip>](wisp-study://open?library=…&paper=…&page=5&file=…&quote=…)`, the same link the tools give agents outside (`tools/look.rs`), `quote` added. It is a pure function with one more property, tested: of a text still being written it gives the part that will not change (up to an unclosed `[`), so that what was sent is always the beginning of what is sent next.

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

`{"note": {"kind": "unpaired"}}` before it deletes the room.

## The desk

### Reading (the first step)

`remote.rs` in core is pure: the keys from a secret, sealing and opening, a head and a body to and from bytes, `Phone` (what `Settings::phones` keeps: `device`, `name`, `secret`, `paired_at`, `seen_at`), and `remote::answer(root, request, …) -> Vec<Frame>` for `hello`, `call` and `file`, which ends in `tools::call_with` as every front end does. `wisp_net::remote` is the link: a thread a pairing that `GET`s with `wait=25`, opens what comes, hands `hello`, `call` and `file` to the engine on a worker and `POST`s the answers; it backs off when the relay is not there (1 s doubling to 60 s) and goes through the app's proxy setting. An `ask` and a `stop` it hands to the window over an `async_channel`, as `open_file.rs` is handed its files.

设置 › 手机 (a page of its own; `src/remote.rs`, drawn with the helpers of `settings.rs`): 手机连接 (a switch; off, nothing is sent anywhere), 中转服务器 (the address; `remote::RELAY` by default, one's own `wisp relay` allowed), the paired phones (name, when last seen, 取消配对), 配对新手机 (a dialog with the QR code, the link to copy, and what the phone may do in one sentence; it closes by itself when the phone said `hello`). The QR code is drawn from `theme` colours with the `qrcode` crate's modules. Requests are answered inside `nap::awake`, as the MCP server's are.

Two examples in `crates/net/examples`, listed in `debugging.md`: `remote_desk` (a computer without a window: prints a pairing link, answers `hello`, `call` and `file` from `WISP_STUDY_HOME`, and with `--mock-ask` plays an `ask` as a fixed answer with a tool and two citations) and `remote_phone` (a phone in a terminal: takes a pairing link, then `call <tool> <json>`, `file …`, `ask …`). The relay, the desk and the phone are tested against each other on one computer with them, and the iOS app against `remote_desk`.

### Asking (the second step)

A phone's question is run by the window's assistant, as a conversation of the library like any other: it is saved, it is in 历史, and the person goes on with it at the desk. There is no second assistant.

- The library need not be on show. `open_library` builds a `Library` inline and needs a window; that construction is split so that a library can be loaded for the background and put among `Workspace::parked`, where a conversation that is answering already lives after its library was left. It stays there while it is at work and is let go when idle, as now.
- The question is started as `cite_check.rs` starts one, through `send_question`'s `again`, in a conversation of its own (`chat_aside`), never in the one the person has on show. Its scope is given, not read off the window: the whole library, or the one paper named. A text that begins with `/` is a question, not a command.
- A conversation the phone names (`conversation`) is opened in the background and gone on with; one that is answering is `busy`.
- A tool that waits for a yes (`ToolDef::confirm`) is refused by itself with a sentence of its own, 「这个问题是从手机上问的，那里不能同意这一步；回到电脑上可以接着这次对话做。」, and the phone is told `refused`. A yes from the phone is a later step.
- Mirroring hooks three places, since there is no one bus: the closure in `chat_step` every `ChatEvent` passes through, `run_tools` / `execute_tools`, and where a run ends (`stop_chat`, `send_direct`, the `ended` check). Each is one call to a method of `src/remote.rs` that does nothing for a conversation no phone asked in.

Before the mirror or the refusal changes what a request holds, `cache_probe` is run on both sides, as for every change of the conversation's wire.

## The phone

`ios/`: an Xcode project made by XcodeGen from `ios/project.yml` (the `.xcodeproj` is not checked in), bundle id `com.wisp.study.ios`, iPhone only, iOS 17, Swift 6, no third-party package but what renders an answer. Chinese and English from a String Catalog, following the system.

- `Peer` is what the app talks to: `hello`, `call`, `file`, `ask` (an `AsyncStream` of events), `stop`, and whether the computer is there. `RelayPeer` is the protocol above over `URLSession`; `DemoPeer` answers from files in the bundle. Every screen takes a `Peer`, so the demo is the app itself with another peer, and the previews and UI tests run on it.
- Screens: 欢迎 (扫码配对, 粘贴配对链接, 看看演示); the shelf of libraries, with whether the computer is there; a library's papers with search; a paper (what `get_paper` gives: the record, the journal's metrics, abstract, notes, tags, files, its conversations, its marks as a list); the PDF (PDFKit, fetched in parts with progress, kept in Caches, opened at a page and with a quotation found when a citation was touched); the assistant (a question in a grey bubble, tool lines folded, one composer; an answer drawn from Markdown with tables and formulas, links of `wisp-study://open` opening the paper at the page); 历史 of a library or a paper; 设置 (the computer paired, 取消配对, the cache and clearing it, 关于, privacy).
- An answer is drawn in a `WKWebView` from files in the bundle (markdown-it and KaTeX, no network): answers hold tables and formulas. A Mermaid diagram is shown as its source for now.
- The demo: fixtures made by `ios/Demo/make.sh` from the `seed` example's libraries through `wisp` (so they are what the tools really answer), a scripted assistant (a few questions it knows by their words, each with tool lines and citations into the demo's PDF, and one answer for everything else that says this is a demo), and PDFs that are CC BY or CC0 only, each with its source and licence in `ios/Demo/LICENSES.md`. A banner says 演示 on every screen of it.
- Nothing is collected: no account, no analytics, no third-party SDK. The privacy manifest says so, and the camera's purpose string says it reads the pairing code.

`ios/REVIEW.md` is what App Review is told: what the app is for, that it needs the desktop app, and that 看看演示 on the first screen shows everything without one.

## Left out of the first version

Agreeing to a tool from the phone; writing anything from the phone (a star, a reading state, a note); a direct connection on the same network; notifications when an answer is done; 写作's conversation; diagrams drawn; marks drawn on the PDF's pages; an iPad layout; Android; a computer whose app is not running (the computer must be awake with Wisp Study open: the window is the assistant).

## Order of work

1. The relay and the desk's engine: `relay.rs`, `remote.rs` in core and net, `wisp relay`, the two examples, their tests against the vectors. No window.
2. The phone against this page and the vectors: the demo first, then `RelayPeer`, tried against `remote_desk` once step 1 has it.
3. The window: 设置 › 手机 and the link (reading), after step 1.
4. Asking from the phone, after step 3.

The owner's part, which no step can do: a domain and a server for the relay (`remote::RELAY`), the Apple Developer team and the app's record in App Store Connect, the ICP filing a listing in mainland China asks for, and the choice of the demo's PDFs.
