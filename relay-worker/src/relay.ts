// The relay of `docs/dev/mobile.md` ("The relay's wire", "A socket for the side that waits", "A relay with a key"), as
// the Rust one is in `crates/core/src/relay.rs`: a request in, an answer out. The Worker (`index.ts`) reads the
// request and hands it here inside the one Durable Object that holds every room. Rooms and the frames not yet
// acknowledged are kept in the object's SQLite storage, since an object that hibernates loses its memory
// (README.md, "How it is built"); what lives in memory is only what a request waiting right now needs.
//
// Everything a constant here bounds is named after the Rust constant it keeps; where the value differs, the comment
// says why.

/** The version of the relay's wire, in a `Wisp-Relay` header on every request; another is refused (426). */
export const VERSION = 1;
export const VERSION_HEADER = "Wisp-Relay";
/** `KEY_HEADER`: the header that carries the relay's key on a `PUT` that opens a room ("A relay with a key"). */
export const KEY_HEADER = "Wisp-Relay-Key";
/** `KEY_CODE`: the `code` of the 401 a room not opened for want of the key is answered with. */
export const KEY_CODE = "key";
/** `FRAME_MOST`: the most one frame carries, a part of a file with its head, sealed. */
export const FRAME_MOST = 512 << 10;
/** `QUEUE_MOST`: the most that may wait for one side of a room; past it, 429 with when to try again. */
export const QUEUE_MOST = 32 << 20;
/** `ANSWER_MOST`: the most one `GET` answers, but always at least one frame. */
export const ANSWER_MOST = 1 << 20;
/** `WAIT_MOST`: the longest a `GET` waits for a frame, in seconds. */
export const WAIT_MOST = 25;
/** `IDLE`: a room nobody asked about for this long is dropped (milliseconds). */
export const IDLE = 30 * 24 * 3600 * 1000;
/** `FRAME_KEPT`: a frame not fetched for this long is dropped (milliseconds). */
export const FRAME_KEPT = 24 * 3600 * 1000;
/** `ROOMS_MOST`: the most rooms at once; a new one past it is answered 503. */
export const ROOMS_MOST = 20_000;
/** `OPENED_AN_HOUR`: the most rooms one address opens in an hour; one more is answered 429. */
export const OPENED_AN_HOUR = 10;
/** `WAITING_MOST`: the most `GET`s waiting at once, over all rooms; one more is answered 503. Sockets count too. */
export const WAITING_MOST = 2_000;
/** `DAY_MOST`: the most bytes one room carries in a day; past it, 429 until the day is over. */
export const DAY_MOST = 2 * 1024 ** 3;
/** `HELD_MOST`: the most bytes waiting in all rooms together; past it, 503. The Rust relay allows 2 GB in memory;
 * here frames wait in the object's storage, which Cloudflare's FAQ bounds at 1 GB an object on the Free plan, so
 * 512 MB. */
export const HELD_MOST = 512 << 20;
/** A socket closed because its room is gone: PUT the room again and reopen from 0 (404 of a request). */
export const CLOSE_GONE = 4404;
/** A socket closed because another opened on the same side of the room. */
export const CLOSE_REPLACED = 4409;
/** `RETRY_SECS`: what a refusal for lack of room says to wait, in seconds. */
export const RETRY_SECS = 5;
/** `SEQ_BITS`: bits of a sequence number that count the frames of one room's side; above them, the second the room was
 * opened. */
export const SEQ_BITS = 20;
/** `SWEEP`: how often rooms and frames are looked over for what has outlived its time (milliseconds). */
export const SWEEP = 60_000;
/** How stale a room's `asked` may get in storage before it is written again: it only decides `IDLE`, so it is not
 * written with every request (each write is a billed row). */
const ASKED_WRITTEN = 3600 * 1000;
const HOUR = 3600 * 1000;
const DAY = 24 * HOUR;

export type Side = "desk" | "phone";
export const SIDES: Side[] = ["desk", "phone"];

/** What a `PUT` said of the relay's key: `null` when the relay has none; else `"right"`, `"wrong"`, or `"missing"`
 * (no `Wisp-Relay-Key`), the last two told apart only in the sentence of the 401. */
export type KeyGiven = "right" | "wrong" | "missing" | null;

