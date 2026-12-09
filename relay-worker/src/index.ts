// The Worker: reads an HTTP request, refuses what can be refused from its head alone (path, version, token, length),
// answers `GET /` itself, and hands the rest to the one Durable Object that holds every room (`Rooms`). A side that
// waits may do so on a WebSocket, which the object holds through Cloudflare's WebSocket Hibernation API, so a
// pairing whose phone is not open costs next to nothing. Why one object, why storage, what is billed: README.md,
// "How it is built".

import { DurableObject } from "cloudflare:workers";
import { type Answer, CLOSE_GONE, CLOSE_REPLACED, FRAME_MOST, KEY_HEADER, type KeyGiven, Relay, type RelayRequest, RETRY_SECS, type Side, VERSION, VERSION_HEADER, admitHead, asked, encode, later, loggedPath, query, retryAfter, root, said, same } from "./relay";

export interface Env {
	ROOMS: DurableObjectNamespace<Rooms>;
	/** The relay's key ("A relay with a key"), set with `npx wrangler secret put RELAY_KEY`; none when unset. */
	RELAY_KEY?: string;
}

/** What a socket keeps across the object's hibernation: whose it is and the last frame pushed down it. */
interface Attachment {
	room: string;
	side: Side;
	sent: number;
}

/** Headers the Worker gives the object with a socket's upgrade; any a client sends of these names is dropped. */
const TOKEN_HASH = "X-Wisp-Token-Hash";
const ADDRESS = "X-Wisp-Address";
// The main module exports only the Worker and its object: workerd refuses to start on any other export.

/** Every room of this relay. One object for all of them: see README.md. */
export class Rooms extends DurableObject<Env> {
	relay: Relay;

	constructor(ctx: DurableObjectState, env: Env) {
		super(ctx, env);
		// Answered by Cloudflare without waking the object; a protocol ping is answered so too.
		ctx.setWebSocketAutoResponse(new WebSocketRequestResponsePair("ping", "pong"));
		this.relay = new Relay(ctx.storage.sql, Date.now, {
			push: (room, side) => {
				for (const socket of ctx.getWebSockets(`${room}:${side}`)) this.push(socket);
			},
			gone: (room) => {
				for (const socket of ctx.getWebSockets(room)) close(socket, CLOSE_GONE, "room gone");
			},
			count: (room, side) => (room === null ? ctx.getWebSockets().length : ctx.getWebSockets(side ? `${room}:${side}` : room).length),
		});
		console.log("rooms: the object started");
	}

	async handle(request: RelayRequest): Promise<Answer> {
		return this.relay.handle(request);
	}

	/** A socket's upgrade, from the Worker, its token checked there against nothing yet: here against the room's. */
	async fetch(request: Request): Promise<Response> {
		const url = new URL(request.url);
		const what = asked(url.pathname);
		if (what?.kind !== "socket") return answered(json404());
		const hash = request.headers.get(TOKEN_HASH) ?? "";
		const tokenHash = new Uint8Array((hash.match(/../g) ?? []).map((pair) => parseInt(pair, 16)));
		const head: RelayRequest = { method: "GET", path: url.pathname, query: url.search.slice(1), tokenHash, version: String(VERSION), address: request.headers.get(ADDRESS) ?? "", body: new Uint8Array() };
		const refused = this.relay.admit(head, 0) ?? this.relay.socketRefused(what.room);
		if (refused) return answered(refused);
		if (request.headers.get("Upgrade")?.toLowerCase() !== "websocket") return answered(said400());
		const after = query(url.search.slice(1)).after;
		// One socket a side of a room: a second takes the place of the first.
		for (const old of this.ctx.getWebSockets(`${what.room}:${what.side}`)) close(old, CLOSE_REPLACED, "replaced");
		const [client, server] = Object.values(new WebSocketPair());
		this.ctx.acceptWebSocket(server, [what.room, `${what.room}:${what.side}`]);
		server.serializeAttachment({ room: what.room, side: what.side, sent: after } satisfies Attachment);
		this.relay.socketOpened(what.room, what.side, after);
		this.push(server);
		return new Response(null, { status: 101, webSocket: client, headers: { [VERSION_HEADER]: String(VERSION) } });
	}

	/** The frames of a socket's side it was not sent yet, each a message of its own, in order. */
	push(socket: WebSocket) {
		const attached = socket.deserializeAttachment() as Attachment | null;
		if (!attached) return;
		const waiting = this.relay.waitingFrames(attached.room, attached.side, attached.sent);
		if (waiting.length === 0) return;
		try {
			for (const frame of waiting) socket.send(encode([frame]));
		} catch {
			return;
		}
		socket.serializeAttachment({ ...attached, sent: waiting[waiting.length - 1].seq } satisfies Attachment);
	}

	async webSocketMessage(socket: WebSocket, message: string | ArrayBuffer) {
		const attached = socket.deserializeAttachment() as Attachment | null;
		if (!attached || typeof message !== "string") return;
		let said: unknown;
		try {
			said = JSON.parse(message);
		} catch {
			return;
		}
		const after = (said as { after?: unknown })?.after;
		if (typeof after === "number" && Number.isSafeInteger(after) && after >= 0) {
			if (!this.relay.has(attached.room)) return close(socket, CLOSE_GONE, "room gone");
			this.relay.acknowledged(attached.room, attached.side, after);
		}
	}

