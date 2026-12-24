import napi from "../napi.cjs";
import { Request } from "./request.ts";
import type { SocketAddress, TransportOptions } from "./session.ts";

/** Options for {@link Server.bind}. */
export interface ServerOptions extends TransportOptions {
	/**
	 * Milliseconds a client may take to complete its handshake before it is dropped, or 0 for no limit.
	 * Defaults to 30000. Only time spent waiting in {@link Server.accept} counts, so a slow accept loop
	 * does not drop healthy clients. Must be a non-negative safe integer.
	 */
	handshakeTimeout?: number;
}

const { NapiServer } = napi;

/** A Node.js WebTransport listener for incoming HTTP/3 sessions. */
export class Server {
	#inner: InstanceType<typeof NapiServer>;

	private constructor(inner: InstanceType<typeof NapiServer>) {
		this.#inner = inner;
	}

	/** Bind a server to `addr`, serving the PEM-encoded certificate chain and private key. */
	static bind(addr: string, certPem: Buffer, keyPem: Buffer, options?: ServerOptions): Server {
		return new Server(NapiServer.bind(addr, certPem, keyPem, options));
	}

	/** The bound address, including the port chosen when binding port 0. Stays readable after `close()`. */
	get localAddress(): SocketAddress {
		return this.#inner.localAddress;
	}

	/** Wait for the next request, returning null when the listener closes. */
	async accept(): Promise<Request | null> {
		const inner = await this.#inner.accept();
		if (!inner) return null;
		return new Request(inner);
	}

	/** Stop accepting new sessions. */
	close(): void {
		this.#inner.close();
	}
}
