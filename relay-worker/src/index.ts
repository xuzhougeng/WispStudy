// The Worker: reads an HTTP request, refuses what can be refused from its head alone (path, version, token, length),
// answers `GET /` itself, and hands the rest to the one Durable Object that holds every room (`Rooms`). The object
// keeps them in memory only; its storage is never written. Why one object and not one a room, and why nothing is
// stored: README.md, "How it is built".

import { DurableObject } from "cloudflare:workers";
import { type Answer, FRAME_MOST, Relay, type RelayRequest, RETRY_SECS, VERSION, VERSION_HEADER, admitHead, later, loggedPath, retryAfter, root } from "./relay";

export interface Env {
	ROOMS: DurableObjectNamespace<Rooms>;
}

/** Every room of this relay, in memory. One object for all of them: see README.md. */
export class Rooms extends DurableObject<Env> {
	relay = new Relay();

	async handle(request: RelayRequest): Promise<Answer> {
		return this.relay.handle(request);
	}
}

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

function response(answer: Answer): Response {
	const headers = new Headers({ [VERSION_HEADER]: String(VERSION) });
	if (answer.body.length > 0) headers.set("Content-Type", answer.contentType);
	const wait = retryAfter(answer);
	if (wait !== null) headers.set("Retry-After", String(wait));
	return new Response(answer.status === 204 ? null : answer.body, { status: answer.status, headers });
}

async function answer(request: Request, env: Env): Promise<Answer> {
	const url = new URL(request.url);
	const declared = request.headers.get("Content-Length");
	const length = declared && /^\d+$/.test(declared) ? Number(declared) : 0;
	const token = bearer(request.headers.get("Authorization"));
	const head = { method: request.method, path: url.pathname, version: request.headers.get(VERSION_HEADER), hasToken: token !== "" };
	const refused = admitHead(head, length);
	if (refused) return refused;
	if (url.pathname === "/" || url.pathname === "") return root(request.method);
	const most = request.method === "POST" ? FRAME_MOST : 0;
	const body = await bounded(request, most);
	if (body === null) return admitHead(head, most + 1)!;
	const asked: RelayRequest = {
		method: request.method,
		path: url.pathname,
		query: url.search.replace(/^\?/, ""),
		tokenHash: await sha256(token),
		version: head.version,
		address: request.headers.get("CF-Connecting-IP") ?? "",
		body,
	};
	try {
		return await env.ROOMS.get(env.ROOMS.idFromName(ROOMS)).handle(asked);
	} catch {
		// The object was reset (a deploy, an update of Cloudflare's runtime) or is overloaded: for the two sides this
		// is a relay that restarts, and they are told to come back shortly.
		return later(503, "中转服务器正在重启，请稍后再试。", RETRY_SECS);
	}
}

export default {
	async fetch(request: Request, env: Env): Promise<Response> {
		const answered = await answer(request, env);
		// A line a request: never a token, a body, or more of a room than six digits.
		console.log(`${request.method} ${loggedPath(new URL(request.url).pathname)} ${answered.status}`);
		return response(answered);
	},
} satisfies ExportedHandler<Env>;
