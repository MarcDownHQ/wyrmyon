# The link crate: wormhole pairing for other apps

`crates/link` (`wyrmyon-link`) lets another Rust app use what `wyrm forward`
does: two people agree on a short wormhole code, then talk over an iroh
connection that is pinned to that code. Nightglass uses it for stream sync,
where one host gives a code and several followers join it.

## Shape

- **`Settings`**: the mailbox URL, the app's **appid**, the app's offer name
  (for example `nightglass-sync-v1`) and the iroh relays. `Settings::new` points
  at the public mailbox and n0's relays.
- **`Host::new(settings, words)`**: picks a reusable code (`Code::reusable`, a
  7-digit nameplate the server never allocates), the same trick as
  [several receivers](../features/several-receivers.md). `Host::accept` waits for
  one follower and returns its `Channel`. Call it again for the next follower,
  with the same code.
- **`join(settings, code)`**: the follower's side, which returns a `Channel`.

## On the mailbox

Both sides `join` the nameplate, run SPAKE2, and exchange version messages that
advertise `{"wyrmyon": {"transports": ["iroh-v1"], "offers": [<app>]}}`. A side
whose peer does not offer the same app sends `{"error": "this code is for
<app>"}` and fails with `OtherApp`, so a plain wormhole client or another app's
code is told why. Then each side sends `{"wyrmyon-iroh-v1": IrohInfo}` (the
same message as the CLI's), connects through the normal
[iroh-v1](iroh-v1.md) path (node ID pinned, binding MACs checked), and closes
the mailbox. Only those few messages cross the shared mailbox.

The host is the iroh `Sender`, the follower the `Receiver`. Each follower gets
its own endpoint and connection, so one follower leaving does not touch the
others.

**One guess per code.** A wrong code fails SPAKE2 on both sides
(`Error::Wormhole`, mood `scary`). The crate does not decide what happens next.
An app that keeps accepting after a failed key exchange gives a guesser more
tries, so it should end the session and pick a new code.

## The channel

`IrohPipe::into_channel` (in `transport-iroh`) turns a verified connection into
a message channel on a second bidirectional stream:

- The `Sender` opens the stream and writes one opening byte (`1`) so the
  `Receiver`'s `accept_bi` sees it. The opening byte is read and not checked.
- Each message is a 4-byte big-endian length, then the bytes. A message is at
  most `MAX_MESSAGE` (64 KiB). A bigger one is refused before it is sent, and a
  bigger header from the peer is an error.
- `send` and `receive` take `&self`, so one task can send while another
  receives. `receive` is cancel-safe: it keeps partial bytes between calls, so a
  `select!` that drops it loses nothing.
- `send` is not cancel-safe: a `send` dropped mid-write leaves part of a frame on
  the stream and garbles every message after it. Never put it in a `select!`
  branch that can lose; run it to completion (or from its own task).
- If the channel stream cannot be opened, `into_channel` aborts the connection
  and closes the endpoint before it returns the error.
- `receive` returns `None` when the peer finished the stream between messages.
  Anything else (an abort, a lost connection, a stream ending mid-message) is an
  error.
- `close` finishes the stream, waits up to 5 s for the peer to have it all,
  then closes the connection with code 0 and the endpoint. `abort` closes at
  once with code 3.
- The connection's 30 s idle timeout still applies. The app must send something
  more often than that.

## Datagrams

`Channel::send_datagram` sends one QUIC datagram (iroh's): it may be lost,
duplicated or reordered, and never waits behind a lost one. One over
`max_datagram_size` (about 1,200 bytes at first, more once MTU discovery finds
room; it can change with the path) is refused. `receive_datagram` returns the
next one, or `None` once either side closed the connection with code 0 or this
side closed it. Datagrams and messages are independent: neither orders the
other.

## Byte streams

Bulk data goes beside the messages, never through them, so it cannot hold a
message up:

- Either side calls `Channel::open_stream`, which opens a new bidirectional
  stream and writes the same opening byte (`1`). The other side gets it from
  `accept_stream`, which reads that byte and does not check it.
- A `Stream` is `AsyncRead` + `AsyncWrite`, or `into_split` for its two halves.
  It ends when either side shuts its writing down.
- `accept_stream` returns `None` once either side closed the channel with
  `close` (code 0) or this side closed it. A connection lost or aborted is an
  error.

## Sources

- [crates/link/src/lib.rs](../../crates/link/src/lib.rs)
- [crates/link/tests/link.rs](../../crates/link/tests/link.rs)
- [crates/transport-iroh/src/channel.rs](../../crates/transport-iroh/src/channel.rs)
- [crates/transport-iroh/tests/channel.rs](../../crates/transport-iroh/tests/channel.rs)
