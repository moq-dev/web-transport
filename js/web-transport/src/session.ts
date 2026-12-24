import type { NapiRecvStream, NapiSendClosed, NapiSendStream, NapiSession } from "../napi.cjs";
import napi from "../napi.cjs";
import { Datagrams } from "./datagrams.ts";
import { fromNapi, resetCode, sessionError } from "./error.ts";

const { NapiClient } = napi;

function wrapRecvStream(recv: NapiRecvStream): ReadableStream<Uint8Array> {
	let cancelled = false;
	return new ReadableStream({
		async pull(controller) {
			const chunk = await recv.read(65536);
			if (cancelled) return;
			if (chunk === null) controller.close();
			else if (chunk instanceof Uint8Array) controller.enqueue(new Uint8Array(chunk));
			else controller.error(fromNapi(chunk));
		},
		cancel(reason) {
			cancelled = true;
			return recv.stop(resetCode(reason));
		},
	});
}

// A STOP_SENDING or session failure errors the stream even while nothing is being written.
// Declared outside wrapSendStream and holding the controller weakly, so the pending watch does not
// keep an abandoned stream (and its native handle) alive, which would withhold its implicit FIN.
function watchClosed(closed: NapiSendClosed, controller: WritableStreamDefaultController) {
	const ref = new WeakRef(controller);
	void closed.wait().then((err) => {
		if (err) ref.deref()?.error(fromNapi(err));
	});
}

function wrapSendStream(send: NapiSendStream): WritableStream<Uint8Array> {
	return new WritableStream({
		start(controller) {
			watchClosed(send.closed(), controller);
		},
		async write(chunk) {
			const err = await send.write(Buffer.from(chunk));
			if (err) throw fromNapi(err);
		},
		async close() {
			await send.finish();
		},
		async abort(reason) {
			await send.reset(resetCode(reason));
		},
	});
}

/** The address of a UDP socket. */
export interface SocketAddress {
	/** IP address, without brackets for IPv6. */
	host: string;
	/** UDP port. */
	port: number;
}

/** QUIC idle timeout and keep-alive settings, in milliseconds, for a client or server. */
export interface TransportOptions {
	/**
	 * Milliseconds without network activity before the connection closes, or 0 to disable this endpoint's
	 * timeout. Defaults to 30000. A connection uses the smaller of both peers' timeouts, so the peer's own
	 * timeout still applies when this one is disabled. Must be a non-negative safe integer.
	 */
	idleTimeout?: number;
	/**
	 * Milliseconds without sending before a keep-alive packet is sent, which keeps an otherwise idle
	 * connection open when shorter than the idle timeout. Omitted or 0 sends none. Must be a non-negative
	 * safe integer.
	 */
	keepAliveInterval?: number;
}

/** Connection, certificate verification, and QUIC options for a Node.js session. */
export interface SessionOptions extends WebTransportOptions, TransportOptions {
	/** Skip all certificate verification. Only use for testing. */
	serverCertificateDisableVerify?: boolean;
	/** Subprotocols for WT-Available-Protocols negotiation, declared because TypeScript 5.9's DOM lib omits it. */
	protocols?: string[];
}

/** Whether a session can deliver data unreliably, declared locally because TypeScript 7.0's DOM lib omits it. */
export type ReliabilityMode = "pending" | "reliable-only" | "supports-unreliable";

/** W3C `WebTransportDatagramStats`, declared locally because TypeScript 7.0's DOM lib omits it. */
export interface DatagramStats {
	/** Incoming datagrams discarded when the receive queue was full. */
	droppedIncoming?: number;
	/** Incoming datagrams discarded after exceeding their maximum age. */
	expiredIncoming?: number;
	/** Outgoing datagrams that expired before transmission. */
	expiredOutgoing?: number;
	/** Sent datagrams declared lost. */
	lostOutgoing?: number;
}

