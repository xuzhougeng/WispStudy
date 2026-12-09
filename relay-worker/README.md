# Wisp Study's relay on Cloudflare

Wisp Study's phone apps reach the computer through a relay: a small server both sides can reach, which passes sealed frames between them and cannot read them (`docs/dev/mobile.md` in this repository). On the same Wi-Fi the computer is its own relay (设置 › 手机 › 本机网络). Away from home you need one on the internet. There are two ways to have one of your own:

- `wisp relay` on a server you keep running, behind nginx or Caddy (`docs/CLI.md`, 手机的中转服务器);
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
{"relay":"wisp-study","version":1}
```

## Use it in Wisp Study

设置 › 手机 › 中转服务器: put in the address (`https://relay.example.com` or `https://wisp-study-relay.<your subdomain>.workers.dev`, nothing after it). The line under the field says whether the relay answers. Then 配对新手机: the pairing code carries the address, so the phone needs nothing else. A phone paired before through another relay keeps that one; pair it again to move it.

## Remove it

From this folder:

```sh
npx wrangler delete
```

or in the dashboard: Workers & Pages › wisp-study-relay › Settings › Delete. If you added a domain, check Domains & Routes and the zone's DNS records afterwards. In Wisp Study, empty 中转服务器; phones paired through it have to be paired again.

## What it costs

Cloudflare's free plan, per day: 100,000 Worker requests ([Workers pricing](https://developers.cloudflare.com/workers/platform/pricing/)); for Durable Objects, 100,000 requests and 13,000 GB-s of duration ([Durable Objects pricing](https://developers.cloudflare.com/durable-objects/platform/pricing/)). The limits reset at 00:00 UTC. An object's duration is counted in wall-clock time while it is active, at the 128 MB it is given whatever it uses, and it is shared by all the requests active on it at once.

From the wire: the computer keeps one long poll open on each pairing, all day, while Wisp Study runs. A poll waits at most 25 s, so that is at most 86,400 / 25 = 3,456 requests a day per pairing when nothing happens. The phone polls only while the app is open: 144 polls an hour, and the iPhone app also asks every 15 s whether the computer is there while a screen shows it (240 an hour). Using it adds a few requests a question or a tool call (the request, the answer, and the two polls they end) and about one per 256 KB of a PDF. A pairing whose phone is open an hour a day is about 4,500 requests a day. Each is a Worker request, and the Worker's call to the object a Durable Object request (`GET /` is answered by the Worker alone). Against 100,000 a day, that is room for some twenty pairings. The duration does not grow with them: every room is in one object, which the computer's polls keep active all day, so a day is 86,400 s × 0.128 GB = 11,059 GB-s, under the 13,000 free. (With one object a room, each pairing would cost that much, and a second pairing would go past the free plan.) Past a free limit, Cloudflare refuses the Worker's requests until 00:00 UTC (error 1027) and the phone says it cannot reach the computer. The Workers Paid plan is $5 a month with 10 million Worker requests, 1 million Durable Object requests and 400,000 GB-s included, which one always-active object (about 332,000 GB-s in 30 days) and a handful of pairings stay within.

## What Cloudflare can and cannot see

HTTPS ends at Cloudflare, so Cloudflare sees each request as the relay does: the room ids in the paths, the bearer tokens, the sizes and times of the frames, and the addresses of your computer and phone (`CF-Connecting-IP`). It cannot read the frames: they are sealed with ChaCha20-Poly1305 under keys that come from the pairing's secret, which only the computer and the phone hold and never send; the token is derived from the same secret but cannot open a frame. A token lets whoever holds it post to, read from or delete its room, so Cloudflare (or anyone with your account) could drop or delay frames, which the two sides see as a relay that is down, but could not forge or read one: a frame that does not open is dropped. This Worker turns Cloudflare's Workers Logs off (`"observability": { "enabled": false }` in `wrangler.jsonc`), so no log of requests is kept in your account; `npx wrangler tail` shows its own line a request as it happens (method, the path with the room cut to 6 digits, status), never a token or a body. What Cloudflare keeps for itself is under its own privacy policy.

## How it is built

`src/relay.ts` is the relay of `crates/core/src/relay.rs` in TypeScript: the same paths, status codes, bodies, headers and bounds, each bound beside a comment naming the Rust constant. `src/index.ts` is the Worker: it answers `GET /` itself, refuses what the head alone refuses (path, `Wisp-Relay`, no token, a body too long), hashes the token (SHA-256) and hands the request to the Durable Object `Rooms`, which runs the relay. Nothing is needed at run time but the Workers runtime.