/** A request as the Worker hands it over: the token already hashed (SHA-256), never the token itself. */
export interface RelayRequest {
	method: string;
	path: string;
	/** Without its `?`. */
	query: string;
	/** The SHA-256 of the bearer token; `null` when no token was given. */
	tokenHash: Uint8Array | null;
	/** What `Wisp-Relay` said, if it was given. */
	version: string | null;
	/** Who asked (`CF-Connecting-IP`): the address a room opened is counted against. */
	address: string;
	/** The relay's key against `Wisp-Relay-Key` (`KeyGiven`). */
	key?: KeyGiven;
	body: Uint8Array;
}

/** An answer: what the Worker turns into an HTTP response. */
export interface Answer {
	status: number;
	contentType: string;
	body: Uint8Array;
}

/** What the object around the relay does with sockets ("A socket for the side that waits"). */
export interface Sockets {
	/** Frames came for `side` of `room`: push them down its socket, if one is open. */
	push(room: string, side: Side): void;
	/** `room` is gone: close its sockets (4404). */
	gone(room: string): void;
	/** How many sockets wait on `side` of `room`; of all rooms when `room` is `null`. */
	count(room: string | null, side?: Side): number;
}

const noSockets: Sockets = { push() {}, gone() {}, count: () => 0 };

type Asked = { kind: "root" } | { kind: "room"; room: string } | { kind: "side"; room: string; side: Side } | { kind: "socket"; room: string; side: Side };

export function asked(path: string): Asked | null {
	if (path === "/" || path === "") return { kind: "root" };
	if (!path.startsWith("/v1/rooms/")) return null;
	const parts = path.slice("/v1/rooms/".length).split("/");
	const room = parts[0];
	if (!/^[0-9a-f]{32}$/.test(room)) return null;
	if (parts.length === 1) return { kind: "room", room };
	const side = parts[1];
	if (side !== "desk" && side !== "phone") return null;
	if (parts.length === 2) return { kind: "side", room, side };
	return parts.length === 3 && parts[2] === "socket" ? { kind: "socket", room, side } : null;
}

/** A path as the log has it: the room cut to its first 6 digits, too few to ask about one (`relay::logged_path`). */
export function loggedPath(path: string): string {
	if (!path.startsWith("/v1/rooms/")) return [...path].slice(0, 64).join("");
	const rest = path.slice("/v1/rooms/".length);
	const slash = rest.indexOf("/");
	const room = [...(slash < 0 ? rest : rest.slice(0, slash))].slice(0, 6).join("");
	return slash < 0 ? `/v1/rooms/${room}…` : `/v1/rooms/${room}…/${rest.slice(slash + 1)}`;
}

/** Whether two hashes are the same, taking as long whichever byte differs. */
export function same(a: Uint8Array, b: Uint8Array): boolean {
	if (a.length !== b.length) return false;
	let differ = 0;
	for (let i = 0; i < a.length; i++) differ |= a[i] ^ b[i];
	return differ === 0;
}

const encoder = new TextEncoder();

export function json(status: number, value: unknown): Answer {
	return { status, contentType: "application/json; charset=utf-8", body: encoder.encode(JSON.stringify(value)) };
}

export function said(status: number, sentence: string): Answer {
	return json(status, { error: sentence });
}

/** Refused for now, and when to try again. */
export function later(status: number, sentence: string, seconds: number): Answer {
	return json(status, { error: sentence, retryAfter: Math.max(1, Math.floor(seconds)) });
}

function nothing(status: number): Answer {
	return { status, contentType: "application/octet-stream", body: new Uint8Array() };
}

export function gone(): Answer {
	return said(404, "中转服务器上没有这个房间：服务器重启过，或者配对已经取消。");
}

/** The answer to a `PUT` that would open a room without the relay's key (`sent` false), or with another: the
 * sentences of `relay.rs`. */
export function keyNeeded(sent: boolean): Answer {
	return json(401, { error: sent ? "密钥不对：这个中转服务器只让带着它的密钥的电脑开新房间。" : "这个中转服务器要密钥才能开新房间：只有电脑带着它，手机等电脑先开好房间。", code: KEY_CODE });
}

/** The seconds a refusal for lack of room says to wait (`Retry-After`), read off its body. */
export function retryAfter(answer: Answer): number | null {
	if (answer.status !== 429 && answer.status !== 503) return null;
	try {
		const wait = JSON.parse(new TextDecoder().decode(answer.body)).retryAfter;
		return Number.isInteger(wait) && wait >= 0 ? wait : null;
	} catch {
		return null;
	}
}

/** A `u64` of a query as Rust's `parse` reads it: digits only and at most 2^64 - 1, else 0. Above 2^53 a number
 * loses its last digits, which no sequence number of this relay reaches. */
