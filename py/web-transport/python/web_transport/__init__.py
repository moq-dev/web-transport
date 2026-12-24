"""WebTransport bindings for Python.

This module exposes a hand-written, backwards-compatible API on top of
the UniFFI-generated ``web_transport._uniffi`` module. Every method that
can fail wraps the underlying call in a ``try / except`` and re-raises
through :func:`._errors.reraise`, so callers see the legacy exception
hierarchy (:class:`SessionClosedByPeer`, :class:`StreamClosedLocally`,
etc.) rather than the flat ``_uniffi.WebTransportError``.
"""

from __future__ import annotations

import asyncio
from collections.abc import AsyncIterator
from types import TracebackType
from typing import Literal

from web_transport import _uniffi
from web_transport._crypto import certificate_hash, generate_self_signed
from web_transport._errors import (
    ConnectError,
    DatagramError,
    DatagramNotSupportedError,
    DatagramTooLargeError,
    ProtocolError,
    SessionClosed,
    SessionClosedByPeer,
    SessionClosedLocally,
    SessionError,
    SessionRejected,
    SessionTimeout,
    StreamClosed,
    StreamClosedByPeer,
    StreamClosedLocally,
    StreamError,
    StreamIncompleteReadError,
    StreamTooLongError,
    WebTransportError,
    _UniffiError,
    reraise,
)

__all__ = [
    "generate_self_signed",
    "certificate_hash",
    "WebTransportError",
    "SessionError",
    "ConnectError",
    "SessionRejected",
    "SessionClosed",
    "SessionClosedByPeer",
    "SessionClosedLocally",
    "SessionTimeout",
    "ProtocolError",
    "StreamError",
    "StreamClosed",
    "StreamClosedByPeer",
    "StreamClosedLocally",
    "StreamTooLongError",
    "StreamIncompleteReadError",
    "DatagramError",
    "DatagramTooLargeError",
    "DatagramNotSupportedError",
    "Server",
    "SessionRequest",
    "Client",
    "Session",
    "SendStream",
    "RecvStream",
]


# ---------------------------------------------------------------------------
# Helpers
# ---------------------------------------------------------------------------

_CongestionStr = Literal["default", "throughput", "low_latency"]


def _congestion(value: _CongestionStr) -> _uniffi.CongestionControl | None:
    """Translate the legacy string into a UniFFI ``CongestionControl`` enum."""
    if value == "default":
        return None
    if value == "throughput":
        return _uniffi.CongestionControl.THROUGHPUT
    if value == "low_latency":
        return _uniffi.CongestionControl.LOW_LATENCY
    raise ValueError(f"unknown congestion_control: {value!r}")


def _addr_tuple(addr: _uniffi.RemoteAddress) -> tuple[str, int]:
    """Convert UniFFI ``RemoteAddress`` record to a legacy ``(host, port)`` tuple."""
    return (addr.host, addr.port)


# ---------------------------------------------------------------------------
# SendStream / RecvStream
# ---------------------------------------------------------------------------


class SendStream:
    """A writable QUIC stream."""

    def __init__(self, inner: _uniffi.SendStream) -> None:
        """Wrap the writable half of a native stream."""
        self._inner = inner

    async def __aenter__(self) -> SendStream:
        """Return this send stream for use in an async context."""
        return self

    async def __aexit__(
        self,
        exc_type: type[BaseException] | None,
        exc_val: BaseException | None,
        exc_tb: TracebackType | None,
    ) -> None:
        """Finish on success or reset the stream if the block raised."""
        # Mirror the legacy semantics: on exception, reset; on clean exit,
        # finish. Both errors during cleanup are swallowed to avoid masking
        # the original exception (Python will set __context__).
        if exc_type is not None:
            try:
                self._inner.reset(0)
            except _UniffiError:
                pass
            # Yield to the event loop so the underlying FFI runtime gets a
            # chance to transmit RESET_STREAM. The legacy PyO3 binding made
            # __aexit__ truly async (it awaited the inner lock), which gave
            # the asyncio loop a scheduling tick — without an equivalent
            # yield, the peer's accept_bi/accept_uni never sees the stream
            # before we tear it down.
            await asyncio.sleep(0)
            return None
        try:
            await self._inner.finish()
        except _UniffiError as e:
            try:
                reraise(e)
            except StreamClosedLocally:
                # Already finished — fine.
                pass
        return None

    async def write(self, data: bytes) -> None:
        """Write all of the supplied bytes."""
        try:
            await self._inner.write(data)
        except _UniffiError as e:
            reraise(e)

    async def write_some(self, data: bytes) -> int:
        """Write a prefix of the data and return the number of bytes written."""
        try:
            return await self._inner.write_some(data)
        except _UniffiError as e:
            reraise(e)

    async def finish(self) -> None:
        """Signal the end of the stream after queued data."""
        try:
            await self._inner.finish()
        except _UniffiError as e:
            reraise(e)

    def reset(self, error_code: int = 0) -> None:
        """Abort pending writes with an application error code."""
        try:
            self._inner.reset(error_code)
        except _UniffiError as e:
            reraise(e)

    async def wait_closed(self) -> int | None:
        """Return the peer's stop code or None after a clean finish."""
        try:
            return await self._inner.wait_closed()
        except _UniffiError as e:
            reraise(e)

    @property
    def priority(self) -> int:
        """Scheduling priority. Higher values are sent first."""
        return self._inner.priority()

    @priority.setter
    def priority(self, value: int) -> None:
        """Change the stream's scheduling priority."""
        self._inner.set_priority(value)


