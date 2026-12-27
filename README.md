# Space Scuffle

Space Scuffle is a real-time strategy game in the spirit of *StarCraft II*: deterministic simulation, crisp unit
control, high-ground vision, turn rates and group movement. Every mobile unit is a glass bubble and every
structure a dome, each playing a video clip of its creature or building ([`DESIGN.md`](DESIGN.md) §1). It is
written in Rust with Bevy, and is meant to be a reference for how to build a large, deterministic, real-time
project ([`AGENTS.md`](AGENTS.md) §1).

<a href="https://close2.github.io/space-scuffle/"><img src="https://close2.github.io/space-scuffle/showcase.webp" width="800" alt="Space Scuffle showcase: a real battle rendered by CI"></a>

The teaser above links to the [full video](https://close2.github.io/space-scuffle/). It is rendered by CI from the
latest green `main` with the real engine on software Vulkan ([workflow](.github/workflows/showcase.yml)); its
closing card is generated from [`DESIGN.md`](DESIGN.md) and the [plan index](docs/plans/README.md).

## Where it is

Every subsystem's status, the test that shows it working and its known gaps are in the table of
[`DESIGN.md` §4](DESIGN.md#4-subsystem-status); the video's closing card counts that table.

## Where it is heading

Active and proposed work is in the [plan index](docs/plans/README.md); decisions waiting for the owner are in
[`docs/questions/`](docs/questions/). Two people can play over a network: one hosts a match and the other joins by
address, over deterministic lockstep. Replays of real matches and a bot API are intent, not built.

## Build and run

With Git, Rust from [rustup.rs](https://rustup.rs) (it fetches the toolchain pinned in
[`rust-toolchain.toml`](rust-toolchain.toml) by itself) and what the system needs for linking:

- **Linux:** the system packages CI installs ([`ci.yml`](.github/workflows/ci.yml)).
- **Windows (x86_64):** the Visual Studio Build Tools with "Desktop development with C++". Git's default settings
  are fine.
- **macOS (Apple silicon):** Apple's command line tools (`xcode-select --install`).

```bash
cargo run --release -p client -- --play
```

There are no ready-made programs to download, but `python3 tools/package/package.py` packs one for the system it
runs on, for a player with neither Rust nor this repository. Windows and macOS are tried by hand on GitHub's machines
([`client-platforms.yml`](.github/workflows/client-platforms.yml)), not on a player's computer yet.

`--play` opens the setup screen: pick your faction, the computer opponent's and its strength, and a map (the one
`assets/maps/skirmish.ron` names is preselected), then start. `--skirmish` starts one
fixed scenario at once, and `--skirmish --scenario <file>` the one in `<file>`; the client logs each match it starts
from the screen as such a file, seed included.

To play against another person, both start the same version with `--play`; their systems may differ. If a match is
refused because the versions differ, `cargo run --release -p client -- --content-identity` prints on each side
what is compared. One picks "Host a
match" and tells the other the address the screen then shows; the other picks "Join a match" and types it. Over the
internet the host's router must let UDP port 7250 through: allowed for IPv6, or forwarded for IPv4.

Contributors start with the engineering charter, [`AGENTS.md`](AGENTS.md).

## Licence

[Apache License 2.0](LICENSE) (also declared in the workspace `Cargo.toml`).