export function number(value: string): number {
	if (!/^\+?\d+$/.test(value)) return 0;
	const big = BigInt(value);
	return big > 0xffff_ffff_ffff_ffffn ? 0 : Number(big);
}

/** `after` and `wait` of a query; what cannot be read counts as 0. */
export function query(text: string): { after: number; wait: number } {
	let after = 0;
	let wait = 0;
	for (const pair of text.split("&")) {
		const at = pair.indexOf("=");
		if (at < 0) continue;
		const [name, value] = [pair.slice(0, at), pair.slice(at + 1)];
		if (name === "after") after = number(value);
		else if (name === "wait") wait = number(value);
	}
	return { after, wait };
}

/** The first sequence number of a side of a room opened at `now` (ms): the second since 1970 in the high bits, so
 * that numbers given before a room was opened anew are all below those given after it. */
export function firstSeq(now: number): number {
	return Math.floor(now / 1000) * 2 ** SEQ_BITS + 1;
}

/** One or more frames as a `GET` answers them, and as a socket pushes them: for each its `u64` seq and `u32` length
 * (big-endian), then its bytes. */
export function encode(frames: { seq: number; bytes: Uint8Array }[]): Uint8Array {
	const body = new Uint8Array(frames.reduce((size, frame) => size + 12 + frame.bytes.length, 0));
	const view = new DataView(body.buffer);
	let at = 0;
	for (const frame of frames) {
		view.setBigUint64(at, BigInt(frame.seq));
		view.setUint32(at + 8, frame.bytes.length);
		body.set(frame.bytes, at + 12);
		at += 12 + frame.bytes.length;
	}
	return body;
}

/** The frames of a `GET`'s answer, each as its sequence number and its bytes; `null` for a body that is not one. */
export function frames(body: Uint8Array): [number, Uint8Array][] | null {
	const out: [number, Uint8Array][] = [];
	const view = new DataView(body.buffer, body.byteOffset, body.byteLength);
	let at = 0;
	while (at < body.length) {
		if (body.length - at < 12) return null;
		const seq = Number(view.getBigUint64(at));
		const length = view.getUint32(at + 8);
		if (body.length - at - 12 < length) return null;
		out.push([seq, body.slice(at + 12, at + 12 + length)]);
		at += 12 + length;
	}
	return out;
}

/** The answer to a request a Worker reads before any room is asked: the path, the version, a token, the length of
 * the body. `null` when it goes on to the rooms. Nothing of a body is read for a request this refuses. */
export function admitHead(head: { method: string; path: string; version: string | null; hasToken: boolean }, length: number): Answer | null {
	const what = asked(head.path);
	if (!what) return said(404, "中转服务器上没有这个地址。");
	if (what.kind === "root") return length === 0 ? null : said(413, "请求太大。");
	if (head.version?.trim() !== String(VERSION)) {
		return said(426, `这个中转服务器用的是 Wisp Study 手机连接协议第 ${VERSION} 版，请求说的是「${head.version ?? "没有说"}」：请把手机上的应用和电脑上的 Wisp Study 升级到最新版本。`);
	}
	if (!head.hasToken) return said(401, "请求没有带令牌。");
	const most = what.kind === "side" && head.method === "POST" ? FRAME_MOST : 0;
	if (length > most) return said(413, `请求太大：一帧最多 ${FRAME_MOST >> 10} KB。`);
	return null;
}

/** `GET /`, and what else is asked of the root: answered by the Worker without a room. */
export function root(method: string, keyed: boolean): Answer {
	if (method !== "GET") return said(405, `这个地址不收 ${method} 请求。`);
	return json(200, keyed ? { relay: "wisp-study", version: VERSION, socket: true, key: true } : { relay: "wisp-study", version: VERSION, socket: true });
}

interface RoomRow {
	token: Uint8Array;
	next: Record<Side, number>;
	asked: number;
	day: number;
	carried: number;
	seen: Record<Side, number | null>;
}

/** The relay: rooms and frames in a SQLite database (the Durable Object's own), the `GET`s waiting now in memory. */
export class Relay {
	/** The `GET`s waiting now, by room: woken when a frame comes and when the room is gone. */
	private sleepers = new Map<string, Set<() => void>>();
	/** The `GET`s waiting now, by room and side, and in all. */
	private waitingIn = new Map<string, number>();
	waiting = 0;
	/** When each side was last seen, for what storage does not say yet (it is written when a socket closes). */
	private seen = new Map<string, number>();
	private swept: number | null = null;
	/** How far the clock was moved on, in tests. */
	skew = 0;

