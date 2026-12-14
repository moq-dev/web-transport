import { afterEach, beforeEach, describe, expect, jest, spyOn, test } from "bun:test";
import type { WebSocketLike, WebSocketStreamLike } from "@moq/web-socket-stream";
import { SessionError, StreamError } from "./error.ts";
import * as Frame from "./frame.ts";
import { DEFAULT_MAX_RECORD_SIZE, type TransportParams } from "./frame.ts";
import Session, { type Config } from "./session.ts";
import * as Stream from "./stream.ts";
import { VarInt } from "./varint.ts";

// A scripted peer standing in for the `WebSocketStream` transport. The test
// plays the remote end: it injects frames into the Session's readable and
// captures frames the Session writes. Installed as `globalThis.WebSocketStream`
// so `openWebSocketStream` (which Session uses) picks it up instead of the real
// ponyfill (it's a distinct class, so the `Native !== WebSocketStream` guard
// holds).
class FakePeer {
	static last: FakePeer | undefined;

	readonly url: string;
	readonly version: Frame.WireFormat;
	#frameWaiters = new Set<() => void>();
	readonly opened: Promise<{
		readable: ReadableStream<Uint8Array | ArrayBuffer | string>;
		writable: WritableStream<Uint8Array>;
		protocol: string;
		extensions: string;
	}>;
	readonly closed: Promise<{ closeCode?: number; reason?: string }>;
	#closedResolve: (info: { closeCode?: number; reason?: string }) => void;
	#closedReject: (err: Error) => void;
	#recv!: ReadableStreamDefaultController<Uint8Array | ArrayBuffer | string>;
	#writeBlocked: Promise<void> | undefined;
	#unblockWrites: (() => void) | undefined;

	/** Raw chunks the Session has written. */
	sent: Uint8Array[] = [];
	closeInfo: { closeCode?: number; reason?: string } | undefined;

	/** `options` mirrors the native `WebSocketStream` constructor, which
	 *  `openWebSocketStream` calls with `{protocols, signal}` — hence `protocol`
	 *  (the *negotiated* value, which only `Session.accept` tests set) rather than
	 *  a positional argument that call would fill in. */
	constructor(url: string, options?: { protocol?: string }) {
		const protocol = options?.protocol ?? "qmux-01";
		this.url = url;
		this.version =
			protocol === "webtransport"
				? "webtransport"
				: protocol.startsWith("qmux-00")
					? "qmux-00"
					: protocol.startsWith("qmux-02")
						? "qmux-02"
						: "qmux-01";
		FakePeer.last = this;
		const readable = new ReadableStream<Uint8Array | ArrayBuffer | string>({
			start: (c) => {
				this.#recv = c;
			},
		});
		const writable = new WritableStream<Uint8Array>({
			write: async (chunk) => {
				await this.#writeBlocked;
				this.sent.push(chunk);
				for (const notify of this.#frameWaiters) notify();
			},
		});
		this.opened = Promise.resolve({ readable, writable, protocol, extensions: "" });
		const closed = Promise.withResolvers<{ closeCode?: number; reason?: string }>();
		this.closed = closed.promise;
		this.#closedResolve = closed.resolve;
		this.#closedReject = closed.reject;
		// A real WebSocketStream's `closed` can reject; nothing may await it here
		// until the test does, so keep that from surfacing as an unhandled rejection.
		this.closed.catch(() => {});
	}

	close(info: { closeCode?: number; reason?: string } = {}) {
		this.closeInfo = info;
		this.#closedResolve(info);
	}
	/** The socket errored out, rather than closing — `WebSocketStream.closed` rejects. */
	error(err = new Error("socket error")) {
		this.#closedReject(err);
	}
	setHighWaterMark() {}
	blockWrites() {
		const blocked = Promise.withResolvers<void>();
		this.#writeBlocked = blocked.promise;
		this.#unblockWrites = blocked.resolve;
	}
	unblockWrites() {
		this.#unblockWrites?.();
		this.#writeBlocked = undefined;
		this.#unblockWrites = undefined;
	}

	// --- test controls ---
	/** Inject a frame as if sent by the peer. */
	send(frame: Frame.Any) {
		this.#recv.enqueue(Frame.encode(frame, this.version));
	}
	/** Inject a raw text frame (invalid for QMux). */
	sendText(text: string) {
		this.#recv.enqueue(text);
	}
	/** Inject a raw binary record — bytes the encoder wouldn't normally emit
	 * (e.g. the no-length 0x30 datagram form). */
	sendRaw(bytes: Uint8Array) {
		this.#recv.enqueue(bytes);
	}
	/** Inject a binary record with the shape Chromium's native WebSocketStream
	 * uses for incoming binary messages. */
	sendArrayBuffer(frame: Frame.Any) {
		this.#recv.enqueue(Uint8Array.from(Frame.encode(frame, "qmux-01")).buffer);
	}
	/** All frames the Session has written so far, decoded. */
	received(): Frame.Any[] {
		return this.sent.flatMap((b) => {
			if (Frame.usesRecords(this.version)) return Frame.decodeRecord(b);
			const frame = Frame.decode(b, this.version);
			return frame ? [frame] : [];
		});
	}
	/** Wait for observable peer output without timers or fixed microtask drains. */
	waitForFrame(predicate: (frame: Frame.Any) => boolean): Promise<Frame.Any> {
		return new Promise((resolve) => {
			const check = () => {
				const frame = this.received().find(predicate);
				if (!frame) return;
				this.#frameWaiters.delete(check);
				resolve(frame);
			};
			this.#frameWaiters.add(check);
			check();
		});
	}

	has(type: Frame.Any["type"]): boolean {
		return this.received().some((f) => f.type === type);
	}
	count(type: Frame.Any["type"]): number {
		return this.received().filter((f) => f.type === type).length;
	}
}

/** A plain `WebSocket` as a server host hands it over: already open, with the
 *  subprotocol picked during the upgrade. `Session.accept` has to wrap this
 *  itself — there's no `WebSocketStream` in sight. */
class FakeServerSocket implements WebSocketLike {
	binaryType = "blob";
	bufferedAmount = 0;
	readyState = 1; // OPEN
	extensions = "";
	sent: Array<string | ArrayBufferLike | ArrayBufferView> = [];

	onopen: ((ev: unknown) => void) | null = null;
	onmessage: ((ev: { data: unknown }) => void) | null = null;
	onerror: ((ev: unknown) => void) | null = null;
	onclose: ((ev: { code?: number; reason?: string }) => void) | null = null;

	constructor(
		readonly url: string,
		readonly protocol: string,
	) {}

