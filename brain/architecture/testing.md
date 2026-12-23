# Testing

The gate, run before every commit and in CI:

```bash
cargo fmt --all --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
```

CI runs the same tests through `cargo nextest run`, which runs every test of
every binary in parallel; the workspace has no doctests for it to miss. The
QR scanner and encoder are built optimized in the dev profile, or the QR
tests' scans dominate the run.

## Coverage

```bash
scripts/coverage.sh            # summary, then files ranked by uncovered lines
scripts/coverage.sh --check    # fails below 98% of lines (WYRMYON_COVERAGE_FLOOR)
scripts/coverage.sh --html     # browsable report
```

`cargo-llvm-cov` over the whole workspace, the CLI tests' runs of the built
binaries included; `crates/testkit` is left out, being test infrastructure,
and so are the app's generated bridge and `crates/mobile/src/api/bridge.rs`,
which only Dart calls ([mobile.md](mobile.md)).
It runs the tests through `cargo-nextest` when that is installed. CI's x86_64
Linux job runs `--check`, so a branch that drops line coverage under the floor
fails. The toolchain pin carries `llvm-tools-preview` for it.

What stays uncovered is what no test can provoke on demand: a UDP or TCP bind
failure, an `accept` error, a write failing in the instant after a handshake,
iroh waiting for a home relay. Everything a peer or a server can do wrong is
reached on purpose: `tests/peers.rs` drives `wyrm` against hand-written library
peers (bad offers and answers, forged acks, oversized zips over iroh, a closed
stdout, prompts answered through a pty from Python's `pty.spawn`, on Unix
only), and
`MailboxServer::start_with(Quirks { .. })` makes the fake server allocate a
malformed nameplate, refuse allocation, flood messages, hang up after the
welcome, chatter between replies, or take 300 ms over each `release`.

## Off the public servers

