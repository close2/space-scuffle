# Plan: a Scripted Computer Opponent

Milestone 1 (`docs/milestone.md`): an opponent that mines, builds, trains an army and attacks until the match ends.
This plan covers its brain (new crate `opponent`), its scripts (`assets/opponents/`) and its hook into the client's
tick. The screen that picks factions and maps is another branch's.

## 1. Rules it keeps

- It acts only through `PlayerCommand`s in the tick's `TickBundle`, like a human. `sim_core` does not know it exists.
- It knows only what its player may know. The brain never receives a `SimWorld`: it receives `Sight` (D-2).
- Deterministic: integers and fixed point only, sorted collections, one `ChaCha8Rng` seeded from the match seed and
  the slot. Equal worlds and equal scripts give equal commands on every platform.
- No unit, structure or faction is named in Rust. A script names them; the catalog says what they can do.

## 2. Decisions

- **D-1, crate.** `opponent` stands directly after `sim_core` in the layers of charter §5. `client` depends on it.
  Its `clippy.toml` bans `HashMap`, `HashSet`, clocks and the types `f32` and `f64`, so the determinism rules are
  compiler-checked there without calling it a simulation crate: its output is input to the simulation, never state,
  and a match replays from the commands alone.
- **D-2, knowledge.** `Sight` wraps `&SimWorld` and one `PlayerId`, keeps both private, and offers only: the
  player's `PlayerView`, its `ForceView` (D-3), the public catalogs, public terrain and node positions, and
  `SimWorld::preview_site`, which already answers from the player's knowledge. Start locations are public (a
  human reads them off the minimap) and come from the map document.
- **D-3, `ForceView`.** `PlayerView` lacks what a player sees on the battlefield itself: their own units with type,
  place, life and current order, and the enemies in sight; the client takes those from the global
  `RenderSnapshot` and filters them. `SimWorld::write_force_view` writes them as one viewer-scoped record in fixed
  point (`sim_types::ForceView`): own entities, shown enemies, and remembered enemy structures. It is a
  separate record, not new fields of `PlayerView`, because the HUD does not need it and must not pay for it.
- **D-4, scripts are goals, not a tape.** A build order is a list of goals in priority order: "from supply N on,
  have C of X" (a structure, a unit, a morph or an upgrade). The brain works on the first unmet goal and saves for
  it. Losses are thereby rebuilt with no extra rule, and one opponent cannot stall on a step that failed.
- **D-5, economy.** Idle workers go to the nearest mineral node not seen spent with the fewest workers. Each finished
  extractor is kept at the script's worker count. Workers are trained up to the script's target; supply
  providers when free supply, counting those on the way, falls under the script's margin. The provider may be a
  structure or a unit: the catalog decides how a thing is made (raise, train, larva or morph).
- **D-6, sites.** A structure goes to the site nearest its hall that `preview_site` accepts, that leaves one free
  cell around other structures and that is clear of the lanes between hall and nodes. A site whose builder gave up is
  not tried again for a while. Extractors go on the gas nodes near a hall.
- **D-7, army.** Producers train the unit furthest below its share in the script's mix. Units gather at a point on the
  enemy's side of the hall. A wave leaves when the gathered supply reaches the script's size, which grows by wave, or
  when patience runs out. It attack-moves to the nearest known enemy structure, else to the places an enemy may be:
  start locations, then resource fields, then whatever ground was seen longest ago. That search always continues, so
  a match cannot end with a hidden last structure.
- **D-7a, last stand.** With no fighter, nothing in the making and every mineral node of its bases seen spent, the
  workers attack, so two mined-out sides still settle the match.
- **D-8, defence.** Enemies near an own structure are met by the units at home; if they are outweighed the wave is
  recalled. A wave that has shrunk under the script's share and faces a stronger enemy goes home.
- **D-8a, recovery.** Under `rebuild_workers` the next worker is paid for before supply, goals and army. A last hall that
  fell is raised again before anything else, and without a hall nothing is saved for: no more money will come in.
- **D-8b, militia.** Armed intruders that the fighters near them do not outweigh are met by workers, `strength_percent`
  of the intruders' worth (the root of life times damage, `forces::might`), called from within `reach`. Against fighters
  at most `most_percent` of those workers are risked; against workers all may come, for that fight decides the match,
  and replacements for the fallen are paid for first. A lone worker calls nobody unless something was hurt in the last
  `grudge_ticks`. Whoever is out returns to mining when no intruder is within `defend_radius` of a structure.
- **D-8c, what is answered.** Only enemies that some fighter has a weapon against. Those that weigh something in a fight
  draw everyone at home who can hit them, hold back waves and new bases, and recall the wave; a worker or an unarmed unit
  gets `stray_hunters` fighters and nothing else changes. One that nobody can hit is left alone.
- **D-8d, power.** A structure of a standing base that lost its power gets a new source beside it. One far from every hall
  no longer counts towards its goal, and a base without a source gets one, so production starts again there.
- **D-9, cadence.** The brain decides every `decision_ticks` (script), offset by slot, so its cost is not paid every
  tick and its speed is human. On other ticks it does no work.
- **D-10, scenario field.** `opponents: [(player_slot: 1, script: "opponents/standard_automaton.ron")]`, optional.
  A script is tied to one start loadout, checked at load.
- **D-11, client hook.** `BattleSession` owns the opponents of its battle and appends their commands to the tick's
  bundle after the human's. Their outcomes are not the human's notices, so they are checked against the bundle and
  then dropped. A restart builds new opponents, so it replays equally.

No prototype (charter §6.4): this is rule-based control without a new algorithm.

## 3. Script format

`assets/opponents/<loadout>.ron`, validated against the catalogs with typed errors: unknown identity, a goal
nobody of the loadout's faction can make, an empty mix, a zero count or cadence.

- identity: `format_version`, `loadout`, `display_name`, `decision_ticks`;
- economy: `worker`, `workers`, `supply_provider`, `supply_margin`, `extractor`, `gas_workers`,
  `rebuild_workers`, `gas_reserve` (banked gas at which the crews mine minerals instead);
- `goals: [(from_supply, have, count)]`;
- `army: [(unit, share)]`;
- `militia`: `strength_percent`, `most_percent`, `reach` (cells), `grudge_ticks`;
- `attack`: `first_wave`, `wave_growth`, `largest_wave` (supply), `jitter`, `patience_ticks`,
  `retreat_percent`, `defend_radius` (cells), `stray_hunters`.

## 4. Steps and proof

1. Contract: crate, script loading, scenario field, `ForceView`. Unit tests of validation; a `sim_core` test that
   `ForceView` hides what fog hides.
2. Mining, workers, gas, supply. Test: every script reaches its worker target and mines gas.
3. Goals, sites, production. Test: every goal of every script is met on its shipped scenario.
4. Army, attack, defence, search. Tests, release profile, on the real files: each script beats an idle player; pairs of
   scripts play to a result; two runs of a match give equal checksums at every checkpoint; losses are rebuilt.
5. Client hook. Test: a session with an opponent issues its commands and the human's notices stay empty.

Measured 2026-12-21 (release, two opponents, 23,843 ticks, a busy server): both together take 0.06 ms a tick on average
and 3 to 5 ms on their worst tick (a site search), beside 2.8 ms for the simulation's step and a budget of 40 ms.
`cargo run --release -p opponent --example spar -- <loadout> <loadout|idle> [seed]` repeats it.

## 5. Out of scope

Expanding to a second base (the shipped skirmish map has one base per player; the scripts can gain it as a goal
later), spells and stances, scouting before the first wave, difficulty levels, transports.