	constructor(
		private readonly sql: SqlStorage,
		private readonly clock: () => number = Date.now,
		private readonly sockets: Sockets = noSockets,
	) {
		sql.exec(`CREATE TABLE IF NOT EXISTS rooms (room TEXT PRIMARY KEY, token BLOB NOT NULL, next_desk INTEGER NOT NULL, next_phone INTEGER NOT NULL, asked INTEGER NOT NULL, day INTEGER NOT NULL, carried INTEGER NOT NULL, seen_desk INTEGER, seen_phone INTEGER)`);
		sql.exec(`CREATE TABLE IF NOT EXISTS frames (room TEXT NOT NULL, side TEXT NOT NULL, seq INTEGER NOT NULL, size INTEGER NOT NULL, at INTEGER NOT NULL, bytes BLOB NOT NULL, PRIMARY KEY (room, side, seq)) WITHOUT ROWID`);
		sql.exec(`CREATE TABLE IF NOT EXISTS opened (address TEXT NOT NULL, at INTEGER NOT NULL)`);
	}

	now(): number {
		return this.clock() + this.skew;
	}

	private room(name: string): RoomRow | null {
		const row = this.sql.exec<Record<string, SqlStorageValue>>("SELECT * FROM rooms WHERE room = ?", name).toArray()[0];
		if (!row) return null;
		return {
			token: new Uint8Array(row.token as ArrayBuffer),
			next: { desk: row.next_desk as number, phone: row.next_phone as number },
			asked: row.asked as number,
			day: row.day as number,
			carried: row.carried as number,
			seen: { desk: (row.seen_desk as number | null) ?? null, phone: (row.seen_phone as number | null) ?? null },
		};
	}

	/** Whether `name` is a room here. */
	has(name: string): boolean {
		return this.sql.exec("SELECT 1 FROM rooms WHERE room = ?", name).toArray().length > 0;
	}

	/** The bytes waiting in all rooms. */
	held(): number {
		return this.sql.exec<{ held: number }>("SELECT COALESCE(SUM(size), 0) AS held FROM frames").one().held;
	}

	private queued(room: string, side: Side): number {
		return this.sql.exec<{ bytes: number }>("SELECT COALESCE(SUM(size), 0) AS bytes FROM frames WHERE room = ? AND side = ?", room, side).one().bytes;
	}

	/** Mark the room asked about, in storage only when what it holds is older than `ASKED_WRITTEN`. */
	private touch(name: string, room: RoomRow, now: number) {
		if (now - room.asked >= ASKED_WRITTEN) this.sql.exec("UPDATE rooms SET asked = ? WHERE room = ?", now, name);
	}

	/** Forget the frames for `side` up to `after`, and those older than `FRAME_KEPT`. */
	forget(room: string, side: Side, after: number, now: number) {
		this.sql.exec("DELETE FROM frames WHERE room = ? AND side = ? AND (seq <= ? OR at <= ?)", room, side, after, now - FRAME_KEPT);
	}

	/** The frames for `side` after `after`, in order, at most `most` bytes of them but always the first. */
	waitingFrames(room: string, side: Side, after: number, most = Infinity): { seq: number; bytes: Uint8Array }[] {
		const out: { seq: number; bytes: Uint8Array }[] = [];
		let size = 0;
		for (const row of this.sql.exec<{ seq: number; bytes: ArrayBuffer }>("SELECT seq, bytes FROM frames WHERE room = ? AND side = ? AND seq > ? ORDER BY seq", room, side, after)) {
			const bytes = new Uint8Array(row.bytes);
			if (out.length > 0 && size + 12 + bytes.length > most) break;
			size += 12 + bytes.length;
			out.push({ seq: row.seq, bytes });
		}
		return out;
	}

	/** A side was seen now. */
	saw(room: string, side: Side, now = this.now()) {
		this.seen.set(`${room}:${side}`, now);
	}

	/** A side's socket closed: when it was last there is written, since the object may forget it by hibernating. */
	left(room: string, side: Side) {
		const now = this.now();
		this.saw(room, side, now);
		this.sql.exec(`UPDATE rooms SET seen_${side} = ? WHERE room = ?`, now, room);
	}