	send(data: string | ArrayBufferLike | ArrayBufferView): void {
		this.sent.push(data);
	}
	close(): void {
		this.readyState = 3; // CLOSED
	}
}

/** Poll an observable condition, yielding a bounded number of macrotask turns
 *  (not wall-clock time, so a loaded machine can't fail it). */
async function waitFor(check: () => boolean, turns = 1000): Promise<void> {
	for (let i = 0; !check(); i++) {
		if (i >= turns) throw new Error("timed out waiting for condition");
		await new Promise((resolve) => setTimeout(resolve, 0));
	}
}

/** Yield a few macrotask turns so queued reads and any pending promise rejections
 * settle (an unhandled rejection surfaces at the end of the current turn). */
async function settle(turns = 5): Promise<void> {
	for (let i = 0; i < turns; i++) {
		await new Promise((resolve) => setTimeout(resolve, 0));
	}
}

/** Drain queued microtasks so a just-issued claim() reaches its parked state.
 *  Parking is pure-microtask work (no I/O), so a bounded drain is deterministic. */
async function flushMicrotasks(turns = 10): Promise<void> {
	for (let i = 0; i < turns; i++) await Promise.resolve();
}

/** Report whether `p` has settled, without awaiting it. */
function settledFlag(p: Promise<unknown>): () => boolean {
	let settled = false;
	const mark = () => {
		settled = true;
	};
	p.then(mark, mark);
	return () => settled;
}

/** Advance fake timers 1ms at a time, draining microtasks at each step so async
 *  sends and receives land at the fake time they were issued. */
async function advance(ms: number): Promise<void> {
	for (let i = 0; i < ms; i++) {
		await flushMicrotasks();
		jest.advanceTimersByTime(1);
	}
	await flushMicrotasks();
}

/** Settle a promise to its value or its rejection error, without leaking an
 *  unhandled rejection while the test arranges the teardown that resolves it. */
function settleTo<T>(p: Promise<T>): Promise<T | Error> {
	return p.then(
		(v) => v,
		(e) => e,
	);
}

/** The session-close frame the Session put on the wire, if any. A locally-detected
 *  violation still owes the peer an explanation, even though it settles `closed`
 *  as a failure on our side. The frame *type* distinguishes the graceful
 *  APPLICATION_CLOSE a `close()` sends from the CONNECTION_CLOSE a violation sends. */
function sentClose(peer: FakePeer): Frame.ApplicationClose | Frame.ConnectionClose | undefined {
	return peer.received().find((f) => f.type === "application_close" || f.type === "connection_close") as
		| Frame.ApplicationClose
		| Frame.ConnectionClose
		| undefined;
}

function sentCloseCode(peer: FakePeer): number | undefined {
	const frame = sentClose(peer);
	return frame ? Number(frame.code.value) : undefined;
}

/** Assert `closed` rejected the way the WebTransport contract requires of an
 *  abnormal end, and hand the error back for further checks. A fulfilled `closed`
 *  is the bug this guards: it makes a dropped session look like a clean shutdown. */
async function expectSessionFailure(session: Session): Promise<SessionError> {
	const settled = await settleTo(session.closed);
	expect(settled).toBeInstanceOf(SessionError);
	const err = settled as SessionError;
	// Shaped like the native WebTransportError so consumers can branch on it.
	expect(err.name).toBe("WebTransportError");
	expect(err.source).toBe("session");
	expect(err.streamErrorCode).toBeNull();
	return err;
}

function peerParams(overrides: Partial<TransportParams> = {}): TransportParams {
	return {
		maxIdleTimeout: 0n,
		initialMaxData: 1_000_000n,
		initialMaxStreamDataBidiLocal: 100_000n,
		initialMaxStreamDataBidiRemote: 100_000n,
		initialMaxStreamDataUni: 100_000n,
		initialMaxStreamsBidi: 100n,
		initialMaxStreamsUni: 100n,
		maxDatagramFrameSize: DEFAULT_MAX_RECORD_SIZE,
		maxRecordSize: DEFAULT_MAX_RECORD_SIZE,
		resetStreamAt: false,
		...overrides,
	};
}

function connect(config?: Config, version: Frame.WireFormat = "qmux-01"): { session: Session; peer: FakePeer } {
	(globalThis as { WebSocketStream?: unknown }).WebSocketStream = class extends FakePeer {
		constructor(url: string) {
			super(url, { protocol: version });
		}
	};
	// Idle timer off so a stray interval can't interfere with the test.
	// Bare version ALPNs are offered by default (requireProtocol defaults to false).
	const session = new Session("https://example/test", {
		config: { maxIdleTimeout: 0n, ...config },
	});
	const peer = FakePeer.last as FakePeer;
	return { session, peer };
}

const ORIGINAL_WSS = (globalThis as { WebSocketStream?: unknown }).WebSocketStream;

describe("Session integration (scripted peer)", () => {
	afterEach(() => {
		if (ORIGINAL_WSS === undefined) {
			delete (globalThis as { WebSocketStream?: unknown }).WebSocketStream;
		} else {
			(globalThis as { WebSocketStream?: unknown }).WebSocketStream = ORIGINAL_WSS;
		}
	});

	test("handshake: sends TRANSPORT_PARAMETERS and resolves ready", async () => {
		const { session, peer } = connect();
		await session.ready;
		await waitFor(() => peer.has("transport_parameters"));
		session.close();
	});

	test("a uni stream write produces a STREAM frame on the wire", async () => {
		const { session, peer } = connect();
		await session.ready;
		peer.send({ type: "transport_parameters", params: peerParams() });

		// createUnidirectionalStream blocks until the peer's stream-count credit arrives.
		const writable = await session.createUnidirectionalStream();
		await writable.getWriter().write(new Uint8Array([1, 2, 3]));

		await waitFor(() => peer.has("stream"));
		const stream = peer.received().find((f) => f.type === "stream") as Frame.Data;
		expect(stream.data).toEqual(new Uint8Array([1, 2, 3]));
		session.close();
	});

	test("aborting after a write sends the transmitted byte count as final_size", async () => {
		const { session, peer } = connect();
		await session.ready;
		peer.send({ type: "transport_parameters", params: peerParams() });

		const writable = await session.createUnidirectionalStream();
		const writer = writable.getWriter();
		await writer.write(new Uint8Array([1, 2, 3]));
		await writer.abort(new Error("cancel"));

		await waitFor(() => peer.has("reset_stream"));
		const reset = peer.received().find((f) => f.type === "reset_stream") as Frame.ResetStream;
		expect(reset.finalSize).toBe(3n);
		session.close();
	});

	test("aborting with a WebTransportError sends its streamErrorCode", async () => {
		const { session, peer } = connect();
		await session.ready;
		peer.send({ type: "transport_parameters", params: peerParams() });

		const writable = await session.createUnidirectionalStream();
		await writable.abort(new StreamError(26, "RESET_STREAM"));

		await waitFor(() => peer.has("reset_stream"));
		const reset = peer.received().find((f) => f.type === "reset_stream") as Frame.ResetStream;
		expect(reset.code.value).toBe(26n);
		session.close();
	});

	test("aborting with a plain error sends code 0", async () => {
		const { session, peer } = connect();
		await session.ready;
		peer.send({ type: "transport_parameters", params: peerParams() });

		const writable = await session.createUnidirectionalStream();
		await writable.abort(new Error("cancel"));

		await waitFor(() => peer.has("reset_stream"));
		const reset = peer.received().find((f) => f.type === "reset_stream") as Frame.ResetStream;
		expect(reset.code.value).toBe(0n);
		session.close();
	});

	test("application aborts do not log warnings", async () => {
		const warn = spyOn(console, "warn").mockImplementation(() => {});
		const { session, peer } = connect();

		try {
			await session.ready;
			peer.send({ type: "transport_parameters", params: peerParams() });

			const uni = await session.createUnidirectionalStream();
			await uni.abort(new Error("application closed uni stream"));

			const bidi = await session.createBidirectionalStream();
			await bidi.writable.abort(new Error("application closed local bidi stream"));

			peer.send({
				type: "stream",
				id: Stream.Id.create(0n, Stream.Dir.Bi, true),
				data: new Uint8Array([1]),
				fin: false,
			});
			const incoming = await session.incomingBidirectionalStreams.getReader().read();
			if (!incoming.value) throw new Error("expected an incoming bidirectional stream");
			await incoming.value.writable.abort(new Error("application closed incoming bidi stream"));

			await waitFor(() => peer.count("reset_stream") === 3);
			expect(warn).not.toHaveBeenCalled();
		} finally {
			session.close();
			warn.mockRestore();
		}
	});

	test("cancelling with a WebTransportError sends its streamErrorCode as STOP_SENDING", async () => {
		const { session, peer } = connect();
		await session.ready;
		peer.send({ type: "transport_parameters", params: peerParams() });

		const id = Stream.Id.create(0n, Stream.Dir.Uni, true);
		peer.send({ type: "stream", id, data: new Uint8Array([1, 2, 3]), fin: false });

		const reader = session.incomingUnidirectionalStreams.getReader();
		const incoming = await reader.read();
		if (!incoming.value) throw new Error("expected an incoming stream");
		await incoming.value.cancel(new StreamError(2, "STOP_SENDING"));

		await waitFor(() => peer.has("stop_sending"));
		const stop = peer.received().find((f) => f.type === "stop_sending") as Frame.StopSending;
		expect(stop.code.value).toBe(2n);
		session.close();
	});

	test("a received RESET_STREAM errors the readable with the peer's code", async () => {
		const { session, peer } = connect();
		await session.ready;
		peer.send({ type: "transport_parameters", params: peerParams() });

		const id = Stream.Id.create(0n, Stream.Dir.Uni, true);
		peer.send({ type: "stream", id, data: new Uint8Array([1, 2, 3]), fin: false });

		const reader = session.incomingUnidirectionalStreams.getReader();
		const incoming = await reader.read();
		if (!incoming.value) throw new Error("expected an incoming stream");

		// Drain what arrived before the reset, so the next read is the one that observes it.
		const stream = incoming.value.getReader();
		expect((await stream.read()).value).toEqual(new Uint8Array([1, 2, 3]));

		peer.send({ type: "reset_stream", id, code: VarInt.from(31), finalSize: 3n });

		// The code is the point: an application distinguishing "cancelled, move on" from
		// "data is missing" reads it off the error rather than parsing the message.
		const err = await stream.read().then(
			() => undefined,
			(e: unknown) => e,
		);
		expect(err).toBeInstanceOf(StreamError);
		expect((err as StreamError).source).toBe("stream");
		expect((err as StreamError).streamErrorCode).toBe(31);
		session.close();
	});

	test("a received STOP_SENDING errors the writable with the peer's code", async () => {
		const { session, peer } = connect();
		await session.ready;
		peer.send({ type: "transport_parameters", params: peerParams() });

		const writable = await session.createUnidirectionalStream();
		const writer = writable.getWriter();
		await writer.write(new Uint8Array([1, 2, 3]));

		const id = Stream.Id.create(0n, Stream.Dir.Uni, false);
		peer.send({ type: "stop_sending", id, code: VarInt.from(2) });

		const err = await writer.closed.then(
			() => undefined,
			(e: unknown) => e,
		);
		expect(err).toBeInstanceOf(StreamError);
		expect((err as StreamError).streamErrorCode).toBe(2);
		session.close();
	});

	test("a RESET_STREAM received first keeps the stream terminal", async () => {
		const { session, peer } = connect();
		await session.ready;
		peer.send({ type: "transport_parameters", params: peerParams() });

		const id = Stream.Id.create(5n, Stream.Dir.Uni, true);
		peer.send({ type: "reset_stream", id, code: VarInt.from(0), finalSize: 0n });
		peer.send({ type: "stream", id, data: new Uint8Array([1, 2, 3]), fin: false });
		peer.send({ type: "ping_request", sequence: 1n });
		await waitFor(() => peer.has("ping_response"));

		// Frames are handled in order, so a resurrected stream would already be queued.
		const reader = session.incomingUnidirectionalStreams.getReader();
		const next = reader.read();
		const resurrected = settledFlag(next);
		await settle();
		expect(resurrected()).toBe(false);
		session.close();
		await next;
		reader.releaseLock();
	});

	test("RESET_STREAM final_size consumes connection flow control", async () => {
		const { session, peer } = connect({ maxData: 4n, maxStreamDataUni: 10n });
		await session.ready;
		peer.send({ type: "transport_parameters", params: peerParams() });

		peer.send({
			type: "reset_stream",
			id: Stream.Id.create(0n, Stream.Dir.Uni, true),
			code: VarInt.from(0),
			finalSize: 5n,
		});

		const err = await expectSessionFailure(session);
		expect(err.message).toContain("flow control error");
		await waitFor(() => sentCloseCode(peer) === 1002);
	});

	test("RESET_STREAM final_size is cumulative with later stream data for MAX_DATA", async () => {
		const { session, peer } = connect({ maxData: 10n, maxStreamDataUni: 10n });
		await session.ready;
		peer.send({ type: "transport_parameters", params: peerParams() });

		// Three bytes do not cross the receive-window replenishment threshold. Eight
		// bytes on a second stream therefore exceed MAX_DATA (3 + 8 > 10), proving
		// the reset-only final size shares the cumulative connection budget.
		peer.send({
			type: "reset_stream",
			id: Stream.Id.create(0n, Stream.Dir.Uni, true),
			code: VarInt.from(0),
			finalSize: 3n,
		});
		peer.send({
			type: "stream",
			id: Stream.Id.create(1n, Stream.Dir.Uni, true),
			data: new Uint8Array(8),
			fin: false,
		});

		const err = await expectSessionFailure(session);
		expect(err.message).toContain("flow control error");
		await waitFor(() => sentCloseCode(peer) === 1002);
	});

	test("RESET_STREAM final_size replenishes connection credit once discarded", async () => {
		const { session, peer } = connect({ maxData: 10n, maxStreamDataUni: 10n });
		await session.ready;
		peer.send({ type: "transport_parameters", params: peerParams() });

		peer.send({
			type: "reset_stream",
			id: Stream.Id.create(0n, Stream.Dir.Uni, true),
			code: VarInt.from(0),
			finalSize: 6n,
		});

		await waitFor(() => peer.has("max_data"));
		const update = peer.received().find((frame) => frame.type === "max_data") as Frame.MaxData;
		expect(update.max).toBe(16n);
		session.close();
	});

	test("stale MAX_STREAMS, MAX_DATA and MAX_STREAM_DATA limits are ignored", async () => {
		const { session, peer } = connect();
		await session.ready;
		peer.send({
			type: "transport_parameters",
			params: peerParams({ initialMaxStreamsUni: 1n, initialMaxData: 4n, initialMaxStreamDataUni: 4n }),
		});

		const first = (await session.createUnidirectionalStream()).getWriter();
		const id = Stream.Id.create(0n, Stream.Dir.Uni, false);

		// Each larger limit is followed by a lower and an equal one, as reordered
		// updates from a peer would arrive. None may close the session or shrink credit.
		peer.send({ type: "max_streams_uni", max: 3n });
		peer.send({ type: "max_streams_uni", max: 2n });
		peer.send({ type: "max_streams_uni", max: 3n });
		peer.send({ type: "max_data", max: 8n });
		peer.send({ type: "max_data", max: 6n });
		peer.send({ type: "max_stream_data", id, max: 8n });
		peer.send({ type: "max_stream_data", id, max: 6n });
		peer.send({ type: "ping_request", sequence: 1n });
		await waitFor(() => peer.has("ping_response"));

		await session.createUnidirectionalStream();
		await session.createUnidirectionalStream();
		await first.write(new Uint8Array(8));
		await waitFor(() => peer.count("stream") >= 1);
		const sent = peer
			.received()
			.filter((f): f is Frame.Data => f.type === "stream" && f.id.value.value === id.value.value)
			.reduce((n, f) => n + f.data.byteLength, 0);
		expect(sent).toBe(8);
		expect(peer.has("connection_close")).toBe(false);
		session.close();
	});

	for (const param of ["initialMaxStreamsBidi", "initialMaxStreamsUni"] as const) {
		test(`${param} above 2^60 closes the session before granting stream credit`, async () => {
			const { session, peer } = connect();
			await session.ready;
			const opening = settleTo<unknown>(
				param === "initialMaxStreamsBidi"
					? session.createBidirectionalStream()
					: session.createUnidirectionalStream(),
			);
			peer.send({ type: "transport_parameters", params: peerParams({ [param]: (1n << 60n) + 1n }) });

			expect(await opening).toMatchObject({ message: "initial_max_streams transport parameter exceeds 2^60" });
			await expectSessionFailure(session);
			await waitFor(() => sentCloseCode(peer) === 1002);
		});
	}

	test("MAX_STREAMS above 2^60 is a connection error", async () => {
		const { session, peer } = connect();
		await session.ready;
		peer.send({ type: "transport_parameters", params: peerParams() });

		peer.send({ type: "max_streams_bidi", max: (1n << 60n) + 1n });

		await expectSessionFailure(session);
		await waitFor(() => sentCloseCode(peer) === 1002);
	});

	test("MAX_STREAM_DATA on a receive-only stream is a connection error", async () => {
		const { session, peer } = connect();
		await session.ready;
		peer.send({ type: "transport_parameters", params: peerParams() });

		// A server-initiated uni stream is receive-only for this client.
		peer.send({ type: "max_stream_data", id: Stream.Id.create(0n, Stream.Dir.Uni, true), max: 10n });

		await expectSessionFailure(session);
		await waitFor(() => sentCloseCode(peer) === 1002);
	});

	describe("send-control stream state", () => {
		for (const version of ["webtransport", "qmux-00", "qmux-01", "qmux-02"] as const) {
			const controls = (id: Stream.Id): Frame.Any[] => [
				...(version === "webtransport" ? [] : [{ type: "max_stream_data" as const, id, max: 10n }]),
				{ type: "stop_sending", id, code: VarInt.from(42) },
			];
			for (const isServer of [false, true]) {
				const setup = async () => {
					const { session, peer } = isServer ? accept({ protocol: version }) : connect(undefined, version);
					await session.ready;
					if (version !== "webtransport")
						peer.send({
							type: "transport_parameters",
							params: peerParams({ initialMaxStreamDataUni: 0n, initialMaxStreamDataBidiRemote: 0n }),
						});
					const sync = async (sequence: bigint) => {
						peer.send({
							type: "stream",
							id: Stream.Id.create(sequence, Stream.Dir.Uni, !isServer),
							data: new Uint8Array(),
							fin: true,
						});
						const incoming = session.incomingUnidirectionalStreams.getReader();
						const { value } = await incoming.read();
						incoming.releaseLock();
						expect(value).toBeDefined();
						await value?.cancel();
					};
					return { session, peer, sync };
				};

				for (const dir of [Stream.Dir.Uni, Stream.Dir.Bi]) {
					const open = async (session: Session) =>
						dir === Stream.Dir.Uni
							? { writable: await session.createUnidirectionalStream(), readable: undefined }
							: session.createBidirectionalStream();
					for (const opened of [0n, 2n]) {
						for (const index of [opened, opened + 10n]) {
							for (const frame of controls(Stream.Id.create(index, dir, isServer))) {
								test(`${version} role=${isServer} dir=${dir} opened=${opened} index=${index} ${frame.type} rejects unopened local stream`, async () => {
									const { session, peer } = await setup();
									// The allocation counters are independent in each direction.
									for (let i = 0; i < 3; i++) {
										if (dir === Stream.Dir.Uni) await session.createBidirectionalStream();
										else await session.createUnidirectionalStream();
									}
									for (let i = 0n; i < opened; i++) await open(session);
									peer.send(frame);
									await expectSessionFailure(session);
									const close = (await peer.waitForFrame(
										(f) => f.type === "connection_close",
									)) as Frame.ConnectionClose;
									expect(close.code.value).toBe(1002n);
								});
							}
						}
					}

					test(`${version} role=${isServer} dir=${dir} accepts controls on opened and retired streams`, async () => {
						const { session, peer, sync } = await setup();
						const stream = await open(session);
						const writer = stream.writable.getWriter();
						const stopped = settleTo(writer.closed);
						const id = Stream.Id.create(0n, dir, isServer);
						if (version !== "webtransport") peer.send({ type: "max_stream_data", id, max: 10n });
						await writer.write(new Uint8Array([1]));
						peer.send({ type: "stop_sending", id, code: VarInt.from(42) });
						expect(await stopped).toMatchObject({ streamErrorCode: 42 });
						await peer.waitForFrame(
							(f) => f.type === "reset_stream" && f.id.value.value === id.value.value,
						);
						if (stream.readable) await stream.readable.cancel();
						for (const frame of controls(id)) peer.send(frame);
						await sync(0n);
						expect(peer.has("connection_close")).toBe(false);
						session.close();
					});
				}

				for (const frame of controls(Stream.Id.create(0n, Stream.Dir.Uni, !isServer))) {
					test(`${version} role=${isServer} preserves peer bidi controls and rejects receive-only ${frame.type}`, async () => {
						const { session, peer, sync } = await setup();
						for (const frame of controls(Stream.Id.create(10n, Stream.Dir.Bi, !isServer))) peer.send(frame);
						await sync(0n);
						expect(peer.has("connection_close")).toBe(false);
						peer.send(frame);
						await expectSessionFailure(session);
						const close = (await peer.waitForFrame(
							(f) => f.type === "connection_close",
						)) as Frame.ConnectionClose;
						expect(close.code.value).toBe(1002n);
					});
				}
			}
		}
	});

	test("send controls after local or peer close are ignored", async () => {
		for (const local of [false, true]) {
			const { session, peer } = connect();
			await session.ready;
			peer.send({ type: "transport_parameters", params: peerParams() });
			await session.createUnidirectionalStream();
			const errors = spyOn(console, "error");
			const timers = spyOn(globalThis, "setTimeout");
			try {
				const close: Frame.ApplicationClose = {
					type: "application_close",
					code: VarInt.from(42),
					reason: "done",
				};
				const frames: Frame.Any[] = [
					{ type: "stop_sending", id: Stream.Id.create(1n, Stream.Dir.Uni, false), code: VarInt.from(0) },
					{ type: "stop_sending", id: Stream.Id.create(0n, Stream.Dir.Uni, true), code: VarInt.from(0) },
					{ type: "max_stream_data", id: Stream.Id.create(1n, Stream.Dir.Bi, false), max: 10n },
				];
				if (local) session.close({ closeCode: 42, reason: "done" });
				const timersBefore = timers.mock.calls.length;
				const record = (local ? frames : [close, ...frames]).flatMap((f) => [...Frame.encode(f, "qmux-01")]);
				peer.sendRaw(Uint8Array.from(record));
				expect(await session.closed).toEqual({ closeCode: 42, reason: "done" });
				await flushMicrotasks();
				expect(errors).not.toHaveBeenCalled();
				expect(timers.mock.calls.length).toBe(timersBefore);
				expect(peer.has("connection_close")).toBe(false);
			} finally {
				errors.mockRestore();
				timers.mockRestore();
			}
		}
	});

	test("draft-01 tolerates the legacy zero final_size after data", async () => {
		const { session, peer } = connect();
		await session.ready;
		peer.send({ type: "transport_parameters", params: peerParams() });

		const id = Stream.Id.create(0n, Stream.Dir.Uni, true);
		peer.send({ type: "stream", id, data: new Uint8Array([1, 2, 3]), fin: false });
		peer.send({ type: "reset_stream", id, code: VarInt.from(0), finalSize: 0n });
		peer.send({ type: "ping_request", sequence: 1n });
		await waitFor(() => peer.has("ping_response"));
		expect(peer.has("connection_close")).toBe(false);
		session.close();
	});

	test("sequential stream writes and FIN carry increasing OFF values", async () => {
		const { session, peer } = connect();
		await session.ready;
		peer.send({ type: "transport_parameters", params: peerParams() });

		const writable = await session.createUnidirectionalStream();
		const writer = writable.getWriter();
		await writer.write(new Uint8Array([1, 2, 3]));
		await writer.write(new Uint8Array([4, 5]));
		await writer.close();

		await waitFor(() => peer.received().filter((frame) => frame.type === "stream").length === 3);
		const streams = peer.received().filter((frame): frame is Frame.Data => frame.type === "stream");
		expect(streams.map((frame) => frame.offset)).toEqual([0n, 3n, 5n]);
		expect(streams.map((frame) => frame.fin)).toEqual([false, false, true]);

		const streamTypes = peer.sent.map((record) => record[0]).filter((type) => type >= 0x08 && type <= 0x0f);
		expect(streamTypes).toEqual([0x0e, 0x0e, 0x0f]);
		session.close();
	});

	test("receive offsets are preserved but not enforced yet", async () => {
		const { session, peer } = connect();
		await session.ready;
		peer.send({ type: "transport_parameters", params: peerParams() });

		const id = Stream.Id.create(0n, Stream.Dir.Uni, true);
		peer.send({ type: "stream", id, offset: 0n, data: new Uint8Array([1, 2]), fin: false });
		peer.send({ type: "stream", id, offset: 99n, data: new Uint8Array([3]), fin: true });

		const incoming = await session.incomingUnidirectionalStreams.getReader().read();
		if (incoming.done || !incoming.value) throw new Error("expected incoming stream");
		const reader = incoming.value.getReader();
		const first = await reader.read();
		const second = await reader.read();
		expect(Array.from(first.value ?? [])).toEqual([1, 2]);
		expect(Array.from(second.value ?? [])).toEqual([3]);
		session.close();
	});

	test("close() sends APPLICATION_CLOSE, resolves closed, and is idempotent", async () => {
		const { session, peer } = connect();
		await session.ready;

		session.close({ closeCode: 42, reason: "bye" });
		expect(await session.closed).toEqual({ closeCode: 42, reason: "bye" });
		await waitFor(() => peer.has("application_close"));
		// A graceful close is an APPLICATION_CLOSE (0x1d), so the peer fulfills.
		expect(sentClose(peer)?.type).toBe("application_close");

		// Second close is a no-op: the resolved info is unchanged.
		session.close({ closeCode: 7, reason: "again" });
		expect(await session.closed).toEqual({ closeCode: 42, reason: "bye" });
	});

	test("reliability and getStats wait for ready, survive a graceful close, and reject on failure", async () => {
		const { session } = connect();
		expect(session.reliability).toBe("pending");
		const early = session.getStats();
		await session.ready;
		expect(session.reliability).toBe("reliable-only");
		expect(await early).toEqual({ datagrams: {} });
		session.close();
		await session.closed;
		expect(await session.getStats()).toEqual({ datagrams: {} });

		const failed = connect();
		await failed.session.ready;
		failed.peer.close({ closeCode: 1000, reason: "" });
		await expectSessionFailure(failed.session);
		for (const cancel of [false, true]) {
			// A session closed while connecting has failed too.
			const session = cancel ? connect().session : failed.session;
			if (cancel) session.close();
			const err = await settleTo(session.getStats());
			expect(err).toBeInstanceOf(DOMException);
			expect((err as DOMException).name).toBe("InvalidStateError");
		}
	});

	// The WebTransport contract: `closed` fulfills only on a graceful end, and rejects
	// with a WebTransportError (source "session") on an abnormal one. Without that
	// split a consumer cannot tell a dropped session from a clean shutdown — the close
	// code can't carry it, since codes are application-defined.
	describe("closed settles graceful vs abnormal", () => {
		test("a peer APPLICATION_CLOSE resolves closed with its code and reason", async () => {
			const { session, peer } = connect();
			await session.ready;

			// The peer closing the session deliberately (APPLICATION_CLOSE / 0x1d) is
			// graceful, even though we didn't initiate it.
			peer.send({ type: "application_close", code: VarInt.from(42), reason: "bye" });
			expect(await session.closed).toEqual({ closeCode: 42, reason: "bye" });
		});

		test("a peer APPLICATION_CLOSE fulfills even when its code looks like a transport error", async () => {
			const { session, peer } = connect();
			await session.ready;

			// 1002 is a transport-error code, but an APPLICATION_CLOSE is graceful by
			// definition — the *subtype*, not the code, decides. Codes are
			// application-defined, so the app still gets its code and reason.
			peer.send({ type: "application_close", code: VarInt.from(1002), reason: "bye" });
			expect(await session.closed).toEqual({ closeCode: 1002, reason: "bye" });
		});

		test("a peer CONNECTION_CLOSE rejects closed", async () => {
			const { session, peer } = connect();
			await session.ready;

			// The peer detected a protocol violation / transport error and sent a
			// CONNECTION_CLOSE (0x1c) — abnormal, so `closed` rejects rather than
			// fulfilling. Mirrors the frame we emit from #abort.
			peer.send({
				type: "connection_close",
				code: VarInt.from(1002),
				reason: "Protocol violation",
			});
			const err = await expectSessionFailure(session);
			expect(err.message).toContain("Protocol violation");
		});

		test("a socket drop with no CONNECTION_CLOSE rejects closed", async () => {
			const { session, peer } = connect();
			await session.ready;

			// Even a "clean" WebSocket status code is a drop at the session layer: the
			// peer never said goodbye in QMux terms.
			peer.close({ closeCode: 1000, reason: "" });

			const err = await expectSessionFailure(session);
			expect(err.message).toContain("Connection closed");
		});

		test("a socket error rejects closed, preserving the underlying failure", async () => {
			const { session, peer } = connect();
			await session.ready;

			peer.error(new Error("connection reset"));

			// Why the transport died is the whole value of the rejection, so the socket's
			// own error has to survive rather than be flattened into a fixed string.
			const err = await expectSessionFailure(session);
			expect(err.message).toBe("connection reset");
			expect((err.cause as Error).message).toBe("connection reset");
		});

		describe("idle timeout", () => {
			// The idle timer polls every 50ms at these timeouts; fake time makes each
			// tick land at a known instant.
			beforeEach(() => {
				jest.useFakeTimers();
			});
			afterEach(() => {
				jest.clearAllTimers();
				jest.useRealTimers();
			});

			test("rejects closed when neither direction makes progress", async () => {
				// The sharpest case: an idle timeout used to resolve with { closeCode: 0,
				// reason: "idle timeout" }, while a graceful close() with no args resolves
				// with { closeCode: 0, reason: "" }. A dead peer and a clean shutdown differed
				// only by a free-text string.
				const { session, peer } = connect({ maxIdleTimeout: 150n });
				await session.ready;
				await peer.waitForFrame((f) => f.type === "transport_parameters");
				// A successfully written keep-alive is send activity under QMux. Block the
				// sink so neither inbound nor outbound frames can reset the idle deadline.
				peer.blockWrites();
				peer.send({ type: "transport_parameters", params: peerParams() });
				const ended = settledFlag(session.closed);

				await advance(150);
				expect(ended()).toBe(false);
				await advance(150);
				expect(ended()).toBe(true);
				const err = await expectSessionFailure(session);
				expect(err.message).toContain("idle timeout");
				peer.unblockWrites();
			});

			test("outbound frame activity resets it", async () => {
				const { session, peer } = connect({ maxIdleTimeout: 120n });
				await session.ready;
				peer.send({ type: "transport_parameters", params: peerParams() });
				const writer = (await session.createUnidirectionalStream()).getWriter();
				const ended = settledFlag(session.closed);

				// The peer speaks every 150ms, right after an idle tick, so receives alone
				// lapse the 120ms deadline. Our write just before the next tick is the
				// first send since that receive, which restarts the deadline (RFC 9000
				// §10.1) and carries the session to the peer's next frame.
				for (let i = 0; i < 4; i++) {
					await advance(49);
					await writer.write(new Uint8Array([i]));
					await advance(101);
					expect(ended()).toBe(false);
					peer.send({ type: "ping_response", sequence: BigInt(i) });
				}

				session.close();
				expect(await session.closed).toEqual({ closeCode: 0, reason: "" });
			});

			test("a one-way sender probes a quiet receiver", async () => {
				const { session, peer } = connect({ maxIdleTimeout: 500n });
				await session.ready;
				peer.send({ type: "transport_parameters", params: peerParams() });
				const writer = (await session.createUnidirectionalStream()).getWriter();
				for (let sequence = 0n; sequence < 10n; sequence++) {
					for (let i = 0; i < 3; i++) {
						await writer.write(new Uint8Array([i]));
						await advance(50);
					}
					expect(peer.received()).toContainEqual({ type: "ping_request", sequence });
					peer.send({ type: "ping_response", sequence });
				}
				session.close();
				await session.closed;
			});

			test("a quiet receiver pings a one-way sender", async () => {
				const { session, peer } = connect({ maxIdleTimeout: 300n });
				await session.ready;
				peer.send({ type: "transport_parameters", params: peerParams() });
				// A 0.7.x sender never probes while busy and needs to hear from us.
				for (let i = 0; i < 4; i++) {
					peer.send({ type: "datagram", data: new Uint8Array([i]) });
					await advance(25);
				}
				expect(peer.has("ping_request")).toBe(true);
				session.close();
				await session.closed;
			});

			test("a silent peer idle-closes even while our own writes land", async () => {
				// The dead-peer case: nothing ever arrives again, but the socket still
				// accepts everything we send. Our own keep-alive pings advance the send
				// clock, so counting every send as activity left the deadline permanently
				// in the future and the session never closed.
				const { session, peer } = connect({ maxIdleTimeout: 120n });
				await session.ready;
				peer.send({ type: "transport_parameters", params: peerParams() });
				const writer = (await session.createUnidirectionalStream()).getWriter();
				const ended = settledFlag(session.closed);

				for (let i = 0; i < 12 && !ended(); i++) {
					await advance(45);
					// The session closes out from under the writer; that's the point.
					await writer.write(new Uint8Array([i])).catch(() => {});
				}

				expect(ended()).toBe(true);
				const err = await expectSessionFailure(session);
				expect(err.message).toContain("idle timeout");
			});
		});

		test("the standard reconnect idiom sees a drop", async () => {
			// The downstream bug this fixes (moq-dev/moq#2183): code written against the
			// native API reconnects from the catch arm, which qmux could never reach.
			const { session, peer } = connect();
			await session.ready;

			let reconnected = false;
			const watch = (async () => {
				try {
					await session.closed;
				} catch {
					reconnected = true;
				}
			})();

			peer.close({ closeCode: 1006, reason: "relay bounced" });
			await watch;

			expect(reconnected).toBe(true);
		});
	});

	test("a text frame rejects closed and tells the peer why (1003)", async () => {
		const { session, peer } = connect();
		await session.ready;
		peer.sendText("not binary");

		const err = await expectSessionFailure(session);
		expect(err.message).toContain("text frames are not valid for QMux");
		await waitFor(() => sentCloseCode(peer) === 1003);
		// A violation we detect is a CONNECTION_CLOSE (0x1c), so the peer rejects too.
		expect(sentClose(peer)?.type).toBe("connection_close");
	});

	test("an oversized WebSocket record rejects closed before frame decoding", async () => {
		const { session, peer } = connect();
		await session.ready;
		peer.send({ type: "transport_parameters", params: peerParams() });

		// An all-zero record is otherwise valid PADDING, so only the negotiated
		// record-size limit should make this fatal.
		peer.sendRaw(new Uint8Array(Number(DEFAULT_MAX_RECORD_SIZE) + 1));

		await waitFor(() => peer.has("connection_close"));
		await expectSessionFailure(session);
		expect(sentCloseCode(peer)).toBe(1002);
	});

	test("draft-01 rejects max_record_size below the default minimum", async () => {
		const { session, peer } = connect();
		await session.ready;

		peer.send({
			type: "transport_parameters",
			params: peerParams({ maxRecordSize: DEFAULT_MAX_RECORD_SIZE - 1n }),
		});

		await waitFor(() => peer.has("connection_close"));
		await expectSessionFailure(session);
		expect(sentCloseCode(peer)).toBe(1002);
	});

	test("an unnegotiated RESET_STREAM_AT rejects closed and tells the peer why (1002)", async () => {
		// The peer negotiates qmux-01, which never advertises `reset_stream_at`, so
		// a RESET_STREAM_AT (0x24) frame is a protocol violation. Hand-built bytes:
		// type=0x24, id=3, code=0, final_size=0, reliable_size=0.
		const { session, peer } = connect();
		await session.ready;
		peer.sendRaw(new Uint8Array([0x24, 0x03, 0x00, 0x00, 0x00]));

		const err = await expectSessionFailure(session);
		// The decode failure itself is carried as the cause, not flattened away.
		expect(err.cause).toBeInstanceOf(Error);
		await waitFor(() => sentCloseCode(peer) === 1002);
		expect(sentClose(peer)?.type).toBe("connection_close");
	});

	test("datagrams: an app write produces a DATAGRAM frame on the wire", async () => {
		const { session, peer } = connect();
		await session.ready;
		peer.send({ type: "transport_parameters", params: peerParams() });

		await waitFor(() => session.datagrams.maxDatagramSize > 0);
		await session.datagrams.writable.getWriter().write(new Uint8Array([1, 2, 3]));

		await waitFor(() => peer.has("datagram"));
		const dg = peer.received().find((f) => f.type === "datagram") as Frame.Datagram;
		expect(Array.from(dg.data)).toEqual([1, 2, 3]);
		session.close();
	});

	test("datagrams: an incoming DATAGRAM frame is delivered to the readable", async () => {
		const { session, peer } = connect();
		await session.ready;
		peer.send({ type: "transport_parameters", params: peerParams() });

		peer.send({ type: "datagram", data: new Uint8Array([9, 8, 7]) });
		const { value } = await session.datagrams.readable.getReader().read();
		expect(Array.from(value as Uint8Array)).toEqual([9, 8, 7]);
		session.close();
	});

	test("native WebSocketStream ArrayBuffer records are normalized before QMux decoding", async () => {
		const { session, peer } = connect();
		await session.ready;
		peer.send({ type: "transport_parameters", params: peerParams() });

		peer.sendArrayBuffer({ type: "datagram", data: new Uint8Array([4, 5, 6]) });
		const { value } = await session.datagrams.readable.getReader().read();
		expect(Array.from(value as Uint8Array)).toEqual([4, 5, 6]);
		session.close();
	});

	test("datagrams: a DATAGRAM whose frame exactly fits our advertised size is delivered", async () => {
		// ourParams.maxDatagramFrameSize = 10; an 8-byte payload encodes to a
		// 1 (type) + 1 (length varint) + 8 = 10-byte frame — exactly the limit.
		const { session, peer } = connect({ maxDatagramFrameSize: 10n });
		await session.ready;
		peer.send({ type: "transport_parameters", params: peerParams() });

		peer.send({ type: "datagram", data: new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]) });
		const { value } = await session.datagrams.readable.getReader().read();
		expect(Array.from(value as Uint8Array)).toEqual([1, 2, 3, 4, 5, 6, 7, 8]);
		session.close();
	});

