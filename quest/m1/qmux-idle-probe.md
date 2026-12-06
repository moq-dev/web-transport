# [S] Keep one-way QMux senders alive by probing a silent peer

## Goal

In Rust and JS, a qmux session that only sends stays open against a live peer that sends no data or keep-alives of its own but answers QX_PING. A peer that answers nothing, including one that vanishes while our writes still land in the kernel's buffer, still times out.

## Plan

[#341](https://github.com/moq-dev/web-transport/pull/341) made a send restart the idle timer only once per receive (RFC 9000 §10.1), which fixed the vanished-peer hang. The keep-alive QX_PING is gated on silence on our own send side, a third of the idle window without sending, so a steady sender never pings. With a peer that never speaks, the session idles out mid-write. The issue has a reproduction.

Settled in the 2026-12-04 import interview, after checking moq-dev/moq's qmux:

- Fix it here, in `rs/qmux` and `js/qmux`, although moq-dev/moq's qmux replaces both: it is an interop bug in the published 0.7.x crate.
- Match moq's rule (Rust `kuic`'s `connection/keep_alive.rs`, js/qmux's `#idleLoop`). Keep #341's once-per-receive send credit, and send QX_PING once the peer has been unheard for 3/10 of the idle timeout, whatever we sent meanwhile. Rejected: draft-02 §7.1 as written, which brings back the vanished-peer hang. Also rejected: the reporter's probe armed only by sends since the last receive, which differs from moq.
- Agent, from the planning PR's review: keep today's ping on our own outbound silence (a third of the idle window) too, so a ping goes out on either condition. A 0.7.x one-way sender relies on its upgraded receiver's ping to refresh its receive-based deadline; with only the peer-silence trigger, the receiver hears the sender constantly, never pings, and the old sender idles out. In the PR, note whether moq-dev/moq's qmux has the same mixed-version gap.
- As today, a session idle in both directions stays open while the peer answers pings.
- Not in scope: moq's `stale` flag.

Liveness is proven by any record from the peer, including its QX_PING response. Draft-02 §4.3 defines the response but doesn't require sending one; [quicwg/qmux#77](https://github.com/quicwg/qmux/issues/77) proposes a MUST. The issue's reporter maintains TrevRPC's Go, Erlang, and JS implementations, which send no keep-alives by default, and their own probe assumed peers answer QX_PING. Their source isn't public, so ask on [#565](https://github.com/moq-dev/web-transport/issues/565) whether they answer it, and say in the PR that the fix covers them only if they do. Turn the issue's reproduction into a test in each language, with the otherwise silent peer answering QX_PING. The issue's peer, which answers nothing, can't be told apart from a vanished one and should still time out. Keep the existing vanished-peer tests, such as js's "a silent peer idle-closes even while our own writes land".

## Closes

- [#565](https://github.com/moq-dev/web-transport/issues/565) - idle timer deviates from draft-02 §7.1, so a one-way sender times out
