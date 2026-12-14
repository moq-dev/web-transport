import type { NapiRequest } from "../napi.cjs";
import Session from "./session.ts";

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

	/** Reply with 200 OK and return the established session. */
	async ok(): Promise<Session> {
		const session = await this.#inner.ok();
		return new Session(session);
	}

	/** Reject the request with the given HTTP status. */
	reject(status: number): Promise<void> {
		return this.#inner.reject(status);
	}
}
