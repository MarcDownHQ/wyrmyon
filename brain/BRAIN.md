# wyrmyon brain

How wyrmyon works, written so a developer or an agent can answer questions
without reading the source. Navigate through the indexes; every leaf doc ends
with the source paths it describes. The code is the source of truth: if a doc
disagrees with it, fix the doc. Docs marked **Planned** describe the agreed
design ahead of the code.

wyrmyon is a magic-wormhole client. It meets its peer on the public mailbox and
runs SPAKE2 like every other client, then picks the data transport: classic
transit with a legacy peer, its own iroh-v1 transport when both peers run
wyrmyon.

## Topics

| Doc | What it covers |
| --- | --- |
| [architecture/index.md](architecture/index.md) | How it is built: crates, negotiation, servers, the iroh-v1 protocol, distribution, tests |
| [features/index.md](features/index.md) | What it does, one doc per user-facing feature |
| [glossary.md](glossary.md) | The terms the code and the docs use |
| [decisions.md](decisions.md) | Non-obvious choices and why they were made |

## Find by question

| Question | Go to |
| --- | --- |
| Which crate does what? | [architecture/overview.md](architecture/overview.md) |
| How do two peers meet and agree on a key? | [architecture/wormhole-core.md](architecture/wormhole-core.md) |
| Which HKDF purposes derive which keys? | [architecture/wormhole-core.md](architecture/wormhole-core.md) |
| How does file data travel to a legacy client? | [architecture/transit-classic.md](architecture/transit-classic.md) |
| What protects the receiver from a hostile file offer? | [features/files.md](features/files.md) |
| What stops a zip bomb or a path escape in a directory? | [features/directories.md](features/directories.md) |
| How do several files travel between two wyrms? | [features/directories.md](features/directories.md) |
| When is the transit relay used? | [architecture/transit-classic.md](architecture/transit-classic.md) |
| How do two peers decide between classic transit and iroh? | [architecture/negotiation.md](architecture/negotiation.md) |
| Can a malicious mailbox downgrade the connection? | [architecture/negotiation.md](architecture/negotiation.md) |
| Which servers does it talk to, and why always the public mailbox? | [architecture/servers.md](architecture/servers.md) |
| What does `wyrm` do without a subcommand? | [features/cli.md](features/cli.md) |
| How does an interrupted transfer resume, and where is the cache? | [features/resume.md](features/resume.md) |
| Where do several paths, or `send -R`, land on the receiver? | [features/bundles.md](features/bundles.md) |
| Can a transfer replace a file the receiver already has? | [features/bundles.md](features/bundles.md), [features/files.md](features/files.md) |
| Can one code serve several receivers? | [features/several-receivers.md](features/several-receivers.md) |
| When does `send --delete-source` delete, and what does it refuse? | [features/delete-source.md](features/delete-source.md) |
| How does `wyrm forward` carry a TCP connection, and what can the taker reach? | [features/forward.md](features/forward.md) |
| How is the iroh connection authenticated? | [architecture/iroh-v1.md](architecture/iroh-v1.md) |
| How can another app (Nightglass) pair over a wormhole code? | [architecture/link.md](architecture/link.md) |
| How is it built, packaged and installed? | [architecture/distribution.md](architecture/distribution.md) |
| How does the Android app call the Rust crates, and how is it built? | [architecture/mobile.md](architecture/mobile.md) |
| Why does `wyrm --update` refuse a .deb or MSI install? | [features/update.md](features/update.md) |
| Why would a transfer go through a relay here? | [features/netcheck.md](features/netcheck.md) |
| Which `wormhole` options work when wyrmyon answers to that name? | [features/wormhole-shim.md](features/wormhole-shim.md) |
| What may `wyrm ssh` / `wormhole ssh` write to `authorized_keys`? | [features/wormhole-shim.md](features/wormhole-shim.md) |
| How do tests avoid the public servers? | [architecture/testing.md](architecture/testing.md) |
| Why `wyrmyon` and `wyrm`? | [decisions.md](decisions.md) |

## Features

| Feature | Doc |
| --- | --- |
| Text messages | [features/text.md](features/text.md) |
| Files, relays, receiver-first codes | [features/files.md](features/files.md) |
| Directories, and collections between two wyrms | [features/directories.md](features/directories.md) |
| Verified, resumable transfers | [features/resume.md](features/resume.md) |
| One code for several receivers in turn | [features/several-receivers.md](features/several-receivers.md) |
| Deleting the sent paths once received | [features/delete-source.md](features/delete-source.md) |
| Forwarding TCP ports between two wyrms | [features/forward.md](features/forward.md) |
| The command line: bare arguments, the code prompt and hint, the QR code, the progress bar | [features/cli.md](features/cli.md) |
| Several paths and kept paths (`-R`), merged into the receiver's directories | [features/bundles.md](features/bundles.md) |
| Updating itself | [features/update.md](features/update.md) |
| Checking the network | [features/netcheck.md](features/netcheck.md) |
| Answering to `wormhole`, `wyrm shim` and `wyrm ssh` | [features/wormhole-shim.md](features/wormhole-shim.md) |

What comes next is in [ROADMAP.md](../ROADMAP.md).
