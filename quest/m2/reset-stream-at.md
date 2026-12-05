# [L] Offer RESET_STREAM_AT so webtransport-go clients can connect

## Goal

A webtransport-go client completes a session with a Rust server here on at least one backend: that backend's QUIC stack negotiates the `reset_stream_at` transport parameter (draft-ietf-quic-reliable-stream-reset), which webtransport-go's client requires of the server before it sends CONNECT.

## Plan

webtransport-go v0.12+ fails `dial` with "server didn't enable QUIC stream reset partial delivery" unless the server offers `reset_stream_at` (`client_conn.go`). As of 2026-12-04, none of quinn 0.11, noq 1.6, or quiche 0.30 implements it. Quinn tracks it in [quinn-rs/quinn#2676](https://github.com/quinn-rs/quinn/issues/2676). Found by CodeRabbit's review of the planning PR for [#605](https://github.com/moq-dev/web-transport/issues/605).

Once a stack ships it, enable it in that backend, then verify a webtransport-go client session against our server.

## Waiting

- Maintainer: how should a backend get RESET_STREAM_AT, given that none of quinn, noq, or quiche implements it?
  - Wait for upstream (Recommended) - check quinn-rs/quinn#2676 and noq's and quiche's releases; no work here until one ships it
  - Implement it upstream - contribute to quinn or noq; large, and outside this repository
  - Drop - Go clients keep failing against Rust servers; Rust clients to Go servers already work

## Required

- [Speak the draft 15/16 WebTransport handshake](/quest/m1/draft-15-handshake.md) - Go clients also need the handshake

## Closes

- [#605](https://github.com/moq-dev/web-transport/issues/605) - support the draft 15 handshake used by webtransport-go
