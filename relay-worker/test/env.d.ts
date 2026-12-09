declare namespace Cloudflare {
	interface Env {
		ROOMS: DurableObjectNamespace<import("../src/index").Rooms>;
		RELAY_KEY?: string;
	}
	interface GlobalProps {
		mainModule: typeof import("../src/index");
	}
}