Tests never reach `relay.magic-wormhole.io`, `transit.magic-wormhole.io` or
n0's relays. `crates/testkit` provides `MailboxServer`, an in-process fake of
the mailbox server (welcome, bind, allocate, claim, open, add, release, close,
acks) on a random localhost port, and `TransitRelay`, a fake transit relay that
pairs two `please relay` lines and splices them, and `IrohRelay`, n0's
relay server (the `iroh-relay` crate's `server` feature) on a localhost
port over plain HTTP, for `--iroh-relays http://...`. `start_with_welcome` sets the MOTD or a
refusal. Like the real server it answers `error` to a third side on a
nameplate (`crowded`), to anything before `bind` and to `add` before `open`,
and a side that released keeps its place on the nameplate until every side
has released, and cannot claim it again (`reclaimed`).
`claimed_nameplates()` and `moods()` let tests check that a session released
its nameplate and closed with the right mood. It is a dev-dependency only.

| Suite | What it covers |
| --- | --- |
| `crates/wormhole-core/src/*` unit tests | Key derivations pinned to the Python client's values, secretbox, code parsing and word choice, server message shapes |
| `crates/wormhole-core/tests/pairing.rs` | Two peers pairing through `MailboxServer`: same keys and verifier, `app_versions` exchanged, phases in order, a wrong code, the welcome message, a nameplate crowded until every side has released, the same code pairing again with a fresh key once both peers paired, pair() returning only after a slow `released`, a malicious peer's malformed PAKE; nameplates released and moods recorded every time. Every await has a 10 s timeout |
| `crates/transport-classic/src/records.rs` unit tests | Oversized length, replayed record and tampered record all refused |
| `crates/transport-classic/tests/transit.rs` | Two transits on localhost: handshake, records both ways including a 4 MiB one, mismatched keys never connecting, `NoConnection` when nothing is reachable, peers meeting only through `TransitRelay`, the relay taking over after the delay when the direct hints are dead |
| `crates/transport-iroh/tests/blobs.rs` | A verified blob over a bound connection with the cache cleared after, blobs bigger or smaller than the offer refused and dropped, a 64 MiB transfer cut mid-way (the receiver stalls in its progress callback while the sender is aborted) that must fail, then resume strictly between 0 and the full size on a fresh connection, an import of a missing file, an import counting no more than the file's size and nothing for a missing one, the provider counting the file as sent, a failed export that discards what it may have moved, a stream offered with the same hash as its file and arriving into a writer, a stream longer or shorter than its size, unreadable or stopped never offered, a writer that fails keeping what arrived |
| `crates/transport-iroh/src/collection.rs` unit tests | Manifests that do not match their offer or do not hold together; a hand-forged sender whose files are bigger or smaller than its manifest says, whose hash sequence and manifest disagree, or whose manifest is not JSON, each refused with its cache entry dropped; a manifest over 16 MiB refused as too big a list of files; which manifests stay within every receiver's limits |
| `crates/transport-iroh/tests/collection.rs` | A collection with nested, empty, duplicate-content files and an empty directory arriving with its permissions and the cache cleared, manifests not matching the offer, or refused by the receiver, dropped, a 64 MiB collection cut mid-way that resumes strictly between 0 and the whole, a missing file never offered, the provider counting exactly the payload bytes as sent, a sender gone before the manifest and a failed export discarding the cache entry, too many files refused before any fetch, a cache left mid-export started afresh, an import counting up to every byte it hashed, an import told to stop failing |
| `crates/transport-iroh/tests/iroh.rs` | Two iroh endpoints on localhost, relays disabled: data and an ack over a bound channel, a different wormhole key refused by both sides, a stranger turned away while the real sender still connects, unusable addresses failing at once; two peers meeting through `IrohRelay` with no direct address, and a relayed connection reporting its route and where its bytes went, direct if hole-punching opened a path within 15 s and through the relay otherwise (some CI runners never punch through); a sender nobody can dial reached from the receiver's side, a receiver that cannot dial taking the sender's dial (as with an older sender), a stranger dialling the sender turned away, and, with the deadline shortened, `timed out` when nobody answers and the dial's own error when it failed |
| `crates/cli/src/qr.rs` and `transfer.rs` unit tests | The QR code is a square with a border, in half blocks or `##`, different per code, encoding `wormhole-transfer:CODE` (with `?role=leader` for a receiver, scanning back to that URI), and wrapped in fixed colours when asked; the module grid with the emblem, rasterised and decoded with `rqrr` (a dev-dependency) back to the exact URI, with the badge dark and as its own pixels, for codes of 1 to 8 words (the longest words and random ones) and custom codes of 120, 300 and 1300 characters (the last with no emblem); the patch on whole text rows, within 12% of the modules, clear of finder, timing, format and version modules, and the version per code length; every version 6 to 40 decoding with each badge module turned against the code (at the first of 4, 3 or 5 pixels per module where the untouched code decodes, since `rqrr` misreads some versions at one scale); grey-ramp brightness; the emblem's colours; the kitty graphics chunks decoding back to the PNG, placed over the patch after the code is drawn, and which terminals get the picture (`TERM` only, not inside a multiplexer or an editor's terminal); the wyrm bar at empty, half, full and past full, in both drawings, with no total and no width; the waiting spinner hidden on request and in ASCII when asked |
| `crates/cli/src/merge.rs` unit tests | What clashes with what is already there, a merge filling existing directories and taking back only what it added, a kept merge overwriting in place, a file in the way, a file appearing meanwhile kept, the move where a hard link fails, a merge into a missing directory, a symlink to a directory counted as one under `--overwrite`, a path outside the offered names refused, the names validated and listed |
| `crates/transfer/src/protocol.rs` unit tests | App messages in the Python client's shapes, unknown offers and answers still parsing, the `bundle` flag on the wire only for a bundle |
| `crates/cli/src/send.rs` unit tests | `-R` keeping the path from the marker on and refusing `..` |
| `crates/transfer/src/send.rs`, `source.rs` and `pipe.rs` unit tests | Dropping or stopping a hashing ends its import; stopping one that finished hands back what it imported; a file source reading its file and naming it when it cannot; a source that does not match its offer failing the send |
| `crates/transfer/tests/streams.rs` | A source read from memory, with no path, arriving into a writer through the library's own send and receive, over classic transit and over iroh; a receiver cancelling mid-stream on either transport, a sender cancelling while hashing (the receiver is told) and before the answer |
| `crates/transfer/tests/trees.rs` | A tree of streams arriving into a writer per file as a collection between wyrmyon peers and as the zip over classic transit, with its bundle names; the zip built from streams, a source that shrank, a cancel; plain relative paths only; a crafted zip refused for an entry outside its directory, more bytes or files than offered, an unknown mode; an unreadable member telling the receiver either way, a name unusable here, a failing sink either way, a single file refused as a tree; a tree whose list of files is too big for a receiver offered as a zip; a tree hashed with one member open at a time |
| `crates/mobile/src/*` unit tests | Scanned links and codes (`?role=leader` to send, a bare code or a follower link to receive, anything else refused), the public servers as defaults and unusable ones named, progress told at most every 100 ms and always at the end, an offered name kept to its last printable part, a typed code completed from the word list, a cancel reaching whoever waits on it, settings refused for a mailbox that is not a websocket or unusable relays |
| `crates/mobile/tests/flows.rs` | The app's flows against `MailboxServer`: a file from a stream sent to a code the computer allocated and accepted into a writer over iroh, a legacy sender reaching the app over classic transit, text with the server's notice, a refused file failing the sender, folders and a file offered without a connection refused, a peer giving up before its offer, a mistyped code or server, cancelling while waiting for the peer, and while the receiver decides (it is told `transfer cancelled`); a folder from a wyrm (a collection) and from a legacy sender (the zip), a bundle, a folder sent to a wyrm, a folder accepted as a file and a file as a folder |
| `apps/mobile/test` (`flutter test`) | The screens against a fake engine and platform (`test/fakes.dart`): Home and its latest files, a shared file sent to a shown code, shared text, several files held back, a leader link, an accepted file saved and listed, a failed one deleted, a declined offer, received text, cancelling, typing a code with completions, several files as a bundle, a picked folder with its empty folders, clashing names, a received folder saved under its name, a failed bundle deleted, settings checked and kept and restored, the full received list, a sent folder's speed, ticks, time and verification, a received bundle shared and shown, a bar filling its share and the current file's own progress; and the bridge called from Dart on the host: a scanned link, a refused one, the default settings, completions, the transfer handle |
| `crates/cli/src/discard.rs` unit tests | `--delete-source` deleting an unchanged file and directory, keeping a path that grew, vanished or gained an entry, refusing the current and home directories and their parents or a missing path, refusing two paths where one holds the other and a tree holding a socket, deleting `p/x/..` as `p`, removing a link but not its target, locating a link by its own name, and reporting a path it cannot delete |
| `crates/cli/src/zipdir.rs` unit tests | A directory round-trips through zip with permissions (checked on Unix) and empty directories; extraction stops past the offered bytes or count; an entry leaving the directory is refused; directory symlinks followed but loops not; an empty top directory still has an entry; symlink entries skipped; cancelling stops building and extracting and removes the new directory, and a cancelled read fails with an error `io::copy` does not retry; a bundle names each path by its last name or as kept by `-R`, and refuses two with the same name, one inside another, or `-R x/./` with another; a directory made with its parents goes unless kept |
| `crates/cli/tests/cli.rs` | The built binaries: version, exit status on a bad code, text and files (empty and 300 kB) between two `wyrm` processes, a refused offer, a file refused without confirmation and over an existing one, non-regular files refused, a hand-written sender that sends more than it offered, a directory through the relay only, a receiver-allocated code, the hint naming the code with a QR code in ASCII and in half blocks, `receive --new --qr` drawing one and `--qr` without `--new` refused, conflicting code flags refused, `-o` naming an existing directory, two wyrms on iroh (a file and a directory as a collection, each side saying `Went direct`) unless either forces classic (a zip then), empty directories in a collection, an `--iroh-relays` value that is neither a name nor a URL, `netcheck` with an `IrohRelay` and with relays disabled, `--force-iroh` refused against a legacy peer on either side with the reason on both, bare arguments (a path, a code, piped stdin), a target that is both a code and a file, several paths as one bundle and duplicate names refused, a code piped into `receive`, before any zip is built, two wyrms given an `IrohRelay` (they may still go direct on localhost), `--times` serving a collection then two zips with each staged once and one hashed file to two iroh receivers, a refused turn counted while the run goes on, a wrong code ending the run, a short `--code` refused, and the sender holding the code during a transfer so the next arrival waits and a third is `crowded`; a file the sender cannot read failing both sides over iroh; `--overwrite` replacing a file but never a directory, keeping the old file through a refused or failed transfer, and letting a directory replace a file over iroh or a zip; kept paths merging into existing directories over iroh and over a zip, a bundle refused over a file already there (and nothing left behind) unless `--overwrite`, a bundle refused over a file named by `-o` and creating a missing `-o` directory, the same content twice in a bundle, a `--force-classic` receiver getting `files/`, the names in the prompt and a rollback after a later clash over a zip, the `/./` marker; `send --delete-source` deleting a file and a directory once received, keeping its path after a refused offer or one failed receiver of two, and refused with `--text` or on `.` before connecting |
| `crates/cli/tests/peers.rs` | `wyrm` against scripted library peers: every refusal both ways, unknown messages and offers, a destination appearing mid-transfer, a zip larger than its offer over iroh, a zip for an older wyrm and a collection for a newer one, a collection offered without iroh, naming a path outside its directory, or aimed at an existing or unwritable destination, an unreadable file in a directory reported to either kind of peer, bad acks, a closed stdout, stdin text, the MOTD, the code and consent prompts through a pty (y, n, Enter accepting, Ctrl-D refusing), a collection of too many files refused before accepting, Ctrl-C at the consent prompt ending `wyrm`, and bare `wyrm` completing a half-typed word with Tab; a directory whose list of files is too big for a receiver offered as a zip (Linux only, for its long paths) |
| `crates/transport-iroh/src/lib.rs` and `crates/cli/src/transfer.rs` unit tests | `--iroh-relays` values (keywords in any case, spaces, a trailing comma, bad schemes); which peer relays are kept for each of our settings; a route change announced only from a known, different route, and the announcer driven through its watch until the pipe goes; the share rounded and kept between 1 and 99% |
| `crates/cli/src/netcheck.rs` and `crates/transport-iroh/src/netcheck.rs` unit tests | Every line of the report and every verdict: a late report, no relay answering, no UDP, a hard IPv4 NAT beside public IPv6, public IPv6, easy and hard NATs with and without port mapping, unknown, relays disabled; each relay keeping its best latency once |
| `crates/cli/tests/interop.rs` | Against the Python client; `#[ignore]`d, see below |
| `crates/xtask/src/main.rs` unit tests | Man pages for both binaries and their subcommands, and completions for five shells, each naming the subcommands' options; an unwritable output is an error |

