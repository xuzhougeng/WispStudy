// The relay of `docs/dev/mobile.md` ("The relay's wire"), as the Rust one is in `crates/core/src/relay.rs`: a request
// in, an answer out, no socket. The Worker (`index.ts`) reads the request and hands it here inside the one Durable
// Object that holds every room in memory; nothing is written to the object's storage.
//
// Everything a constant here bounds is named after the Rust constant it keeps; where the value differs, the comment
// says why.

/** The version of the relay's wire, in a `Wisp-Relay` header on every request; another is refused (426). */
export const VERSION = 1;
export const VERSION_HEADER = "Wisp-Relay";
/** `FRAME_MOST`: the most one frame carries, a part of a file with its head, sealed. */
export const FRAME_MOST = 512 << 10;
/** `QUEUE_MOST`: the most that may wait for one side of a room; past it, 429 with when to try again. */
export const QUEUE_MOST = 32 << 20;
/** `ANSWER_MOST`: the most one `GET` answers, but always at least one frame. */
export const ANSWER_MOST = 1 << 20;
/** `WAIT_MOST`: the longest a `GET` waits for a frame, in seconds. */
export const WAIT_MOST = 25;
/** `IDLE`: a room nobody asked about for this long is dropped (in milliseconds; the object rarely lives this long). */
export const IDLE = 30 * 24 * 3600 * 1000;
/** `FRAME_KEPT`: a frame not fetched for this long is dropped (milliseconds). */
export const FRAME_KEPT = 24 * 3600 * 1000;
/** `ROOMS_MOST`: the most rooms at once; a new one past it is answered 503. */
export const ROOMS_MOST = 20_000;
/** `OPENED_AN_HOUR`: the most rooms one address opens in an hour; one more is answered 429. */
export const OPENED_AN_HOUR = 10;
/** `WAITING_MOST`: the most `GET`s waiting at once, over all rooms; one more is answered 503. */
export const WAITING_MOST = 2_000;
/** `DAY_MOST`: the most bytes one room carries in a day; past it, 429 until the day is over. */
export const DAY_MOST = 2 * 1024 ** 3;
/** `HELD_MOST`: the most bytes waiting in all rooms together; past it, 503. The Rust relay allows 2 GB; here every
 * room is in one Durable Object, whose isolate has 128 MB of memory (Workers' limits), so 64 MB: two sides' queues
 * full, with room left for the answers being put together. */
export const HELD_MOST = 64 << 20;
/** `RETRY_SECS`: what a refusal for lack of room says to wait, in seconds. */
export const RETRY_SECS = 5;
/** `SEQ_BITS`: bits of a sequence number that count the frames of one room's side; above them, the second the room was
 * opened. */
export const SEQ_BITS = 20;
/** `SWEEP`: how often rooms and frames are looked over for what has outlived its time (milliseconds). */
export const SWEEP = 60_000;
const HOUR = 3600 * 1000;
const DAY = 24 * HOUR;

export type Side = "desk" | "phone";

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
	body: Uint8Array;
}

/** An answer: what the Worker turns into an HTTP response. */
export interface Answer {
	status: number;
	contentType: string;
	body: Uint8Array;
}

type Asked = { kind: "root" } | { kind: "room"; room: string } | { kind: "side"; room: string; side: Side };