	test("datagrams: a DATAGRAM whose frame overflows our advertised size is fatal", async () => {
		// ourParams.maxDatagramFrameSize = 10. A 10-byte payload encodes to a
		// 1 + 1 + 10 = 12-byte frame > 10 — a peer exceeding the size we negotiated
		// is a PROTOCOL_VIOLATION (RFC 9221), so the session must close, not drop.
		const { session, peer } = connect({ maxDatagramFrameSize: 10n });
		await session.ready;
		peer.send({ type: "transport_parameters", params: peerParams() });

		peer.send({ type: "datagram", data: new Uint8Array(10) });
		await expectSessionFailure(session);
		await waitFor(() => sentCloseCode(peer) === 1002);
	});

	test("datagrams: a DATAGRAM we never advertised support for is fatal", async () => {
		// ourParams.maxDatagramFrameSize = 0 → we advertised no datagram support, so
		// receiving one at all is a PROTOCOL_VIOLATION (RFC 9221), not a droppable frame.
		const { session, peer } = connect({ maxDatagramFrameSize: 0n });
		await session.ready;
		peer.send({ type: "transport_parameters", params: peerParams() });

		peer.send({ type: "datagram", data: new Uint8Array([1, 2, 3]) });
		await expectSessionFailure(session);
		await waitFor(() => sentCloseCode(peer) === 1002);
	});

