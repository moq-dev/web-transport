import { beforeAll, expect, test } from "bun:test";
import { createSocket } from "node:dgram";
import { join } from "node:path";
import napi from "../napi.cjs";
import Session, { install, Server, WebTransportError } from "../src/index.ts";

let url: string;
let pem: Buffer;
let peerExecutable: string;

// The peer of each client session, in connect order.
const accepted: Session[] = [];
const waiters: ((session: Session) => void)[] = [];

beforeAll(async () => {
	// One PEM holding both the certificate and its key; the server reads each block out of it.
	const certificate = Bun.spawnSync(
		[
			"openssl",
			"req",
			"-x509",
			"-newkey",
			"ec",
			"-pkeyopt",
			"ec_paramgen_curve:prime256v1",
			"-nodes",
			"-days",
			"1",
			"-subj",
			"/CN=localhost",
			"-keyout",
			"-",
		],
		{ stderr: "pipe" },
	);
	if (!certificate.success) throw new Error(`openssl failed: ${certificate.stderr}`);
	pem = certificate.stdout;
	const metadata = Bun.spawnSync(["cargo", "metadata", "--no-deps", "--format-version", "1"]);
	if (!metadata.success) throw new Error(`cargo metadata failed: ${metadata.stderr}`);
	peerExecutable = join(
		JSON.parse(metadata.stdout.toString()).target_directory,
		"debug",
		"examples",
		`session-peer${process.platform === "win32" ? ".exe" : ""}`,
	);

	const server = Server.bind("127.0.0.1:0", pem, pem);
	url = `https://127.0.0.1:${server.localAddress.port}`;

	void (async () => {
		for (;;) {
			const request = await server.accept();
			if (!request) return;
			const session = await request.ok();
			const waiter = waiters.shift();
			if (waiter) waiter(session);
			else accepted.push(session);
		}
	})();
});

async function connect(): Promise<{ client: Session; peer: Session }> {
	const client = new Session(url, { serverCertificateDisableVerify: true });
	await client.ready;
	const peer = accepted.shift() ?? (await new Promise<Session>((resolve) => waiters.push(resolve)));
	return { client, peer };
}

async function rejection(promise: Promise<unknown>): Promise<WebTransportError> {
	const err = await promise.then(
		() => {
			throw new Error("expected a rejection");
		},
		(err: unknown) => err,
	);
	expect(err).toBeInstanceOf(WebTransportError);
	expect(err).toBeInstanceOf(DOMException);
	expect((err as WebTransportError).name).toBe("WebTransportError");
	return err as WebTransportError;
}

test("install() defines WebTransportError alongside WebTransport", () => {
	const global = globalThis as { WebTransport?: unknown; WebTransportError?: unknown };
	try {
		expect(install()).toBe(true);
		expect(global.WebTransport).toBe(Session);
		expect(global.WebTransportError).toBe(WebTransportError);
	} finally {
		delete global.WebTransport;
		delete global.WebTransportError;
	}
});

test("disabling verification while pinning certificate hashes throws from the constructor", () => {
	const hash = { algorithm: "sha-256", value: new Uint8Array(32) };
	expect(() => new Session(url, { serverCertificateDisableVerify: true, serverCertificateHashes: [hash] })).toThrow(
		"serverCertificateDisableVerify and serverCertificateHashes cannot be used together",
	);
});

test("a failed TLS connection rejects ready and closed with a session error", async () => {
	// The loopback server has a self-signed certificate, which system roots reject.
	const client = new Session(url);
	const closed = rejection(client.closed);
	const ready = await rejection(client.ready);
	expect(ready.source).toBe("session");
	expect(ready.streamErrorCode).toBeNull();
	expect(await closed).toBe(ready);
});