	async webSocketClose(socket: WebSocket, code: number) {
		const attached = socket.deserializeAttachment() as Attachment | null;
		if (attached && this.relay.has(attached.room)) this.relay.left(attached.room, attached.side);
		close(socket, code === 1005 || code === 1006 ? 1000 : code, "");
	}

	async webSocketError(socket: WebSocket) {
		const attached = socket.deserializeAttachment() as Attachment | null;
		if (attached && this.relay.has(attached.room)) this.relay.left(attached.room, attached.side);
	}
}

function close(socket: WebSocket, code: number, reason: string) {
	try {
		socket.close(code, reason);
	} catch {
		// Already closed.
	}
}

const json404 = () => said(404, "中转服务器上没有这个地址。");
const said400 = () => said(400, "这个地址只接受 WebSocket 连接（Upgrade: websocket）。");

/** The name of the one object. */
const ROOMS = "rooms";

/** The bearer token of an `Authorization` header, as the Rust listener reads it; empty when there is none. */
function bearer(header: string | null): string {
	if (!header) return "";
	const space = header.indexOf(" ");
	if (space < 0 || header.slice(0, space).toLowerCase() !== "bearer") return "";
	return header.slice(space + 1).trim();
}

async function sha256(text: string): Promise<Uint8Array> {
	return new Uint8Array(await crypto.subtle.digest("SHA-256", new TextEncoder().encode(text)));
}

/** The relay's key against what a request gave, compared in constant time (as hashes of the same length). As
 * `wisp relay` reads its key, it is trimmed and an empty one is none. */
async function keyGiven(env: Env, given: string | null): Promise<KeyGiven> {
	const key = env.RELAY_KEY?.trim() ?? "";
	if (key === "") return null;
	if (given === null) return "missing";
	return same(await sha256(key), await sha256(given)) ? "right" : "wrong";
}

/** The body, read up to `most` bytes; `null` once it is longer. */
async function bounded(request: Request, most: number): Promise<Uint8Array | null> {
	if (!request.body) return new Uint8Array();
	const reader = request.body.getReader();
	const chunks: Uint8Array[] = [];
	let length = 0;
	for (;;) {
		const { done, value } = await reader.read();
		if (done) break;
		length += value.length;
		if (length > most) {
			await reader.cancel();
			return null;
		}
		chunks.push(value);
	}
	const body = new Uint8Array(length);
	let at = 0;
	for (const chunk of chunks) {
		body.set(chunk, at);
		at += chunk.length;
	}
	return body;
}

function answered(answer: Answer): Response {
	const headers = new Headers({ [VERSION_HEADER]: String(VERSION) });
	if (answer.body.length > 0) headers.set("Content-Type", answer.contentType);
	const wait = retryAfter(answer);
	if (wait !== null) headers.set("Retry-After", String(wait));
	return new Response(answer.status === 204 ? null : answer.body, { status: answer.status, headers });
}

function rooms(env: Env) {
	return env.ROOMS.get(env.ROOMS.idFromName(ROOMS));
}

/** The object could not answer: reset (a deploy, an update of Cloudflare's runtime) or overloaded. For the two
 * sides this is a relay that restarts, and they are told to come back shortly. */
const restarting = () => later(503, "中转服务器正在重启，请稍后再试。", RETRY_SECS);

async function answer(request: Request, env: Env): Promise<Response> {
	const url = new URL(request.url);
	const declared = request.headers.get("Content-Length");
	const length = declared && /^\d+$/.test(declared) ? Number(declared) : 0;
	const token = bearer(request.headers.get("Authorization"));
	const head = { method: request.method, path: url.pathname, version: request.headers.get(VERSION_HEADER), hasToken: token !== "" };
	const refused = admitHead(head, length);
	if (refused) return answered(refused);
	const what = asked(url.pathname)!;
	if (what.kind === "root") return answered(root(request.method, (env.RELAY_KEY?.trim() ?? "") !== ""));
	if (what.kind === "socket") {
		if (request.method !== "GET") return answered(said(405, `这个地址不收 ${request.method} 请求。`));
		const headers = new Headers(request.headers);
		headers.delete("Authorization");
		headers.set(TOKEN_HASH, [...(await sha256(token))].map((byte) => byte.toString(16).padStart(2, "0")).join(""));
		headers.set(ADDRESS, request.headers.get("CF-Connecting-IP") ?? "");
		try {
			return await rooms(env).fetch(new Request(request.url, { method: "GET", headers }));
		} catch {
			return answered(restarting());
		}
	}
	const most = request.method === "POST" ? FRAME_MOST : 0;
	const body = await bounded(request, most);
	if (body === null) return answered(admitHead(head, most + 1)!);
	const relayed: RelayRequest = {
		method: request.method,
		path: url.pathname,
		query: url.search.replace(/^\?/, ""),
		tokenHash: await sha256(token),
		version: head.version,
		address: request.headers.get("CF-Connecting-IP") ?? "",
		key: request.method === "PUT" ? await keyGiven(env, request.headers.get(KEY_HEADER)) : null,
		body,
	};
	try {
		return answered(await rooms(env).handle(relayed));
	} catch {
		return answered(restarting());
	}
}

export default {
	async fetch(request: Request, env: Env): Promise<Response> {
		const response = await answer(request, env);
		// A line a request: never a token, a key, a body, or more of a room than six digits.
		console.log(`${request.method} ${loggedPath(new URL(request.url).pathname)} ${response.status}`);
		return response;
	},
} satisfies ExportedHandler<Env>;