	test("datagrams: a no-length (0x30) DATAGRAM is sized without a length varint", async () => {
		// ourParams.maxDatagramFrameSize = 10. A 0x30 datagram carries no length
		// varint, so a 9-byte payload is a 1 + 9 = 10-byte frame — exactly the
		// limit — even though the length-prefixed reconstruction (1 + 1 + 9 = 11)
		// would wrongly drop it. Hand-build the record: a 0x30 type byte + payload.
		const { session, peer } = connect({ maxDatagramFrameSize: 10n });
		await session.ready;
		peer.send({ type: "transport_parameters", params: peerParams() });

		const payload = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8, 9]);
		peer.sendRaw(new Uint8Array([0x30, ...payload]));
		const { value } = await session.datagrams.readable.getReader().read();
		expect(Array.from(value as Uint8Array)).toEqual([1, 2, 3, 4, 5, 6, 7, 8, 9]);
		session.close();
	});

	test("datagrams: maxDatagramSize reflects the peer's advertised frame size", async () => {
		const { session, peer } = connect();
		await session.ready;
		// frame size 1201 → payload 1201 - (1 type byte + 2-byte length varint) = 1198.
		peer.send({ type: "transport_parameters", params: peerParams({ maxDatagramFrameSize: 1201n }) });

		await waitFor(() => session.datagrams.maxDatagramSize > 0);
		expect(session.datagrams.maxDatagramSize).toBe(1198);
		session.close();
	});

	test("datagrams: a peer that disables datagrams leaves maxDatagramSize at 0 and drops writes", async () => {
		const { session, peer } = connect();
		await session.ready;
		peer.send({ type: "transport_parameters", params: peerParams({ maxDatagramFrameSize: 0n }) });

		// A ping barrier confirms the params have been processed.
		peer.send({ type: "ping_request", sequence: 1n });
		await waitFor(() => peer.has("ping_response"));

		expect(session.datagrams.maxDatagramSize).toBe(0);

		// Writing is dropped, not errored: no DATAGRAM frame reaches the wire.
		await session.datagrams.writable.getWriter().write(new Uint8Array([1, 2, 3]));
		peer.send({ type: "ping_request", sequence: 2n });
		await waitFor(() => peer.count("ping_response") === 2);
		expect(peer.has("datagram")).toBe(false);
		session.close();
	});

	test("datagrams: readable closes cleanly on a graceful session close", async () => {
		const { session, peer } = connect();
		await session.ready;
		peer.send({ type: "transport_parameters", params: peerParams() });

		const reader = session.datagrams.readable.getReader();
		session.close(); // graceful: no #closeReason, so the readable must not error
		const { done } = await reader.read();
		expect(done).toBe(true);
	});

	test("MAX_STREAM_DATA is extended on delivery to the app, not on receipt", async () => {
		// Small per-stream window so a few delivered chunks cross the half-window threshold.
		const { session, peer } = connect({ maxStreamDataUni: 1000n });
		await session.ready;
		peer.send({ type: "transport_parameters", params: peerParams() });

		// Peer opens a server-initiated uni stream and sends 4×200B (=800 ≤ window).
		const id = Stream.Id.create(0n, Stream.Dir.Uni, true);
		for (let i = 0; i < 4; i++) {
			peer.send({ type: "stream", id, data: new Uint8Array(200), fin: false });
		}
		// A ping after the data acts as a barrier: the Session processes frames in
		// order, so once we see the PONG, all four STREAM frames have been received.
		peer.send({ type: "ping_request", sequence: 1n });
		await waitFor(() => peer.has("ping_response"));

		// All bytes are received but not yet delivered to the app (only the eagerly
		// pulled first chunk, 200B < half the window). Credit-on-receipt would have
		// already emitted MAX_STREAM_DATA here; credit-on-delivery has not.
		expect(peer.count("max_stream_data")).toBe(0);

		// App takes the incoming stream and drains it.
		const reader = session.incomingUnidirectionalStreams.getReader();
		const { value: incoming, done } = await reader.read();
		reader.releaseLock();
		if (done || !incoming) throw new Error("expected an incoming unidirectional stream");

		const streamReader = incoming.getReader();
		let got = 0;
		while (got < 800) {
			const chunk = await streamReader.read();
			if (chunk.done) break;
			got += chunk.value.byteLength;
		}
		expect(got).toBe(800);

		// Delivering the buffered bytes replenishes the window.
		await waitFor(() => peer.count("max_stream_data") > 0);
		session.close();
	});

	test("completed unaccepted streams do not recycle receive credit", async () => {
		// A single-stream/single-payload budget makes any premature replenishment
		// immediately observable. This is the reproduction from issue #299: the peer
		// sends a full stream plus FIN while the application never reads the acceptor.
		const { session, peer } = connect({
			maxStreamsUni: 1n,
			maxData: 100n,
			maxStreamDataUni: 100n,
		});
		await session.ready;
		peer.send({ type: "transport_parameters", params: peerParams() });

		peer.send({
			type: "stream",
			id: Stream.Id.create(0n, Stream.Dir.Uni, true),
			data: new Uint8Array(100),
			fin: true,
		});
		peer.send({ type: "ping_request", sequence: 1n });
		await waitFor(() => peer.has("ping_response"));

		// FIN only completed the wire-level receive. The stream object and all 100
		// bytes are still transport-owned, so neither budget may be recycled yet.
		expect(peer.count("max_streams_uni")).toBe(0);
		expect(peer.count("max_data")).toBe(0);
		expect(peer.count("max_stream_data")).toBe(0);

		const acceptor = session.incomingUnidirectionalStreams.getReader();
		const accepted = await acceptor.read();
		if (accepted.done || !accepted.value) throw new Error("expected an incoming stream");

		// Accepting transfers ownership of the stream object, but the unread payload
		// remains charged to MAX_DATA until the application asks for it.
		await waitFor(() => peer.count("max_streams_uni") === 1);
		expect(peer.count("max_data")).toBe(0);

		const payload = await accepted.value.getReader().read();
		expect(payload.value?.byteLength).toBe(100);
		await waitFor(() => peer.count("max_data") === 1);
		session.close();
	});

	test("accepted active streams do not recycle stream-count credit", async () => {
		const { session, peer } = connect({ maxStreamsUni: 1n });
		await session.ready;
		peer.send({ type: "transport_parameters", params: peerParams() });

		const id = Stream.Id.create(0n, Stream.Dir.Uni, true);
		peer.send({ type: "stream", id, data: new Uint8Array([1]), fin: false });

		const acceptor = session.incomingUnidirectionalStreams.getReader();
		const accepted = await acceptor.read();
		if (accepted.done || !accepted.value) throw new Error("expected an incoming stream");

		peer.send({ type: "ping_request", sequence: 1n });
		await waitFor(() => peer.has("ping_response"));
		expect(peer.count("max_streams_uni")).toBe(0);

		peer.send({ type: "stream", id, data: new Uint8Array(), fin: true });
		await waitFor(() => peer.count("max_streams_uni") === 1);
		session.close();
	});

	// RFC 9000 §4.5: every byte up to a stream's final size counts against
	// MAX_DATA, so a cancelled stream must keep crediting what the peer still
	// sends until FIN or RESET_STREAM, exactly once.
	describe("cancelled receive streams return connection credit", () => {
		/** Every MAX_DATA value the session advertised, in order. */
		const maxDataSent = (peer: FakePeer) => peer.received().flatMap((f) => (f.type === "max_data" ? [f.max] : []));
		/** Whether the session has told the peer `id` is stopped. */
		const stopped = (peer: FakePeer, id: Stream.Id) =>
			peer.waitForFrame((f) => f.type === "stop_sending" && f.id.value.value === id.value.value);
		const sync = async (peer: FakePeer, sequence: bigint) => {
			peer.send({ type: "ping_request", sequence });
			await peer.waitForFrame((f) => f.type === "ping_response" && f.sequence === sequence);
		};

		/** Accept the peer's next uni stream and cancel it without reading. */
		const acceptAndCancel = async (session: Session) => {
			const acceptor = session.incomingUnidirectionalStreams.getReader();
			const { value } = await acceptor.read();
			acceptor.releaseLock();
			if (!value) throw new Error("expected an incoming stream");
			await value.cancel();
		};

		test("late STREAM data after cancel is credited once", async () => {
			const { session, peer } = connect({ maxData: 100n, maxStreamDataUni: 100n });
			await session.ready;
			peer.send({ type: "transport_parameters", params: peerParams() });

			const id = Stream.Id.create(0n, Stream.Dir.Uni, true);
			peer.send({ type: "stream", id, data: new Uint8Array(10), fin: false });
			await acceptAndCancel(session);
			await stopped(peer, id);

			// In flight before the peer saw STOP_SENDING. 70 of 100 consumed crosses
			// the half-window threshold, so MAX_DATA advances to 70 + 100.
			peer.send({ type: "stream", id, data: new Uint8Array(60), fin: false });
			peer.send({ type: "reset_stream", id, code: VarInt.from(0), finalSize: 70n });
			// Retired: neither may count again.
			peer.send({ type: "stream", id, data: new Uint8Array(5), fin: false });
			peer.send({ type: "reset_stream", id, code: VarInt.from(0), finalSize: 70n });
			await sync(peer, 1n);

			expect(maxDataSent(peer)).toEqual([170n]);
			expect(peer.has("connection_close")).toBe(false);
			session.close();
		});

		test("the RESET_STREAM gap after cancel is credited once", async () => {
			const { session, peer } = connect({ maxData: 100n, maxStreamDataUni: 100n });
			await session.ready;
			peer.send({ type: "transport_parameters", params: peerParams() });

			const id = Stream.Id.create(0n, Stream.Dir.Uni, true);
			peer.send({ type: "stream", id, data: new Uint8Array(10), fin: false });
			await acceptAndCancel(session);
			await stopped(peer, id);

			// 60 bytes the peer sent but we never saw, still charged to MAX_DATA.
			peer.send({ type: "reset_stream", id, code: VarInt.from(0), finalSize: 70n });
			peer.send({ type: "reset_stream", id, code: VarInt.from(0), finalSize: 70n });
			await sync(peer, 1n);

			expect(maxDataSent(peer)).toEqual([170n]);
			expect(peer.has("connection_close")).toBe(false);
			session.close();
		});

		test("a cancelled local bidi stream credits late data and the reset gap", async () => {
			const { session, peer } = connect({ maxData: 100n, maxStreamDataBidiLocal: 100n });
			await session.ready;
			peer.send({ type: "transport_parameters", params: peerParams() });

			const stream = await session.createBidirectionalStream();
			const id = Stream.Id.create(0n, Stream.Dir.Bi, false);
			peer.send({ type: "stream", id, data: new Uint8Array(10), fin: false });
			await stream.readable.cancel();
			await stopped(peer, id);

			peer.send({ type: "stream", id, data: new Uint8Array(30), fin: false });
			peer.send({ type: "reset_stream", id, code: VarInt.from(0), finalSize: 70n });
			peer.send({ type: "stream", id, data: new Uint8Array(5), fin: false });
			await sync(peer, 1n);

			expect(maxDataSent(peer)).toEqual([170n]);
			expect(peer.has("connection_close")).toBe(false);
			session.close();
		});

		test("stream-count credit returns when a cancelled stream retires", async () => {
			const { session, peer } = connect({ maxStreamsUni: 1n });
			await session.ready;
			peer.send({ type: "transport_parameters", params: peerParams() });

			const id = Stream.Id.create(0n, Stream.Dir.Uni, true);
			peer.send({ type: "stream", id, data: new Uint8Array(1), fin: false });
			await acceptAndCancel(session);
			await stopped(peer, id);

			// The peer may still send up to the final size, so the retained entry
			// keeps holding its slot: a peer ignoring STOP_SENDING stays bounded.
			await sync(peer, 1n);
			expect(peer.count("max_streams_uni")).toBe(0);

			peer.send({ type: "reset_stream", id, code: VarInt.from(0), finalSize: 1n });
			await peer.waitForFrame((f) => f.type === "max_streams_uni");
			session.close();
		});

		test("many cancelled streams leave the session usable", async () => {
			const window = 300n;
			const { session, peer } = connect({ maxData: window, maxStreamDataUni: window, maxStreamsUni: 2n });
			await session.ready;
			peer.send({ type: "transport_parameters", params: peerParams() });

			// The peer honors our limits: it never sends past MAX_DATA or MAX_STREAMS.
			let sent = 0n;
			const dataLimit = () => maxDataSent(peer).reduce((max, next) => (next > max ? next : max), window);
			const streamLimit = () =>
				peer
					.received()
					.flatMap((f) => (f.type === "max_streams_uni" ? [f.max] : []))
					.reduce((max, next) => (next > max ? next : max), 2n);
			const send = async (frame: Frame.Data | Frame.ResetStream, bytes: bigint) => {
				await peer.waitForFrame(() => dataLimit() >= sent + bytes);
				sent += bytes;
				peer.send(frame);
			};

			// Ten streams, each sending 300 bytes (a full connection window) across
			// data before the cancel, data after it, and the RESET_STREAM gap.
			for (let i = 0n; i < 10n; i++) {
				await peer.waitForFrame(() => streamLimit() > i);
				const id = Stream.Id.create(i, Stream.Dir.Uni, true);
				await send({ type: "stream", id, data: new Uint8Array(100), fin: false }, 100n);
				await acceptAndCancel(session);
				await stopped(peer, id);
				await send({ type: "stream", id, data: new Uint8Array(100), fin: false }, 100n);
				await send({ type: "reset_stream", id, code: VarInt.from(0), finalSize: 300n }, 100n);
			}

			// A fresh stream still gets through and is readable.
			await peer.waitForFrame(() => streamLimit() > 10n);
			const id = Stream.Id.create(10n, Stream.Dir.Uni, true);
			await send({ type: "stream", id, data: new Uint8Array(Number(window)), fin: true }, window);
			const acceptor = session.incomingUnidirectionalStreams.getReader();
			const { value } = await acceptor.read();
			if (!value) throw new Error("expected an incoming stream");
			expect((await value.getReader().read()).value?.byteLength).toBe(Number(window));
			expect(peer.has("connection_close")).toBe(false);
			session.close();
		});
	});

	// Regression: a STREAM frame delivered by the read loop after the session has
	// closed used to hit the already-closed incoming-stream controllers, and the
	// throw escaped as an unhandled rejection because #handleStreamFrame was an
	// unawaited async call. These tests capture process-level unhandled rejections
	// so the failure mode is asserted, not just observed in logs.
	describe("STREAM frame vs session teardown", () => {
		const rejections: unknown[] = [];
		const onRejection = (err: unknown) => {
			rejections.push(err);
		};

		beforeEach(async () => {
			process.on("unhandledRejection", onRejection);
			// Drain any late async work from earlier tests before arming the capture,
			// so a stray rejection from another test's teardown can't be misattributed
			// to the test about to run.
			await settle();
			rejections.length = 0;
		});
		afterEach(() => {
			process.off("unhandledRejection", onRejection);
		});

		test("a STREAM frame arriving after close() is dropped without an unhandled rejection", async () => {
			const { session, peer } = connect();
			await session.ready;
			peer.send({ type: "transport_parameters", params: peerParams() });

			session.close({ closeCode: 42, reason: "bye" });

			// Peer-initiated streams still in flight when the session closed: one uni,
			// one bidi — both would hit the now-closed incoming-stream controllers.
			// The third targets a stream id that could only exist pre-close (#recvStreams
			// was cleared by close), so it also takes the new-stream branch.
			peer.send({
				type: "stream",
				id: Stream.Id.create(0n, Stream.Dir.Uni, true),
				data: new Uint8Array(3),
				fin: false,
			});
			peer.send({
				type: "stream",
				id: Stream.Id.create(0n, Stream.Dir.Bi, true),
				data: new Uint8Array(3),
				fin: false,
			});
			peer.send({
				type: "stream",
				id: Stream.Id.create(0n, Stream.Dir.Uni, true),
				data: new Uint8Array(3),
				fin: true,
			});

			await settle();
			expect(rejections).toEqual([]);
			expect(await session.closed).toEqual({ closeCode: 42, reason: "bye" });
		});

		test("a STREAM frame on a send-only stream ID fails the session with 1002", async () => {
			const { session, peer } = connect();
			await session.ready;
			peer.send({ type: "transport_parameters", params: peerParams() });

			// A client-initiated uni stream is send-only from our (client) perspective;
			// the peer writing to it is a protocol violation. Now that #handleStreamFrame
			// is synchronous, the throw propagates to #onData and closes with 1002 —
			// previously it leaked as a rejection while the session limped on.
			peer.send({
				type: "stream",
				id: Stream.Id.create(0n, Stream.Dir.Uni, false),
				data: new Uint8Array([1]),
				fin: false,
			});

			await expectSessionFailure(session);
			await waitFor(() => sentCloseCode(peer) === 1002);
			await settle();
			expect(rejections).toEqual([]);
		});

		test("a stream arriving after the app cancelled the acceptor is refused, not fatal", async () => {
			const { session, peer } = connect();
			await session.ready;
			peer.send({ type: "transport_parameters", params: peerParams() });

			// App stops accepting incoming uni streams while the session stays open.
			await session.incomingUnidirectionalStreams.cancel();
			peer.send({
				type: "stream",
				id: Stream.Id.create(0n, Stream.Dir.Uni, true),
				data: new Uint8Array(3),
				fin: false,
			});

			// Ping barrier: once the pong is seen the STREAM frame above has been fully
			// processed. The session must still be alive — an app-local cancel is not a
			// peer protocol violation.
			peer.send({ type: "ping_request", sequence: 1n });
			await waitFor(() => peer.has("ping_response"));

			await settle();
			expect(rejections).toEqual([]);
			expect(peer.has("connection_close")).toBe(false);
			session.close();
		});

		test("repeated frames on a refused stream id do not amplify STOP_SENDING or re-credit stream count", async () => {
			const { session, peer } = connect();
			await session.ready;
			peer.send({ type: "transport_parameters", params: peerParams() });

			await session.incomingUnidirectionalStreams.cancel();

			// One peer-initiated uni stream, its payload split across several in-flight
			// STREAM frames (all before the peer could honor any STOP_SENDING). Deleting
			// the stream on refusal would make each later frame re-open it, re-crediting
			// MAX_STREAMS and emitting a STOP_SENDING per frame; keeping it registered
			// means exactly one refusal.
			const id = Stream.Id.create(0n, Stream.Dir.Uni, true);
			for (let i = 0; i < 8; i++) {
				peer.send({ type: "stream", id, data: new Uint8Array(3), fin: false });
			}
			peer.send({ type: "ping_request", sequence: 1n });
			await waitFor(() => peer.has("ping_response"));

			await settle();
			expect(rejections).toEqual([]);
			// No per-frame amplification: the refused stream never sends STOP_SENDING and
			// never re-credits the peer's stream-count limit.
			expect(peer.count("stop_sending")).toBe(0);
			expect(peer.has("max_streams_uni")).toBe(false);
			expect(peer.has("connection_close")).toBe(false);
			session.close();
		});

		test("refused streams do not leak connection flow-control credit", async () => {
			// Tight connection window (300B). Each refused stream's bytes advance the
			// connection recv offset; if they aren't also counted as consumed, the
			// advertised window never replenishes and the peer is wrongly starved /
			// eventually tripped into a 1002 flow-control close.
			const { session, peer } = connect({ maxData: 300n });
			await session.ready;
			peer.send({ type: "transport_parameters", params: peerParams() });

			await session.incomingUnidirectionalStreams.cancel();

			// Five distinct refused uni streams carrying 500B total — well past the 300B
			// window. With correct accounting the window keeps pace (MAX_DATA is emitted)
			// and the session stays healthy; the buggy refuse path froze `consumed` and
			// closed with a spurious flow-control error by the 4th stream.
			for (let i = 0n; i < 5n; i++) {
				peer.send({
					type: "stream",
					id: Stream.Id.create(i, Stream.Dir.Uni, true),
					data: new Uint8Array(100),
					fin: false,
				});
			}
			peer.send({ type: "ping_request", sequence: 1n });
			await waitFor(() => peer.has("ping_response"));

			await settle();
			expect(rejections).toEqual([]);
			expect(peer.has("connection_close")).toBe(false);
			// The connection window advanced, proving refused bytes were credited back.
			expect(peer.has("max_data")).toBe(true);
			session.close();
		});
	});

	describe("close threads its reason into blocked Credit.claim() waiters", () => {
		test("a uni stream blocked on stream-count credit rejects with the graceful close reason", async () => {
			const { session, peer } = connect();
			await session.ready;
			// Peer grants zero uni stream-count credit, so createUnidirectionalStream parks on claim().
			peer.send({ type: "transport_parameters", params: peerParams({ initialMaxStreamsUni: 0n }) });
			peer.send({ type: "ping_request", sequence: 1n });
			await waitFor(() => peer.has("ping_response"));

			const created = settleTo(session.createUnidirectionalStream());
			await flushMicrotasks(); // let the call reach its parked claim()

			session.close({ closeCode: 42, reason: "bye" });

			const err = await created;
			expect(err).toBeInstanceOf(Error);
			expect((err as Error).message).toBe("Connection closed: 42 bye");
		});

		test("a bidi stream blocked on stream-count credit rejects with a CONNECTION_CLOSE frame's reason", async () => {
			const { session, peer } = connect();
			await session.ready;
			peer.send({ type: "transport_parameters", params: peerParams({ initialMaxStreamsBidi: 0n }) });
			peer.send({ type: "ping_request", sequence: 1n });
			await waitFor(() => peer.has("ping_response"));

			const created = settleTo(session.createBidirectionalStream());
			await flushMicrotasks();

			// The peer aborts the connection (CONNECTION_CLOSE / 0x1c); the frame's
			// code/reason must reach the waiter.
			peer.send({ type: "connection_close", code: VarInt.from(7n), reason: "peer gone" });

			const err = await created;
			expect(err).toBeInstanceOf(Error);
			expect((err as Error).message).toBe("Connection closed: 7 peer gone");
		});

		test("a stream write blocked on send credit rejects with the close reason", async () => {
			// Tiny per-stream send window: the first chunk drains it, the next write parks.
			const { session, peer } = connect();
			await session.ready;
			peer.send({ type: "transport_parameters", params: peerParams({ initialMaxStreamDataUni: 5n }) });

			const writable = await session.createUnidirectionalStream();
			const writer = writable.getWriter();
			const wrote = settleTo(writer.write(new Uint8Array(8)));

			// The first 5 bytes flush to the wire, so the write is now parked on the remaining 3.
			await waitFor(() => peer.has("stream"));

			session.close({ closeCode: 9, reason: "credit gone" });

			const err = await wrote;
			expect(err).toBeInstanceOf(Error);
			expect((err as Error).message).toBe("Connection closed: 9 credit gone");
		});

		test("a blocked claim rejects with the reason from a WebSocket-level close", async () => {
			const { session, peer } = connect();
			await session.ready;
			peer.send({ type: "transport_parameters", params: peerParams({ initialMaxStreamsUni: 0n }) });
			peer.send({ type: "ping_request", sequence: 1n });
			await waitFor(() => peer.has("ping_response"));

			const created = settleTo(session.createUnidirectionalStream());
			await flushMicrotasks();

			// The transport closes underneath the session (no CONNECTION_CLOSE frame).
			peer.close({ closeCode: 1001, reason: "going away" });

			const err = await created;
			expect(err).toBeInstanceOf(Error);
			expect((err as Error).message).toBe("Connection closed: 1001 going away");
		});
	});

	describe("stream count credit", () => {
		for (const [name, create] of [
			["unidirectional", (session: Session) => session.createUnidirectionalStream({ waitUntilAvailable: false })],
			["bidirectional", (session: Session) => session.createBidirectionalStream({ waitUntilAvailable: false })],
		] satisfies ReadonlyArray<readonly [string, (session: Session) => Promise<unknown>]>) {
			test(`${name} creation rejects when waiting is disabled and no credit is available`, async () => {
				const { session, peer } = connect();
				await session.ready;
				peer.send({
					type: "transport_parameters",
					params: peerParams({ initialMaxStreamsBidi: 0n, initialMaxStreamsUni: 0n }),
				});
				peer.send({ type: "ping_request", sequence: 1n });
				await waitFor(() => peer.has("ping_response"));

				const err = await settleTo(create(session) as Promise<unknown>);
				expect(err).toBeInstanceOf(DOMException);
				expect((err as DOMException).name).toBe("QuotaExceededError");
				session.close();
			});
		}
	});

	test("createBidirectionalStream on an already-closed session rejects with the descriptive reason", async () => {
		const { session } = connect();
		await session.ready;

		// Graceful app-initiated close leaves #closeReason unset, so the synchronous
		// already-closed throw must fall back to #closed's "Connection closed: <code> <reason>",
		// not a generic "Connection closed".
		session.close({ closeCode: 5, reason: "done" });

		const err = await settleTo(session.createBidirectionalStream());
		expect(err).toBeInstanceOf(Error);
		expect((err as Error).message).toBe("Connection closed: 5 done");
	});
});