for (const cancel of [false, true]) {
	test(`getStats rejects and reliability stays pending after a ${cancel ? "close while connecting" : "failed connection"}`, async () => {
		// The loopback's self-signed certificate fails verification. A close while connecting targets a
		// silent socket, so it must settle without waiting for a handshake that never completes.
		const silent = cancel ? createSocket("udp4") : undefined;
		try {
			let target = url;
			if (silent) {
				await new Promise<void>((resolve) => silent.bind(0, "127.0.0.1", resolve));
				target = `https://127.0.0.1:${silent.address().port}`;
			}
			const client = new Session(target, { serverCertificateDisableVerify: cancel, idleTimeout: 1000 });
			expect(client.reliability).toBe("pending");
			const stats = client.getStats().then(
				() => {
					throw new Error("expected a rejection");
				},
				(err: unknown) => err,
			);
			if (cancel) {
				client.close({ closeCode: 7, reason: "cancel" });
				expect(await client.closed).toEqual({ closeCode: 7, reason: "cancel" });
			}
			const err = await stats;
			expect(err).toBeInstanceOf(DOMException);
			expect((err as DOMException).name).toBe("InvalidStateError");
			expect(client.reliability).toBe("pending");
		} finally {
			await new Promise<void>((resolve) => (silent ? silent.close(resolve) : resolve()));
		}
	});
}

test("getStats reports QUIC counters while open and after a graceful close", async () => {
	const client = new Session(url, { serverCertificateDisableVerify: true });
	expect(client.reliability).toBe("pending");
	const early = client.getStats();
	await client.ready;
	const peer = accepted.shift() ?? (await new Promise<Session>((resolve) => waiters.push(resolve)));
	expect(client.reliability).toBe("supports-unreliable");
	expect(peer.reliability).toBe("supports-unreliable");

	for (const stats of [await early, await client.getStats(), await peer.getStats()]) {
		expect(stats.datagrams).toEqual({});
		expect(stats.packetsSent).toBeGreaterThan(0);
		expect(stats.packetsLost).toBeTypeOf("number");
		expect(stats.smoothedRtt).toBeGreaterThan(0);
		expect(stats.minRtt).toBeGreaterThan(0);
		expect(stats.minRtt).toBeLessThanOrEqual(stats.smoothedRtt ?? 0);
		// UDP datagrams and their byte totals don't match the spec's QUIC packet and payload counters.
		expect(stats.packetsReceived).toBeUndefined();
		expect(stats.bytesSent).toBeUndefined();
	}

	const before = (await client.getStats()).packetsSent ?? 0;
	client.close();
	await client.closed;
	const after = await client.getStats();
	expect(after.packetsSent).toBeGreaterThanOrEqual(before);
	expect(after.smoothedRtt).toBeGreaterThan(0);
});

test("local and peer closes preserve nonzero application codes and reasons", async () => {
	const { client, peer } = await connect();
	const info = { closeCode: 42, reason: "done" };
	client.close(info);
	client.close({ closeCode: 43, reason: "ignored" });
	expect(await client.closed).toEqual(info);
	expect(await peer.closed).toEqual(info);
});

for (const side of ["client", "server"] as const) {
	for (const mode of ["failure", "orderly", "application"] as const) {
		test(`${mode === "failure" ? "an underlying connection failure rejects" : `${mode} capsule-free shutdown resolves`} the ${side} Session.closed`, async () => {
			const child = Bun.spawn([peerExecutable, ...(side === "server" ? [url] : [])], {
				env: {
					...process.env,
					WEB_TRANSPORT_TEST_PEM: pem.toString(),
					WEB_TRANSPORT_TEST_ORDERLY_CLOSE: mode === "orderly" ? "1" : undefined,
					WEB_TRANSPORT_TEST_WT_CLOSE: mode === "application" ? "1" : undefined,
				},
				stdin: "pipe",
				stdout: "pipe",
				stderr: "pipe",
			});
			let session: Session | undefined;
			try {
				if (side === "client") {
					const { value } = await child.stdout.getReader().read();
					if (!value) throw new Error("peer did not print its address");
					session = new Session(new TextDecoder().decode(value).trim(), {
						serverCertificateDisableVerify: true,
					});
					await session.ready;
				} else {
					session = accepted.shift() ?? (await new Promise<Session>((resolve) => waiters.push(resolve)));
				}
				const closed = mode === "failure" ? rejection(session.closed) : session.closed;
				await session.datagrams.writable.getWriter().write(new Uint8Array([1]));
				if (mode === "orderly") expect(await closed).toEqual({ closeCode: 0, reason: "" });
				else if (mode === "application")
					expect(await closed).toEqual({ closeCode: 42, reason: "connection shutdown" });
				else {
					const err = (await closed) as WebTransportError;
					expect(err.source).toBe("session");
					expect(err.streamErrorCode).toBeNull();
					// A late local close must not turn an already observed failure into success.
					session.close();
					expect(await rejection(session.closed)).toBe(err);
				}
				child.stdin.end();
				expect(await child.exited).toBe(0);
				expect(await new Response(child.stderr).text()).toBe("");
			} finally {
				session?.close();
				child.kill();
				await child.exited;
			}
		});
	}
}