	/** What a `PUT` that opens a room, or the token of a request for one, says before anything else happens. */
	admit(request: RelayRequest, length: number): Answer | null {
		const refused = admitHead({ method: request.method, path: request.path, version: request.version, hasToken: request.tokenHash !== null }, length);
		if (refused) return refused;
		const what = asked(request.path)!;
		if (what.kind === "root") return null;
		const open = this.room(what.room);
		if (open && !same(open.token, request.tokenHash!)) return said(401, "令牌不对：这个房间属于另一次配对。");
		if (!open && request.method !== "PUT") return gone();
		return null;
	}

	/** The answer to a request whose body was read. A `GET` of frames may wait for one (`WAIT_MOST`). */
	async handle(request: RelayRequest): Promise<Answer> {
		const refused = this.admit(request, request.body.length);
		if (refused) return refused;
		const now = this.now();
		if (this.swept === null || now - this.swept >= SWEEP) this.sweep(now);
		const what = asked(request.path)!;
		const method = request.method;
		if (what.kind === "root") return root(method, false);
		if (what.kind === "room") {
			if (method === "PUT") return this.open(what.room, request, now);
			if (method === "GET") {
				const room = this.room(what.room);
				if (!room) return gone();
				this.touch(what.room, room, now);
				const since = (side: Side) => {
					if ((this.waitingIn.get(`${what.room}:${side}`) ?? 0) > 0 || this.sockets.count(what.room, side) > 0) return 0;
					const seen = this.seen.get(`${what.room}:${side}`) ?? room.seen[side];
					return seen === null ? null : Math.floor(Math.max(0, now - seen) / 1000);
				};
				return json(200, { desk: since("desk"), phone: since("phone") });
			}
			if (method === "DELETE") {
				this.remove(what.room);
				return nothing(204);
			}
		} else if (what.kind === "side") {
			if (method === "POST") return this.post(what.room, what.side, request.body, now);
			if (method === "GET") {
				const { after, wait } = query(request.query);
				return this.fetch(what.room, what.side, after, Math.min(wait, WAIT_MOST) * 1000);
			}
		}
		return said(405, `这个地址不收 ${method} 请求。`);
	}

	/** The room and what waits in it, gone; whoever waits in it is answered 404 (a socket: closed 4404). */
	private remove(name: string) {
		this.sql.exec("DELETE FROM frames WHERE room = ?", name);
		this.sql.exec("DELETE FROM rooms WHERE room = ?", name);
		for (const side of SIDES) this.seen.delete(`${name}:${side}`);
		this.wake(name);
		this.sockets.gone(name);
	}

	private wake(room: string) {
		const sleepers = this.sleepers.get(room);
		if (!sleepers) return;
		this.sleepers.delete(room);
		for (const wake of sleepers) wake();
	}

	/** Whether a socket may open on `side` of `room` now, and what it is answered if not. Its token was checked by
	 * `admit`. */
	socketRefused(room: string): Answer | null {
		if (!this.has(room)) return gone();
		if (this.waiting + this.sockets.count(null) >= WAITING_MOST) return later(503, "中转服务器正忙：等待的连接太多。", RETRY_SECS);
		return null;
	}

	/** A socket opened on `side` of `room`, with what it has: what it had is forgotten, and the side seen. */
	socketOpened(room: string, side: Side, after: number) {
		const now = this.now();
		const open = this.room(room);
		if (open) this.touch(room, open, now);
		this.forget(room, side, after, now);
		this.saw(room, side, now);
	}

	/** A socket said it has the frames up to `after` (`{"after": n}`). */
	acknowledged(room: string, side: Side, after: number) {
		const now = this.now();
		this.forget(room, side, after, now);
		this.saw(room, side, now);
	}

	/** The frames for `side` after `after`, waiting up to `wait` milliseconds for one. */
	private async fetch(name: string, side: Side, after: number, wait: number): Promise<Answer> {
		const until = this.now() + wait;
		const key = `${name}:${side}`;
		for (;;) {
			const now = this.now();
			const room = this.room(name);
			if (!room) return gone();
			this.touch(name, room, now);
			this.saw(name, side, now);
			this.forget(name, side, after, now);
			const waiting = this.waitingFrames(name, side, after, ANSWER_MOST);
			if (waiting.length > 0) return { status: 200, contentType: "application/octet-stream", body: encode(waiting) };
			if (now >= until) return nothing(204);
			if (this.waiting + this.sockets.count(null) >= WAITING_MOST) return later(503, "中转服务器正忙：等待的连接太多。", RETRY_SECS);
			this.waitingIn.set(key, (this.waitingIn.get(key) ?? 0) + 1);
			this.waiting++;
			await new Promise<void>((resolve) => {
				const sleepers = this.sleepers.get(name) ?? new Set();
				this.sleepers.set(name, sleepers);
				const timer = setTimeout(done, until - now);
				function done() {
					clearTimeout(timer);
					sleepers.delete(done);
					resolve();
				}
				sleepers.add(done);
			});
			this.waitingIn.set(key, (this.waitingIn.get(key) ?? 1) - 1);
			this.waiting--;
			this.saw(name, side);
		}
	}