/** Hand `Session.accept` a scripted socket, standing in for one a host handed us
 *  after an HTTP upgrade. The subprotocol is already negotiated at this point, so
 *  the peer reports it rather than the session advertising it. */
function accept(options?: { config?: Config; protocol?: string }): { session: Session; peer: FakePeer } {
	const peer = new FakePeer("wss://example/test", { protocol: options?.protocol });
	const session = Session.accept(peer as unknown as WebSocketStreamLike, {
		// Idle timer off so a stray interval can't interfere with the test.
		config: { maxIdleTimeout: 0n, ...options?.config },
	});
	return { session, peer };
}

/** The first STREAM frame the session put on the wire. */
async function firstStreamId(peer: FakePeer): Promise<Stream.Id> {
	await waitFor(() => peer.has("stream"));
	return (peer.received().find((f) => f.type === "stream") as Frame.Data).id;
}

describe("Session.accept (server role)", () => {
	test("streams we open are server-initiated", async () => {
		// The whole point of the role: a server minting client-initiated ids would
		// collide with the client's own streams.
		const { session, peer } = accept();
		await session.ready;
		peer.send({ type: "transport_parameters", params: peerParams() });

		const writable = await session.createUnidirectionalStream();
		await writable.getWriter().write(new Uint8Array([1]));

		const id = await firstStreamId(peer);
		expect(id.serverInitiated).toBe(true);
		expect(id.dir).toBe(Stream.Dir.Uni);
		session.close();
	});

	test("bidi streams we open are server-initiated", async () => {
		const { session, peer } = accept();
		await session.ready;
		peer.send({ type: "transport_parameters", params: peerParams() });

		const stream = await session.createBidirectionalStream();
		await stream.writable.getWriter().write(new Uint8Array([1]));

		const id = await firstStreamId(peer);
		expect(id.serverInitiated).toBe(true);
		expect(id.dir).toBe(Stream.Dir.Bi);
		session.close();
	});

	test("a client-initiated stream arrives as an incoming stream", async () => {
		const { session, peer } = accept();
		await session.ready;
		peer.send({ type: "transport_parameters", params: peerParams() });

		// Client-initiated (isServer: false) — the mirror of what a client session
		// accepts, and what a client session would reject as a violation.
		peer.send({
			type: "stream",
			id: Stream.Id.create(0n, Stream.Dir.Uni, false),
			data: new Uint8Array([7, 8, 9]),
			fin: true,
		});

		const reader = session.incomingUnidirectionalStreams.getReader();
		const { value: incoming } = await reader.read();
		const { value } = await (incoming as ReadableStream<Uint8Array>).getReader().read();
		expect(value).toEqual(new Uint8Array([7, 8, 9]));
		reader.releaseLock();
		session.close();
	});

	test("a peer using our own role's stream ids is a protocol violation", async () => {
		const { session, peer } = accept();
		await session.ready;
		peer.send({ type: "transport_parameters", params: peerParams() });

		// Only the server may open server-initiated uni streams; a client sending
		// one is either confused or spoofing our side of the id space.
		peer.send({
			type: "stream",
			id: Stream.Id.create(0n, Stream.Dir.Uni, true),
			data: new Uint8Array([1]),
			fin: false,
		});

		await waitFor(() => peer.has("connection_close"));
		expect(sentCloseCode(peer)).toBe(1002);
		await expectSessionFailure(session);
	});

	test("ArrayBuffer chunks decode on a transport we were handed directly", async () => {
		// `openWebSocketStream` normalizes the native API's ArrayBuffer chunks, but
		// accept() gets the transport as-is — and Chromium's WebSocketStream yields
		// ArrayBuffer. Without normalization in the read loop this throws
		// "Expected ArrayBuffer for the first argument" out of the varint decoder
		// and the session never opens a stream.
		const { session, peer } = accept();
		await session.ready;
		peer.sendArrayBuffer({ type: "transport_parameters", params: peerParams() });

		// Decoding the params is what grants the stream-count credit this claims.
		const writable = await session.createUnidirectionalStream();
		await writable.getWriter().write(new Uint8Array([1]));
		expect((await firstStreamId(peer)).serverInitiated).toBe(true);
		session.close();
	});

	test("the wire format comes from the socket's negotiated subprotocol", async () => {
		const { session, peer } = accept({ protocol: "qmux-01.moq-lite-04" });
		await session.ready;
		expect(session.protocol).toBe("moq-lite-04");
		// A QMux draft was negotiated, so we owe the peer our parameters.
		await waitFor(() => peer.has("transport_parameters"));
		session.close();
	});

	test("the protocol option stands in for a socket that doesn't report one", async () => {
		// Without the override this negotiates the legacy `webtransport` wire format
		// and misreads every QMux frame the peer sends.
		const peer = new FakePeer("wss://example/test", { protocol: "" });
		const session = Session.accept(peer as unknown as WebSocketStreamLike, {
			config: { maxIdleTimeout: 0n },
			protocol: "qmux-01.moq-lite-04",
		});
		await session.ready;
		expect(session.protocol).toBe("moq-lite-04");
		await waitFor(() => peer.has("transport_parameters"));
		session.close();
	});

	test("a plain WebSocket is adopted, not just a WebSocketStream", async () => {
		// What Deno.upgradeWebSocket / `ws` actually hand back.
		const ws = new FakeServerSocket("wss://example/test", "qmux-01");
		const session = Session.accept(ws, { config: { maxIdleTimeout: 0n } });
		await session.ready;

		await waitFor(() => ws.sent.length > 0);
		const [params] = Frame.decodeRecord(ws.sent[0] as Uint8Array);
		expect(params.type).toBe("transport_parameters");
		session.close();
	});
});