test("a peer's RESET_STREAM errors the reader with its code", async () => {
	const { client, peer } = await connect();

	const writer = (await peer.createUnidirectionalStream()).getWriter();
	await writer.write(new Uint8Array([1]));

	const { value: readable } = await client.incomingUnidirectionalStreams.getReader().read();
	if (!readable) throw new Error("no stream");
	const reader = readable.getReader();
	expect((await reader.read()).value).toEqual(new Uint8Array([1]));

	await writer.abort(new WebTransportError("cancel", { streamErrorCode: 7 }));

	const err = await rejection(reader.read());
	expect(err.source).toBe("stream");
	expect(err.streamErrorCode).toBe(7);
	expect((await rejection(reader.closed)).streamErrorCode).toBe(7);

	client.close();
});

test("a peer's STOP_SENDING errors the idle writer with its code", async () => {
	const { client, peer } = await connect();

	const stream = await client.createBidirectionalStream();
	const writer = stream.writable.getWriter();
	await writer.write(new Uint8Array([1]));

	const { value: bi } = await peer.incomingBidirectionalStreams.getReader().read();
	if (!bi) throw new Error("no stream");
	const reader = bi.readable.getReader();
	expect((await reader.read()).value).toEqual(new Uint8Array([1]));

	// A field-shaped reason carries its code too, as a library without this class would pass.
	await reader.cancel(Object.assign(new Error("stop"), { streamErrorCode: 9 }));

	// Nothing is written after the stop, so only the watcher can surface it.
	const err = await rejection(writer.closed);
	expect(err.source).toBe("stream");
	expect(err.streamErrorCode).toBe(9);
	expect((await rejection(writer.write(new Uint8Array([2])))).streamErrorCode).toBe(9);

	client.close();
});

test("a session close fails its streams and new streams with a session error", async () => {
	const { client, peer } = await connect();

	const stream = await client.createBidirectionalStream();
	const reader = stream.readable.getReader();
	const writer = stream.writable.getWriter();
	await writer.write(new Uint8Array([1]));
	await peer.incomingBidirectionalStreams.getReader().read();

	peer.close({ closeCode: 1, reason: "bye" });
	await client.closed;

	for (const err of [
		await rejection(reader.read()),
		await rejection(writer.closed),
		await rejection(client.createUnidirectionalStream()),
	]) {
		expect(err.source).toBe("session");
		expect(err.streamErrorCode).toBeNull();
	}
});

test("streamErrorCode is clamped like a WebIDL [Clamp] unsigned long", () => {
	const code = (streamErrorCode: number) => new WebTransportError("", { streamErrorCode }).streamErrorCode;
	expect(code(-1)).toBe(0);
	expect(code(2 ** 32)).toBe(0xffffffff);
	expect(code(2.5)).toBe(2);
	expect(code(3.5)).toBe(4);
	expect(code(Number.NaN)).toBe(0);
});

