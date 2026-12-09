// The Worker over HTTP, inside workerd with its Durable Object: what the Rust listener's tests hold
// (`crates/net/src/relay.rs`), and what only Cloudflare has (the object evicted, `CF-Connecting-IP`).

import { env, exports } from "cloudflare:workers";
import { evictDurableObject } from "cloudflare:test";
import { afterEach, describe, expect, it, vi } from "vitest";
import worker from "../src/index";
import { CLOSE_GONE, CLOSE_REPLACED, OPENED_AN_HOUR, frames } from "../src/relay";

const ROOM = "c0f8f4254a33d9dc063213430bb29ff7";
const BASE = "https://relay.example";

function call(method: string, path: string, init: { token?: string | null; version?: string | null; body?: BodyInit; headers?: Record<string, string> } = {}) {
	const headers = new Headers(init.headers);
	if (init.token !== null) headers.set("Authorization", `Bearer ${init.token ?? "secret-token"}`);
	if (init.version !== null) headers.set("Wisp-Relay", init.version ?? "1");
	return exports.default.fetch(new Request(`${BASE}${path}`, { method, headers, body: init.body }));
}

const room = `/v1/rooms/${ROOM}`;

/** Wait until `done` holds, asking every 50 ms for up to 5 s. */
async function until(done: () => Promise<boolean>) {
	for (let n = 0; n < 100; n++) {
		if (await done()) return;
		await new Promise((resolve) => setTimeout(resolve, 50));
	}
	throw new Error("never came");
}

/** A socket opened on `path`: its frames, its text messages and how it closed, each as it comes. */
async function opened(path: string) {
	const answer = await call("GET", path, { headers: { Upgrade: "websocket" } });
	expect(answer.status).toBe(101);
	const ws = answer.webSocket!;
	ws.accept();
	const frames: [number, string][] = [];
	const texts: string[] = [];
	let code: number | null = null;
	// Binary messages come to a test as Blobs: read them in the order they came.
	let reading = Promise.resolve();
	ws.addEventListener("message", (event) => {
		if (typeof event.data === "string") return void texts.push(event.data);
		const data = event.data as Blob | ArrayBuffer;
		reading = reading.then(async () => {
			const bytes = new Uint8Array(data instanceof Blob ? await data.arrayBuffer() : data);
			const view = new DataView(bytes.buffer);
			const length = view.getUint32(8);
			expect(bytes.length).toBe(12 + length);
			frames.push([Number(view.getBigUint64(0)), new TextDecoder().decode(bytes.slice(12))]);
		});
	});
	const closed = new Promise<number>((resolve) => ws.addEventListener("close", (event) => resolve((code = event.code))));
	const take = async <T>(list: T[]): Promise<T> => {
		await until(async () => list.length > 0 || code !== null);
		if (list.length === 0) throw new Error(`closed ${code}`);
		return list.shift()!;
	};
	return { ws, closed, next: () => take(frames), text: () => take(texts) };
}

afterEach(async () => {
	await call("DELETE", room);
	vi.restoreAllMocks();
});