// STREAM frame sizing. What we accept is bounded by the `max_record_size` we
// advertised (enforced on the record, not on the frame inside it). What we send
// also keeps the compatibility ceiling required by released receivers.
describe("STREAM frame size", () => {
	afterEach(() => {
		if (ORIGINAL_WSS === undefined) {
			delete (globalThis as { WebSocketStream?: unknown }).WebSocketStream;
		} else {
			(globalThis as { WebSocketStream?: unknown }).WebSocketStream = ORIGINAL_WSS;
		}
	});

	/** Read one incoming uni stream to completion. */
	async function readIncomingUni(session: Session): Promise<Uint8Array> {
		const incoming = await session.incomingUnidirectionalStreams.getReader().read();
		if (!incoming.value) throw new Error("expected an incoming stream");
		const reader = incoming.value.getReader();
		const chunks: Uint8Array[] = [];
		while (true) {
			const { value, done } = await reader.read();
			if (done) break;
			chunks.push(value);
		}
		const out = new Uint8Array(chunks.reduce((n, c) => n + c.byteLength, 0));
		let offset = 0;
		for (const chunk of chunks) {
			out.set(chunk, offset);
			offset += chunk.byteLength;
		}
		return out;
	}

	test("a record-sized STREAM frame is delivered", async () => {
		// A 5-byte STREAM header plus 16377 payload bytes is a record of exactly the
		// max_record_size we advertised: refusing it refuses the very size the
		// handshake invited. A peer chunking at any other header budget — an older
		// release, a third-party stack — lands somewhere in this range too.
		const { session, peer } = connect();
		await session.ready;
		peer.send({ type: "transport_parameters", params: peerParams() });

		const id = Stream.Id.create(0n, Stream.Dir.Uni, true);
		const data = new Uint8Array(Number(DEFAULT_MAX_RECORD_SIZE) - 5).fill(0x5a);
		const frame: Frame.Data = { type: "stream", id, offset: 0n, data, fin: true };
		expect(Frame.encode(frame, "qmux-01").byteLength).toBe(Number(DEFAULT_MAX_RECORD_SIZE));
		peer.send(frame);

		expect(await readIncomingUni(session)).toEqual(data);
		session.close();
	});

	test("qmux-00 delivers a frame of exactly max_frame_size", async () => {
		// draft-00 §5.2 bounds the whole frame, header included, so a 16384-byte
		// frame is legal — and the parameter may only ever be raised.
		const { session, peer } = accept({ protocol: "qmux-00" });
		await session.ready;

		const id = Stream.Id.create(0n, Stream.Dir.Uni, false);
		const data = new Uint8Array(Frame.MAX_FRAME_SIZE - 5).fill(0x5a);
		const frame = Frame.encode({ type: "stream", id, offset: 0n, data, fin: true }, "qmux-00");
		expect(frame.byteLength).toBe(Frame.MAX_FRAME_SIZE);
		peer.sendRaw(frame);

		expect(await readIncomingUni(session)).toEqual(data);
		session.close();
	});

	test("a qmux-00 frame over max_frame_size closes the session", async () => {
		// One byte past the limit is a frame-size violation, which draft-00 §5.2
		// requires closing the connection over.
		const { session, peer } = accept({ protocol: "qmux-00" });
		await session.ready;

		const id = Stream.Id.create(0n, Stream.Dir.Uni, false);
		const data = new Uint8Array(Frame.MAX_FRAME_SIZE - 4).fill(0x5a);
		const frame = Frame.encode({ type: "stream", id, offset: 0n, data, fin: true }, "qmux-00");
		expect(frame.byteLength).toBe(Frame.MAX_FRAME_SIZE + 1);
		peer.sendRaw(frame);

		const err = await expectSessionFailure(session);
		expect((err.cause as Error).message).toContain("max_frame_size");
		await waitFor(() => sentCloseCode(peer) !== undefined);
		expect(sentCloseCode(peer)).toBe(1002);
	});

	test("the legacy binding delivers a full-size frame", async () => {
		// No record layer here, so the message is the frame; these bytes are
		// unchanged across every release of this package.
		const { session, peer } = accept({ protocol: "webtransport" });
		await session.ready;

		const id = Stream.Id.create(0n, Stream.Dir.Uni, false);
		const data = new Uint8Array(Frame.MAX_FRAME_SIZE - 2).fill(0x5a);
		peer.sendRaw(Frame.encode({ type: "stream", id, data, fin: true }, "webtransport"));

		expect(await readIncomingUni(session)).toEqual(data);
		session.close();
	});

	test("a record over max_record_size closes the session", async () => {
		// The record is the limit a peer can actually derive from the handshake, so
		// it is the one worth enforcing — and a record too large to parse is a
		// connection-level violation.
		const { session, peer } = connect();
		await session.ready;
		peer.send({ type: "transport_parameters", params: peerParams() });

		peer.sendRaw(new Uint8Array(Number(DEFAULT_MAX_RECORD_SIZE) + 1));

		const err = await expectSessionFailure(session);
		expect((err.cause as Error).message).toContain("max_record_size");
		await waitFor(() => sentCloseCode(peer) !== undefined);
		expect(sentCloseCode(peer)).toBe(1002);
	});

	test("we keep STREAM payloads within the released-receiver ceiling", async () => {
		const { session, peer } = connect();
		await session.ready;
		peer.send({ type: "transport_parameters", params: peerParams() });

		const writable = await session.createUnidirectionalStream();
		await writable.getWriter().write(new Uint8Array(Number(DEFAULT_MAX_RECORD_SIZE) * 2).fill(0x5a));

		await waitFor(() => peer.has("stream"));
		const stream = peer.received().find((f) => f.type === "stream") as Frame.Data;
		expect(stream.data.byteLength).toBe(Frame.MAX_FRAME_PAYLOAD);
		session.close();
	});

	test("a peer advertising the largest max_record_size can still be written to", async () => {
		// max_record_size is a varint, so 2^62-1 is legal — and is not a value
		// `number` holds exactly, so the budget has to stay a bigint.
		const { session, peer } = connect();
		await session.ready;
		peer.send({ type: "transport_parameters", params: peerParams({ maxRecordSize: VarInt.MAX }) });

		const writable = await session.createUnidirectionalStream();
		const data = new Uint8Array(1024).fill(0x5a);
		await writable.getWriter().write(data);

		await waitFor(() => peer.has("stream"));
		const stream = peer.received().find((f) => f.type === "stream") as Frame.Data;
		expect(stream.data).toEqual(data);
		session.close();
	});

	test("a larger peer record limit does not bypass the compatibility ceiling", async () => {
		const maxRecordSize = 32_768n;
		const { session, peer } = connect();
		await session.ready;
		peer.send({ type: "transport_parameters", params: peerParams({ maxRecordSize }) });

		const writable = await session.createUnidirectionalStream();
		await writable.getWriter().write(new Uint8Array(Number(maxRecordSize) * 2).fill(0x5a));

		await waitFor(() => peer.has("stream"));
		const stream = peer.received().find((f) => f.type === "stream") as Frame.Data;
		expect(stream.data.byteLength).toBe(Frame.MAX_FRAME_PAYLOAD);
		session.close();
	});
});