test("an abandoned writer still finishes its stream", async () => {
	const { client, peer } = await connect();

	// Leave nothing referencing the writable once this returns.
	await (async () => {
		const writer = (await client.createUnidirectionalStream()).getWriter();
		await writer.write(new Uint8Array([1]));
	})();

	const { value: readable } = await peer.incomingUnidirectionalStreams.getReader().read();
	if (!readable) throw new Error("no stream");
	const reader = readable.getReader();
	expect((await reader.read()).value).toEqual(new Uint8Array([1]));

	// Collecting the writable drops the native stream, which sends its implicit FIN. Finalizers
	// run between turns of the event loop, so collect until the FIN arrives.
	let done = false;
	const read = reader.read().then((result) => {
		done = result.done;
	});
	while (!done) {
		Bun.gc(true);
		await new Promise(setImmediate);
	}
	await read;

	client.close();
});

test("cancelling a pending read stops the peer with the requested code", async () => {
	const { client, peer } = await connect();
	try {
		const writer = (await peer.createUnidirectionalStream()).getWriter();
		await writer.write(new Uint8Array([1]));
		const { value: readable } = await client.incomingUnidirectionalStreams.getReader().read();
		if (!readable) throw new Error("no stream");
		const reader = readable.getReader();
		await reader.read();
		const read = reader.read();
		// Let the native call park before cancellation has to wake it.
		await new Promise(setImmediate);
		await reader.cancel(new WebTransportError("cancel", { streamErrorCode: 17 }));
		expect((await read).done).toBe(true);
		const err = await rejection(writer.closed);
		expect(err.source).toBe("stream");
		expect(err.streamErrorCode).toBe(17);
	} finally {
		client.close();
	}
});

test("concurrent read requests keep pulling through data and FIN", async () => {
	const { client, peer } = await connect();
	try {
		const writer = (await peer.createUnidirectionalStream()).getWriter();
		await writer.write(new Uint8Array([1]));
		const { value: readable } = await client.incomingUnidirectionalStreams.getReader().read();
		if (!readable) throw new Error("no stream");
		const reader = readable.getReader();
		expect((await reader.read()).value).toEqual(new Uint8Array([1]));
		const first = reader.read();
		const second = reader.read();
		await writer.write(new Uint8Array([2]));
		expect((await first).value).toEqual(new Uint8Array([2]));
		await writer.write(new Uint8Array([3]));
		expect((await second).value).toEqual(new Uint8Array([3]));
		await writer.close();
		expect((await reader.read()).done).toBe(true);
	} finally {
		client.close();
	}
});

test("native cancellation rejects pending and subsequent reads instead of reporting FIN", async () => {
	const client = await napi.NapiClient.withOptions({ serverCertificateDisableVerify: true }).connect(url);
	const peer = accepted.shift() ?? (await new Promise<Session>((resolve) => waiters.push(resolve)));
	try {
		const writer = (await peer.createUnidirectionalStream()).getWriter();
		const closed = rejection(writer.closed);
		await writer.write(new Uint8Array([1]));
		const recv = await client.acceptUni();
		await recv.read(65536);
		const pending = recv.read(65536).then(
			() => "unexpected FIN",
			(err: Error) => err.message,
		);
		await Bun.sleep(0);
		await recv.stop(17);
		expect(await pending).toBe("stream already closed");
		expect(
			await recv.read(65536).then(
				() => "unexpected FIN",
				(err: Error) => err.message,
			),
		).toBe("stream already closed");
		expect(((await closed) as WebTransportError).streamErrorCode).toBe(17);
	} finally {
		client.close(0, "done");
		await client.closed();
	}
});

test("native cancellation is idempotent after FIN and RESET_STREAM", async () => {
	for (const reset of [false, true]) {
		const client = await napi.NapiClient.withOptions({ serverCertificateDisableVerify: true }).connect(url);
		const peer = accepted.shift() ?? (await new Promise<Session>((resolve) => waiters.push(resolve)));
		try {
			const writer = (await peer.createUnidirectionalStream()).getWriter();
			await writer.write(new Uint8Array([1]));
			const recv = await client.acceptUni();
			await recv.read(65536);
			if (reset) await writer.abort(new WebTransportError("reset", { streamErrorCode: 7 }));
			else await writer.close();
			await recv.read(65536);
			await recv.stop(17);
			await recv.stop(17);
		} finally {
			client.close(0, "done");
			await client.closed();
		}
	}
});