describe("the worker", () => {
	it("says what it is at the root, to anyone, without a room", async () => {
		const answer = await exports.default.fetch(`${BASE}/`);
		expect(answer.status).toBe(200);
		expect(answer.headers.get("Wisp-Relay")).toBe("1");
		expect(await answer.text()).toBe('{"relay":"wisp-study","version":1,"socket":true}');
		expect((await exports.default.fetch(new Request(`${BASE}/`, { method: "POST" }))).status).toBe(405);
		// With a key, it says so; a key of spaces is none, as `wisp relay` reads it.
		expect(await (await worker.fetch(new Request(`${BASE}/`), { ...env, RELAY_KEY: "k" })).text()).toBe('{"relay":"wisp-study","version":1,"socket":true,"key":true}');
		expect(await (await worker.fetch(new Request(`${BASE}/`), { ...env, RELAY_KEY: "  " })).text()).toBe('{"relay":"wisp-study","version":1,"socket":true}');
	});

	it("passes frames between two sides, a waiting GET woken at once", async () => {
		expect((await call("GET", `${room}/phone?after=0&wait=0`)).status).toBe(404);
		expect((await call("PUT", room)).status).toBe(200);
		const started = Date.now();
		const waiting = call("GET", `${room}/desk?after=0&wait=10`);
		await new Promise((resolve) => setTimeout(resolve, 300));
		expect(await (await call("GET", room)).json()).toEqual({ desk: 0, phone: null });
		const posted = await call("POST", `${room}/desk`, { body: new TextEncoder().encode("sealed"), headers: { "Content-Type": "application/octet-stream" } });
		const { seq } = (await posted.json()) as { seq: number };
		const answer = await waiting;
		expect(answer.status).toBe(200);
		expect(answer.headers.get("Content-Type")).toBe("application/octet-stream");
		const got = frames(new Uint8Array(await answer.arrayBuffer()))!;
		expect(got.map(([s, bytes]) => [s, new TextDecoder().decode(bytes)])).toEqual([[seq, "sealed"]]);
		expect(Date.now() - started).toBeLessThan(5000);
		// Acknowledged, nothing more; a 204 has no body.
		const none = await call("GET", `${room}/desk?after=${seq}&wait=0`);
		expect([none.status, (await none.arrayBuffer()).byteLength]).toEqual([204, 0]);
		expect((await call("DELETE", room)).status).toBe(204);
		expect((await call("GET", `${room}/phone?after=0&wait=0`)).status).toBe(404);
	});

	it("refuses another version, no token, another token, a frame too long", async () => {
		for (const version of [null, "2"]) {
			const refused = await call("PUT", room, { version });
			expect(refused.status).toBe(426);
			expect(refused.headers.get("Wisp-Relay")).toBe("1");
			expect(((await refused.json()) as { error: string }).error).toContain("升级");
		}
		expect((await call("PUT", room, { token: null })).status).toBe(401);
		expect((await call("PUT", room)).status).toBe(200);
		const stranger = await call("PUT", room, { token: "another" });
		expect(stranger.status).toBe(401);
		expect(((await stranger.json()) as { error: string }).error).toContain("令牌");
		expect((await call("POST", `${room}/desk`, { body: new Uint8Array(512 * 1024 + 1) })).status).toBe(413);
		expect((await call("POST", `${room}/desk`, { body: new Uint8Array(512 * 1024) })).status).toBe(200);
		expect((await call("GET", "/v1/rooms/ABC")).status).toBe(404);
	});

	it("counts rooms opened by CF-Connecting-IP, and says when to come back", async () => {
		const address = { "CF-Connecting-IP": "203.0.113.9" };
		const name = (n: number) => `${n.toString(16).padStart(30, "0")}ff`;
		for (let n = 0; n < OPENED_AN_HOUR; n++) expect((await call("PUT", `/v1/rooms/${name(n)}`, { headers: address })).status).toBe(200);
		const refused = await call("PUT", `/v1/rooms/${name(99)}`, { headers: address });
		expect(refused.status).toBe(429);
		const wait = Number(refused.headers.get("Retry-After"));
		expect(wait).toBeGreaterThan(3500);
		expect(((await refused.json()) as { retryAfter: number }).retryAfter).toBe(wait);
		expect((await call("PUT", `/v1/rooms/${name(99)}`, { headers: { "CF-Connecting-IP": "203.0.113.10" } })).status).toBe(200);
		for (let n = 0; n < OPENED_AN_HOUR; n++) await call("DELETE", `/v1/rooms/${name(n)}`);
		await call("DELETE", `/v1/rooms/${name(99)}`);
	});

	it("keeps every room and what waits in it when the object is evicted", async () => {
		expect((await call("PUT", room)).status).toBe(200);
		const { seq: old } = (await (await call("POST", `${room}/phone`, { body: "old" })).json()) as { seq: number };
		await evictDurableObject(env.ROOMS.get(env.ROOMS.idFromName("rooms")));
		// The object started again from its storage, as after hibernating, a deploy, or an update of the runtime.
		const got = frames(new Uint8Array(await (await call("GET", `${room}/phone?after=0&wait=0`)).arrayBuffer()))!;
		expect(got.map(([seq, bytes]) => [seq, new TextDecoder().decode(bytes)])).toEqual([[old, "old"]]);
		const { seq: next } = (await (await call("POST", `${room}/phone`, { body: "new" })).json()) as { seq: number };
		expect(next).toBe(old + 1);
	});

	it("opens a room only with the relay's key, when it has one", async () => {
		const keyed = { ...env, RELAY_KEY: " the-relay-key\n" };
		const put = (key?: string, token = "secret-token") => {
			const headers = new Headers({ Authorization: `Bearer ${token}`, "Wisp-Relay": "1" });
			if (key !== undefined) headers.set("Wisp-Relay-Key", key);
			return worker.fetch(new Request(`${BASE}${room}`, { method: "PUT", headers }), keyed);
		};
		for (const key of [undefined, "", "another", "the-relay-kez"]) {
			const refused = await put(key);
			expect(refused.status, String(key)).toBe(401);
			const said = (await refused.json()) as { code: string; error: string };
			expect(said.code).toBe("key");
			expect(said.error).toContain(key === undefined ? "要密钥" : "密钥不对");
		}
		// Nothing was opened.
		expect((await call("GET", room)).status).toBe(404);
		expect((await put("the-relay-key")).status).toBe(200);
		// The room is there: its token is what counts, as before; the key does not stand in for it.
		expect((await put()).status).toBe(200);
		const stranger = await put("the-relay-key", "another");
		expect(stranger.status).toBe(401);
		expect(((await stranger.json()) as { code?: string }).code).toBeUndefined();
		// Nothing else asks for the key.
		const post = new Request(`${BASE}${room}/desk`, { method: "POST", headers: { Authorization: "Bearer secret-token", "Wisp-Relay": "1" }, body: "x" });
		expect((await worker.fetch(post, keyed)).status).toBe(200);
	});

	it("pushes frames down a socket, which acknowledges them", async () => {
		expect((await call("PUT", room)).status).toBe(200);
		const { seq: early } = (await (await call("POST", `${room}/desk`, { body: "before" })).json()) as { seq: number };
		const socket = await opened(`${room}/desk/socket?after=0`);
		// What waited is pushed when it opens, then each frame as it is posted, one message each.
		expect(await socket.next()).toEqual([early, "before"]);
		const { seq } = (await (await call("POST", `${room}/desk`, { body: "after" })).json()) as { seq: number };
		expect(await socket.next()).toEqual([seq, "after"]);
		// The other side's frames do not come down it.
		await call("POST", `${room}/phone`, { body: "not-mine" });
		// Waiting on it is being there.
		expect(await (await call("GET", room)).json()).toEqual({ desk: 0, phone: null });
		// A text ping is answered by Cloudflare, without the object.
		socket.ws.send("ping");
		expect(await socket.text()).toBe("pong");
		// Acknowledged, forgotten: a long poll of the same side finds nothing.
		socket.ws.send(JSON.stringify({ after: seq }));
		await until(async () => (await call("GET", `${room}/desk?after=0&wait=0`)).status === 204);
		socket.ws.close(1000);
		await until(async () => (((await (await call("GET", room)).json()) as { desk: number | null }).desk ?? -1) >= 0);
	});

	it("reopened from a seq, a socket is sent what follows it; a second takes the first's place; a room gone closes it", async () => {
		expect((await call("PUT", room)).status).toBe(200);
		const seqs: number[] = [];
		for (const text of ["one", "two", "three"]) seqs.push(((await (await call("POST", `${room}/phone`, { body: text })).json()) as { seq: number }).seq);
		const first = await opened(`${room}/phone/socket?after=${seqs[0]}`);
		expect(await first.next()).toEqual([seqs[1], "two"]);
		expect(await first.next()).toEqual([seqs[2], "three"]);
		const second = await opened(`${room}/phone/socket?after=${seqs[1]}`);
		expect(await first.closed).toBe(CLOSE_REPLACED);
		expect(await second.next()).toEqual([seqs[2], "three"]);
		expect((await call("DELETE", room)).status).toBe(204);
		expect(await second.closed).toBe(CLOSE_GONE);
	});

	it("refuses a socket as it refuses a GET of frames", async () => {
		const upgrade = { Upgrade: "websocket" };
		expect((await call("GET", `${room}/desk/socket`, { headers: upgrade })).status).toBe(404);
		expect((await call("PUT", room)).status).toBe(200);
		expect((await call("GET", `${room}/desk/socket`, { headers: upgrade, token: "another" })).status).toBe(401);
		expect((await call("GET", `${room}/desk/socket`, { headers: upgrade, token: null })).status).toBe(401);
		expect((await call("GET", `${room}/desk/socket`, { headers: upgrade, version: "2" })).status).toBe(426);
		expect((await call("GET", `${room}/desk/socket`)).status).toBe(400);
		expect((await call("POST", `${room}/desk/socket`)).status).toBe(405);
	});

	it("logs a line a request with no token and no whole room", async () => {
		const lines: string[] = [];
		vi.spyOn(console, "log").mockImplementation((line: string) => void lines.push(line));
		await call("PUT", room);
		await call("POST", `${room}/desk`, { body: "frame-bytes" });
		const log = lines.join("\n");
		expect(log).toContain("PUT /v1/rooms/c0f8f4… 200");
		expect(log).toContain("POST /v1/rooms/c0f8f4…/desk 200");
		expect(log).not.toContain("secret-token");
		expect(log).not.toContain(ROOM);
		expect(log).not.toContain("frame-bytes");
	});
});
