# Decisions

Each entry is a choice a reader might want to undo, with the reason not to.

## Our own protocol code, not magic-wormhole.rs

magic-wormhole.rs is EUPL-1.2, a copyleft licence; linking it would make the
shipped binary EUPL while wyrmyon is MIT. The client side of the protocol is
small (a few WebSocket messages, SPAKE2, HKDF, secretbox) and the Python client
is a precise reference, so `wormhole-core` implements it and the interop suite
holds it to the reference.

## One reader on the mailbox connection

The mailbox connection is read by whoever is waiting, never by a background
task. The protocol is a strict request/response dance with the peer's messages
in between, so buffering those messages while waiting for a server reply is
enough, and there is no task to cancel or channel to drain on close. The cost:
no reconnection after a dropped mailbox connection, which the Python client
does handle. Revisit if transfers fail on flaky networks.

## Close the mailbox on every failure

On the real server a dropped connection frees nothing: a claimed nameplate and
an open mailbox stay until pruning, 11 to 16 minutes later, on a shared
community server. So every failure after the claim releases and closes, with
the mood the Python client would send: `scary` when the peer's messages do not
check out (the server's signal of someone guessing codes), `errory` for server
errors, and `happy` for an application-level refusal, which is not an error of
the protocol.

## Refuse rather than ask without a terminal

The Python receiver asks before accepting a file and fails when stdin is not a
terminal, which leaves its sender waiting. `wyrm receive` refuses with an
`error` message instead, and `--accept-file` is the way to receive
unattended. Writing into a fresh `.<name>.wyrm-part` and renaming at the end
means a failed or hostile transfer never leaves a file that looks complete.

## Directories create their destination, and stop at what was offered

The receiver creates the destination directory itself (`create_dir`, which
fails if anything is there) instead of checking and then extracting, so it
never merges into a directory that appeared meanwhile, and removes it if
extraction fails. Extraction counts files and bytes against the offer and
stops past either: the offer is what the user said yes to, and a zip's own
headers can claim anything. Symlink entries are skipped on both sides, as the
Python receiver never recreates them either.

## No fallback from iroh to classic transit

When both peers chose iroh-v1 and iroh cannot connect, the transfer fails
with a message, rather than falling back to classic transit on the same
wormhole. A fallback needs both sides to agree when to give up and what to
try next, a second negotiation that can itself go wrong; iroh already falls
back to its relays, which reach almost anywhere. `--force-classic` is the
manual way out.

## Both peers dial

With relays, iroh hole-punches over the relayed connection and a direct path
follows by itself. Without them (`--iroh-relays disabled`), a connection only
exists if one side can reach the other, and before this the sender was always
the one dialling. Both sides now dial and accept, and the sender's choice of
connection (the one it writes its tag on) settles which one both use, so
nothing new travels on the wire and an older wyrm still connects. The cost is
a second, discarded handshake when both directions work, and a sender whose
dial fails now waits for the receiver's dial rather than failing at once.
True simultaneous hole-punching without relays would also need each side's
public address, which only the relays' QAD probes provide.

## Our own wire form for iroh addresses

`IrohInfo` (`id`, `relays`, `direct`) is defined here rather than serialising
iroh's `EndpointAddr`, whose serde form is iroh's to change between releases.
The endpoint uses the `Minimal` preset: no pkarr or DNS publishing, since the
address only ever needs to reach the one peer, through the encrypted mailbox.

## Close iroh endpoints, never drop them

Dropping an iroh endpoint does not send the QUIC close: the peer only notices
after the 30 s idle timeout, and an ack still in flight is lost. Every path
out of `IrohTransport::connect` and `IrohPipe::finish` closes the endpoint, and
the side that writes the ack waits for the other's close first.

## No UDP segmentation offload on Android

Some Android Wi-Fi drivers silently drop UDP GSO batches: a phone's first
datagrams arrive, then everything it sends in bulk vanishes, so each direct path
it sends on starves until iroh's 15 s path idle timeout and the transfer falls
back to the relay. Seen on a Galaxy A55 sending over a LAN: 2 MB took about 39 s
at 3% direct, about 4 s at 99% direct once GSO was off. The endpoint turns
segmentation offload off on Android only; other platforms keep it.

## iroh-blobs inside the bound connection, one store per hash

The receiver fetches with iroh-blobs over the very connection that passed the
node ID pin and the channel binding: the sender serves blob requests on that
connection's streams and has no `iroh-blobs` ALPN on its endpoint, so nobody
else can ask for anything. The hash travels on the bound control stream, not
the mailbox, so the mailbox protocol did not change. The sender imports by
reference, so a large file is hashed but not copied. The receiver keeps one
store per hash under the cache directory: resuming is reopening it, a
finished transfer or bad data removes one directory, and an interrupted one
leaves it with a message saying where. Nothing evicts abandoned entries; that
is the price of resuming across codes. Two receivers fetching the same content
on one machine at once would contend for the same store; the second fails
rather than corrupting it. Exporting replaces the placeholder partial file by
path, which a local user able to write the destination directory could race
with a symlink; such a user can already write there, so this is left as is.

## Collections between wyrms, decided after pairing, with our own manifest

Between two wyrms a directory is a collection of blobs rather than one zip:
no temporary copy of the whole directory on the sender's disk, no zip
inflated on the receiver's, and every file verified on its own. The sender
cannot know which client the receiver runs before the version messages, so it
only lists the directory before showing the code, and zips it, for a legacy
peer or an older wyrm, once the peer is known; the receiver may wait for the
zip a little longer than with the Python client. The capability is a separate
`offers` entry rather than a new transport name, so an older wyrm keeps iroh
and gets a zip. The manifest is our own JSON rather than iroh-blobs'
`Collection` format, for the same reason as `IrohInfo`: an iroh-blobs upgrade
cannot change the wire, and it carries what we need (sizes up front, so the
offer can be checked before the data, permission bits and empty
directories). The hash sequence itself is a plain list of BLAKE3 hashes.

## Interoperate first, upgrade second

wyrmyon is a magic-wormhole client before it is anything else. A tool that
only talks to itself needs both people to install it; one that talks to the
existing network is useful from the first transfer, and the iroh path is a
bonus when both ends happen to have it.

## Choose the transport after PAKE, not before

The capability advert rides in the encrypted version message. Deciding earlier
(a nameplate prefix, a mailbox side message) would either show legacy clients
something they do not understand or let the mailbox server tamper with the
choice. After PAKE the advert is authenticated by the code, and both peers
decide from the same two messages at once, so there is no race and no
downgrade.

## Always the public mailbox

The sender cannot know which client the receiver will run, so the code has to
live where every client looks. Our own mailbox is only a fallback when the
public one is unreachable, and its codes are marked so a legacy client refuses
them rather than waiting on the wrong server.

## Pin the node ID and bind the channel

The NodeAddr comes through the encrypted mailbox, so pinning its node ID makes
QUIC/TLS reach exactly the endpoint the peer announced. The MAC exchange keyed
from the wormhole key then proves that endpoint belongs to whoever knows the
code. Either check alone leaves a gap; see
[architecture/iroh-v1.md](architecture/iroh-v1.md).

## Legacy path first

Classic transit is built before iroh-v1 (M1 to M3 before M4) because the Python
CLI tests it for free and it is what most transfers will use. The iroh path then
lands as a pure upgrade behind the same `Transport` trait.

## The name: wyrmyon, installed as `wyrmyon` and `wyrm`

A wyrm (a wormhole pun) made of tachyon-like particles: the `-yon` is the
particle ending of tachyon, luxon and tardyon. The name was free on crates.io,
PyPI, npm and Homebrew with no GitHub repository using it. `wyrm` is shorter to
type but taken as a package name on crates.io and PyPI (libraries, without a
`wyrm` binary), so it ships only as a second binary inside the `wyrmyon`
package. Internal crates carry a `wyrmyon-` prefix for the same reason.

## Wheels for distribution

maturin's `bindings = "bin"` puts the native binary in a wheel, so `uvx` and
`pipx` users (the people who already have the Python `wormhole`) get it with no
Python runtime involved, as ruff and uv do.

## Binaries, not crates

wyrmyon ships as release archives and packages (PyPI wheels and a Homebrew
formula later); no crate goes to crates.io (`publish = false` everywhere). The crates
are internals of one tool, not a library with a stable API, and publishing
them would freeze names and versions nobody asked for; `cargo install --git`
still works for Rust users. The workspace crates depend on each other by path
only, so the version lives in one line of the workspace `Cargo.toml`.

`wyrmyon-link` is the one crate meant for another project: Nightglass takes it
as a git dependency pinned to a revision. It stays unpublished too; its API is
kept small (`Settings`, `Host`, `join`, `Channel`) so a pinned revision is easy
to move.

## Our own release workflow, static musl on Linux

The release workflow is ours rather than cargo-dist's: cargo-dist builds
archives, shell and PowerShell installers and MSIs, but no .deb, .rpm or Arch
package, and bolting those onto its generated workflow left two pipelines to
reason about. nfpm builds the .deb and .rpm from one config with `wyrm` as a
real symlink, which cargo-generate-rpm cannot do; makepkg builds the Arch
packages from the PKGBUILDs the AUR will get, so they are tested by the same
run. The Linux binaries are static musl: one binary per architecture for
every package format and distribution, with no glibc floor, as fd and atuin
ship. The x86_64 binary keeps to the x86-64 baseline, C included: 0.5.1
and 0.6.0 were built on an Ubuntu 26.04 runner whose C toolchain targets
x86-64-v3, and ring's X25519 died with SIGILL on an Ivy Bridge Xeon the
moment a peer connected. Thin LTO runs once per target, on the binary that
ships: over every test executable and every workspace binary it was most of
the workflow's time. Every package is installed on a matching system
before the release job (all but the aarch64 Arch package, for want of an
arm64 Arch image), and the release job runs last, so a broken package never
reaches a published release.

## `--update` leaves packages to their package managers

A .deb, .rpm, Arch package, Homebrew keg or MSI records the version and the
files it installed; replacing them in place leaves that record describing a
version that is gone, and the next upgrade comparing against it. So
`--update` only replaces a copy nobody else keeps a record of, and tells
everyone else how to upgrade instead. The updater is selvedge's, shared with
TailGauge and TokenGauge, rather than a third copy of the same download,
lock and replace logic; its `updater` feature leaves the TLS provider to
wyrmyon, which installs ring, the one iroh links, so the binary carries one
crypto library and no C build of aws-lc for musl and Windows arm64.

## The emblem in the QR code, at error correction level H

The QR code carries the wyrm emblem in its middle, so it is encoded at level
H, which recovers about 30% of the codewords, and at version 6 or more, so
the emblem's 13 by 14 patch stays within 12% of the modules; only the badge
itself replaces modules, fewer still. The badge stays off alignment
patterns when a spot near the centre allows it, and covers one only on
versions 7 to 13, whose patterns near the middle leave no gap wide enough:
moving the emblem far off-centre looked worse than leaning on the error
correction there. A terminal that speaks the kitty graphics protocol gets the
picture itself, the others a pixel version, so the code never depends on
graphics support. Unit tests decode the drawn grid with `rqrr` for code
lengths of every kind, with the badge read as dark and as its own light and
dark pixels, and for every version 6 to 40 with each badge module turned
against the code, the worst a camera could read, rather than trusting the
arithmetic.

## One OpenPGP key signs the packages

The RPMs, the Arch packages and `SHA256SUMS` are signed with one ed25519
OpenPGP release key, since that is what rpm and pacman check. It ships in
the repository rather than on a keyserver: users fetch it from
`packaging/wyrmyon.asc` and compare the fingerprint the README prints. The
.deb stays unsigned (apt ignores signatures on local files), and the MSI and
any macOS package would need paid code-signing certificates, which the
project does not have.

## One code for several receivers: a 7-digit nameplate, in turn, ended by a wrong code

`wyrm send --times N` reuses one code rather than printing one code per
receiver, so a group chat gets a single code. The code would have been safe to
reuse only if it were long, but ending the run at the first failed pairing
keeps the attacker to one guess, as with any code, so the usual word count
stays. The nameplate is a random 7-digit number because the server hands out
1 to 999999 and would give a freed small nameplate to a stranger between two
receivers, whose receiver would then meet ours and fail both; for the same
reason a `--code` on a shorter nameplate is refused. Receivers take turns
because the server counts a released side on a nameplate until every side
has released, and the sender joins again as soon as a turn has paired so
that it always holds the nameplate: two receivers on a free nameplate would
pair with each other. Serving them at once is in the roadmap. The cost of
reuse: anyone who sees the code can take a turn until the N are used up.

## `wormhole ssh` leaves the standard appid, and writes only a well-formed key

The mailbox rules pin the file-transfer appid so that legacy clients can read
our codes. The Python client's `wormhole ssh` meets on
`lothar.com/wormhole/ssh-add`, so the same goal asks for that appid here: on
the other one, the two would never meet. It is that client's own standard
appid and nothing about it is ours. The Python invite appends any text to
`authorized_keys`, so a `command=` option or a second line would go in
unnoticed. wyrmyon parses the key first and refuses the rest, at no cost to
interop, since a real public key always passes.

`--user` follows no link, but the default does. As root on another user's
files, a link that user planted could redirect the key into root's
`authorized_keys`, or have root create and hand over a file anywhere, so
`--user` works through `O_NOFOLLOW` descriptors and `fchown`. A user's own
`~/.ssh` is often a link into a dotfiles repository, and following it there
crosses no privilege boundary.

## `wyrm forward`: only between wyrms, the host fixed by the sharer

The forward needs many streams on a long-lived connection, which iroh gives
and classic transit does not: transit is one record pipe per transfer, and
the legacy side would need dilation to carry several. So it runs only over
iroh-v1, and the Python client is turned away with a standard `error`
instead of seeing an unknown offer. The taking side advertises `forward-v1`
rather than the usual `collection-v1`, so a sharing side refuses a plain
`wyrm receive` before sending anything nonstandard. The sharing side
advertises an empty list: if it advertised `forward-v1` as well, two sharers
on one code would each take the other for a taker and wait for an answer
forever. With one role per advert, every mismatch (two sharers, two takers,
a send or receive on either side) ends in a standard `error` on both.

The taker names only a port, never a host: the sharer's spec fixes where each
port leads, so knowing the code reaches exactly what was shared, as a
tailcat address does. The taker listens on `127.0.0.1` by default, so the
forward is not open to the taker's network unless `--bind` asks for it. Each
connection waits for the sharer's status byte before it carries data, which
costs a round trip at connection time and buys a clean refusal (an unshared
port, a dead target) the taker can report.

The mailbox is closed as soon as the connection is up, so a forward that
lasts hours costs the public server the same few messages as a transfer.

## The Android app: Flutter over the Rust crates, the phone always scanning

The app is a full client built on `wormhole-core` and both transports, so it
meets the Python client and other apps on the public mailbox and upgrades to
iroh with a wyrm. Flutter, through flutter_rust_bridge, is the shortest way
to call those crates (async calls and event streams come generated) and
keeps iOS a build target rather than a second app; React Native would need
uniffi-bindgen-react-native and its C++ glue.

Between a phone and a computer, the computer shows the code and the phone
scans it in both directions: `wyrm send --qr` for the phone to receive,
`wyrm receive --new --qr` (`role=leader`) for it to send. Only the phone has
a camera and the computer the bigger screen. On the phone the files are
chosen first and the code scanned after, as a share from another app
already starts with them; the protocol does not mind the order, since the
computer is waiting on the code.
