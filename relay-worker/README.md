# Wisp Study's relay on Cloudflare

Wisp Study's phone apps reach the computer through a relay: a small server both sides can reach, which passes sealed frames between them and cannot read them (`docs/dev/mobile.md` in this repository). On the same Wi-Fi the computer is its own relay (设置 › 手机 › 本机网络). Away from home you need one on the internet. There are two ways to have one of your own:

- `wisp relay` on a server you keep running, behind nginx or Caddy (`docs/CLI.md`, 手机的中转服务器), or in Docker with Caddy in front (`deploy/relay/README.md`);
- this folder: the same relay as a Cloudflare Worker on your own Cloudflare account. There is no machine to keep running, and for one person it fits in Cloudflare's free plan.

Its address goes into Wisp Study at 设置 › 手机 › 中转服务器. The desktop app and the phone apps work with it unchanged.

## What you need

- A Cloudflare account (free). Sign up at <https://dash.cloudflare.com/sign-up>.
- For mainland China: a domain of your own whose DNS is on Cloudflare (see "Your own domain"). The `workers.dev` address Cloudflare gives every Worker is often not reachable from mainland China.
- For the command-line way: Node.js 22.12 or later (<https://nodejs.org>, the LTS installer). Nothing else is installed globally: `wrangler`, Cloudflare's tool, is installed into this folder.

## Deploy

### With the button (needs a GitHub or GitLab account)

[![Deploy to Cloudflare](https://deploy.workers.cloudflare.com/button)](https://deploy.workers.cloudflare.com/?url=https://github.com/xuzhougeng/WispStudy/tree/main/relay-worker)

Cloudflare's deploy button copies this folder into a new repository in your GitHub or GitLab account and builds and deploys it from there (Workers Builds). According to Cloudflare's documentation it sets up what `wrangler.jsonc` names by itself, the Durable Object the relay needs among it. Sign in to Cloudflare and to GitHub when asked, keep the name `wisp-study-relay` or choose another, and press Deploy. When it is done, the Worker's page shows its address, `https://wisp-study-relay.<your subdomain>.workers.dev`. Then go on with "Check it" below. (Source: [Deploy buttons](https://developers.cloudflare.com/workers/platform/deploy-buttons/): a button may name a subdirectory of a public repository; required resources are provisioned, Durable Objects among them; the repository is cloned into the user's GitHub/GitLab account.)

This way was not tried end to end while writing this folder (it needs an account). If it fails, use the command line below.

### From the command line

1. Get this folder: clone the repository (`git clone https://github.com/xuzhougeng/WispStudy.git`), or download it as a ZIP from GitHub (Code › Download ZIP) and unpack it. Then, in a terminal:

   ```sh
   cd WispStudy/relay-worker
   ```

2. Install `wrangler` into the folder (from mainland China, add `--registry https://registry.npmmirror.com` if npm is slow or fails):

   ```sh
   npm install
   ```

3. Sign in to Cloudflare. This opens your browser; allow wrangler access to your account:

   ```sh
   npx wrangler login
   ```

4. Deploy:

   ```sh
   npx wrangler deploy
   ```

   On the first deploy of an account, wrangler may ask you to choose a `workers.dev` subdomain; any free name will do. At the end it prints the address, `https://wisp-study-relay.<your subdomain>.workers.dev`.

To change the name (and so the address), change `"name"` in `wrangler.jsonc` before deploying.

### Your own domain

`<name>.<subdomain>.workers.dev` is fine for a quick try, but from mainland China `workers.dev` is often not reachable, so a domain of your own is the normal case there.

1. The domain must be a zone active on Cloudflare: add it in the dashboard (Add a domain, the Free plan is enough) and change its nameservers at your registrar to the two Cloudflare gives you. Wait until the dashboard says it is active. (Source: [Custom Domains](https://developers.cloudflare.com/workers/configuration/routing/custom-domains/): "An active Cloudflare zone".)
2. Choose a name under it that has no DNS record yet, such as `relay.example.com` (a Custom Domain cannot be put on a name that already has a CNAME record).
3. Either in `wrangler.jsonc` add

   ```jsonc
   "routes": [{ "pattern": "relay.example.com", "custom_domain": true }],
   ```

   and run `npx wrangler deploy` again; or in the dashboard open Workers & Pages › wisp-study-relay › Settings › Domains & Routes › Add › Custom Domain. Cloudflare makes the DNS record and the certificate itself.
4. Optionally turn the `workers.dev` address off: set `"workers_dev": false` in `wrangler.jsonc` and deploy again. Turning it off only in the dashboard is undone by the next deploy ([workers.dev](https://developers.cloudflare.com/workers/configuration/routing/workers-dev/)).

Whether a Cloudflare address is reached from a given network in mainland China is not something this folder can promise. Check it from the phone, on its mobile data, before relying on it.

## Check it

Open the address in a browser, or:

```sh
curl https://relay.example.com/
```

A relay of Wisp Study answers:

```json
{"relay":"wisp-study","version":1,"socket":true}
```

(with `"key":true` once it has a key, below).

## A key (optional)

As deployed, the relay opens a room for whoever asks (at most ten an hour from one address). With a key, only your computer can open rooms on it: a phone only ever uses a room the computer opened.

```sh
npx wrangler secret put RELAY_KEY
```

asks for the key (any long random string, for example the output of `openssl rand -base64 32`) and stores it as an encrypted secret of the Worker; the dashboard has the same under Settings › Variables and Secrets. `npx wrangler secret delete RELAY_KEY` takes it away again. The key is not in `wrangler.jsonc` and never in a file of this folder.

The key then goes into Wisp Study on the computer, under the relay's address (设置 › 手机 › 在外面也能连, 密钥); a relay with a key opens no room for a computer that does not send it. The phones need nothing: a phone never has the key, and when it finds the room not opened yet it waits for the computer. The rule is `docs/dev/mobile.md`, "A relay with a key", and the Worker answers as `wisp relay --key` does.

## Use it in Wisp Study

设置 › 手机 › 中转服务器: put in the address (`https://relay.example.com` or `https://wisp-study-relay.<your subdomain>.workers.dev`, nothing after it). The line under the field says whether the relay answers. Then 配对新手机: the pairing code carries the address, so the phone needs nothing else. A phone paired before through another relay keeps that one; pair it again to move it.

## Remove it

From this folder:

```sh
npx wrangler delete
```

or in the dashboard: Workers & Pages › wisp-study-relay › Settings › Delete. If you added a domain, check Domains & Routes and the zone's DNS records afterwards. In Wisp Study, empty 中转服务器; phones paired through it have to be paired again.

## What it costs

Cloudflare's free plan, per day: 100,000 Worker requests ([Workers pricing](https://developers.cloudflare.com/workers/platform/pricing/)); for Durable Objects, 100,000 requests, 13,000 GB-s of duration, and for their SQLite storage 5 million rows read, 100,000 rows written and 5 GB stored ([Durable Objects pricing](https://developers.cloudflare.com/durable-objects/platform/pricing/)). The limits reset at 00:00 UTC. An object's duration is counted in wall-clock time while it is awake, at the 128 MB it is given whatever it uses.

**Duration** is what a relay pays for waiting, and it depends on how the side that waits all day, the computer, waits.

- On a socket (`GET …/desk/socket`, "A socket for the side that waits" in `docs/dev/mobile.md`): the object holds it through Cloudflare's WebSocket Hibernation API and goes to sleep 10 s after the last thing that happened. Asleep it pays no duration; the computer's `ping` every 30 s is answered by Cloudflare without waking it ([WebSocket hibernation](https://developers.cloudflare.com/durable-objects/best-practices/websockets/)). A frame posted wakes it, and it is pushed down the socket. Opening the socket is one request; messages the computer sends count as one request per 20, messages pushed to it are free ([Durable Objects pricing](https://developers.cloudflare.com/durable-objects/platform/pricing/)). With the phone closed, a day costs next to nothing.
- On long polls: each poll keeps the object awake while it waits, so a computer polling all day keeps it awake all day: 86,400 s × 0.128 GB = 11,059 GB-s, under the 13,000 free. Wisp Study's desktop waits this way only where the socket cannot be had (through an HTTPS proxy, say). One relay fits in the free plan this way; it is the reason every room is in one object (one object a room would cost that much per pairing).

The phone always long-polls, and only while its app is open: about 0.128 GB × 3,600 s = 460 GB-s an hour of the app open, plus 144 polls an hour and, on the iPhone, a question every 15 s whether the computer is there while a screen shows it (240 an hour). With the computer on a socket, an hour of the phone a day is about 460 GB-s and 400 requests.

**Requests**: a long poll waits at most 25 s, so a computer polling is at most 3,456 Worker requests a day per pairing, and as many to the object, when nothing happens; on a socket, a handful. Using it adds a few requests a question or a tool call and about one per 256 KB of a PDF. Against 100,000 a day, that is room for some twenty pairings polling, many more on sockets.

**Rows written**: about three a frame (the frame, the room's counters, the frame forgotten once fetched), and a room's "last asked" at most once an hour. A question with its streamed answer is some tens of frames, a PDF one per 256 KB: well under 100,000 a day.

Past a free limit, Cloudflare refuses the Worker's requests until 00:00 UTC (error 1027) and the phone says it cannot reach the computer. The Workers Paid plan is $5 a month with 10 million Worker requests, 1 million Durable Object requests and 400,000 GB-s included.

## What Cloudflare can and cannot see

HTTPS ends at Cloudflare, so Cloudflare sees each request as the relay does: the room ids in the paths, the bearer tokens, the sizes and times of the frames, and the addresses of your computer and phone (`CF-Connecting-IP`). It cannot read the frames: they are sealed with ChaCha20-Poly1305 under keys that come from the pairing's secret, which only the computer and the phone hold and never send; the token is derived from the same secret but cannot open a frame. A token lets whoever holds it post to, read from or delete its room, so Cloudflare (or anyone with your account) could drop or delay frames, which the two sides see as a relay that is down, but could not forge or read one: a frame that does not open is dropped. The frames waiting are kept in the object's storage, sealed as they came, until fetched (at most a day). This Worker turns Cloudflare's Workers Logs off (`"observability": { "enabled": false }` in `wrangler.jsonc`), so no log of requests is kept in your account; `npx wrangler tail` shows its own line a request as it happens (method, the path with the room cut to 6 digits, status), never a token or a body. What Cloudflare keeps for itself is under its own privacy policy.

## How it is built

`src/relay.ts` is the relay of `crates/core/src/relay.rs` in TypeScript: the same paths, status codes, bodies, headers and bounds, each bound beside a comment naming the Rust constant, plus the key and the socket of `docs/dev/mobile.md` ("A relay with a key", "A socket for the side that waits"). `src/index.ts` is the Worker: it answers `GET /` itself, refuses what the head alone refuses (path, `Wisp-Relay`, no token, a body too long), hashes the token (SHA-256), compares the key, and hands the request to the Durable Object `Rooms`, which runs the relay. Nothing is needed at run time but the Workers runtime.

- **One object for every room.** It lets every bound of the wire hold as `wisp relay` holds it (rooms in all, rooms opened an hour by one address, connections waiting in all, bytes waiting in all), which objects a room could not count together, and it costs no more: an object asleep costs nothing, and one awake for a long-polling computer costs the same whatever it holds. A relay of one person's is far below the 1,000 requests a second an object takes ([Durable Objects limits](https://developers.cloudflare.com/durable-objects/platform/limits/)).
- **Rooms in storage.** An object that sleeps forgets its memory, and one is also evicted when idle and restarted on a deploy or an update of Cloudflare's runtime ([Durable Object lifecycle](https://developers.cloudflare.com/durable-objects/concepts/durable-object-lifecycle/)). So the rooms (the token's SHA-256, the next sequence numbers, when each side was last there) and the frames not yet fetched are kept in the object's SQLite storage, and survive all of these, where `wisp relay`'s are gone when it restarts. A frame is deleted once the side it is for says it has it, and after 24 hours if it never does; a room nobody asked about for 30 days is deleted. Sealed frames are on Cloudflare's disks meanwhile, which they cannot open (below).
- **The socket** is accepted by the object with `ctx.acceptWebSocket`, tagged with its room and side, with what it was last sent kept on the socket itself (`serializeAttachment`), so the object can sleep and wake with it open. `ping` is answered by `setWebSocketAutoResponse`, without waking the object.
- **A long poll** is a request the object holds open until a frame comes or 25 s pass, a timer and a promise. It costs no CPU time, but keeps the object awake. The Worker in front waits on the object; waiting does not count as CPU time ([Workers limits](https://developers.cloudflare.com/workers/platform/limits/)).
- **Durable Objects on the Free plan**: available, with the SQLite storage backend only ([Durable Objects pricing](https://developers.cloudflare.com/durable-objects/platform/pricing/)). The object is declared with a `migrations` entry `new_sqlite_classes`; Cloudflare's newer `exports` form would also do, but a Worker that moved to it cannot move back.

Where it is not `wisp relay`:

| | `wisp relay` | this Worker |
|---|---|---|
| Rooms and frames | in memory, gone when it restarts | in the object's storage, kept through sleep, eviction, deploys |
| A socket for the side that waits | yes, beside the long poll (a connection and two threads a socket) | yes, beside the long poll |
| A key for opening rooms | `--key` or `WISP_RELAY_KEY` | `RELAY_KEY`, a secret |
| Bytes waiting in all rooms (`HELD_MOST`) | 2 GB | 512 MB, in storage (1 GB an object on the Free plan) |
| A body sent with a token that is not the room's | refused before the body is read | read, then refused (Cloudflare has received it at its edge either way) |
| The address bounds count by | the peer, or `X-Real-IP` from a proxy on the same computer | `CF-Connecting-IP` |
| Connections | at most `CONNECTIONS_MOST`, one request a connection | Cloudflare's; no bound of the relay's own |
| A request the object could not answer (reset mid-request, overloaded) | — | 503 with `retryAfter` 5 |
| `Transfer-Encoding`, a header given twice | 501, 400 | read by Cloudflare's front as any HTTP |

## Run it on this computer

```sh
npm install
npm test               # the relay's tests in workerd, Cloudflare's runtime (vitest with @cloudflare/vitest-plugin)
npm run check          # TypeScript
scripts/dev.sh start   # wrangler dev at http://127.0.0.1:4898 (WISP_RELAY_PORT for another port); stop | restart
scripts/dev.sh across  # the Rust desk and phone (crates/net/tests/remote.rs) through it, the relay restarted midway
WISP_RELAY_LOG=.wrangler/relay-dev/log node test/desk.mjs http://127.0.0.1:4898 20
                       # a computer on the socket and a phone on long polls; says whether the object slept
```

None of these needs a Cloudflare account or signs in.

With the examples, by hand (`docs/dev/debugging.md`):

```sh
scripts/dev.sh start
WISP_STUDY_HOME=/tmp/wisp-demo cargo run -p wisp_net --example remote_desk -- --relay http://127.0.0.1:4898 --mock-ask
cargo run -p wisp_net --example remote_phone -- '<the link remote_desk printed>'
```

Local runs prove that the Worker keeps to the wire, as the Rust clients speak it, inside the same runtime Cloudflare runs (workerd); that a restart keeps the rooms; and that the object sleeps with a socket open and wakes for a frame. They do not prove what only Cloudflare's network has: the deploy itself, when the object really sleeps and is evicted, the memory and CPU limits under real load, the billing as counted, sockets and long polls held open through Cloudflare's front over hours, and whether the address is reached from mainland China.