type SendSink = "outgoing bidi" | "outgoing uni" | "incoming bidi";
type CreditWait = "stream" | "connection";

/** Open a send half of the given kind and return it with its stream id. */
async function openSendStream(
	session: Session,
	peer: FakePeer,
	sink: SendSink,
): Promise<{ writable: WritableStream<Uint8Array>; id: Stream.Id }> {
	if (sink === "outgoing uni") {
		return {
			writable: await session.createUnidirectionalStream(),
			id: Stream.Id.create(0n, Stream.Dir.Uni, false),
		};
	}
	if (sink === "outgoing bidi") {
		const { writable } = await session.createBidirectionalStream();
		return { writable, id: Stream.Id.create(0n, Stream.Dir.Bi, false) };
	}
	const id = Stream.Id.create(0n, Stream.Dir.Bi, true);
	peer.send({ type: "stream", id, offset: 0n, data: new Uint8Array([9]), fin: false });
	const reader = session.incomingBidirectionalStreams.getReader();
	const { value } = await reader.read();
	reader.releaseLock();
	return { writable: (value as WebTransportBidirectionalStream).writable, id };
}

/** The STREAM and RESET_STREAM frames the session sent on `id`, in wire order. */
function sendFrames(peer: FakePeer, id: Stream.Id): Array<Frame.Data | Frame.ResetStream> {
	return peer
		.received()
		.filter(
			(f): f is Frame.Data | Frame.ResetStream =>
				(f.type === "stream" || f.type === "reset_stream") && f.id.value.value === id.value.value,
		);
}

