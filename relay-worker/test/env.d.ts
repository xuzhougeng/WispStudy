declare namespace Cloudflare {
	interface Env {
		ROOMS: DurableObjectNamespace<import("../src/index").Rooms>;
	}
	interface GlobalProps {
		mainModule: typeof import("../src/index");
	}
}
