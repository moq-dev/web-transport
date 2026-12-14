import type { NapiStreamError } from "../napi.cjs";

/** The W3C `WebTransportError`, which Node and Bun do not define: a stream reset or stop, or a session failure. */
export class WebTransportError extends DOMException {
	/** Whether the failure affects one stream or the whole session. */
	readonly source: WebTransportErrorSource;
	/** Application stream code, or null if unavailable. */
	readonly streamErrorCode: number | null;

	/** Create a stream or session error with an optional application code. */
	constructor(message = "", options: WebTransportErrorOptions = {}) {
		super(message, "WebTransportError");
		this.source = options.source ?? "stream";
		this.streamErrorCode = options.streamErrorCode == null ? null : clamp(options.streamErrorCode);
	}
}

/** Convert a failure reported by the native binding. */
export function fromNapi(err: NapiStreamError): WebTransportError {
	return new WebTransportError(err.message, { source: err.source, streamErrorCode: err.streamErrorCode ?? null });
}

/** A session failure, as a closed session fails new streams. */
export function sessionError(cause: unknown): WebTransportError {
	return new WebTransportError(cause instanceof Error ? cause.message : String(cause), { source: "session" });
}

/**
 * The RESET_STREAM or STOP_SENDING code for an `abort()` / `cancel()` reason.
 *
 * The spec takes a `WebTransportError`'s `streamErrorCode` and sends 0 for anything else. The
 * field is read rather than the class, so an error shaped like one from another polyfill or a
 * library that cannot see this class still carries its code.
 */
export function resetCode(reason: unknown): number {
	if (typeof reason !== "object" || reason === null) return 0;
	const { streamErrorCode } = reason as { streamErrorCode?: unknown };
	return typeof streamErrorCode === "number" ? clamp(streamErrorCode) : 0;
}

/** Convert to a WebIDL `[Clamp] unsigned long`: saturate, then round half to even. */
function clamp(code: number): number {
	if (Number.isNaN(code)) return 0;
	const saturated = Math.min(Math.max(code, 0), 0xffffffff);
	const rounded = Math.round(saturated);
	return rounded - saturated === 0.5 && rounded % 2 === 1 ? rounded - 1 : rounded;
}
