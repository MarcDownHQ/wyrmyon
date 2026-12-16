# The UDP bridge: link-udp

`crates/link-udp` (`wyrmyon-link-udp`, a `cdylib` named `wyrmyon_link_udp`
plus an rlib for the tests) lets a program that already speaks UDP use a
wormhole code instead of an IP address and a forwarded port. BozoEngine's
netplay uses it: the host shows a code, the other players type it.

## Shape

- **`Bridge::host(settings, words, port)`**: a [link](link.md) `Host` on a
  fresh reusable code, accepting followers until dropped. Each follower's
  channel gets its own loopback UDP socket, which sends to and hears from
  `127.0.0.1:port`, where the host's program listens. Datagrams from any other
  address are ignored, so the host's program sees one distinct peer address
  per follower.
- **`Bridge::join(settings, code)`**: a follower. Once linked, `port()` is a
  loopback port: the program sends there and hears the host's answers there
  (the bridge answers whoever sent last).
- **`status()`**: waiting, linked or ended, the channels up, whether one goes
  through a relay, and the last news for the player. Never the code.

Each bridge runs its own two-thread tokio runtime, so the caller needs none.
Dropping a bridge closes its channels (code 3), so the other side hears it at
once rather than at the 30 s idle timeout; it must not be dropped from inside
an async runtime.

## The datagrams

Bytes cross unchanged. One that fits `max_datagram_size` goes as a
[datagram](link.md#datagrams); a bigger one goes as a channel message, whole
and reliable. The receiving bridge hands both to the program the same way, so
the program sees UDP with a 64 KiB ceiling.

## Wrong codes

A wrong code fails the key exchange on both sides. The host forgives two (a
typo), then stops accepting and says to host again, so a guesser gets at most
three tries per code ([link.md](link.md)).

## The C interface

`include/wyrmyon_link_udp.h`: `wyrmyon_udp_host`, `wyrmyon_udp_join`,
`wyrmyon_udp_code`, `wyrmyon_udp_port`, `wyrmyon_udp_status`,
`wyrmyon_udp_close`. Strings are UTF-8 and NUL-terminated; every out buffer is
cut on a character boundary and the full length returned. It uses the public
mailbox and n0's relays unless `WYRMYON_RELAY_URL` or `WYRMYON_IROH_RELAYS` say
otherwise (as for the CLI), so an app's own tests can run without them. A Windows build for
programs that do not ship the Visual C++ runtime uses
`RUSTFLAGS="-C target-feature=+crt-static"`.

## Sources

- [crates/link-udp/src/lib.rs](../../crates/link-udp/src/lib.rs)
- [crates/link-udp/src/ffi.rs](../../crates/link-udp/src/ffi.rs)
- [crates/link-udp/include/wyrmyon_link_udp.h](../../crates/link-udp/include/wyrmyon_link_udp.h)
- [crates/link-udp/tests/bridge.rs](../../crates/link-udp/tests/bridge.rs)
- [crates/link-udp/tests/ffi.rs](../../crates/link-udp/tests/ffi.rs)
