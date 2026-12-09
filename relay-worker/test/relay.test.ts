// The engine, held to what `crates/core/src/relay.rs`'s tests hold the Rust relay to: one test here for each there.

import { describe, expect, it } from "vitest";
import { ANSWER_MOST, DAY_MOST, FRAME_KEPT, FRAME_MOST, HELD_MOST, IDLE, OPENED_AN_HOUR, QUEUE_MOST, RETRY_SECS, ROOMS_MOST, Relay, type RelayRequest, SEQ_BITS, SWEEP, WAITING_MOST, admitHead, frames, loggedPath, same } from "../src/relay";

const ROOM = "2352596c5409e811f36b67fe5b41b6c7";

async function hash(token: string): Promise<Uint8Array | null> {
	return token === "" ? null : new Uint8Array(await crypto.subtle.digest("SHA-256", new TextEncoder().encode(token)));
}

async function ask(method: string, path: string, query: string, token: string, body: Uint8Array | string = new Uint8Array()): Promise<RelayRequest> {
	return { method, path, query, tokenHash: await hash(token), version: "1", address: "10.0.0.1", body: typeof body === "string" ? new TextEncoder().encode(body) : body };
}

function read(answer: { body: Uint8Array }): any {
	try {
		return JSON.parse(new TextDecoder().decode(answer.body));
	} catch {
		return null;
	}
}

async function opened(relay: Relay, room: string, token: string) {
	expect((await relay.handle(await ask("PUT", `/v1/rooms/${room}`, "", token))).status).toBe(200);
}

async function post(relay: Relay, side: string, token: string, frame: Uint8Array | string) {
	return relay.handle(await ask("POST", `/v1/rooms/${ROOM}/${side}`, "", token, frame));
}

async function get(relay: Relay, side: string, after: number, wait: number) {
	return relay.handle(await ask("GET", `/v1/rooms/${ROOM}/${side}`, `after=${after}&wait=${wait}`, "t"));
}

const text = (bytes: Uint8Array) => new TextDecoder().decode(bytes);

