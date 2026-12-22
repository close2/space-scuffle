# Plan: Two Players over Deterministic Lockstep

The milestone after the skirmish (`docs/milestone.md`): two clients play the same match over a network. This plan
covers the engine-free core, the new crate `lockstep`, which is built, and lists what the client needs next (§6). It
lands when the owner starts the milestone. How players find each other is the owner's: Q0282.

## 1. What the code gives

- `SimWorld::step_into` runs one 40 ms tick from a `TickBundle`: `PlayerCommand`s in order, and nothing else. The world
  hashes itself after every tick (`last_checksum`, schema `CHECKSUM_SCHEMA_VERSION`), so comparing costs nothing extra.
- A starting world is a function of the map file, the ten catalog files, `start_loadouts.ron`, the players' slots and
  loadouts, and one seed (`build_world_with_catalogs`). Catalogs are not hashed: "lockstep peers must load equal files".
- Admission is atomic: one dead or missing recipient refuses the whole command (`MissingRecipient`). The client hides
  this today by checking queued commands again in the tick that runs them (`BattleCommandQueue::prepare_tick`).
- The client's `BattleTickClock` turns frame time into ticks, up to 5 a frame and 250 ms of debt.

## 2. What others do

| Design | How | Taken from it |
|---|---|---|
| *Age of Empires* ([Terrano and Bettner, GDC 2001](https://www.gamedeveloper.com/programming/1500-archers-on-a-28-8-network-programming-in-age-of-empires-and-beyond)) | Peer to peer; turns of about 200 ms, commands run two turns later; turn length follows ping and frame rate; out of sync stops the game | An adaptive delay; players did not notice 250 ms; stop on a desync |
| *Deterministic lockstep* ([Fiedler](https://gafferongames.com/post/deterministic_lockstep/)) | UDP; every packet repeats all unconfirmed input | The transport: over TCP his example hitches every few seconds at 1 % loss |
| *Factorio* ([FFF-76](https://factorio.com/blog/post/fff-76)) | Lockstep peer to peer with a fixed latency for local actions | Its warnings: NAT, and the slowest machine sets the speed |
| OpenRA ([`OrderBuffer.cs`](https://github.com/OpenRA/OpenRA/blob/bleed/OpenRA.Game/Server/OrderBuffer.cs)) | A server passes orders on and slows the clients that are ahead by at most 10 % | Slowing the side that is ahead instead of letting it stall |
| Rollback (GGPO) | Run on at once with a guess, go back when it was wrong | Not taken: going back means copying and re-running a world of hundreds of units several times a frame, to hide a delay strategy players accept |
| State sent by a server | One machine simulates | Not taken: bandwidth grows with the armies, and determinism is already paid for |

## 3. Decisions

- **D-1, crate.** `lockstep` depends on `sim_types` only, beside `thiserror` and `xxhash-rust` (BSL-1.0), both already in
  the workspace. It stands after `opponent` in the layers so that its tests can use real worlds and scripted players.
  Its `clippy.toml` bans floats, hashed collections and clocks. No serialization or network crate is added: the
  encoding is 34 orders and a few integers, and must be bounded field by field anyway.
- **D-2, no input or output inside.** `Lockstep` takes received datagrams and elapsed time and returns ticks to run and
  datagrams to send. The simulated network of the tests, UDP and a later relay are the same to it.
- **D-3, a turn is one tick.** Longer turns save packets nobody misses (25 datagrams a second, 1 to 8 kB/s each way) and
  add up to a turn of delay.
- **D-4, input delay.** At the start of tick `n` a side *seals* its turns up to `n + delay`; new commands go into the first
  turn sealed. The delay is each side's own affair, because only the turns decide what happens: nothing is negotiated and
  a wrong guess costs time, never equality. It starts at 5 ticks (200 ms) and moves between 2 and 25.
- **D-5, pace.** Each side reports the fewest peer turns it recently had in hand. If both together had less than two, both
  raise their delay; after ten calm seconds with six or more, both lower it. A side with fewer than the other is ahead
  and runs a tenth slower until they are level. Measured in simulated time, 180 s each after 20 s to settle:

  | One way, loss | Delay found | Ticks of 4,500 | Late in all |
  |---|---|---|---|
  | under a frame, 0 % | 2 to 3 ticks | 4,500 | none |
  | 25 to 35 ms, 1 % | 4 | 4,498 | none |
  | 80 to 140 ms, 10 % | 7 to 8 | 4,463 | 35 ms |
  | 150 to 200 ms, 3 % | 7 | 4,486 | 15 ms |
  | 300 to 400 ms, 5 % | 12 to 13 | 4,477 | none |

- **D-6, order.** Within a tick a player's commands keep their order; the lower slot's turn goes first on even ticks and
  the other's on odd ones, so neither player always wins a race for a spot. Computer opponents need no messages: both
  machines ask the same script about the same world, behind the players' commands.
- **D-7, units that died on the way.** Because admission is atomic, a move for fifty units would be lost when one of them
  dies during the delay. Before the tick both sides drop recipients that are gone, by the same test on equal worlds
  (`Turn::retain_recipients`).
- **D-8, checksums.** Every tick's checksum travels in the stream, 9 bytes, starting with the starting world's. Both
  sides compare in tick order, so a desync is named at its first tick and a wrong map or rule file before tick 0 runs. A
  desync ends the match without a winner: neither world is the right one, and lockstep has no referee.
- **D-9, the stream.** Turns and checksums form one byte stream per side. Each datagram repeats it from the last byte the
  peer confirmed, up to 1,100 bytes a piece and four pieces at once. One lost datagram costs 40 ms, not a round trip, and
  an order for 400 units needs no case of its own.
- **D-10, start.** The guest says hello with its build, the digest of its rule files, its name and its faction. The host
  refuses with a reason and keeps waiting, or offers the match: map slug and digest, seed, slots, loadouts. Each side
  builds its world and starts sending; tick 0 runs when both sides' first turns are there. The host's settings count; the
  guest sees them and may decline. The build label should hold the crate version and the checksum schema. Two builds of
  one label that differ anyway are caught by D-8.
- **D-11, transport.** UDP from the standard library (`UdpLink`). TCP holds everything back behind a lost segment. QUIC
  crates (`quinn`, `s2n-quic`) bring an async runtime and TLS for guarantees this stream does not need; game crates
  (`laminar`, `renet`) bring their own channels and clocks. Traffic is not encrypted.
- **D-12, hosting.** One player hosts and the other joins by address (default of Q0282). After the handshake both sides
  are equal, so a relay that passes datagrams on can come later without a change to the protocol.
- **D-13, speed.** The match runs at normal speed. A speed both agree on would be a field of the offer.
- **D-14, rejoining** is out of scope. The seed and the turns of a match rebuild its world, so a recording is the way to
  it, and to replays.

## 4. What a player sees

| Case | What the session does | What the client should show |
|---|---|---|
| Waiting for a guest | `Phase::Waiting`; refused guests do not end it | The address to pass on, and why the last guest was turned away |
| No host answers | Ends after 15 s, `NoAnswer` | "Nobody answers at this address" |
| Different version, data or faction | `Version`, `Refused` | What differs, and which version the host has |
| Map missing or different | The client calls `decline`; the host hears `PeerUnplayable` | Which map is missing |
| The other side still loads | `Wait::Loading`, up to 120 s | "Waiting for Ben" |
| Turns are late | `Wait::Peer(time)`; the world stands still, commands are kept | Nothing up to half a second, then "Waiting for Ben", with a button to leave |
| Outage | Waits 30 s of silence, or 30 s without a turn, then `TimedOut` on both sides | The countdown, then "Connection lost", no winner |
| Pause | Either player, three minutes each in all; it ends by itself when spent; only its owner ends it earlier | Who paused, and the time left |
| Leaving | `PeerLeft`, after the leaver's last turns have run, so a finished match ends on both sides | Victory: "Ben left the match" |
| Desync | `Desync` with tick and both checksums, on both sides | "The two games no longer agree", no winner; write setup, commands and checksums to a file |
| Broken protocol | `Violation`, and `Rejected` on the other side | "The other game sent something this one does not understand" |

## 5. A peer is not trusted

- A command carries no player: it belongs to the sender's slot. The simulation judges legality on both sides alike.
  `hostile_tests.rs` sends orders with any unit, index and position into real worlds: 2,400 random commands in each of
  seven runs, and by hand in 54 more; no panic and no diagnostic.
- Bounds, each checked before memory is reserved: 1,200 bytes a datagram, 512 units a command, 32 commands and 1,024
  units a turn, 100 commands a second (a local burst beyond that is spread, not lost), 250 datagrams a second, and no turn
  or checksum an honest peer could not have reached. Exceeding a bound of the stream ends the match.
- Names cannot hold control characters or change the writing direction. Maps and factions are slugs, never paths.
- Each datagram ends with a 64-bit tag keyed by the receiver's random token. Damage, old matches and strangers who cannot
  read the traffic are dropped. It is no cryptography: someone on the path can forge.
- A host takes the first guest that fits, so a stranger who finds the open port can take the seat until the host leaves.
- Lockstep cannot stop a changed client from showing the whole map, since every machine holds the whole world.

**Tests:** `encoding_properties.rs` (every order survives, any bytes are refused or canonical, every cut asks for more);
`session_tests.rs` (handshake, pace, bursts, outages, pauses, goodbyes, noise); `match_tests.rs` (two shipped worlds
commanded by scripts over 80 to 140 ms with 10 % loss, 5 % doubled, 2 % damaged and a 5 s outage give equal checksums at
every tick; a forced difference of one mineral is reported by both sides at its tick, whichever side it is on);
`udp_tests.rs` (real sockets). By hand, `examples/duel.rs`: two processes over local UDP at eight times the speed played two
whole matches, of 13,819 and 16,295 ticks, to the same victory with equal checksums.

## 6. What the client needs next

1. **The local slot.** `battle_presentation.rs` `reset_players` gives control to the first participant;
   `runtime_battle/scene.rs` `focus_battle_cameras` looks at the lowest slot's base; `skirmish/match_up.rs` puts the player
   on the lowest start. All three should read one "local player" of the session. Selection, HUD, fog, minimap and the
   result screen already follow `BattlePresentation::controlled`.
2. **The tick driver** (`battle_pipeline/driver.rs` `advance`): in a network match `Lockstep::next_tick` replaces
   `BattleTickClock::observe`, the `Turn`'s bundle replaces the one `prepare_tick` fills, and `finish_tick` follows
   each step. It must also run while the battle tab is hidden or the window has no focus, or the peer stalls.
3. **Commands** (`commands.rs`): `prepare_tick` checks and drops commands in the tick that runs them, which one side alone
   must not do. Check when the command is given, pass it to `Lockstep::submit`, and apply D-7 to the whole bundle.
4. **Outcomes** (`record_outcome`): it takes the commands at the front of the bundle for local ones. `Turn::local` says
   which are; the submissions are answered in order.
5. **Controls:** the inspector's player picker, the speed slider and "play again" are off in a network match; pause goes
   through `set_paused`; a failure that stops one client (`battle_failure`) calls `leave`.
6. **Screens:** host and join beside the skirmish setup, the cases of §4, and an acknowledgement when an order is given,
   since its effect comes 80 to 320 ms later.
7. **Content:** a digest over the ten catalog files, `start_loadouts.ron` and the opponents' scripts, and one over the map
   (`RulesDigest::of_files`).
8. **A command log** (setup and bundles) for the desync report, which is also a replay.
