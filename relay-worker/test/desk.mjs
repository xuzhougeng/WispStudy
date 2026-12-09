// A stand-in for the computer on the relay's socket ("A socket for the side that waits", docs/dev/mobile.md), and the
// phone on long polls beside it, run across the wire against a relay that is running:
//
//   node test/desk.mjs http://127.0.0.1:4898 [seconds idle]
//
// WISP_RELAY_KEY is sent on the PUT when set. With WISP_RELAY_LOG naming wrangler's log, it also counts how often
// the object started ("rooms: the object started"), which tells whether it hibernated while the socket was open.
// Node's own WebSocket (undici) carries the headers. Exits non-zero at the first thing that is not as the wire says.

import { readFileSync } from "node:fs";

const base = (process.argv[2] ?? "http://127.0.0.1:4898").replace(/\/$/, "");
const idle = Number(process.argv[3] ?? 15);
const room = [...crypto.getRandomValues(new Uint8Array(16))].map((b) => b.toString(16).padStart(2, "0")).join("");
const token = [...crypto.getRandomValues(new Uint8Array(16))].map((b) => b.toString(16).padStart(2, "0")).join("");
const head = { Authorization: `Bearer ${token}`, "Wisp-Relay": "1" };
const started = Date.now();

function say(line) {
	console.log(`${((Date.now() - started) / 1000).toFixed(1).padStart(6)} s  ${line}`);
}

function fail(line) {
	console.error(`FAILED: ${line}`);
	process.exit(1);
}

function check(holds, line) {
	if (!holds) fail(line);
}

function starts() {
	const log = process.env.WISP_RELAY_LOG;
	if (!log) return null;
	return readFileSync(log, "utf8").split("\n").filter((line) => line.includes("rooms: the object started")).length;
}

async function call(method, path, body, headers = {}) {
	return fetch(`${base}${path}`, { method, headers: { ...head, ...headers }, body });
}

async function post(side, text) {
	const answer = await call("POST", `/v1/rooms/${room}/${side}`, text);
	check(answer.status === 200, `POST ${side}: ${answer.status}`);
	return (await answer.json()).seq;
}

async function presence() {
	return (await call("GET", `/v1/rooms/${room}`)).json();
}

/** The desk's socket: its frames, text messages and close, each as it comes. */
function socket(after) {
	const url = `${base.replace(/^http/, "ws")}/v1/rooms/${room}/desk/socket?after=${after}`;
	const ws = new WebSocket(url, { headers: head });
	ws.binaryType = "arraybuffer";
	const frames = [];
	const texts = [];
	let code = null;
	ws.addEventListener("message", (event) => {
		if (typeof event.data === "string") return void texts.push(event.data);
		const bytes = new Uint8Array(event.data);
		const view = new DataView(bytes.buffer);
		const length = view.getUint32(8);
		check(bytes.length === 12 + length, `a message is one frame: ${bytes.length} bytes, ${length} said`);
		frames.push([Number(view.getBigUint64(0)), new TextDecoder().decode(bytes.slice(12))]);
	});
	const closed = new Promise((resolve) => ws.addEventListener("close", (event) => resolve((code = event.code))));
	const opened = new Promise((resolve, reject) => {
		ws.addEventListener("open", resolve);
		ws.addEventListener("error", () => reject(new Error("the socket did not open")));
	});
	async function take(list, what) {
		for (let n = 0; n < 200; n++) {
			if (list.length > 0) return list.shift();
			if (code !== null) fail(`closed ${code} waiting for ${what}`);
			await new Promise((resolve) => setTimeout(resolve, 25));
		}
		fail(`no ${what} in 5 s`);
	}
	return { ws, opened, closed, next: () => take(frames, "frame"), text: () => take(texts, "text") };
}

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

const root = await (await fetch(`${base}/`)).json();
say(`GET / ${JSON.stringify(root)}`);
check(root.socket === true, "the relay offers no socket");
const key = process.env.WISP_RELAY_KEY;
if (root.key) {
	const refused = await call("PUT", `/v1/rooms/${room}`);
	check(refused.status === 401 && (await refused.json()).code === "key", `a PUT without the key: ${refused.status}`);
	say("PUT without the key: 401, code key");
}
const put = await call("PUT", `/v1/rooms/${room}`, undefined, key ? { "Wisp-Relay-Key": key } : {});
check(put.status === 200, `PUT: ${put.status}`);

// A frame for the desk before it is there: pushed when it opens.
const early = await post("desk", "while away");
const desk = socket(0);
await desk.opened;
let [seq, text] = await desk.next();
check(seq === early && text === "while away", `first pushed: ${seq} ${text}`);
say(`socket open, pushed what waited: ${seq} "${text}"`);
desk.ws.send(JSON.stringify({ after: seq }));
check((await presence()).desk === 0, "the desk is not there while its socket is open");

let sent = Date.now();
const one = await post("desk", "one");
[seq, text] = await desk.next();
check(seq === one && text === "one", `pushed: ${seq} ${text}`);
say(`a frame posted by the phone came down the socket in ${Date.now() - sent} ms`);
desk.ws.send(JSON.stringify({ after: seq }));

// Idle, as a desk with nothing to do is: a text ping every 5 s, answered without the object.
const before = starts();
say(`idle for ${idle} s, a ping every 5 s${before === null ? "" : `; the object has started ${before} times`}`);
for (let waited = 0; waited < idle; waited += 5) {
	await sleep(Math.min(5, idle - waited) * 1000);
	desk.ws.send("ping");
	check((await desk.text()) === "pong", "no pong");
}
const quiet = starts();
sent = Date.now();
const two = await post("desk", "two");
[seq, text] = await desk.next();
check(seq === two && text === "two", `pushed after idle: ${seq} ${text}`);
const woken = starts();
say(`after the idle, a frame came down the socket in ${Date.now() - sent} ms`);
if (before !== null) say(`the object started ${quiet - before} times during the idle and pings, ${woken - quiet} times for the frame after it`);
desk.ws.send(JSON.stringify({ after: seq }));

// Gone a while, the desk comes back from the last seq it handled and is sent what it missed.
desk.ws.close(1000);
await desk.closed;
await sleep(300);
const away = await presence();
check(typeof away.desk === "number" && away.desk >= 0, `presence after the socket closed: ${JSON.stringify(away)}`);
const missed = await post("desk", "missed");
const again = socket(seq);
await again.opened;
[seq, text] = await again.next();
check(seq === missed && text === "missed", `pushed on reopening: ${seq} ${text}`);
say(`reopened from its last seq: sent only what it missed (${seq} "${text}")`);

// The long poll is still the wire for the phone, and for a desk that would rather.
const phoneSeq = await post("phone", "to the phone");
const polled = await call("GET", `/v1/rooms/${room}/phone?after=0&wait=5`);
check(polled.status === 200, `phone long poll: ${polled.status}`);
say(`the phone's long poll got its frame (seq ${phoneSeq})`);

// The room deleted: the socket is closed 4404.
check((await call("DELETE", `/v1/rooms/${room}`)).status === 204, "DELETE");
const code = await again.closed;
check(code === 4404, `closed ${code}, not 4404`);
say("room deleted: the socket closed 4404");
say("all as the wire says");