/** W3C `WebTransportConnectionStats`, declared locally because TypeScript 7.0's DOM lib omits it. */
export interface ConnectionStats {
	/** Total bytes sent on the connection. */
	bytesSent?: number;
	/** Packets sent, including retransmissions. */
	packetsSent?: number;
	/** Bytes in packets declared lost. */
	bytesLost?: number;
	/** Packets declared lost. */
	packetsLost?: number;
	/** Total bytes received on the connection. */
	bytesReceived?: number;
	/** Packets received on the connection. */
	packetsReceived?: number;
	/** Milliseconds. */
	smoothedRtt?: number;
	/** Milliseconds. */
	rttVariation?: number;
	/** Milliseconds. */
	minRtt?: number;
	/** Datagram counters available for this connection. */
	datagrams: DatagramStats;
	/** Bits per second. */
	estimatedSendRate?: number | null;
	/** Whether the sender is using all available capacity. */
	atSendCapacity?: boolean;
}

/** A WebTransport session over HTTP/3 backed by the native Node.js binding. */
export default class Session implements WebTransport {
	/** Resolves when the session is ready to use or rejects if setup fails. */
	readonly ready: Promise<void>;
	/** Resolves with application close details or rejects on transport failure. */
	readonly closed: Promise<WebTransportCloseInfo>;
	/** Readable and writable queues for unreliable messages. */
	readonly datagrams: WebTransportDatagramDuplexStream;

	#session: NapiSession | undefined;
	#reliability: ReliabilityMode = "pending";
	#failed = false;
	#pendingClose: { closeCode: number; reason: string } | undefined;
	// Settles the lifecycle promises when close() cancels a connect still in progress.
	#cancelConnect: ((info: WebTransportCloseInfo) => void) | undefined;
	#incomingBidirectionalStreams: ReadableStream<WebTransportBidirectionalStream> | undefined;
	#incomingUnidirectionalStreams: ReadableStream<ReadableStream<Uint8Array>> | undefined;

	/** Connect to a WebTransport server at the given URL. */
	constructor(url: string | URL, options?: SessionOptions);
	/** Wrap a session accepted by the native server. */
	constructor(session: NapiSession);
	constructor(urlOrSession: string | URL | NapiSession, options?: SessionOptions) {
		const ready = Promise.withResolvers<void>();
		const closed = Promise.withResolvers<WebTransportCloseInfo>();
		this.ready = ready.promise;
		this.closed = closed.promise;
		// The spec marks lifecycle promises handled; callers can still await their rejections.
		void this.ready.catch(() => {});
		void this.closed.catch(() => {});

		const watchSession = (session: NapiSession) => {
			void session.closed().then(closed.resolve, (err: unknown) => {
				this.#failed = true;
				closed.reject(sessionError(err));
			});
		};
		const open = (session: NapiSession) => {
			this.#session = session;
			this.#reliability = session.maxDatagramSize() > 0 ? "supports-unreliable" : "reliable-only";
		};

		// Check if we got an existing NapiSession (server-side path)
		if (typeof urlOrSession === "object" && !(urlOrSession instanceof URL)) {
			open(urlOrSession);
			this.datagrams = new Datagrams(urlOrSession);

			ready.resolve();

			watchSession(urlOrSession);
		} else {
			// Client-side: create NapiClient and connect
			const url = typeof urlOrSession === "string" ? urlOrSession : urlOrSession.toString();

			const connected = Promise.withResolvers<NapiSession>();
			this.datagrams = new Datagrams(connected.promise);

			const hashes = options?.serverCertificateHashes;
			const client = NapiClient.withOptions({
				serverCertificateDisableVerify: options?.serverCertificateDisableVerify,
				serverCertificateHashes:
					hashes && hashes.length > 0
						? hashes
								.filter((h): h is WebTransportHash & { value: BufferSource } => h.value != null)
								.map((h) => Buffer.from(h.value as ArrayBuffer))
						: undefined,
				idleTimeout: options?.idleTimeout,
				keepAliveInterval: options?.keepAliveInterval,
			});

			this.#cancelConnect = (info) => {
				// The spec fails a session closed while connecting.
				this.#failed = true;
				const error = new Error("session closed before connect");
				connected.reject(error);
				ready.reject(error);
				closed.resolve(info);
			};

			const connectOptions = options?.protocols ? { protocols: options.protocols } : null;

			client
				.connect(url, connectOptions)
				.then((session) => {
					// close() already settled the lifecycle while connecting; close the native session too.
					if (this.#pendingClose) {
						session.close(this.#pendingClose.closeCode, this.#pendingClose.reason);
						return;
					}

					open(session);
					connected.resolve(session);
					ready.resolve();

					watchSession(session);
				})
				.catch((err) => {
					const error = sessionError(err);
					this.#failed = true;
					connected.reject(error);
					ready.reject(error);
					closed.reject(error);
				});
		}
	}