function asked(path: string): Asked | null {
	if (path === "/" || path === "") return { kind: "root" };
	if (!path.startsWith("/v1/rooms/")) return null;
	const rest = path.slice("/v1/rooms/".length);
	const slash = rest.indexOf("/");
	const room = slash < 0 ? rest : rest.slice(0, slash);
	if (!/^[0-9a-f]{32}$/.test(room)) return null;
	if (slash < 0) return { kind: "room", room };
	const side = rest.slice(slash + 1);
	return side === "desk" || side === "phone" ? { kind: "side", room, side } : null;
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

function said(status: number, sentence: string): Answer {
	return json(status, { error: sentence });
}

/** Refused for now, and when to try again. */
export function later(status: number, sentence: string, seconds: number): Answer {
	return json(status, { error: sentence, retryAfter: Math.max(1, Math.floor(seconds)) });
}

function nothing(status: number): Answer {
	return { status, contentType: "application/octet-stream", body: new Uint8Array() };
}

function gone(): Answer {
	return said(404, "中转服务器上没有这个房间：服务器重启过，或者配对已经取消。");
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
function number(value: string): number {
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
 * that numbers given before a restart are all below those given after it. Below 2^53 for a long while yet. */
export function firstSeq(now: number): number {
	return Math.floor(now / 1000) * 2 ** SEQ_BITS + 1;
}

interface Held {
	seq: number;
	bytes: Uint8Array;
	at: number;
}

/** The frames waiting for one side of a room. */
class Queue {
	next: number;
	frames: Held[] = [];
	bytes = 0;

	constructor(now: number) {
		this.next = firstSeq(now);
	}

	/** Forget the frames up to `after`, and those older than `FRAME_KEPT`; how many bytes were let go. */
	forget(after: number, now: number): number {
		let freed = 0;
		let gone = 0;
		for (const first of this.frames) {
			if (first.seq > after && now - first.at < FRAME_KEPT) break;
			freed += first.bytes.length;
			gone++;
		}
		if (gone > 0) this.frames.splice(0, gone);
		this.bytes -= freed;
		return freed;
	}
}

class Room {
	queues: Record<Side, Queue>;
	asked: number;
	seen: Record<Side, number | null> = { desk: null, phone: null };
	waiting: Record<Side, number> = { desk: 0, phone: 0 };
	/** When its day began, and the bytes it was sent since. */
	day: number;
	carried = 0;
	/** The `GET`s waiting in it, woken whenever a frame comes and when the room is gone. */
	sleepers = new Set<() => void>();

	constructor(
		readonly token: Uint8Array,
		now: number,
	) {
		this.queues = { desk: new Queue(now), phone: new Queue(now) };
		this.asked = now;
		this.day = now;
	}

	wake() {
		for (const wake of this.sleepers) wake();
		this.sleepers.clear();
	}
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
export function root(method: string): Answer {
	return method === "GET" ? json(200, { relay: "wisp-study", version: VERSION }) : said(405, `这个地址不收 ${method} 请求。`);
}

/** The relay: every room in memory. */
export class Relay {
	rooms = new Map<string, Room>();
	/** When each address opened rooms in the last hour. */
	opened = new Map<string, number[]>();
	/** The bytes waiting in all rooms. */
	held = 0;
	/** The `GET`s waiting in all rooms. */
	waiting = 0;
	swept: number | null = null;
	/** How far the clock was moved on, in tests. */
	skew = 0;

	constructor(private readonly clock: () => number = Date.now) {}

	now(): number {
		return this.clock() + this.skew;
	}

	/** Whether a request is answered, said from its head and how long its body is: `null` to go on. */
	admit(request: RelayRequest, length: number): Answer | null {
		const refused = admitHead({ method: request.method, path: request.path, version: request.version, hasToken: request.tokenHash !== null }, length);
		if (refused) return refused;
		const what = asked(request.path)!;
		if (what.kind === "root") return null;
		const open = this.rooms.get(what.room);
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
		if (what.kind === "root") return root(method);
		if (what.kind === "room") {
			if (method === "PUT") return this.open(what.room, request, now);
			if (method === "GET") {
				const room = this.rooms.get(what.room);
				if (!room) return gone();
				room.asked = now;
				const since = (side: Side) => (room.waiting[side] > 0 ? 0 : room.seen[side] === null ? null : Math.floor(Math.max(0, now - room.seen[side]!) / 1000));
				return json(200, { desk: since("desk"), phone: since("phone") });
			}
			if (method === "DELETE") {
				const room = this.rooms.get(what.room);
				if (room) {
					this.rooms.delete(what.room);
					this.held -= room.queues.desk.bytes + room.queues.phone.bytes;
					room.wake();
				}
				return nothing(204);
			}
		} else {
			if (method === "POST") return this.post(what.room, what.side, request.body, now);
			if (method === "GET") {
				const { after, wait } = query(request.query);
				return this.fetch(what.room, what.side, after, Math.min(wait, WAIT_MOST) * 1000);
			}
		}
		return said(405, `这个地址不收 ${method} 请求。`);
	}

	/** The frames for `side` after `after`, waiting up to `wait` milliseconds for one. */
	private async fetch(name: string, side: Side, after: number, wait: number): Promise<Answer> {
		const until = this.now() + wait;
		for (;;) {
			const now = this.now();
			const room: Room | undefined = this.rooms.get(name);
			if (!room) return gone();
			const here: Room = room;
			room.asked = now;
			room.seen[side] = now;
			const queue = room.queues[side];
			this.held -= queue.forget(after, now);
			if (queue.frames.length > 0) return answered(queue.frames);
			if (now >= until) return nothing(204);
			if (this.waiting >= WAITING_MOST) return later(503, "中转服务器正忙：等待的连接太多。", RETRY_SECS);
			room.waiting[side]++;
			this.waiting++;
			await new Promise<void>((resolve) => {
				const timer = setTimeout(done, until - now);
				function done() {
					clearTimeout(timer);
					here.sleepers.delete(done);
					resolve();
				}
				here.sleepers.add(done);
			});
			room.waiting[side]--;
			this.waiting--;
			// A room gone while it was waited in: answered 404, as the Rust relay answers it.
			if (this.rooms.get(name) !== room) return gone();
		}
	}

	private open(name: string, request: RelayRequest, now: number): Answer {
		const token = request.tokenHash!;
		const open = this.rooms.get(name);
		if (open) {
			if (!same(open.token, token)) return said(401, "令牌不对：这个房间属于另一次配对。");
			open.asked = now;
			return json(200, { room: name });
		}
		if (this.rooms.size >= ROOMS_MOST) return later(503, "中转服务器上的房间满了，请稍后再试。", 60);
		const opened = this.opened.get(request.address) ?? [];
		while (opened.length > 0 && now - opened[0] >= HOUR) opened.shift();
		if (opened.length >= OPENED_AN_HOUR) {
			const wait = opened.length > 0 ? 3600 - Math.floor((now - opened[0]) / 1000) : 3600;
			return later(429, "这个地址一小时里开的房间太多了，请稍后再试。", wait);
		}
		opened.push(now);
		this.opened.set(request.address, opened);
		this.rooms.set(name, new Room(token, now));
		return json(200, { room: name });
	}

	private post(name: string, side: Side, body: Uint8Array, now: number): Answer {
		if (body.length === 0) return said(400, "请求里没有帧。");
		const room = this.rooms.get(name);
		if (!room) return gone();
		room.asked = now;
		if (now - room.day >= DAY) [room.day, room.carried] = [now, 0];
		if (room.carried + body.length > DAY_MOST) {
			const wait = Math.max(1, 24 * 3600 - Math.floor((now - room.day) / 1000));
			return later(429, `这次配对今天经中转服务器传送的数据已经超过 ${DAY_MOST / 1024 ** 3} GB，明天再试。`, wait);
		}
		const queue = room.queues[side];
		this.held -= queue.forget(0, now);
		if (queue.bytes + body.length > QUEUE_MOST) return later(429, "对方还没有取走之前的内容，请稍后再发。", RETRY_SECS);
		if (this.held + body.length > HELD_MOST) return later(503, "中转服务器正忙：暂存的内容太多。", RETRY_SECS);
		const seq = queue.next++;
		// A copy of its own: the body's buffer may be reused by whoever handed it over.
		queue.frames.push({ seq, bytes: body.slice(), at: now });
		queue.bytes += body.length;
		this.held += body.length;
		room.carried += body.length;
		room.wake();
		return json(200, { seq });
	}

	/** Drop the rooms nobody asked about for `IDLE`, the frames older than `FRAME_KEPT`, and what is counted of
	 * opening rooms longer than an hour ago. */
	private sweep(now: number) {
		this.swept = now;
		for (const [name, room] of this.rooms) {
			if (room.waiting.desk + room.waiting.phone === 0 && now - room.asked >= IDLE) {
				this.held -= room.queues.desk.bytes + room.queues.phone.bytes;
				this.rooms.delete(name);
				continue;
			}
			for (const side of ["desk", "phone"] as const) this.held -= room.queues[side].forget(0, now);
		}
		for (const [address, at] of this.opened) {
			while (at.length > 0 && now - at[0] >= HOUR) at.shift();
			if (at.length === 0) this.opened.delete(address);
		}
	}
}

/** A `GET`'s answer: for each frame its `u64` seq and `u32` length (big-endian) and its bytes; at most
 * `ANSWER_MOST`, but always the first frame. */
function answered(frames: Held[]): Answer {
	let size = 0;
	let count = 0;
	for (const frame of frames) {
		if (count > 0 && size + 12 + frame.bytes.length > ANSWER_MOST) break;
		size += 12 + frame.bytes.length;
		count++;
	}
	const body = new Uint8Array(size);
	const view = new DataView(body.buffer);
	let at = 0;
	for (const frame of frames.slice(0, count)) {
		view.setBigUint64(at, BigInt(frame.seq));
		view.setUint32(at + 8, frame.bytes.length);
		body.set(frame.bytes, at + 12);
		at += 12 + frame.bytes.length;
	}
	return { status: 200, contentType: "application/octet-stream", body };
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