class RecvStream:
    """A readable QUIC stream."""

    def __init__(self, inner: _uniffi.RecvStream) -> None:
        """Wrap the readable half of a native stream."""
        self._inner = inner
        self._eof = False

    async def __aenter__(self) -> RecvStream:
        """Return this receive stream for use in an async context."""
        return self

    async def __aexit__(
        self,
        exc_type: type[BaseException] | None,
        exc_val: BaseException | None,
        exc_tb: TracebackType | None,
    ) -> None:
        """Ask the peer to stop sending any unread data."""
        # Always best-effort STOP_SENDING on exit; swallow errors so they
        # don't mask anything in flight. Yield after to give the FFI runtime
        # a chance to transmit the frame (see SendStream.__aexit__).
        try:
            self._inner.stop(0)
        except _UniffiError:
            pass
        await asyncio.sleep(0)
        return None

    def __aiter__(self) -> AsyncIterator[bytes]:
        """Iterate over incoming byte chunks until end of stream."""
        return self

    async def __anext__(self) -> bytes:
        """Read the next chunk, ending iteration at EOF."""
        chunk = await self.read(65536)
        if not chunk:
            raise StopAsyncIteration
        return chunk

    async def read(self, n: int = -1, *, limit: int | None = None) -> bytes:
        """Read up to *n* bytes, or until EOF if *n* == -1."""
        try:
            if n < 0:
                cap = limit if limit is not None else 2**63 - 1
                data = await self._inner.read_to_end(cap)
                self._eof = True
                return data
            if self._eof:
                return b""
            data = await self._inner.read(n)
            if not data:
                self._eof = True
            return data
        except _UniffiError as e:
            reraise(e)

    async def readexactly(self, n: int) -> bytes:
        """Read n bytes or raise StreamIncompleteReadError with the partial data."""
        try:
            return await self._inner.read_exact(n)
        except _UniffiError as e:
            reraise(e)

    def stop(self, error_code: int = 0) -> None:
        """Ask the peer to stop sending with an application error code."""
        try:
            self._inner.stop(error_code)
        except _UniffiError as e:
            reraise(e)

    async def wait_closed(self) -> int | None:
        """Return the peer's reset code or None after a clean end of stream."""
        try:
            return await self._inner.wait_closed()
        except _UniffiError as e:
            reraise(e)


# ---------------------------------------------------------------------------
# Session
# ---------------------------------------------------------------------------