	private open(name: string, request: RelayRequest, now: number): Answer {
		const token = request.tokenHash!;
		const open = this.room(name);
		if (open) {
			if (!same(open.token, token)) return said(401, "令牌不对：这个房间属于另一次配对。");
			this.touch(name, open, now);
			return json(200, { room: name });
		}
		// "A relay with a key": a room is opened only with the key, by the computer.
		if (request.key === "wrong" || request.key === "missing") return keyNeeded(request.key === "wrong");
		const rooms = this.sql.exec<{ rooms: number }>("SELECT COUNT(*) AS rooms FROM rooms").one().rooms;
		if (rooms >= ROOMS_MOST) return later(503, "中转服务器上的房间满了，请稍后再试。", 60);
		this.sql.exec("DELETE FROM opened WHERE at <= ?", now - HOUR);
		const opened = this.sql.exec<{ at: number }>("SELECT at FROM opened WHERE address = ? ORDER BY at", request.address).toArray();
		if (opened.length >= OPENED_AN_HOUR) {
			const wait = 3600 - Math.floor((now - opened[0].at) / 1000);
			return later(429, "这个地址一小时里开的房间太多了，请稍后再试。", wait);
		}
		this.sql.exec("INSERT INTO opened (address, at) VALUES (?, ?)", request.address, now);
		const first = firstSeq(now);
		this.sql.exec("INSERT INTO rooms (room, token, next_desk, next_phone, asked, day, carried) VALUES (?, ?, ?, ?, ?, ?, 0)", name, token, first, first, now, now);
		return json(200, { room: name });
	}

	private post(name: string, side: Side, body: Uint8Array, now: number): Answer {
		if (body.length === 0) return said(400, "请求里没有帧。");
		const room = this.room(name);
		if (!room) return gone();
		if (now - room.day >= DAY) [room.day, room.carried] = [now, 0];
		if (room.carried + body.length > DAY_MOST) {
			const wait = Math.max(1, 24 * 3600 - Math.floor((now - room.day) / 1000));
			return later(429, `这次配对今天经中转服务器传送的数据已经超过 ${DAY_MOST / 1024 ** 3} GB，明天再试。`, wait);
		}
		this.forget(name, side, 0, now);
		if (this.queued(name, side) + body.length > QUEUE_MOST) return later(429, "对方还没有取走之前的内容，请稍后再发。", RETRY_SECS);
		if (this.held() + body.length > HELD_MOST) return later(503, "中转服务器正忙：暂存的内容太多。", RETRY_SECS);
		const seq = room.next[side];
		this.sql.exec("INSERT INTO frames (room, side, seq, size, at, bytes) VALUES (?, ?, ?, ?, ?, ?)", name, side, seq, body.length, now, body);
		this.sql.exec(`UPDATE rooms SET next_${side} = ?, day = ?, carried = ?, asked = ? WHERE room = ?`, seq + 1, room.day, room.carried + body.length, now, name);
		this.wake(name);
		this.sockets.push(name, side);
		return json(200, { seq });
	}

	/** Drop the rooms nobody asked about for `IDLE`, the frames older than `FRAME_KEPT`, and what is counted of
	 * opening rooms longer than an hour ago. */
	private sweep(now: number) {
		this.swept = now;
		for (const { room } of this.sql.exec<{ room: string }>("SELECT room FROM rooms WHERE asked <= ?", now - IDLE).toArray()) {
			const waited = SIDES.some((side) => (this.waitingIn.get(`${room}:${side}`) ?? 0) > 0 || this.sockets.count(room, side) > 0);
			if (!waited) this.remove(room);
		}
		this.sql.exec("DELETE FROM frames WHERE at <= ?", now - FRAME_KEPT);
		this.sql.exec("DELETE FROM opened WHERE at <= ?", now - HOUR);
	}

	/** For tests: a room's bytes carried today, set. */
	setCarried(room: string, carried: number) {
		this.sql.exec("UPDATE rooms SET carried = ? WHERE room = ?", carried, room);
	}
}

// Throwaway: CI narrowing proof, never merged.
