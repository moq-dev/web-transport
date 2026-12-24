import { WebTransportError } from "./error.ts";
import Session from "./session.ts";

/** Install the Node.js polyfill if WebTransport is absent and return whether it was installed. */
export function install(): boolean {
	if ("WebTransport" in globalThis) return false;
	globalThis.WebTransport = Session;
	globalThis.WebTransportError ??= WebTransportError;
	return true;
}

export default Session;
export { WebTransportError } from "./error.ts";
export { Request, type RequestAcceptOptions } from "./request.ts";
export { Server, type ServerOptions } from "./server.ts";
export type {
	ConnectionStats,
	DatagramStats,
	ReliabilityMode,
	SessionOptions,
	SocketAddress,
	TransportOptions,
} from "./session.ts";