class Session:
    """An established WebTransport session.

    Keep the Session alive while using its streams: stream objects do not retain
    it, and releasing the final Session reference closes the connection.
    """

    def __init__(self, inner: _uniffi.Session) -> None:
        """Wrap an established native session and record its initial datagram limit."""
        self._inner = inner
        # quinn's max_datagram_size can grow during the session as path-MTU
        # discovery learns a larger MTU. Cache the initial value so the
        # public property is stable and the boundary check in
        # send_datagram is predictable for callers (legacy behavior).
        self._max_datagram_size = inner.max_datagram_size()

    async def __aenter__(self) -> Session:
        """Return this session for use in an async context."""
        return self

    async def __aexit__(
        self,
        exc_type: type[BaseException] | None,
        exc_val: BaseException | None,
        exc_tb: TracebackType | None,
    ) -> None:
        """Close the session and wait for shutdown."""
        self._inner.close(0, "")
        # Mirror the legacy PyO3 binding: await closed() so the close
        # capsule actually transmits before __aexit__ returns. Without
        # this, peer-side observers won't see the close in time.
        await self._inner.wait_closed()
        return None

    # -- Streams --------------------------------------------------------

    async def open_bi(self) -> tuple[SendStream, RecvStream]:
        """Open a bidirectional stream and return its send and receive halves."""
        try:
            bi = await self._inner.open_bi()
        except _UniffiError as e:
            reraise(e)
        return SendStream(bi.send), RecvStream(bi.recv)

    async def open_uni(self) -> SendStream:
        """Open a send-only stream."""
        try:
            send = await self._inner.open_uni()
        except _UniffiError as e:
            reraise(e)
        return SendStream(send)

    async def accept_bi(self) -> tuple[SendStream, RecvStream]:
        """Wait for a peer-initiated stream and return its send and receive halves."""
        try:
            bi = await self._inner.accept_bi()
        except _UniffiError as e:
            reraise(e)
        return SendStream(bi.send), RecvStream(bi.recv)

    async def accept_uni(self) -> RecvStream:
        """Wait for a receive-only stream opened by the peer."""
        try:
            recv = await self._inner.accept_uni()
        except _UniffiError as e:
            reraise(e)
        return RecvStream(recv)

    # -- Datagrams ------------------------------------------------------

    def send_datagram(self, data: bytes) -> None:
        """Send an unreliable message up to max_datagram_size bytes."""
        # Enforce the strict cached boundary so callers see the same limit
        # at any point in the session (quinn's live max grows with path-MTU
        # discovery; without this check, send_datagram(max+1) might or
        # might not succeed depending on what was sent earlier).
        if len(data) > self._max_datagram_size:
            raise DatagramTooLargeError(
                f"datagram size {len(data)} exceeds maximum {self._max_datagram_size}"
            )
        try:
            self._inner.send_datagram(data)
        except _UniffiError as e:
            reraise(e)

    async def receive_datagram(self) -> bytes:
        """Wait for the next incoming datagram."""
        try:
            return await self._inner.receive_datagram()
        except _UniffiError as e:
            reraise(e)

    # -- Lifecycle ------------------------------------------------------

    def close(self, code: int = 0, reason: str = "") -> None:
        """Start closing the session with a 32-bit application code and reason."""
        # Legacy contract: `close(code)` with an out-of-range u32 raises
        # OverflowError (uniffi would raise ValueError for the same case).
        if not 0 <= code < 2**32:
            raise OverflowError(f"code out of range for u32: {code}")
        self._inner.close(code, reason)

    async def wait_closed(self) -> None:
        """Wait for shutdown without raising the error recorded in close_reason."""
        # Legacy contract: never raises; read the reason from close_reason.
        await self._inner.wait_closed()

    # -- Properties -----------------------------------------------------

    @property
    def close_reason(self) -> SessionError | None:
        """The structured close reason, or ``None`` if the session is still open.

        Returns the same subclass that the originating operation would raise —
        :class:`SessionClosedByPeer` for peer-initiated closes (with
        ``.source``, ``.code``, ``.reason`` attributes), :class:`SessionTimeout`
        for idle timeout, :class:`SessionClosedLocally` for local close, etc.
        Always a :class:`SessionError` subclass because the FFI only emits
        session-level variants on a closed session.
        """
        raw = self._inner.close_reason()
        if raw is None:
            return None
        # Translate the structured FFI variant into the legacy subclass.
        try:
            reraise(raw)
        except SessionError as exc:
            return exc
        except WebTransportError as exc:
            # Defensive: a non-session WebTransportError variant somehow
            # surfaced. Wrap it so the return type stays SessionError.
            return SessionError(str(exc))

    @property
    def max_datagram_size(self) -> int:
        """Maximum payload size in bytes recorded when the session opened."""
        # Stable across the session; see note in __init__.
        return self._max_datagram_size

    @property
    def remote_address(self) -> tuple[str, int]:
        """Current peer IP address and UDP port."""
        return _addr_tuple(self._inner.remote_address())

    @property
    def rtt(self) -> float:
        """Estimated round-trip time in seconds."""
        return self._inner.rtt()


# ---------------------------------------------------------------------------
# SessionRequest
# ---------------------------------------------------------------------------


class SessionRequest:
    """An incoming WebTransport session request."""

    def __init__(self, inner: _uniffi.SessionRequest) -> None:
        """Wrap a pending CONNECT request."""
        self._inner = inner

    @property
    def url(self) -> str:
        """URL requested by the client."""
        return self._inner.url()

    @property
    def remote_address(self) -> tuple[str, int]:
        """Client IP address and UDP port at the time of the request."""
        return _addr_tuple(self._inner.remote_address())

    async def accept(self) -> Session:
        """Accept the request and return the established session."""
        try:
            sess = await self._inner.accept()
        except _UniffiError as e:
            reraise(e)
        return Session(sess)

    async def reject(
        self,
        status_code: int = 404,
        *,
        headers: list[tuple[str, bytes]] | None = None,
        protocol: str | None = None,
    ) -> None:
        """Reject with repeated headers and an optional protocol offered by the peer.

        Waits for delivery or peer termination; cancel for an application deadline.
        """
        try:
            await self._inner.reject(
                status_code,
                [
                    _uniffi.HttpHeader(name=name, value=value)
                    for name, value in headers or ()
                ],
                protocol,
            )
        except _UniffiError as e:
            reraise(e)