test("an awaited read and pipe retain an active receiver through collection", async () => {
	for (const pipe of [false, true]) {
		const { client, peer } = await connect();
		try {
			const writer = (await peer.createUnidirectionalStream()).getWriter();
			await writer.write(new Uint8Array([1]));
			const started = Promise.withResolvers<void>();
			const result = (async () => {
				const { value: readable } = await client.incomingUnidirectionalStreams.getReader().read();
				if (!readable) throw new Error("no stream");
				if (pipe) {
					const observed = readable.pipeThrough(
						new TransformStream<Uint8Array, Uint8Array>({
							transform(chunk, controller) {
								started.resolve();
								controller.enqueue(chunk);
							},
						}),
					);
					return new Response(observed).arrayBuffer();
				}
				const reader = readable.getReader();
				await reader.read();
				started.resolve();
				return reader.read();
			})();
			// Force collection while only the consumer's pending result is retained.
			await started.promise;
			await new Promise(setImmediate);
			Bun.gc(true);
			await new Promise(setImmediate);
			await writer.write(new Uint8Array([2]));
			await writer.close();
			const value = await result;
			if (pipe) expect(new Uint8Array(value as ArrayBuffer)).toEqual(new Uint8Array([1, 2]));
			else expect((value as ReadableStreamReadResult<Uint8Array>).value).toEqual(new Uint8Array([2]));
		} finally {
			client.close();
		}
	}
});

test("Node retains an awaited read and pipe through collection", async () => {
	const child = Bun.spawn(["node", "--expose-gc", join(import.meta.dir, "fixtures/active-reader.ts"), url], {
		stdout: "pipe",
		stderr: "pipe",
	});
	let peer: Session | undefined;
	try {
		peer = accepted.shift() ?? (await new Promise<Session>((resolve) => waiters.push(resolve)));
		const datagrams = peer.datagrams.readable.getReader();
		for (let i = 0; i < 2; i++) {
			const writer = (await peer.createUnidirectionalStream()).getWriter();
			await writer.write(new Uint8Array([1]));
			await datagrams.read();
			await writer.write(new Uint8Array([2]));
			await writer.close();
		}
		expect(await child.exited).toBe(0);
		expect(await new Response(child.stderr).text()).toBe("");
	} finally {
		peer?.close();
		child.kill();
		await child.exited;
	}
});

// A server of its own, for tests that decide how each request is answered.
async function connecting(protocols?: string[], addr = "127.0.0.1:0") {
	const server = Server.bind(addr, pem, pem);
	const { host, port } = server.localAddress;
	const client = new Session(`https://${host.includes(":") ? `[${host}]` : host}:${port}`, {
		serverCertificateDisableVerify: true,
		protocols,
	});
	const request = await server.accept();
	if (!request) throw new Error("no request");
	return { server, client, request };
}

for (const host of ["127.0.0.1", "::1"]) {
	test(`localAddress reports an ephemeral ${host} bind while accepting and after close`, async () => {
		const server = Server.bind(host.includes(":") ? `[${host}]:0` : `${host}:0`, pem, pem);
		const address = server.localAddress;
		expect(address).toEqual({ host, port: expect.any(Number) });
		expect(address.port).toBeGreaterThan(0);
		const accepting = server.accept();
		// Let the native accept park while holding the server.
		await new Promise(setImmediate);
		expect(server.localAddress).toEqual(address);
		server.close();
		expect(await accepting).toBeNull();
		expect(server.localAddress).toEqual(address);
	});

	test(`remoteAddress identifies both peers over ${host}`, async () => {
		const { server, client, request } = await connecting(
			undefined,
			host.includes(":") ? `[${host}]:0` : `${host}:0`,
		);
		try {
			expect(client.remoteAddress).toBeUndefined();
			const remote = request.remoteAddress;
			expect(remote).toEqual({ host, port: expect.any(Number) });
			expect(remote.port).not.toBe(server.localAddress.port);
			const peer = await request.ok();
			await client.ready;
			expect(request.remoteAddress).toEqual(remote);
			expect(peer.remoteAddress).toEqual(remote);
			// The client's dual-stack socket reports an IPv4 server as an IPv4-mapped address.
			expect(client.remoteAddress?.host.replace("::ffff:", "")).toBe(host);
			expect(client.remoteAddress?.port).toBe(server.localAddress.port);

			client.close();
			await Promise.all([client.closed, peer.closed]);
			expect(peer.remoteAddress).toEqual(remote);
		} finally {
			client.close();
			server.close();
		}
	});
}