describe("the relay", () => {
	it("frames wait for their side until acknowledged", async () => {
		const relay = new Relay();
		await opened(relay, ROOM, "t");
		const first = read(await post(relay, "desk", "t", "one")).seq;
		const second = read(await post(relay, "desk", "t", "two")).seq;
		expect(second).toBe(first + 1);
		// Above any number a run of the relay before this one gave.
		expect(first).toBeGreaterThan(2 ** SEQ_BITS);
		expect((await get(relay, "phone", 0, 0)).status).toBe(204);
		const got = frames((await get(relay, "desk", 0, 0)).body)!;
		expect(got.map(([seq, bytes]) => [seq, text(bytes)])).toEqual([[first, "one"], [second, "two"]]);
		// Asked again without acknowledging, the same again: an answer lost on its way is not lost.
		expect(frames((await get(relay, "desk", 0, 0)).body)!.length).toBe(2);
		// `after` forgets what it names and answers what follows.
		expect(frames((await get(relay, "desk", first, 0)).body)!.map(([seq, bytes]) => [seq, text(bytes)])).toEqual([[second, "two"]]);
		expect((await get(relay, "desk", second, 0)).status).toBe(204);
		expect(relay.held).toBe(0);
	});

	it("the token is the room's", async () => {
		const relay = new Relay();
		await opened(relay, ROOM, "t");
		await opened(relay, ROOM, "t");
		const room = `/v1/rooms/${ROOM}`;
		expect((await relay.handle(await ask("PUT", room, "", "u"))).status).toBe(401);
		expect((await post(relay, "desk", "u", "x")).status).toBe(401);
		expect((await relay.handle(await ask("DELETE", room, "", "u"))).status).toBe(401);
		expect((await relay.handle(await ask("GET", room, "", ""))).status).toBe(401);
		// Kept as its hash only.
		expect(relay.rooms.get(ROOM)!.token).toEqual(await hash("t"));
		expect(same((await hash("t"))!, (await hash("t"))!) && !same((await hash("t"))!, (await hash("u"))!)).toBe(true);
	});

	it("a room unknown is 404 but to PUT, and a restart numbers above what came before", async () => {
		const relay = new Relay();
		for (const [method, path] of [["POST", `/v1/rooms/${ROOM}/desk`], ["GET", `/v1/rooms/${ROOM}/phone`], ["GET", `/v1/rooms/${ROOM}`], ["DELETE", `/v1/rooms/${ROOM}`]]) {
			expect((await relay.handle(await ask(method, path, "", "t", method === "POST" ? "x" : ""))).status, `${method} ${path}`).toBe(404);
		}
		const start = Date.now();
		const before = new Relay(() => start);
		await opened(before, ROOM, "t");
		const old = read(await post(before, "phone", "t", "old")).seq;
		const after = new Relay(() => start + 1100);
		await opened(after, ROOM, "t");
		const fresh = read(await post(after, "phone", "t", "new")).seq;
		expect(fresh).toBeGreaterThan(old);
		expect(frames((await get(after, "phone", old, 0)).body)!.map(([seq, bytes]) => [seq, text(bytes)])).toEqual([[fresh, "new"]]);
		expect((await after.handle(await ask("DELETE", `/v1/rooms/${ROOM}`, "", "t"))).status).toBe(204);
		expect((await get(after, "phone", 0, 0)).status).toBe(404);
	});

	it("a request is refused from its head", async () => {
		const relay = new Relay();
		await opened(relay, ROOM, "t");
		const side = `/v1/rooms/${ROOM}/desk`;
		for (const version of [null, "2", "one"]) {
			const refused = admitHead({ method: "POST", path: side, version, hasToken: true }, 3)!;
			expect(refused.status).toBe(426);
			expect(text(refused.body)).toContain("升级");
		}
		// A frame too long is refused before a byte of it is read; nothing else has a body.
		expect(relay.admit(await ask("POST", side, "", "t"), FRAME_MOST + 1)!.status).toBe(413);
		expect(relay.admit(await ask("POST", side, "", "t"), FRAME_MOST)).toBeNull();
		expect(relay.admit(await ask("PUT", `/v1/rooms/${ROOM}`, "", "t"), 10)!.status).toBe(413);
		// Rooms are 32 lowercase hex digits, sides are two.
		for (const path of ["/v1/rooms/ABC", `/v1/rooms/${ROOM.toUpperCase()}`, `/v1/rooms/${ROOM}/car`, "/v2/rooms"]) {
			expect(relay.admit(await ask("GET", path, "", "t"), 0)!.status, path).toBe(404);
		}
		// The root says what it is, to anyone.
		const root = await relay.handle({ method: "GET", path: "/", query: "", tokenHash: null, version: null, address: "", body: new Uint8Array() });
		expect([root.status, read(root).relay]).toEqual([200, "wisp-study"]);
		expect((await post(relay, "desk", "t", "")).status).toBe(400);
	});

	it("a GET waits for a frame", async () => {
		const relay = new Relay();
		await opened(relay, ROOM, "t");
		let started = Date.now();
		const waiting = get(relay, "phone", 0, 10);
		await new Promise((resolve) => setTimeout(resolve, 200));
		// Seen while it waits.
		expect(read(await relay.handle(await ask("GET", `/v1/rooms/${ROOM}`, "", "t")))).toEqual({ desk: null, phone: 0 });
		await post(relay, "phone", "t", "hello");
		expect(text(frames((await waiting).body)![0][1])).toBe("hello");
		expect(Date.now() - started).toBeLessThan(5000);
		expect(relay.waiting).toBe(0);
		// With nothing coming: 204 once the wait is over.
		started = Date.now();
		expect((await get(relay, "desk", 0, 1)).status).toBe(204);
		expect(Date.now() - started).toBeGreaterThanOrEqual(900);
		// A wait asked longer than `WAIT_MOST` is `WAIT_MOST`; a room deleted ends a wait at once.
		const long = get(relay, "desk", 0, 3600);
		await new Promise((resolve) => setTimeout(resolve, 200));
		await relay.handle(await ask("DELETE", `/v1/rooms/${ROOM}`, "", "t"));
		expect((await long).status).toBe(404);
		expect(relay.waiting).toBe(0);
	});

	it("an answer holds a megabyte or one frame", async () => {
		const relay = new Relay();
		await opened(relay, ROOM, "t");
		for (let n = 0; n < 5; n++) await post(relay, "phone", "t", new Uint8Array(FRAME_MOST).fill(7));
		const got = frames((await get(relay, "phone", 0, 0)).body)!;
		expect(got.length).toBe(1);
		expect(got.reduce((sum, [, frame]) => sum + frame.length + 12, 0)).toBeLessThanOrEqual(ANSWER_MOST);
		const small = new Relay();
		await opened(small, ROOM, "t");
		for (let n = 0; n < 3; n++) await post(small, "phone", "t", new Uint8Array(100).fill(1));
		expect(frames((await get(small, "phone", 0, 0)).body)!.length).toBe(3);
	});

	it("a side holds at most its queue", async () => {
		const relay = new Relay();
		await opened(relay, ROOM, "t");
		const frame = new Uint8Array(FRAME_MOST).fill(1);
		for (let n = 0; n < QUEUE_MOST / FRAME_MOST; n++) expect((await post(relay, "phone", "t", frame)).status).toBe(200);
		const refused = await post(relay, "phone", "t", frame);
		expect(refused.status).toBe(429);
		expect(read(refused).retryAfter).toBe(RETRY_SECS);
		// The other side is not held up, and a fetch makes room.
		expect((await post(relay, "desk", "t", frame)).status).toBe(200);
		const got = frames((await get(relay, "phone", 0, 0)).body)!;
		await get(relay, "phone", got[0][0], 0);
		expect((await post(relay, "phone", "t", frame)).status).toBe(200);
	});

	it("a room carries at most its day", async () => {
		const relay = new Relay();
		await opened(relay, ROOM, "t");
		relay.rooms.get(ROOM)!.carried = DAY_MOST - 10;
		expect((await post(relay, "desk", "t", new Uint8Array(10).fill(1))).status).toBe(200);
		const refused = await post(relay, "desk", "t", new Uint8Array([1]));
		expect(refused.status).toBe(429);
		expect(read(refused).retryAfter).toBeGreaterThan(3600);
		// A day later it carries again.
		relay.skew += 24 * 3600 * 1000;
		expect((await post(relay, "desk", "t", new Uint8Array([1]))).status).toBe(200);
	});

	it("rooms are bounded in all and by address", async () => {
		const relay = new Relay();
		const room = (n: number) => n.toString(16).padStart(32, "0");
		for (let n = 0; n < OPENED_AN_HOUR; n++) await opened(relay, room(n), "t");
		expect((await relay.handle(await ask("PUT", `/v1/rooms/${room(99)}`, "", "t"))).status).toBe(429);
		// Another address may; this one again after an hour. Opening one that is there is no opening.
		const elsewhere = await ask("PUT", `/v1/rooms/${room(99)}`, "", "t");
		elsewhere.address = "10.0.0.2";
		expect((await relay.handle(elsewhere)).status).toBe(200);
		await opened(relay, room(0), "t");
		relay.skew += 3601 * 1000;
		await opened(relay, room(100), "t");
		// In all.
		const one = relay.rooms.get(room(0))!;
		for (let n = 0; n < ROOMS_MOST; n++) relay.rooms.set(room(1000 + n), one);
		const full = await ask("PUT", `/v1/rooms/${room(101)}`, "", "t");
		full.address = "10.0.0.3";
		expect((await relay.handle(full)).status).toBe(503);
	});

	it("what outlives its time is dropped", async () => {
		const relay = new Relay();
		await opened(relay, ROOM, "t");
		await post(relay, "phone", "t", "stale");
		relay.skew += FRAME_KEPT + SWEEP;
		expect((await get(relay, "phone", 0, 0)).status).toBe(204);
		expect(relay.held).toBe(0);
		relay.skew += IDLE + SWEEP;
		expect((await get(relay, "phone", 0, 0)).status).toBe(404);
	});

	it("waiting is bounded", async () => {
		const relay = new Relay();
		await opened(relay, ROOM, "t");
		relay.waiting = WAITING_MOST;
		const refused = await get(relay, "desk", 0, 5);
		expect(refused.status).toBe(503);
		expect(read(refused).retryAfter).toBe(RETRY_SECS);
		// One that need not wait is answered.
		await post(relay, "desk", "t", "x");
		expect((await get(relay, "desk", 0, 5)).status).toBe(200);
	});

	it("all that waits is bounded", async () => {
		const relay = new Relay();
		await opened(relay, ROOM, "t");
		relay.held = HELD_MOST;
		expect((await post(relay, "desk", "t", "x")).status).toBe(503);
	});

	it("the log does not name a room", () => {
		expect(loggedPath(`/v1/rooms/${ROOM}/desk`)).toBe("/v1/rooms/235259…/desk");
		expect(loggedPath(`/v1/rooms/${ROOM}`)).toBe("/v1/rooms/235259…");
		expect(loggedPath("/")).toBe("/");
	});

	it("a GET body is read back", () => {
		const body = new Uint8Array([0, 0, 0, 0, 0, 0, 0, 9, 0, 0, 0, 2, 97, 98]);
		expect(frames(body)!.map(([seq, bytes]) => [seq, text(bytes)])).toEqual([[9, "ab"]]);
		expect(frames(body.slice(0, body.length - 1))).toBeNull();
		expect(frames(new Uint8Array())).toEqual([]);
	});
});