	/** Negotiated application protocol, or an empty string if none was selected. */
	get protocol(): string {
		return this.#session?.protocol ?? "";
	}

	/** The peer's current address, which changes if the connection migrates. Undefined until a client is ready. */
	get remoteAddress(): SocketAddress | undefined {
		return this.#session?.remoteAddress;
	}

	/** Bidirectional streams opened by the peer. */
	get incomingBidirectionalStreams(): ReadableStream<WebTransportBidirectionalStream> {
		if (!this.#incomingBidirectionalStreams) {
			this.#incomingBidirectionalStreams = new ReadableStream({
				pull: async (controller) => {
					await this.ready;
					const session = this.#session;
					if (!session) {
						controller.close();
						return;
					}
					try {
						const bi = await session.acceptBi();
						const stream: WebTransportBidirectionalStream = {
							readable: wrapRecvStream(bi.takeRecv()),
							writable: wrapSendStream(bi.takeSend()),
						};
						controller.enqueue(stream);
					} catch {
						controller.close();
					}
				},
			});
		}
		return this.#incomingBidirectionalStreams;
	}

	/** Receive-only streams opened by the peer. */
	get incomingUnidirectionalStreams(): ReadableStream<ReadableStream<Uint8Array>> {
		if (!this.#incomingUnidirectionalStreams) {
			this.#incomingUnidirectionalStreams = new ReadableStream({
				pull: async (controller) => {
					await this.ready;
					const session = this.#session;
					if (!session) {
						controller.close();
						return;
					}
					try {
						const recv = await session.acceptUni();
						controller.enqueue(wrapRecvStream(recv));
					} catch {
						controller.close();
					}
				},
			});
		}
		return this.#incomingUnidirectionalStreams;
	}

	/** Open a stream with independent readable and writable halves. */
	async createBidirectionalStream(): Promise<WebTransportBidirectionalStream> {
		await this.ready;
		if (!this.#session) throw new Error("session not connected");
		// Opening only fails when the session does.
		const bi = await this.#session.openBi().catch((err: unknown) => {
			throw sessionError(err);
		});
		return {
			readable: wrapRecvStream(bi.takeRecv()),
			writable: wrapSendStream(bi.takeSend()),
		};
	}

	/** Open a send-only stream to the peer. */
	async createUnidirectionalStream(): Promise<WritableStream<Uint8Array>> {
		await this.ready;
		if (!this.#session) throw new Error("session not connected");
		const send = await this.#session.openUni().catch((err: unknown) => {
			throw sessionError(err);
		});
		return wrapSendStream(send);
	}

	/** Close the session with an optional application code and reason. */
	close(info?: { closeCode?: number; reason?: string }): void {
		const closeCode = info?.closeCode ?? 0;
		const reason = info?.reason ?? "";
		if (this.#session) {
			this.#session.close(closeCode, reason);
		} else if (!this.#pendingClose) {
			// Connect hasn't completed yet: settle now, and close the native session once it arrives.
			this.#pendingClose = { closeCode, reason };
			this.#cancelConnect?.(this.#pendingClose);
		}
	}

	/** Reports the default congestion control mode. */
	get congestionControl(): WebTransportCongestionControl {
		return "default";
	}

	/** `"pending"` until ready, then whether the peer accepts datagrams. */
	get reliability(): ReliabilityMode {
		return this.#reliability;
	}

	/** Waits while connecting, then reports the QUIC counters, which stay readable after a graceful close. */
	async getStats(): Promise<ConnectionStats> {
		await this.ready.catch(() => {});
		if (this.#failed) throw new DOMException("session failed", "InvalidStateError");
		return { ...this.#session?.stats(), datagrams: {} };
	}
}