test("session.remoteAddress follows a connection migration while request.remoteAddress does not", async () => {
	const server = Server.bind("127.0.0.1:0", pem, pem);
	// Relay the client through one socket, then another, so the server sees its address change.
	const front = createSocket("udp4");
	const paths = [createSocket("udp4"), createSocket("udp4")];
	let client: Session | undefined;
	try {
		for (const socket of [front, ...paths]) {
			await new Promise<void>((resolve) => socket.bind(0, "127.0.0.1", resolve));
		}
		let [path] = paths;
		let clientPort = 0;
		front.on("message", (data, remote) => {
			clientPort = remote.port;
			path.send(data, server.localAddress.port, "127.0.0.1");
		});
		for (const socket of paths) socket.on("message", (data) => front.send(data, clientPort, "127.0.0.1"));

		client = new Session(`https://127.0.0.1:${front.address().port}`, { serverCertificateDisableVerify: true });
		const request = await server.accept();
		if (!request) throw new Error("no request");
		const peer = await request.ok();
		await client.ready;
		const before = { host: "127.0.0.1", port: paths[0].address().port };
		expect(peer.remoteAddress).toEqual(before);

		path = paths[1];
		const writer = (await client.createUnidirectionalStream()).getWriter();
		await writer.write(new Uint8Array([1]));
		await peer.incomingUnidirectionalStreams.getReader().read();
		expect(peer.remoteAddress).toEqual({ host: "127.0.0.1", port: paths[1].address().port });
		expect(request.remoteAddress).toEqual(before);

		client.close();
		await peer.closed;
	} finally {
		client?.close();
		server.close();
		for (const socket of [front, ...paths]) await new Promise<void>((resolve) => socket.close(resolve));
	}
});

test("a server reads the offered protocols in order and selects one", async () => {
	const { server, client, request } = await connecting(["first", "second"]);
	try {
		expect(request.protocols).toEqual(["first", "second"]);
		const peer = await request.ok({ protocol: "second" });
		await client.ready;
		expect(peer.protocol).toBe("second");
		expect(client.protocol).toBe("second");
		expect(request.protocols).toEqual(["first", "second"]);
	} finally {
		client.close();
		server.close();
	}
});

for (const [name, protocols, options] of [
	["ok() without options", ["first"], undefined],
	["ok({}) without a protocol", ["first"], {}],
	["ok() without an offer", undefined, undefined],
] as const) {
	test(`${name} selects no protocol`, async () => {
		const { server, client, request } = await connecting(protocols && [...protocols]);
		try {
			expect(request.protocols).toEqual([...(protocols ?? [])]);
			const peer = await request.ok(options);
			await client.ready;
			expect(peer.protocol).toBe("");
			expect(client.protocol).toBe("");
		} finally {
			client.close();
			server.close();
		}
	});
}

for (const retry of ["reject", "ok"] as const) {
	test(`selecting an unoffered protocol leaves the request open to ${retry}()`, async () => {
		const { server, client, request } = await connecting(["offered"]);
		try {
			const remote = request.remoteAddress;
			await expect(request.ok({ protocol: "unoffered" })).rejects.toThrow("was not offered by the client");
			if (retry === "ok") {
				const peer = await request.ok({ protocol: "offered" });
				await client.ready;
				expect(peer.protocol).toBe("offered");
			} else {
				const failed = rejection(client.ready);
				await request.reject(406);
				expect((await failed).source).toBe("session");
			}
			expect(request.protocols).toEqual(["offered"]);
			expect(request.remoteAddress).toEqual(remote);
			await expect(request.ok()).rejects.toThrow("request already consumed");
		} finally {
			client.close();
			server.close();
		}
	});
}
