# Changelog

## [Unreleased]

### Changed

- Building the `wyrmyon` Arch package from source takes less time: it compiles
  one binary, not the same program twice.

## [0.11.0] - 2026-12-16

### Added

- `Channel::send_datagram` and `Channel::receive_datagram`: unreliable
  datagrams beside a link's messages, for traffic that must never wait behind a
  lost packet (a game's inputs).
- `wyrmyon-link-udp`: a C library that links programs speaking UDP with a
  wormhole code. The host's program listens on a local port; each follower's
  program talks to it through a local port of its own, directly between the
  machines when the routers allow it, through a relay otherwise.

## [0.10.1] - 2026-12-16

### Fixed

- Sending a directory with a very large number of files to another wyrm (for
  example one holding a link to a whole other drive) no longer fails with
  "the data is bigger than what was offered". When the list of files would be
  over the 16 MiB a receiver accepts, the directory goes as a zip instead, and
  a receiver sent such a list now says so (#45).
- Sending a folder with many files from the app no longer opens every file at
  once while hashing, which could run out of open files.

## [0.10.0] - 2026-12-15

### Added

- `Channel::open_stream` and `Channel::accept_stream`: byte streams beside a
  link's messages, opened by either side, so bulk data never holds the messages
  up.

### Fixed

- Sending from the Android app to a wyrm on the same network now stays
  direct. Before, the direct path kept closing and most of the transfer went
  through the relay, so even small files took up to a minute.

## [0.9.1] - 2026-12-09

### Changed

- The project moved to `github.com/MarcDownHQ/wyrmyon`: the install scripts,
  `wyrm update` and the packages now point there. Old `Arzaroth/wyrmyon` links
  and update checks from earlier versions still redirect.

### Fixed

- The Android app's Open on a received APK now starts the installer (or asks
  to allow installs from wyrmyon first) instead of silently doing nothing,
  and Open after a transfer says when no app can open the file.

## [0.9.0] - 2026-11-24

### Added

- `wyrm receive --new --qr` shows the allocated code as a QR code with
  `role=leader`, the `wormhole-transfer:` URI that asks the phone scanning it
  to send, so a phone sends to a computer by scanning its screen.
- The Android app (`apps/mobile`, Android 10 and newer): files, several files,
  folders and text between a phone and a computer, both ways. Send from the
  share menu or the pickers, then scan the computer's QR code, type its code
  or show one; receive by scanning or typing, with the offer to accept.
  Received files land in `Download/wyrmyon` and are listed on Home. It talks
  to `wyrm` over iroh and to any other magic-wormhole client over classic
  transit, keeps going with the screen off, and its servers can be changed in
  Settings. Its signed APKs, one per ABI, are attached to the release.

## [0.8.0] - 2026-11-16

### Added

- `wyrm forward` forwards TCP ports from one wyrm to another over iroh.
  `wyrm forward 8080` shares `localhost:8080` (or `host:port`) and prints a
  code; `wyrm forward CODE` listens on the shared ports on `127.0.0.1`, or
  `wyrm forward CODE 18080:8080` maps them to other ports. Each connection
  is its own QUIC stream, direct when hole-punching allows, and a reset on
  one end resets the other. It lasts until either side presses Ctrl-C. Both
  sides must run wyrmyon: any other client on the code, a `wyrm send` or
  `wyrm receive`, or two sharers or two takers get a clear error instead.
  `--bind` listens elsewhere than `127.0.0.1`; a forward shares 32 ports at
  most. Sends and receives are unchanged, so older wyrmyon peers are not
  affected.

## [0.7.0] - 2026-11-10

### Added

- `wyrm send --delete-source` deletes the sent paths once the receiver
  confirms it got them, or every receiver with `--times`. A failed or refused
  transfer deletes nothing, a path that changed during the transfer is kept,
  a link goes but not what it points at, and the current and home
  directories, overlapping paths and trees holding a socket, FIFO or device
  are refused. The paths to delete are listed next to the code.

## [0.6.1] - 2026-11-07

### Fixed

- The x86_64 Linux binaries and packages of 0.5.1 and 0.6.0 crashed with
  "illegal hardware instruction" as soon as the peer connected, on CPUs and
  VMs without AVX2: Intel before Haswell, many Pentium, Celeron and Atom
  chips up to about 2021, AMD before Excavator, and VMs whose CPU model hides
  it (such as Proxmox's default). The C code in their crypto was compiled for
  x86-64-v3; it now targets the x86-64 baseline, and the release tests run
  on an emulated near-baseline CPU.

## [0.6.0] - 2026-11-07

### Added

- `wyrm tx` and `wyrm rx` stand for `wyrm send` and `wyrm receive`, as they
  already did under the `wormhole` name. A file named `tx`, `rx` or `ssh` is
  now sent with `wyrm ./tx`, since the bare name is taken by the subcommand.
- `wyrm ssh invite` and `wyrm ssh accept` (also `wormhole ssh ...`) hand an
  SSH public key over and add it to `~/.ssh/authorized_keys`, with the Python
  client on either side. Unlike the Python client, the invite writes only a
  single well-formed public key: no `authorized_keys` options, no second
  line. `--user` works on Unix only and follows no symlink the user may have
  planted. The released Linux builds, packages included, generally find its
  accounts only in `/etc/passwd`, so not LDAP ones; macOS and builds from
  source on glibc ask the system's directory.

## [0.5.1] - 2026-11-02

### Fixed

- 0.5.0 was tagged but never published: its release checks failed on Fedora
  45, whose rpm 6 refuses a package it cannot check, and the check installed
  the .rpm without the release key. They now import the key as a user must,
  and the README says to `rpm --import` it before `dnf install`. This is the
  first published release of the
  [0.5.0 changes](https://github.com/MarcDownHQ/wyrmyon/blob/master/CHANGELOG.md#050---2026-11-02):
  `wyrm send -R`, `wyrm receive --overwrite`, several paths landing side by
  side on another wyrm, hashing while the code waits, and the receiver's
  spinner.

## [0.5.0] - 2026-11-02

### Added

- `wyrm send -R` (`--relative`) keeps each path as typed, the way `rsync -R`
  and `tar` do: `wyrm send -R /etc/x/y.conf` arrives as `etc/x/y.conf`, so
  `wyrm receive -o / CODE` puts it back at `/etc/x/y.conf`. A `/./` in the
  path marks where the kept part starts; a trailing slash changes nothing.
- `wyrm receive --overwrite` replaces what is already at the destination
  (a file, or a symlink, never followed), but never a directory. The old one
  stays until the new data is complete, so a failed transfer loses nothing.

### Changed

- Several paths sent to another wyrm no longer arrive inside a `files`
  directory: they land side by side in the receiver's current directory, or
  under `-o DIR` (created when missing), merged into the directories already
  there. The prompt lists the names the bundle brings at the top, and nothing
  lands outside them. A file already there refuses the whole transfer unless
  the receiver passed `--overwrite`. The Python client, wyrmyon 0.4.0 and
  older, and a wyrm receiving with `--force-classic` still get a `files`
  directory.
- The sender hashes what it sends for iroh while the code waits for its
  receiver, instead of after the two sides meet, so a large file no longer
  holds both ends silent for the time it takes to hash. When the receiver
  arrives before it is done, `Hashing..` comes with a bar of how far it got.
- The receiver no longer sits silent between the code and the offer: a
  spinner says whether it is connecting, waiting for the sender, or waiting
  while the sender prepares the transfer, and for how long.

## [0.4.0] - 2026-10-16

### Added

- `wyrm send --times N` serves N receivers with one code, one after
  another, so the same files can go to several people. Each receiver can
  run any magic-wormhole client. The generated code sits on a 7-digit
  nameplate the server never hands out (a `--code` needs one too), the
  sender holds it between receivers, a failed transfer uses up its turn,
  and a wrong code ends the run, so the code still allows a single guess.

## [0.3.0] - 2026-10-14

### Added

- The `wyrm send --qr` QR code carries the wyrm emblem in its middle: the
  picture itself in Ghostty, kitty and WezTerm (when `TERM` says so, outside
  tmux and the like), and colour pixels in other terminals. It is now
  encoded at the highest error correction level and at least 41 modules
  wide, so it scans just the same.
- The project has a logo, the same emblem, at the top of the README, and
  it is the icon of `wyrmyon.exe`, `wyrm.exe` and the MSI on Windows.
- Run as `wormhole`, wyrmyon takes the Python client's options:
  `send`/`tx` and `receive`/`rx` with `--code`, `-c`, `--text`, `-o`,
  `--accept-file`, `--allocate`, `--only-text`, `--hide-progress`,
  `--no-listen`, `--relay-url`, `--transit-helper` and their `WORMHOLE_`
  environment variables (falling back on the `WYRMYON_` ones), and the QR
  code on by default (`--no-qr` turns it off). `receive -o` replaces an
  existing file, as Python's does, and `recv`/`recieve` work. `-0`,
  `--verify`, Tor, `ssh`, `--ignore-unsendable-files`, `--dump-timing` and
  any appid but the standard one are refused by name.
- `wyrm shim` links `wormhole` to wyrmyon, beside the binary or in
  `~/.local/bin` (`--dir` picks), and refuses when another `wormhole` is on
  PATH; `wyrm shim --remove` removes only a link to wyrmyon. On Windows it is
  a hard link, which `wyrm --update` relinks to the new binary, or warns
  when it cannot.
- `install.sh` and `install.ps1` add that `wormhole` when none is on PATH.
  The packages and the MSI do not ship one.

### Changed

- The progress wyrm is drawn in braille and colour: its whole body wiggles,
  faster as the transfer speeds up, it rests when the transfer stalls,
  and it breathes fire when the speed jumps (say, when the connection goes
  direct, or a stalled transfer resumes) and at the end. Over classic
  transit, as with another magic-wormhole client, it crosses a wormhole in
  the middle of the bar. `NO_COLOR` turns the colour off, `--ascii` still
  draws it in ASCII, and so does a Windows console outside Windows Terminal.
- `wyrm send --code CODE` shows `Wormhole code is: CODE` and the command for
  the other side, as `wyrm send` does with a code it allocates.
- The accept prompt takes any answer starting with `y`, as the Python client
  does, as well as Enter.

### Fixed

- `pacman -U` given the Arch package's URL failed: pacman looks for a `.sig`
  beside it, and the release had none. The Arch packages, the RPMs and
  `SHA256SUMS` are now signed with the release key (`packaging/wyrmyon.asc`,
  fingerprint `D399CF355EE4767B49F8C76E76B59B8342D88151`), and the README
  shows how to trust it.

## [0.2.0] - 2026-10-12

### Added

- `wyrm send --qr` also shows the code as a QR code of
  `wormhole-transfer:CODE`, as the Python client does. Off by default.
- The progress bar is a wyrm eating its way to the end, and the sender now
  draws one between two wyrms too. `--ascii` (or `WYRMYON_ASCII=1`) draws
  it, and the QR code, with ASCII characters only.
- Between two wyrms, a directory or several paths travel as a collection:
  one verified blob per file, with no temporary zip on the sender and no
  extraction on the receiver. An interrupted collection resumes when the same
  files are sent again. Older wyrms and other magic-wormhole clients still get
  a zip, which is now built only once the receiver's client is known.
- `wyrm --update` replaces a copy installed by `install.sh`, `install.ps1` or
  from a release archive with the latest release. A copy installed by the
  .deb, the .rpm, an Arch package, Homebrew, Nix or the MSI is refused, with
  how to upgrade it instead. The MSI now records its ProductCode and install
  directory under `HKCU\Software\wyrmyon`, so its copy can be told apart
  from one `install.ps1` put in the same directory.
- `wyrm netcheck`: local and public addresses, UDP, whether the NAT is easy
  or hard, UPnP, PCP and NAT-PMP, relay latencies, and what that means for
  direct connections.
- Between two wyrms, both sides dial each other, so with
  `--iroh-relays disabled` a transfer works when either side can reach the
  other, not only when the sender can reach the receiver. The cost: a
  sender whose dial fails now waits up to a minute for the receiver's dial
  before giving up, and then says why its own dial failed.
- `--iroh-relays` takes relay URLs (`http` or `https`, separated by commas)
  besides `default` and `disabled`, for relays of your own.
- Between two wyrms, a line says when hole-punching moves the connection
  from the relay to a direct path (or back), and the end of the transfer
  says how much went direct: `Went direct`, `Went through the relay`, or
  `Went 97% direct, the rest through the relay`.

### Changed

- The hint after the code names it: `wyrm CODE` (or `wormhole receive CODE`).
- The receiver's `ok?` prompt accepts on Enter: `ok? (Y/n)`. On Unix,
  anything typed before the prompt appeared is dropped first.
- Wire: the encrypted version message now also advertises
  `"offers": ["collection-v1"]`, and the collection offer goes only to a
  peer that advertised it. wyrmyon 0.1.0 and other magic-wormhole clients
  are unaffected: they get a zip, as before.

### Fixed

- Ctrl-C while `wyrm send` builds a zip file, while `wyrm receive` unpacks
  one, or at the receiver's `ok?` prompt, now ends `wyrm`. It used to print
  `error: interrupted` and hang.
- Between two wyrms, a receive whose final export failed or was cut short
  no longer leaves a cache entry that makes every retry fail: the entry is
  deleted, or started afresh if the process was killed mid-export.

### Security

- A relay the other wyrm advertises is dialled only over https, over http
  on loopback, or when it is one of your own `--iroh-relays`, and never with
  `--iroh-relays disabled`. Before, any URL the peer named was dialled, plain
  http included.

## [0.1.0] - 2026-10-10

### Added

- `wyrm send --text` and `wyrm receive`: text messages to and from any
  magic-wormhole client, over the public mailbox or `--relay-url`.
- `wyrm send FILE`: one file to any magic-wormhole client over a direct
  connection. `wyrm receive` asks before accepting, or takes `--accept-file`,
  and `-o` picks where the file goes. It never overwrites an existing file.
- Directories, sent as a zip file like the Python client does.
- The transit relay fallback, for peers that cannot connect directly:
  `--transit-helper` picks the relay, `--no-listen` turns off inbound
  connections.
- Progress bars (`--hide-progress` turns them off).
- Receiver-first codes: `wyrm receive --new` allocates the code, and
  `wyrm send --code CODE` (or `wormhole send --code`) uses it.
- The iroh-v1 transport: when both sides run wyrmyon, files and directories
  travel over iroh QUIC with hole-punching and n0's relays, bound to the code.
  `--force-classic` and `--force-iroh` override the choice; `--iroh-relays
  disabled` keeps iroh to direct connections.
- Between two wyrms, transfers are verified chunk by chunk (BLAKE3) and
  resume after an interruption: sending the same file again, with a new code,
  fetches only what the receiver does not have yet. Partial data waits in
  `~/.cache/wyrmyon/partial`, `%LOCALAPPDATA%\wyrmyon\partial` on Windows,
  or `WYRMYON_CACHE_DIR`.
- No subcommand needed: `wyrm FILE...` sends, `wyrm CODE` receives, `echo hi |
  wyrm` sends text, and plain `wyrm` asks for a code. An argument that is both
  a code and a file here is refused rather than guessed.
- The code prompt completes words with Tab.
- Several paths at once travel as one bundle, unpacked as a directory named
  `files`.
- Runs on Linux, macOS and Windows, on x86_64 and arm64. Each release has
  .deb, .rpm and Arch packages, a Windows MSI and archives, and
  `scripts/install.sh` and `scripts/install.ps1` install the latest one; the
  Linux binaries are static and run on any distribution.
- Man pages and bash, zsh and fish completions in the Linux packages, the
  archives and what `install.sh` installs; the archives add PowerShell and
  elvish completions.