# ---------------------------------------------------------------------------
# Client
# ---------------------------------------------------------------------------


class Client:
    """WebTransport client."""

    def __init__(
        self,
        *,
        server_certificate_hashes: list[bytes] | None = None,
        no_cert_verification: bool = False,
        congestion_control: _CongestionStr = "default",
        max_idle_timeout: float | None = 30,
        keep_alive_interval: float | None = None,
    ) -> None:
        """Configure server authentication and QUIC timers in seconds."""
        cfg = _uniffi.ClientConfig(
            server_certificate_hashes=server_certificate_hashes,
            no_cert_verification=no_cert_verification,
            congestion_control=_congestion(congestion_control),
            max_idle_timeout_secs=max_idle_timeout,
            keep_alive_interval_secs=keep_alive_interval,
        )
        try:
            self._inner = _uniffi.Client(cfg)
        except _UniffiError as e:
            reraise(e)

    async def __aenter__(self) -> Client:
        """Return this client for use in an async context."""
        return self

    async def __aexit__(
        self,
        exc_type: type[BaseException] | None,
        exc_val: BaseException | None,
        exc_tb: TracebackType | None,
    ) -> None:
        """Close the client and wait for its connections to drain."""
        try:
            self._inner.close(0, "")
        except _UniffiError:
            pass
        await self._inner.wait_closed()
        return None

    def close(self, code: int = 0, reason: str = "") -> None:
        """Close all client connections with the given code and reason."""
        try:
            self._inner.close(code, reason)
        except _UniffiError as e:
            reraise(e)

    async def wait_closed(self) -> None:
        """Wait for the client's connections to drain."""
        await self._inner.wait_closed()

    async def connect(self, url: str) -> Session:
        """Establish a WebTransport session at the given URL."""
        try:
            sess = await self._inner.connect(url)
        except _UniffiError as e:
            reraise(e)
        return Session(sess)


# ---------------------------------------------------------------------------
# Server
# ---------------------------------------------------------------------------


class Server:
    """WebTransport server."""

    def __init__(
        self,
        *,
        certificate_chain: list[bytes],
        private_key: bytes,
        bind: str = "[::]:4433",
        congestion_control: _CongestionStr = "default",
        max_idle_timeout: float | None = 30,
        keep_alive_interval: float | None = None,
        handshake_timeout: float | None = 30,
    ) -> None:
        """Bind a UDP listener using a DER certificate chain and private key.

        Clients that take longer than ``handshake_timeout`` seconds to complete their
        handshake are dropped, or never with None. Only time spent waiting in
        :meth:`accept` counts.
        """
        cfg = _uniffi.ServerConfig(
            certificate_chain=certificate_chain,
            private_key=private_key,
            bind=bind,
            congestion_control=_congestion(congestion_control),
            max_idle_timeout_secs=max_idle_timeout,
            keep_alive_interval_secs=keep_alive_interval,
            handshake_timeout_secs=handshake_timeout,
        )
        try:
            self._inner = _uniffi.Server(cfg)
        except _UniffiError as e:
            reraise(e)

    async def __aenter__(self) -> Server:
        """Return this server for use in an async context."""
        return self

    async def __aexit__(
        self,
        exc_type: type[BaseException] | None,
        exc_val: BaseException | None,
        exc_tb: TracebackType | None,
    ) -> None:
        """Close the server and wait for its connections to drain."""
        try:
            self._inner.close(0, "")
        except _UniffiError:
            pass
        await self._inner.wait_closed()
        return None

    def __aiter__(self) -> AsyncIterator[SessionRequest]:
        """Iterate over incoming session requests until the server closes."""
        return self

    async def __anext__(self) -> SessionRequest:
        """Wait for the next request, ending iteration on shutdown."""
        req = await self.accept()
        if req is None:
            raise StopAsyncIteration
        return req

    async def accept(self) -> SessionRequest | None:
        """Wait for a session request or return None if the server is closed."""
        req = await self._inner.accept()
        if req is None:
            return None
        return SessionRequest(req)

    def close(self, code: int = 0, reason: str = "") -> None:
        """Stop accepting requests and close all connections."""
        try:
            self._inner.close(code, reason)
        except _UniffiError as e:
            reraise(e)

    async def wait_closed(self) -> None:
        """Wait for all connections to shut down cleanly."""
        await self._inner.wait_closed()

    @property
    def local_addr(self) -> tuple[str, int]:
        """Bound IP address and UDP port, including any assigned ephemeral port."""
        return _addr_tuple(self._inner.local_addr())

    def reload_certificates(
        self,
        certificate_chain: list[bytes],
        private_key: bytes,
    ) -> None:
        """Use a new DER certificate chain and private key for future connections."""
        try:
            self._inner.reload_certificates(certificate_chain, private_key)
        except _UniffiError as e:
            reraise(e)
