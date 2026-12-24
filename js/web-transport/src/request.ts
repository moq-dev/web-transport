import type { NapiRequest } from "../napi.cjs";
import Session, { type SocketAddress } from "./session.ts";

/** Options for {@link Request.ok}. */
export interface RequestAcceptOptions {
	/** Subprotocol to select, which must be one of {@link Request.protocols}. Omitted selects none. */
	protocol?: string;
}

/** An incoming CONNECT request that can be accepted or rejected once. */
export class Request {
	#inner: NapiRequest;

	/** Wrap a pending native request.
	 * @internal */
	constructor(inner: NapiRequest) {
		this.#inner = inner;
	}

	/** The URL requested by the client. */
	get url(): Promise<string> {
		return this.#inner.url;
	}

	/** Subprotocols offered by the client, in its order of preference. */
	get protocols(): readonly string[] {
		return this.#inner.protocols;
	}

	/** The client's address when the request arrived. */
	get remoteAddress(): SocketAddress {
		return this.#inner.remoteAddress;
	}

	/**
	 * Reply with 200 OK and return the established session. Selecting a protocol the client did not offer
	 * rejects and leaves the request pending, so it can still be accepted or rejected.
	 */
	async ok(options?: RequestAcceptOptions): Promise<Session> {
		const session = await this.#inner.ok(options);
		return new Session(session);
	}

	/** Reject the request with the given HTTP status. */
	reject(status: number): Promise<void> {
		return this.#inner.reject(status);
	}
}