/** Round-trip a ping, then let any frame queued behind it reach the wire. */
async function drain(peer: FakePeer, sequence: bigint) {
	peer.send({ type: "ping_request", sequence });
	await peer.waitForFrame((f) => f.type === "ping_response" && f.sequence === sequence);
	await settle();
}

describe("cancelling a send stream", () => {
	afterEach(() => {
		if (ORIGINAL_WSS === undefined) {
			delete (globalThis as { WebSocketStream?: unknown }).WebSocketStream;
		} else {
			(globalThis as { WebSocketStream?: unknown }).WebSocketStream = ORIGINAL_WSS;
		}
	});

	const sinks: SendSink[] = ["outgoing bidi", "outgoing uni", "incoming bidi"];
	const waits: CreditWait[] = ["stream", "connection"];
	const cases = sinks.flatMap((sink) => waits.map((wait) => [sink, wait] as const));

	/** A 4-byte write that sends 2 bytes, then parks waiting for `wait` credit. */
	async function blockedWrite(sink: SendSink, wait: CreditWait) {
		const window = (kind: CreditWait) => (kind === wait ? 2n : 100_000n);
		const { session, peer } = connect();
		await session.ready;
		peer.send({
			type: "transport_parameters",
			params: peerParams({
				initialMaxData: window("connection"),
				initialMaxStreamDataBidiLocal: window("stream"),
				initialMaxStreamDataBidiRemote: window("stream"),
				initialMaxStreamDataUni: window("stream"),
			}),
		});
		const { writable, id } = await openSendStream(session, peer, sink);
		const writer = writable.getWriter();
		const write = settleTo(writer.write(new Uint8Array([1, 2, 3, 4])));
		await peer.waitForFrame((f) => f.type === "stream" && f.id.value.value === id.value.value);
		await flushMicrotasks();
		return { session, peer, writer, write, id };
	}

	/** Grant more credit than the write needs, then check the stream ended in
	 *  one RESET_STREAM whose final size counts the 2 bytes sent before it. */
	async function expectOneReset(peer: FakePeer, id: Stream.Id) {
		peer.send({ type: "max_data", max: 1_000_000n });
		peer.send({ type: "max_stream_data", id, max: 1_000_000n });
		await drain(peer, 1n);

		const frames = sendFrames(peer, id);
		const resets = frames.filter((f) => f.type === "reset_stream");
		expect(resets.length).toBe(1);
		expect(frames.at(-1)?.type).toBe("reset_stream");
		expect((resets[0] as Frame.ResetStream).finalSize).toBe(2n);
		const sent = frames
			.filter((f) => f.type === "stream")
			.reduce((n, f) => n + (f as Frame.Data).data.byteLength, 0);
		expect(sent).toBe(2);
	}

	test.each(cases)("%s: writer.abort() rejects a write waiting for %s credit", async (sink, wait) => {
		const { session, peer, writer, write, id } = await blockedWrite(sink, wait);

		const reason = new StreamError(7, "RESET_STREAM");
		const abort = settleTo(writer.abort(reason));
		expect(await write).toBe(reason);
		expect(await abort).toBeUndefined();

		await expectOneReset(peer, id);
		expect((sendFrames(peer, id).at(-1) as Frame.ResetStream).code.value).toBe(7n);
		session.close();
	});

	test.each(cases)("%s: STOP_SENDING rejects a write waiting for %s credit", async (sink, wait) => {
		const { session, peer, write, id } = await blockedWrite(sink, wait);

		peer.send({ type: "stop_sending", id, code: VarInt.from(5) });
		const err = await write;
		expect(err).toBeInstanceOf(StreamError);
		expect((err as StreamError).streamErrorCode).toBe(5);

		await expectOneReset(peer, id);
		session.close();
	});

	test("STOP_SENDING racing writer.abort() sends one RESET_STREAM", async () => {
		const { session, peer } = connect();
		await session.ready;
		peer.send({ type: "transport_parameters", params: peerParams() });
		const { writable, id } = await openSendStream(session, peer, "outgoing uni");
		await waitFor(() => peer.has("transport_parameters"));

		// Hold the write in the socket so STOP_SENDING arrives after the local abort's reset.
		peer.blockWrites();
		const writer = writable.getWriter();
		const write = settleTo(writer.write(new Uint8Array([1, 2, 3])));
		await flushMicrotasks();
		const abort = settleTo(writer.abort(new Error("cancel")));
		peer.send({ type: "stop_sending", id, code: VarInt.from(5) });
		peer.send({ type: "ping_request", sequence: 1n });
		await flushMicrotasks();
		peer.unblockWrites();

		await write;
		expect(await abort).toBeUndefined();
		await drain(peer, 2n);
		const resets = sendFrames(peer, id).filter((f) => f.type === "reset_stream");
		expect(resets.length).toBe(1);
		expect((resets[0] as Frame.ResetStream).finalSize).toBe(3n);
		session.close();
	});

	test("aborting a multi-frame write mid-socket-write keeps connection credit spent", async () => {
		const maxData = 30_000n;
		const { session, peer } = connect();
		await session.ready;
		peer.send({ type: "transport_parameters", params: peerParams({ initialMaxData: maxData }) });
		const first = await openSendStream(session, peer, "outgoing uni");
		await waitFor(() => peer.has("transport_parameters"));

		// The first frame sits in the socket write when the stream resets.
		peer.blockWrites();
		const writer = first.writable.getWriter();
		const write = settleTo(writer.write(new Uint8Array(20_000)));
		await flushMicrotasks();
		const abort = settleTo(writer.abort(new Error("cancel")));
		peer.unblockWrites();
		expect(await write).toBeInstanceOf(Error);
		await abort;

		// A later stream may send only what the reset stream left of MAX_DATA.
		const second = (await session.createUnidirectionalStream()).getWriter();
		void settleTo(second.write(new Uint8Array(Number(maxData))));
		await drain(peer, 1n);
		const secondId = Stream.Id.create(1n, Stream.Dir.Uni, false);
		const bytes = (id: Stream.Id) =>
			sendFrames(peer, id)
				.filter((f) => f.type === "stream")
				.reduce((n, f) => n + BigInt((f as Frame.Data).data.byteLength), 0n);
		const reset = sendFrames(peer, first.id).find((f) => f.type === "reset_stream") as Frame.ResetStream;
		expect(reset.finalSize).toBe(bytes(first.id));
		expect(reset.finalSize + bytes(secondId)).toBe(maxData);
		session.close();
	});

	test("writer.abort() after close() drops the queued FIN and resets", async () => {
		const { session, peer } = connect();
		await session.ready;
		peer.send({ type: "transport_parameters", params: peerParams() });
		const { writable, id } = await openSendStream(session, peer, "outgoing uni");
		await waitFor(() => peer.has("transport_parameters"));

		// Hold the data frame in the socket so the FIN waits in the scheduler.
		peer.blockWrites();
		const writer = writable.getWriter();
		const write = settleTo(writer.write(new Uint8Array([1, 2, 3])));
		const close = settleTo(writer.close());
		await flushMicrotasks();
		const abort = settleTo(writer.abort(new Error("cancel")));
		peer.unblockWrites();

		await write;
		expect(await close).toBeInstanceOf(Error);
		expect(await abort).toBeUndefined();
		await drain(peer, 1n);
		const frames = sendFrames(peer, id);
		expect(frames.map((f) => f.type)).toEqual(["stream", "reset_stream"]);
		expect((frames[0] as Frame.Data).fin).toBe(false);
		expect((frames[1] as Frame.ResetStream).finalSize).toBe(3n);
		session.close();
	});

	test("STOP_SENDING during a frame's socket write counts it in the final size", async () => {
		const { session, peer } = connect();
		await session.ready;
		peer.send({ type: "transport_parameters", params: peerParams() });
		const { writable, id } = await openSendStream(session, peer, "outgoing uni");
		await waitFor(() => peer.has("transport_parameters"));

		peer.blockWrites();
		const writer = writable.getWriter();
		const write = settleTo(writer.write(new Uint8Array([1, 2, 3])));
		await flushMicrotasks();
		peer.send({ type: "stop_sending", id, code: VarInt.from(5) });
		peer.send({ type: "ping_request", sequence: 1n });
		await flushMicrotasks();
		peer.unblockWrites();

		await write;
		await drain(peer, 2n);
		const frames = sendFrames(peer, id);
		expect(frames.map((f) => f.type)).toEqual(["stream", "reset_stream"]);
		expect((frames[1] as Frame.ResetStream).finalSize).toBe(3n);
		session.close();
	});
});