The tests that need a pty, Unix permissions, Unix sockets or symlinks, or
`/dev/null` are `#[cfg(unix)]`, and so is the interop suite: the Windows CI
job runs the rest.

## Packages

The release workflow tests packaging on every pull request that touches it:
it builds the six release targets and tests them all but arm64 macOS and x86_64
Windows, which `ci.yml` tests (a tag tests all six; x86_64 Linux in release mode
under qemu's near-baseline `qemu64` CPU, its CLI tests starting the binary that
ships), then installs each package on a
matching system and runs it ([distribution.md](distribution.md)).

## Interop with the Python client

```bash
cargo test -p wyrmyon --test interop -- --ignored
```

Needs `wormhole` (the Python CLI) and `uvx` on PATH. Each test starts the real
Python mailbox server (`uvx --from magic-wormhole-mailbox-server twist
wormhole-mailbox`) on a free port and runs text and a 3 MB file each way, a
directory each way through the real Python transit relay with both sides
`--no-listen`, `wyrm send -R` with a deep path and a file reaching Python inside
`files/`, a Python sender using a code wyrm allocated, and one `wyrm send --times 3` code
serving three Python receivers back to back. Both clients
get a local or dead `--transit-helper`, so nothing reaches the public transit
relay; `tests/support` sets `WYRMYON_TRANSIT_HELPER=tcp:127.0.0.1:9` and
`WYRMYON_IROH_RELAYS=disabled` and a fresh `WYRMYON_CACHE_DIR` under
`target/tmp` for every `wyrm` it starts, so wyrm-to-wyrm
tests use iroh over localhost only. The server
runs in its own process group, killed whole when the test ends: killing only
`uvx` would orphan the `twist` process it starts. It is the real
test of the legacy path; run it whenever a change touches the wire. CI does not
run it.

`tests/support/mod.rs` spawns the binaries with `WYRMYON_RELAY_URL` set, reads
the code off the sender's stderr and keeps draining it, so a sender never dies
of a closed pipe.

## The app on a device

The scanner and the foreground service are checked by hand on an emulator:
the emulator's back camera can render an image file (`-camera-back
imagefile:`), so a QR code of `wormhole-transfer:CODE?role=leader` from a
`wyrm receive --new` stands in for the computer's screen; and a large receive
survives `adb shell input keyevent KEYCODE_SLEEP`.

## Sources

- [crates/testkit/src/lib.rs](../../crates/testkit/src/lib.rs)
- [crates/wormhole-core/tests/pairing.rs](../../crates/wormhole-core/tests/pairing.rs)
- [crates/cli/tests/cli.rs](../../crates/cli/tests/cli.rs)
- [crates/cli/tests/interop.rs](../../crates/cli/tests/interop.rs)
- [crates/cli/tests/support/mod.rs](../../crates/cli/tests/support/mod.rs)
- [scripts/coverage.sh](../../scripts/coverage.sh)
- [.github/workflows/ci.yml](../../.github/workflows/ci.yml)
