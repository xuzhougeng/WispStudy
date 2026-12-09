// The Worker over HTTP, inside workerd with its Durable Object: what the Rust listener's tests hold
// (`crates/net/src/relay.rs`), and what only Cloudflare has (the object evicted, `CF-Connecting-IP`).

import { env, exports } from "cloudflare:workers";
import { evictDurableObject } from "cloudflare:test";
import { afterEach, describe, expect, it, vi } from "vitest";
import { OPENED_AN_HOUR, frames } from "../src/relay";

const ROOM = "c0f8f4254a33d9dc063213430bb29ff7";
const BASE = "https://relay.example";

function call(method: string, path: string, init: { token?: string | null; version?: string | null; body?: BodyInit; headers?: Record<string, string> } = {}) {
	const headers = new Headers(init.headers);
	if (init.token !== null) headers.set("Authorization", `Bearer ${init.token ?? "secret-token"}`);
	if (init.version !== null) headers.set("Wisp-Relay", init.version ?? "1");
	return exports.default.fetch(new Request(`${BASE}${path}`, { method, headers, body: init.body }));
}

const room = `/v1/rooms/${ROOM}`;

afterEach(async () => {
	await call("DELETE", room);
	vi.restoreAllMocks();
});

describe("the worker", () => {
	it("says what it is at the root, to anyone, without a room", async () => {
		const answer = await exports.default.fetch(`${BASE}/`);
		expect(answer.status).toBe(200);
		expect(answer.headers.get("Wisp-Relay")).toBe("1");
		expect(await answer.text()).toBe('{"relay":"wisp-study","version":1}');
		expect((await exports.default.fetch(new Request(`${BASE}/`, { method: "POST" }))).status).toBe(405);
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

	it("loses every room when the object is evicted, which the sides take as a restart", async () => {
		expect((await call("PUT", room)).status).toBe(200);
		const { seq: old } = (await (await call("POST", `${room}/phone`, { body: "old" })).json()) as { seq: number };
		const stub = env.ROOMS.get(env.ROOMS.idFromName("rooms"));
		await new Promise((resolve) => setTimeout(resolve, 1100));
		await evictDurableObject(stub);
		// Gone, and opened again; its numbers above any of before, so an `after` kept acknowledges none of the new.
		expect((await call("POST", `${room}/phone`, { body: "x" })).status).toBe(404);
		expect((await call("PUT", room)).status).toBe(200);
		const { seq: fresh } = (await (await call("POST", `${room}/phone`, { body: "new" })).json()) as { seq: number };
		expect(fresh).toBeGreaterThan(old);
		const got = frames(new Uint8Array(await (await call("GET", `${room}/phone?after=${old}&wait=0`)).arrayBuffer()))!;
		expect(got.map(([, bytes]) => new TextDecoder().decode(bytes))).toEqual(["new"]);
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