- **One object for every room.** An object is billed for wall-clock time while it is active, and the computer's long polls keep the object of its room active all day. One object a room would cost a whole day of duration per pairing; one object for all of them costs one day, however many pairings there are. It also lets every bound of the wire hold as `wisp relay` holds it (rooms in all, rooms opened an hour by one address, `GET`s waiting in all), which objects a room could not count together. A relay of one person's is far below the 1,000 requests a second an object takes ([Durable Objects limits](https://developers.cloudflare.com/durable-objects/platform/limits/)).
- **Memory only.** The rooms (the token's hash, the sequence numbers, the frames not yet fetched) are kept in the object's memory and never written to its storage, as `wisp relay` keeps nothing on disk. The object is declared SQLite-backed only because that is the kind the Free plan offers. An object is evicted from memory 70 to 140 s after its last request and restarted when the Worker is deployed or Cloudflare updates its runtime ([Durable Object lifecycle](https://developers.cloudflare.com/durable-objects/concepts/durable-object-lifecycle/)). Every room is then gone, which both sides take as a restart of the relay: a 404, the room opened again, `after` from 0, the sequence numbers above any before. While Wisp Study runs on the computer its polls keep the object alive; when nothing has asked for two minutes, it is gone. Keeping the rooms in storage would survive that, but would put sealed frames on Cloudflare's disks for up to a day and count rows written against the free plan's 100,000 a day.
- **A long poll** is a request the object holds open until a frame comes or 25 s pass, a timer and a promise. Holding it costs no CPU time, but keeps the object active, which is the duration above. The Worker in front waits on the object; waiting does not count as CPU time ([Workers limits](https://developers.cloudflare.com/workers/platform/limits/)), and there is no limit on a request's duration while the client stays connected.
- **Durable Objects on the Free plan**: available, with the SQLite storage backend only ([Durable Objects pricing](https://developers.cloudflare.com/durable-objects/platform/pricing/)). The object is declared with a `migrations` entry `new_sqlite_classes`; Cloudflare's newer `exports` form would also do, but a Worker that moved to it cannot move back.

Where it is not `wisp relay`:

| | `wisp relay` | this Worker |
|---|---|---|
| A room not asked about | dropped after 30 days; a frame not fetched after 24 h | the same while the object lives; everything gone once it is evicted (about two minutes with nobody polling) or restarted |
| Bytes waiting in all rooms (`HELD_MOST`) | 2 GB | 64 MB: the object has 128 MB of memory |
| A body sent with a token that is not the room's | refused before the body is read | read, then refused (Cloudflare has received it at its edge either way) |
| The address bounds count by | the peer, or `X-Real-IP` from a proxy on the same computer | `CF-Connecting-IP` |
| Connections | at most `CONNECTIONS_MOST`, one request a connection | Cloudflare's; no bound of the relay's own |
| A request the object could not answer (reset mid-request, overloaded) | — | 503 with `retryAfter` 5 |
| `Transfer-Encoding`, a header given twice | 501, 400 | read by Cloudflare's front as any HTTP |

What this means for a person: an unpairing note (取消配对 on one side while the other is away) waits on `wisp relay` for a day; here it may be lost if nothing keeps the object alive meanwhile. Then the side that was away still lists the pairing; remove it there with 取消配对 as well.

## Run it on this computer

```sh
npm install
npm test               # the relay's tests in workerd, Cloudflare's runtime (vitest with @cloudflare/vitest-plugin)
npm run check          # TypeScript
scripts/dev.sh start   # wrangler dev at http://127.0.0.1:4898 (WISP_RELAY_PORT for another port); stop | restart
scripts/dev.sh across  # the Rust desk and phone (crates/net/tests/remote.rs) through it, the relay restarted midway
```

None of these needs a Cloudflare account or signs in.

With the examples, by hand (`docs/dev/debugging.md`):

```sh
scripts/dev.sh start
WISP_STUDY_HOME=/tmp/wisp-demo cargo run -p wisp_net --example remote_desk -- --relay http://127.0.0.1:4898 --mock-ask
cargo run -p wisp_net --example remote_phone -- '<the link remote_desk printed>'
```

Local runs prove that the Worker keeps to the wire, as the Rust clients speak it, inside the same runtime Cloudflare runs (workerd), and that a restart is survived. They do not prove what only Cloudflare's network has: the deploy itself, how often and when the object is really evicted, the 128 MB of memory and CPU limits under real load, the billing as counted, long polls held open through Cloudflare's front over hours, and whether the address is reached from mainland China.
