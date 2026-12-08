# Blueprint: Transport Unload Cadence — one passenger per period, unloading on the move (B-65)

This plan settles bug B-65 of the register ("Unload sets every passenger down at once and stops the carrier",
WP17 of plan [`2026-11-05-sc2-deviation-fixes`](2026-11-05-sc2-deviation-fixes.md), U-19's "unload interval").
It replaces the bare `transport_capacity: u32` capability with a `TransportSpec` that carries StarCraft II
5.0.14's per-transport `CAbilTransport` values as catalog data, makes the carrier set down **one passenger per
`UnloadPeriod`**, adds the game's targeted **Unload All At** (`UnloadAt`) command so a carrier unloads as it
closes on a point, lets an in-place unload **glide** instead of stopping the carrier dead, and finds each
passenger's ground nearest the carrier instead of on a snapped cell ring. On the way it fixes the Warp Prism
analogue's load range (**B-308**, new) and records the transports our catalog lacks (**B-309**, new).

A full plan is required (charter §6): a new mechanic, a new player order, new hashed state and a checksum schema
bump. No shipped world unloads, so no battle or golden trace is expected to move (§8).

**Status of this document:** a stage 1 blueprint under charter §6, written on 2026-12-07 against `main` at
`4b6b564c` (checksum schema 78). Code is read from that tree.
- Line numbers drift, so search for the quoted symbol.
- Claims not confirmed while planning are marked **verify**.
- Later decisions are appended as `## Amendment N (orchestrator, YYYY-MM-DD): <decision>`, numbered from 1.
- An `## As built` section follows the merge.

**Questions and standing rules.**

| Question or rule | State | Where in this plan |
|---|---|---|
| Charter §8: mechanics follow StarCraft II 5.0.14; an unnamed difference is a bug | Standing rule | §2, every D; B-308, B-309 |
| Charter §3.3: no hardcoded identities; mechanics are queried through capabilities read from data | Standing rule | D-1 (every value is `TransportSpec` data; no rule names a unit) |
| Q0002: scoping is the agent's call if written down | Standing rule | §14 |
| Q0061: implementation agents hand back after `cargo gate quick`; a verifier runs `cargo gate package` | Standing rule | §11 |
| Owner, 2026-11-20: no fitting to fixed seed sets; judge on principled properties | Followed: no tuned constant; every value is 5.0.14 data or an existing rule | §7, §8 |
| Owner, 2026-11-24 (movement over matchup claims) | Read; no matrix battle carries a transport | §8 |
| Q0052 (sanctioned deviations) | Read; nothing there touches transports | — |
| Open questions in `docs/questions/open/` (0144, 0173, 0175, 0187, 0189, 0190) | Read 2026-12-07; none touches transports | — |
| Queued plan `2026-12-07-autocast-toggle` (schema 79 provisional, `UnitOrder` tag 28, B-306/B-307) | Read; this plan takes **the next free schema number and order tag at build time** and **B-308/B-309** | §6, WP0 |
| New owner question | One draft (§13): two engine behaviours the data does not state; the plan proceeds on its defaults | §13 |

---

## 1. Summary

Today `step_unload` (`crates/sim_core/src/transport/orders.rs`) collects every live passenger and calls
`set_passengers_down`, which places all of them in the same tick on the first legal cell centre of up to
`UNLOAD_SEARCH_RINGS` (4) rings around the carrier's cell; `end_task` then zeroes the carrier's velocity. To drop
elsewhere the player must queue `UnloadAll` behind a `Move`.

StarCraft II 5.0.14 (§2): both shipped carriers' analogues (Medivac, Warp Prism) have `UnloadPeriod 1` (Normal
seconds, 18 ticks), a card whose only unload button is the targeted `UnloadAt`, `MaxUnloadRange 3`, load `Range`
1 (Medivac) and 5 (Warp Prism), and 8 slots. After this plan:

1. **Data.** `ArchetypeCapabilities::transport: Option<TransportSpec>` with `cargo_space`, `max_cargo_count`,
   `max_cargo_size`, `load_range`, `max_unload_range` and `unload_period_ticks` (D-1).
2. **Cadence.** A carrier sets down at most one passenger per `unload_period_ticks`, timed by a hashed per-carrier
   countdown `Entity::unload_cooldown` that outlives the order (D-3).
3. **Unload All At.** `UnitOrder::UnloadAt { target }`: the carrier flies to the point and sets passengers down,
   one per period, from the first tick it is within its unload reach, so the first drops fall while it is still
   moving; it holds at the point until empty (D-4).
4. **Unload in place.** `UnitOrder::UnloadAll` keeps its meaning (unload here), but the carrier glides to rest by
   its deceleration while it drops, and the order's end does not stop it dead (D-4).
5. **Ground.** Each passenger lands on the legal point nearest the carrier's position, the exact point first,
   within `max_unload_range`; a passenger with no ground is skipped for one that has some (D-5, D-6).
6. **Load range.** The boarding reach becomes the archetype's `load_range` (B-308: the Warp Prism analogue boards
   from 5) (D-2).
7. **Client.** The card's Unload entry arms a targeted mode: a click on the ground orders `UnloadAt`, a click on
   one of the selected carriers orders `UnloadAll` (D-8).

---

## 2. What StarCraft II does

### 2.1 Sources

Data: StarCraft II 5.0.14.94342, the catalog-time copy in `~/scratch/combat_wp3_data/` (and
`~/scratch/triage1207/data/` for `core` and `balancemulti` AbilData). Chain `core → liberty → swarm → void →
voidmulti`, as in plan `2026-11-23-splash-centres` S1; `libertymulti`, `swarmmulti` and `balancemulti` are not in
it. `liberty AbilData:N` is line N of that layer's file. Time: 1 Normal s = 25 / 1.4 = 17.857 ticks, whole-tick
periods rounded half up (S-5 of the deviation-fixes plan).

| # | Source | What it says |
|---|---|---|
| S1 | `core` AbilData:1192–1212 (`CAbilTransport default="1"`) | `Range 1` (:1200), `MaxUnloadRange 3` (:1201), `AllowSmartCmd 1`, `AllowPassengerSmartCmd 1`; no `UnloadPeriod`, `LoadPeriod`, `InitialUnloadDelay` or `InitialLoadDelay` |
| S2 | `liberty` AbilData:1359–1379 (`MedivacTransport`) | `MaxCargoCount 8`, `MaxCargoSize 8`, `TotalCargoSpace 8` (:1361–1363), `UnloadPeriod 1` (:1364), `UnloadAt` face `MedivacUnloadAll` (:1370), `UnloadAll` and `UnloadUnit` `Hidden`, `CargoDeath 1` (:1377) |
| S3 | `liberty` AbilData:1970–1989 (`WarpPrismTransport`) | Same counts (:1972–1974), `UnloadPeriod 1` (:1975), `UnloadAt` face `MedivacUnloadAll` (:1980), `CargoDeath 1` (:1987) |
| S4 | `swarm` AbilData:107–109, :360–362 | Both gain only `LoadValidatorArray NotWidowMineTarget` |
| S5 | `void` AbilData:988–990, :1513–1515 | Both gain only `TargetFilters` (excluding `UnderConstruction`) |
| S6 | `voidmulti` AbilData:695–699 (`MedivacTransport`) | `UnloadCargoEffect PurificationNovaTargettedCasterRB` (a `CEffectRemoveBehavior` gated by `IsDisruptor`, `voidmulti` EffectData:1441–1445); no `Range` or period change |
| S7 | `voidmulti` AbilData:1165–1172 (`WarpPrismTransport`) | **`Range 5`** (:1166), `UnloadCargoEffect WarpPrismUnloadCargoSetEffect` (Disruptor nova removal, EffectData:1647–1651), `LoadCargoEffect WarpPrismLoadDummy` (an empty `CEffectDamage`, EffectData:2144) |
| S8 | `liberty` UnitData:5478, :5484, :5488 (Medivac); :3852, :3861–3862 (Warp Prism), :3915, :3938–3939 (Warp Prism Phasing) | Each carries its transport ability; the card's unload button is `…Transport,UnloadAt` (Row 2, Column 3). No later layer's UnitData changes these buttons (grep of `Transport,Unload` over all layers). Structures' cards use `UnloadAll` instead (Bunker :6203, Nydus :9189/:9940, Command Center :10427/:10497) |
| S9 | `liberty` AbilData:1454–1505, :2922–2943, :3022–3049; `void` AbilData:707–742 | The other multiplayer transports: Bunker (`Range 0`, 4 slots, `MaxCargoSize 2`), Command Center (5, size 1), Overlord (8, `UnloadPeriod 1`, requires `UseOverlordTransport`), Nydus Network and Worm (`InitialUnloadDelay 0.5`, `LoadPeriod 0.25`, `UnloadPeriod 0.5`; `voidmulti` :798–811 sets `MaxUnloadRange 4`) |
| S10 | `balancemulti` AbilData:590–593 | Medivac `UnloadCargoEffect SiegeTankUnloadDelayAB`; not in the chain (§14 F-6) |
| S11 | SC2Mapster wiki mirror, `Data/Abilities/Transport` (`~/scratch/sc2-wiki/sc2mapster/`, secondary) | Field meanings: `Range` is the load range; `MaxUnloadRange` is "range at which units can be unloaded" and "also range of the Unload Target command"; `UnloadPeriod` is the rate at which several units are unloaded; `CargoDeath` kills the cargo with the transport |
| S12 | starcraft-fandom mirror, `Medivac_dropship` (secondary, beta-era statements) | Units drop one at a time with a delay between each; loading is near instant |

Not stated by any source read (§13, U-1 to U-3): whether an unload in progress survives a later non-queued order;
whether `UnloadAt` flies to the point or stops at `MaxUnloadRange`; the order in which cargo leaves.

### 2.2 The rules that follow

1. **One at a time.** A transport sets down one passenger, then waits `UnloadPeriod` before the next (S2, S3, S11,
   S12). For both shipped analogues the period is 1 Normal s = 17.857 → **18 ticks**. With no
   `InitialUnloadDelay` (S1–S7) the first passenger leaves on the first tick the unload can act.
2. **Unload All At.** The card's button is the targeted `UnloadAt` (S8). A transport unloads within
   `MaxUnloadRange` 3 of the target (S1, S11). The plan's reading: it keeps flying to the point and sets passengers
   down from the first tick it is in that range, so with an approach at speed the first ones fall while it moves
   (U-2).
3. **Unload here.** `UnloadAll` (hidden on both cards but present, `ToSelection`) unloads where the transport is.
   In the game the same happens when the targeted button is pointed at the transport itself (**verify** U-2).
4. **Loading** is instant once in `Range` (no `LoadPeriod`, S1–S7): 1 for the Medivac, **5 for the Warp Prism**
   (S7).
5. **Capacity.** `TotalCargoSpace` slots; at most `MaxCargoCount` passengers; a passenger whose `CargoSize`
   exceeds `MaxCargoSize` cannot board (S2, S3, S11). Our passenger's size is its supply rounded up (B-64).
6. **Death.** `CargoDeath 1`: the cargo dies with the transport (S2, S3). Ours already does (`transport/lifecycle.rs`).

### 2.3 Census: 5.0.14 transports against our catalog

| 5.0.14 ability | Analogue in our catalog | Carries `transport_capacity` today | This plan |
|---|---|---|---|
| `MedivacTransport` | `repair_shuttle` (unit 17, `units.ron`) | 8 | `TransportSpec` (8, 8, 8, load 1, unload reach 3, 18 ticks) |
| `WarpPrismTransport` | `phase_prism_saucer` (unit 30, `units.ron`) | 8 | `TransportSpec` (8, 8, 8, **load 5**, unload reach 3, 18 ticks); B-308 |
| `BunkerTransport` | `fortress_bunker_dome` (`structures.ron`) | none (structures have no transport field) | B-309; out of scope (F-1) |
| `CommandCenterTransport` | `foundry_core_dome` (the Command Center analogue) | none | B-309; F-1 |
| `OverlordTransport` | `amber_pollen_dome` (the Overlord analogue, `units.ron`; no Ventral Sacs analogue in `upgrades.ron`) | none | B-309; F-1 |
| `NydusCanalTransport`, `NydusWormTransport` | `subterranean_network_dome` (no worm) | none | B-309; F-1 |
| `DigesterTransport` (`swarm` :318) | none (campaign) | — | — |

The census is reproduced by `~/scratch/b65-plan/probe.sh` (§16) and a grep of `CAbilTransport` over the layers.

---

## 3. Diagnosis (on `main` `4b6b564c`, read from the code)

- **All at once.** `step_unload` fills `economy.passengers` with every live passenger and calls
  `set_passengers_down`, which loops over all of them in the same tick (B-65).
- **Stops dead.** `step_unload` ends with `end_task`, which sets `velocity = ZERO` and `AnimState::Idle`; a carrier
  told to unload in flight stops in one tick instead of gliding by its deceleration (B-39's glide rule; locomotion's
  `coast` would otherwise carry it, since a task order without a goal falls to `walking_goal`'s `_ => coast` arm).
- **No targeted unload.** Only `UnloadAll` exists; "drop there" is `Move` then queued `UnloadAll`, which arrives,
  brakes to rest and then drops everything.
- **Snapped ring placement.** `unload_spot` returns the first legal **cell centre** in ring order over 4 rings (an
  unsourced constant, `UNLOAD_SEARCH_RINGS`) rather than the legal point nearest the carrier, so a passenger can
  land up to half a cell off even on open ground, and a far ring corner wins over a nearer one later in the ring.
- **Capacity is one number.** `capabilities.transport_capacity` (`sim_types/src/commands.rs`) is read by
  `carrier_capacity`, `player_view.rs` (`CarrierView`), catalog validators (`hangar_validation.rs`,
  `strike_validation.rs`) and the client (`battle_hud/catalog.rs`, `battle_input/context_order.rs`,
  `battle_pipeline/commands.rs`); no load range, unload range, period, count or size limit is data.
- **One boarding reach for all.** `BOARDING_REACH` = 1.0 (B-247 sourced it to S1's `Range 1`), so the Warp Prism
  analogue's `Range 5` (S7) is missed: **B-308**.
- **Patience.** A carrier with no ground gives up after `UNLOAD_PATIENCE_TICKS` (50) with `NoUnloadSpace`. The value
  is unsourced (U-3); it is kept.
- **Tick order** (`world.rs` `step_into`): `update_production_and_buffs` (upkeep, cooldowns) runs before
  `update_unit_tasks` (where `step_unload` runs), which runs before `step_movement_and_steering`. So a countdown set
  to P on a drop tick T reaches zero in the upkeep of T + P and the next drop happens at T + P exactly.

---

## 4. A new plan, not an amendment

The transport plans on file do not own unload behaviour:
- [`51-round9-transport-ownership`](51-round9-transport-ownership.md) is the ownership lifecycle (carrier link,
  admission, death groups) and says of itself "It is not a complete transport gameplay feature"; it is frozen
  architecture.
- Plan [`2026-12-03-movement-work-on-solver`](2026-12-03-movement-work-on-solver.md) WP-T1 added only the carrier's
  pickup (`LoadUnit`, B-247).
- The deviation-fixes plan routes B-58 to B-67 to "WP17's own plan" (its §3.10, row WP17 "→ own plan"), and the
  economy rows of WP17 were since settled one plan each (B-66 by `2026-11-23-production-queue`, B-64 by
  `2026-12-05-half-unit-supply`). No WP17 transport plan exists.

This change adds a capability type, a player order, hashed state and a schema bump, and moves the rules of the
unload, so charter §6 requires a full plan. Amending round 9 would mix gameplay timing into a frozen ownership
contract, and amending the deviation-fixes plan would bury a mechanic in a register. A new plan it is; WP4 points
both at it.

---

## 5. Design decisions

### D-1. The data: `TransportSpec`

In `sim_types` (beside the other capability specs; file `sim_types/src/transport.rs`, re-exported):

```rust
/// A carrier's transport ability (`StarCraft` II 5.0.14 `CAbilTransport`; plan
/// `2026-12-07-transport-unload-cadence` D-1). Distances are world units, periods ticks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TransportSpec {
    /// Slots for passengers (`TotalCargoSpace`).
    pub cargo_space: u32,
    /// Most passengers aboard at once (`MaxCargoCount`).
    pub max_cargo_count: u32,
    /// Largest passenger, in slots (`MaxCargoSize`).
    pub max_cargo_size: u32,
    /// Gap between the passenger's and the carrier's edges at which a passenger boards (`Range`).
    pub load_range: SimScalar,
    /// Reach of an unload: an `UnloadAt` acts while the target point is within this distance of the
    /// carrier's edge, and a passenger lands at most this far from the carrier's centre (`MaxUnloadRange`).
    pub max_unload_range: SimScalar,
    /// Ticks from one passenger set down to the next (`UnloadPeriod`, Normal seconds × 25 / 1.4,
    /// rounded half up).
    pub unload_period_ticks: u16,
}
```

- `ArchetypeCapabilities::transport_capacity: u32` is **replaced** by `transport: Option<TransportSpec>`
  (`#[serde(default)]`); `None` means no carrier, exactly where `0` did. The authored RON in `catalog.rs` mirrors it
  (authored distances as `f32`, converted with the loader's checked conversion, as other authored distances are).
- **Validation** (`sim_core/src/catalog/transport_validation.rs`, typed `thiserror` errors in the catalog error
  enum): `cargo_space ≥ 1`; `1 ≤ max_cargo_count`; `1 ≤ max_cargo_size ≤ cargo_space`; `load_range ≥ 0`;
  `max_unload_range > 0`; `unload_period_ticks ≥ 1` (no 5.0.14 transport unloads with period 0; a zero would make
  the cadence vanish); only a **mobile** archetype or a structure may carry one (both are legal in 5.0.14), and an
  archetype with a transport and a hangar is refused as today (`hangar_validation.rs` keeps its rule, re-keyed).
- **Data** (`assets/catalog/units.ron`, each value with its S-citation in a comment):
  - `repair_shuttle`: `transport: Some((cargo_space: 8, max_cargo_count: 8, max_cargo_size: 8, load_range: 1.0,
    max_unload_range: 3.0, unload_period_ticks: 18))`.
  - `phase_prism_saucer`: the same with `load_range: 5.0`.
- **Not data yet** (no shipped analogue needs them, §14 F-2): `LoadPeriod`, `InitialLoadDelay`,
  `InitialUnloadDelay`, `SearchRadius`, validators, cargo behaviours and effects. Adding one later is a field plus
  its rule; none is a placeholder here.
- **Readers migrate** to the spec: `carrier_capacity` → `transport_spec(carrier) -> Option<&TransportSpec>`;
  `CarrierView::capacity` reads `cargo_space`; the validators and client predicates test `transport.is_some()`.
  Behaviour of capacity is unchanged.

### D-2. Admission and boarding read the spec (B-308)

- `admit_load`, `pickup_refusal`, `step_load`, `step_load_unit`: besides free slots, a passenger is refused
  (`CarrierFull`, the existing typed error) when the carrier already holds `max_cargo_count` passengers, and with a
  new `GameCommandError::PassengerTooLarge { carrier, passenger, size, max }` when its slots exceed
  `max_cargo_size`. Both are checked at admission and again at the door, as space is.
- `within_boarding_reach(actor, target)` takes the carrier's `load_range` instead of `BOARDING_REACH`, which is
  removed. `pursue_unit`'s re-aim threshold also used `BOARDING_REACH`; it keeps a goal-staleness tolerance of its
  own, named `PURSUIT_REAIM_GAP` (value 1.0, unchanged), since that is a mover tolerance (B-67 (ii)), not the load
  range.
- B-308 is fixed by data alone: the Warp Prism analogue's passengers board from a gap of 5.

### D-3. The cadence: one hashed countdown per carrier

- `Entity::unload_cooldown: u16`: ticks until this carrier may set the next passenger down; 0 when it may. Set to
  `unload_period_ticks` on each drop; decremented by one in `upkeep.rs` beside `attack_dash_cooldown`. Zero at
  creation; survives a morph (no transport morph ships).
- **It belongs to the carrier, not the order.** Replacing or re-issuing an unload order does not reset it, so a
  player cannot beat the period by re-clicking (the order in 5.0.14 is an ability with its own period; **verify**
  that the game keeps the timer across orders, U-1; the conservative reading never unloads faster than the data).
- **Exact spacing.** With upkeep before tasks (§3), drops at T, T + P, T + 2P …; P-1 tests the ticks exactly.
- **One per tick at most**, whatever the period, and only on a tick where a passenger actually lands; a tick with
  no legal ground for anyone does not start a period (D-6).

### D-4. The two unload orders

Both are task orders (`has_task_order`), stepped by `update_unit_tasks` before movement, at most one drop per
step.

**`UnloadAll` — unload here.**
- Each step: if `unload_cooldown == 0`, set down one passenger (D-5, D-6). The carrier has no task goal, so the
  movement phase's existing `_ => coast` arm glides it to rest by its deceleration (B-39); no movement file changes.
- The order ends when no passenger is left. It ends through a new `finish_task_gliding(id)` (pop the order, clear
  the task leg, emit no event) that **leaves velocity and `AnimState::Walk` alone**, so the glide continues after
  the last drop; `end_task`'s stop remains for every other task.

**`UnloadAt { target }` — Unload All At** (new `UnitOrder` variant; `target` in world units).
- Admission (`admit_unload`, extended): every selected carrier holding passengers takes it; an air carrier's target
  is moved into its domain with the existing `clamp_into_map`; a ground carrier's by the existing nearest-reachable
  rule (S-4). No carrier with passengers → `NothingToUnload`, as today.
- Each step:
  1. `in_reach` = the distance from the carrier's centre to `target` ≤ `max_unload_range` + the carrier's
     collision radius (the point-cast reach convention of `world/casts.rs` `cast_reach`, plan
     `2026-12-07-ability-no-deceleration` D-2; **verify** that the game measures from the edge, U-2).
  2. If no task goal is set and the carrier is not at the point, set the goal to `target` (bounded by
     `MAX_TASK_LEGS`; out of legs → `Unreachable`, as `pursue_unit` does). The walk brakes into the point itself
     (`walking_goal`'s task arm, `brake_short = 0`); arrival clears the goal (locomotion, unchanged).
  3. If `in_reach` and `unload_cooldown == 0`, set down one passenger (D-5, D-6). The carrier is typically still
     moving: this is the moving unload.
  4. An immobile carrier out of reach ends the order with `TaskEventKind::Unreachable` (no new error).
  5. The order ends with `finish_task_gliding` when no passenger is left. A carrier that empties before reaching
     the point does **not** fly on (the order is the unload; U-2).
- **Queueing** works as for every order: `UnloadAt` then Shift-`Move` flies on once empty; a non-queued order
  replaces the unload, and the passengers still aboard stay aboard (U-1 default).

### D-5. Which passenger, and where it lands

- **Order:** ascending `EntityId` among live passengers, as today's `set_passengers_down` (no boarding sequence is
  stored; U-3 records the open question).
- **Ground:** `unload_spot(passenger, carrier)` returns the legal point **nearest the carrier's position**:
  1. the carrier's own position (a body directly below);
  2. otherwise the cell centres within `max_unload_range` of the carrier's position, nearest first, ties in
     today's ring order (`ring_perimeter`), over rings 0 to ⌈`max_unload_range`⌉.

  Legal means `validate_displacement_destination_prevalidated` accepts it (map bounds, ground connectivity of the
  footprint, same-layer occupancy, foundations), unchanged. The search allocates nothing and visits at most
  (2⌈r⌉ + 1)² = 49 cells for the shipped reach. `UNLOAD_SEARCH_RINGS` is removed.
- The passenger keeps today's post-unload state (`unload_transport_prevalidated`: no orders, zero velocity, at the
  spot).

### D-6. Blocked ground

- In one step the carrier tries passengers in D-5's order and sets down **the first that has ground**; a larger
  passenger with no room does not hold back a smaller one behind it. A drop starts the period.
- When no passenger has ground: no drop, the countdown stays 0 (it retries next tick), and `task.wait_ticks` counts
  the tick **only while the carrier is in reach** (always for `UnloadAll`; for `UnloadAt` once `in_reach`), so a
  carrier still flying in never gives up. After `UNLOAD_PATIENCE_TICKS` such ticks the order ends with
  `NoUnloadSpace` (existing event and feed sentence) through `end_task`, passengers aboard. A drop resets
  `wait_ticks`.
- Invariant failures in `unload_transport_prevalidated` are reported as today and count as "no ground" for that
  passenger.

### D-7. What is published

- `CarrierView { entity, slots_used, capacity }` unchanged in shape; `capacity` reads `cargo_space`. The slots fall
  one by one as passengers leave.
- `record_order_paths` (`player_view.rs`) draws an `UnloadAt` like a move to its point (`OrderPathKind::Other`), so
  the viewer sees where its carriers will drop.
- No new event: the drops are visible as units appearing; `NoUnloadSpace` and `Unreachable` already have
  sentences.

### D-8. The command card and the targeted mode (client)

- 5.0.14's card has one unload button, the targeted `UnloadAt` (S8). The card's `CardLabel::Unload` entry becomes
  `CardAction::Mode(CommandMode::UnloadAt)` (new variant), shown when a selected carrier holds passengers (today's
  condition). The entry keeps its position and hotkey.
- In the mode, a left click:
  - on one of the **selected carriers** → `UnitOrder::UnloadAll` to the selection (unload here; S8 / rule 3);
  - anywhere else on the ground (a unit under the pointer gives the ground under it) → `UnitOrder::UnloadAt
    { target }`.
  - Shift queues and keeps the mode, as Shift keeps a targeting mode in 5.0.14 (rally, warp-in). The minimap takes
    the ground point (**verify** the button's `AllowMinimap`; default allowed, as for Move).
- `battle_pipeline/commands.rs`: the order's capability check accepts `UnloadAt` for carriers, like `UnloadAll`;
  `UnloadAt` joins the list of orders with no hangar or rally meaning.
- No new asset, flipbook, shader or media: the passenger's bubble appears where it lands; the 5.0.14 drop animation
  is actor-side presentation and is out of scope (F-4). The cursor uses the targeting cursor of the other point
  modes.

### D-9. Alternatives considered

- **Unload timer in the order** (in `UnitTask`): rejected; re-issuing would reset it and let a player beat the
  period (D-3).
- **Brake into `MaxUnloadRange` and unload while gliding to rest** (the cast-approach rule of plan
  `2026-12-07-ability-no-deceleration` D-2): rejected as the default because the carrier would rest about 3 from the
  clicked point and drop nothing while still fast. It is U-2's alternative; switching is a change of D-4 step 2
  only.
- **Unloading as carrier state that survives a later `Move`** ("moving drop" by issuing Move after the unload
  starts): not chosen without a source (U-1). If the owner's answer says the game does this, the state moves from
  the order to an `Entity::unloading: Option<UnloadTarget>` field (schema stays the one this plan takes if not yet
  merged; otherwise the next free).

---

## 6. Determinism and checksum

- **Integer state only:** one `u16` per entity, one `SimVec2` in the new order. No float; C7 unchanged. Catalog
  values are not hashed (as the other capability specs).
- **Schema: the next free number at build time** (78 on `main` today; the queued autocast plan provisionally takes
  79 and trial K of Amendment 27 may take one too):
  - `Entity::unload_cooldown` (`u16`), encoded after `attack_dash_cooldown` in `checksum/encoding.rs`;
  - `UnitOrder` tag **next free at build time** (27 is `WarpIn` on `main`; 28 is provisionally autocast's
    `SetAutocast`), `UnloadAt`: the tag, then `target`.
  - The doc comment of `CHECKSUM_SCHEMA_VERSION` gains this schema's paragraph.
- **Order independence:** a drop mutates only the carrier and the one passenger; carriers are stepped in ascending
  id; the spot search reads the occupancy of bodies already committed this tick, as today. The movement-order
  rotation probe gives identical checksums for offsets 0, 1 and 7 on the worlds of P-1 to P-6.
- **Goldens.** No golden script loads or unloads (probe, §8). Before re-recording, WP2 runs the **trace-identity
  probe**: a scratch-only build that leaves `unload_cooldown` and the `UnloadAt` arm unencoded and keeps the old
  schema number must reproduce every golden checkpoint and pinned checksum byte for byte. Then `golden_replay.ron`,
  `golden_replay_orders.ron`, the sandbox constant (`sim_fixtures`) and the pinned checksums the gate reports
  (Horizon tests and others) are re-recorded **for the schema only**, on native debug and release and
  `wasm32-wasip1` debug and release.
- **Throughput:** one saturating decrement per entity in upkeep; a bounded 49-cell search per drop. No benchmark
  scenario has a carrier; WP2 reports the `64x64, 400` row.
- **wasm / dependencies:** none new.

---

## 7. Acceptance: principled properties (fixed before implementation)

Worlds use the shipped catalog unless stated. P-1 to P-10 use scratch carrier archetypes built by editing a loaded
catalog in the test (the `grant` pattern of `spellcaster_pipeline_tests.rs`), with their periods and ranges read
back from the spec, so no property but P-14 names a unit or a number from the shipped data.

| # | Property | Test (`crates/sim_core/tests/unload_cadence_tests.rs` unless stated) |
|---|---|---|
| P-1 | Cadence: a carrier at rest with 4 passengers given `UnloadAll` at tick T sets one down at T, T + P, T + 2P, T + 3P (P = its `unload_period_ticks`) and none on any other tick; the order ends at T + 3P | `unload_all_sets_one_passenger_down_per_period` |
| P-2 | Order: passengers leave in ascending `EntityId` | `passengers_leave_in_id_order` |
| P-3 | Glide: a carrier moving at speed v given a non-queued `UnloadAll` drops its first passenger that tick; its speed falls by at most its deceleration per tick until rest; after the last drop it keeps gliding (it is not stopped by the order's end) | `unloading_in_place_glides_to_rest` |
| P-4 | Unload All At: a carrier 20 from the point drops nothing while out of reach; the first drop is on the first tick in reach, at a speed above zero; drops are P apart; it comes to rest within arrival tolerance of the point; all passengers end on legal ground within `max_unload_range` of where the carrier stood when each dropped | `unload_at_drops_from_reach_while_moving` |
| P-5 | Ground: on open ground the first passenger lands exactly at the carrier's position; the next at the nearest legal point; no passenger is ever placed farther than `max_unload_range` from the carrier or on illegal ground | `passengers_land_nearest_the_carrier` (and `transport::orders` unit tests of `unload_spot`) |
| P-6 | Blocked head: a passenger too large for any free spot is skipped for a smaller one behind it; only a landing starts the period | `a_blocked_passenger_does_not_hold_back_the_next` |
| P-7 | No ground: `NoUnloadSpace` after `UNLOAD_PATIENCE_TICKS` ticks in reach, passengers aboard; an `UnloadAt` carrier still flying in does not count ticks | `load_orders_tests::a_carrier_over_nowhere_keeps_its_passengers_and_reports_it` (kept), `a_carrier_flying_in_does_not_give_up` |
| P-8 | Period outlives the order: `UnloadAll`, one drop, `Stop`, `UnloadAll` again next tick → the second drop is not before T + P | `re_issuing_does_not_beat_the_period` |
| P-9 | Replacement (U-1 default): a non-queued `Move` after the first drop ends the unload; the rest stay aboard. Queued (Shift) `Move` after `UnloadAt` runs once the carrier is empty | `a_new_order_ends_the_unload`, `a_queued_move_follows_the_unload` |
| P-10 | Load range (B-308): a passenger boards at a gap of exactly `load_range` and not at `load_range` + ε, for carriers with ranges 1 and 5; `max_cargo_count` and `max_cargo_size` refuse with their typed errors at admission and at the door | `load_orders_tests::boarding_reach_is_the_carriers_load_range`, `…::cargo_count_and_size_are_checked` |
| P-11 | Death mid-unload: the carrier dies after two drops; the two survive, the rest die with it (`CargoDeath`) | `transport_ownership_tests::carrier_death_mid_unload_kills_only_those_aboard` |
| P-12 | Immobile carrier: `UnloadAt` out of reach ends with `Unreachable`, passengers aboard; in reach it unloads | `an_anchored_carrier_unloads_only_in_reach` |
| P-13 | Validation: each D-1 bound refused with its typed error | `catalog/transport_validation.rs` unit tests |
| P-14 | Shipped data: the Medivac and Warp Prism analogues' specs equal §2.3 with their S-citations; no other row has one | `catalog_reference_values_tests::transports_follow_starcraft` |
| P-15 | Runtime data (C6): an edited `units.ron` with `unload_period_ticks: 5` on the Medivac analogue loads in the same binary and its drops are 5 apart | `runtime_catalog_tests::an_edited_unload_period_changes_the_cadence` |
| P-16 | Checksum: worlds differing only in one `unload_cooldown` differ; the `UnloadAt` digest differs by target; the schema constant is the new one | `checksum/encoding.rs` unit tests, `checksum_state_tests` |
| P-17 | Determinism: identical checksums for movement order rotations 0, 1 and 7 on the worlds of P-1 to P-6 | each test |
| P-18 (measured) | Every shipped world is trace-identical: the probe of §6 reproduces every golden checkpoint and pinned checksum at the old schema; the matchup matrix at its seeds of record gives the same winner, survivors and end tick for every battle | WP2 evidence |

**Client (WP3)**, in `card.rs`, `command_mode.rs` and `battle_pipeline/commands` unit tests and the integration
file named:

| # | Property |
|---|---|
| C-1 | A selection with a loaded carrier shows the Unload entry; its action is `Mode(CommandMode::UnloadAt)`; without passengers it is absent |
| C-2 | In the mode, a click on the ground issues one `UnloadAt { target }` to the selection's carriers; a click on a selected carrier issues `UnloadAll`; Shift queues and keeps the mode; Escape or a right click leaves it |
| C-3 | `battle_card_path_tests::load_and_unload_through_right_click_and_the_card` loads by right click, unloads by card and ground click, and sees the passengers land one by one, each at least P ticks after the last |
| C-4 | The order path of an `UnloadAt` is drawn to its point (`order path display` rule's tests) |
| C-5 | Deriving the card and syncing the battle stay allocation-free once warm with a carrier unloading (`sync_steady_state_tests`, `sync_allocation_count_tests` subjects unchanged) |
| C-6 | Every new `GameCommandError` (`PassengerTooLarge`) has a feed sentence (the exhaustive status test) |

---

## 8. Worlds that move (predicted)

- **Probe (static, run while planning):** `~/scratch/b65-plan/probe.sh` lists the carriers (`repair_shuttle`,
  `phase_prism_saucer`) and counts carrier slugs and transport orders in every golden, matrix, scenario, benchmark
  and sandbox file: the only hits are the golden fixtures' re-record **comments** about the `LoadUnit` tag and
  `SquadLoad` in `benches/throughput.rs` (a struct name). No scripted world spawns a carrier or issues `Load`,
  `LoadUnit` or `UnloadAll`, and no production code but the client's card and right click issues them.
- **Traces: none.** No matrix battle (all `AttackMove` and similar orders, no carrier) and no golden world unloads,
  so no position, life or end tick can change.
- **Battles:** no winner, survivor or end tick moves (P-18).
- **Goldens:** re-recorded **for the schema only**, after the trace-identity probe.
- **Tests that change by design:** `load_orders_tests::unload_all_sets_everyone_down_near_the_carrier` (all at
  once → one per period; renamed and rewritten as P-1's sibling), `…::passengers_follow_a_moving_carrier` and
  `transport_pickup_tests` only if their reach assertions used `BOARDING_REACH` for the Warp Prism analogue
  (**verify**; the Medivac analogue's range is unchanged), `card.rs`'s `UnloadAll` slot test, and
  `battle_card_path_tests`'s unload half.
- **Skirmish play:** a player's drop now takes 7 × 18 = 126 ticks (5.04 Faster s) for 8 passengers instead of one
  tick, and with the shipped Medivac analogue (speed 0.14, deceleration 0.007056 per tick, braking run 1.39) an
  `UnloadAt` from afar enters reach (3 + its radius 0.75) about 2.4 world units, some 17 ticks, before it starts to
  brake, and brakes for about 20 ticks, so the drops at 0 and 18 ticks in reach (and likely the one at 36) fall
  while it is still moving.
- **No fitting.** No constant is tuned; every bar is byte identity of shipped traces or a property.

---

## 9. Stop rules (fixed in advance)

| # | Condition | Action |
|---|---|---|
| S-1 | The trace-identity probe differs from any old-schema golden checkpoint or pinned checksum, or any matrix battle differs | Stop; report the first difference with its trace. The plan predicts none |
| S-2 | Any tick sets down more than one passenger from one carrier, or drops are not exactly the spec's period apart in P-1, P-4 or P-15 | Stop |
| S-3 | A carrier's speed falls by more than its deceleration in one tick because of an unload order or its end (P-3) | Stop |
| S-4 | The `UnloadAt` approach needs a change in a movement file (`movement/**`) beyond what D-4 states (it expects none: the task arm and `coast` exist) | Stop; amend D-4 |
| S-5 | Research in WP0 finds a source for U-1, U-2 or U-3 that contradicts D-3, D-4 or D-5 | Stop before WP2; amend the plan (D-9 says which line changes) |
| S-6 | A determinism difference between the four builds or between movement order rotations | Stop |
| S-7 | Throughput below the release benchmark's bar on any row | Stop; report the row |
| S-8 | Any production code names a unit or structure identity to decide a transport rule (C5) | Stop; the rule must read `TransportSpec` |
| S-9 | A client click in the unload mode also reaches the world as a selection change or smart command | Stop |

---

## 10. Client consequences

D-7 and D-8. The `skirmish_match_tests` subject (a skirmish won through input alone) issues no unload and is
unaffected. No asset, flipbook, shader or media changes; `assets/media/required_set.ron`'s transport path is the
carrier's existing clips.

---

## 11. Work packages (commit order)

Base: `main` at or after `4b6b564c`. WP2 touches `entity.rs`, `world/upkeep.rs` and `checksum/encoding.rs`, which
the autocast plan's WP1 also touches: the orchestrator runs them one after the other, and whichever merges second
takes the next free schema number and order tag. Each implementation package hands back after `cargo gate quick`
and the tests it changed; a verifier runs `cargo gate package` on the final tree (Q0061). Builds use
`CARGO_TARGET_DIR=/home/spacescuffle/cargo-target/<worktree>`; workspace-scale cargo runs under
`flock ~/scratch/gate.lock`.

### WP0: records, research and base (XS; docs and scratch)

- `DESIGN.md` §4: B-65's row points to this plan. Register, numbers provisional (the next free at merge; B-306 and
  B-307 are the autocast plan's):
  - **B-308:** "The Warp Prism analogue (`phase_prism_saucer`) boards passengers from a gap of 1. 5.0.14's
    `WarpPrismTransport` has `Range 5` (`voidmulti` AbilData:1166; the Medivac keeps `core`'s `Range 1`,
    AbilData:1200)." Owner: this plan, WP1.
  - **B-309:** "Four 5.0.14 transports have no capability in our catalog: the Bunker (`BunkerTransport`, 4 slots,
    `MaxCargoSize 2`, Terran biological only), the Command Center (5 workers), the Overlord with its transport
    upgrade (8, `UnloadPeriod 1`) and the Nydus Network and Worm (`UnloadPeriod 0.5`, `InitialUnloadDelay 0.5`)
    (`liberty` AbilData:1454–1505, :2922–2943, :3022–3049; `void` :707–742)." Owner: an own plan each (F-1).
- **Research step (U-1 to U-3):** read the sources once more (SC2Mapster mirror's transport, unit-order and trigger
  pages; Liquipedia only if the owner's download rule permits). Record what is found in the evidence file. If none
  settles them, the orchestrator files §13's question with its defaults; WP1 to WP3 proceed on the defaults.
- Base records in `~/scratch/b65/`: the matrix results at their seeds of record, the golden checkpoints and pinned
  checksums at the base commit (for P-18 and S-1).

### WP1: `TransportSpec` and the load range (M; `sim_types`, `sim_core`, `client` compile, data; B-308)

D-1 and D-2: the type, authored struct, loader, validation, the two data rows, every reader migrated (sim and the
client's predicates, so the workspace builds), `BOARDING_REACH` removed, `PassengerTooLarge` with its feed
sentence. No hashed state changes: the goldens must pass **unchanged** at schema 78 (S-1). Tests: P-10, P-13, P-14,
the boarding parts of `load_orders_tests` and `transport_pickup_tests`.

Gate catalog: a new path rule **"transport"** in `crates/gate/suites.ron` (paths
`crates/sim_types/src/transport.rs`, `crates/sim_core/src/transport/**`,
`crates/sim_core/src/catalog/transport_validation.rs`; targets `sim_core/load_orders_tests`,
`sim_core/transport_pickup_tests`, `sim_core/transport_ownership_tests`, `sim_core/unload_cadence_tests` (from
WP2), `sim_core/runtime_catalog_tests`, `sim_core/catalog_reference_values_tests`, `client/lib`,
`client/battle_card_path_tests`).

### WP2: the cadence and Unload All At (M–L; `sim_types`, `sim_core`; B-65)

Two commits:

1. **State, order and schema.** `Entity::unload_cooldown` and its upkeep decrement; `UnitOrder::UnloadAt` with its
   encoding and every exhaustive match (entity order lists, `world/commands.rs`, `hangar/commands.rs`,
   `player_view.rs`, the client's `battle_pipeline/commands.rs` arm so the workspace builds; admission still
   answers as for an unsupported order); the schema bump. Trace-identity probe (scratch only, never committed) and
   P-18's comparison against WP0; then the goldens and pinned checksums for the schema. Tests: P-16.
2. **Rules.** D-3 to D-7: `step_unload` rewritten for one drop per period, `step_unload_at`, `finish_task_gliding`,
   `unload_spot` nearest-first, D-6's blocked rules, `admit_unload` for both orders, the order path. Tests: P-1 to
   P-9, P-11, P-12, P-15, P-17; the rewritten `load_orders_tests` unload tests.

### WP3: the card (S; `client`)

D-8: `CommandMode::UnloadAt`, the card entry, the click resolution, Shift and minimap. Tests C-1 to C-6. No
simulation file changes.

### WP4: bookkeeping (XS; docs)

- `DESIGN.md`: B-65 and B-308 **fixed** (commits, evidence); the "Transport" subsystem row gains one clause (one
  passenger per period from data, Unload All At); B-67's row: boarding reach is now data (`load_range`); B-309 as
  registered.
- Pointers: plan `2026-11-05-sc2-deviation-fixes` §3.10 and U-19 (unload interval) → this plan; plan
  `51-round9-transport-ownership` gains a one-line forward pointer.
- This plan's `## As built`; `docs/plans/README.md` row → `Done`.
- Evidence file `docs/evidence/2026-12-07-transport-unload-cadence.md`: the census and probe output, the research
  step's findings, the trace-identity probe, P-18's comparison, P-1 and P-4 tick tables.

---

## 12. File ownership

| File | WP | Change |
|---|---|---|
| `crates/sim_types/src/transport.rs` (new), `lib.rs`, `commands.rs` (`ArchetypeCapabilities::transport`, `UnitOrder::UnloadAt`) | 1, 2 | D-1, D-4 |
| `crates/sim_core/src/catalog.rs`, `catalog/transport_validation.rs` (new), `catalog/hangar_validation.rs`, `catalog/strike_validation.rs` | 1 | D-1 |
| `crates/sim_core/src/transport/orders.rs`, `transport/tests.rs` | 1, 2 | D-2 to D-6 |
| `crates/sim_core/src/entity.rs`, `world/upkeep.rs` | 2 | D-3 (field, creation, decrement, order lists) |
| `crates/sim_core/src/economy/mod.rs` (dispatch, `finish_task_gliding`), `world/commands.rs`, `hangar/commands.rs` | 2 | D-4 |
| `crates/sim_core/src/player_view.rs` | 1, 2 | D-7 |
| `crates/sim_core/src/checksum.rs`, `checksum/encoding.rs` | 2 | §6 |
| `assets/catalog/units.ron` | 1 | D-1 data |
| `crates/sim_core/tests/unload_cadence_tests.rs` (new), `load_orders_tests.rs`, `transport_pickup_tests.rs`, `transport_ownership_tests.rs`, `runtime_catalog_tests.rs`, `catalog_reference_values_tests.rs`, `checksum_state_tests.rs`, other tests filtering on `transport_capacity` (mechanical), golden fixtures and pinned checksums | 1, 2 | §7, §6 |
| `crates/gate/suites.ron` | 1 | path rule |
| `crates/client/src/battle_hud/card.rs`, `battle_hud/catalog.rs`, `battle_input/command_mode.rs`, `battle_input/context_order.rs`, `battle_pipeline/commands.rs`, `battle_pipeline/status.rs`; `crates/client/tests/battle_card_path_tests.rs` and the client tests filtering on `transport_capacity` | 1 (predicates, status), 2 (arm), 3 | D-8 |
| `DESIGN.md`, this plan, `docs/plans/README.md`, evidence | 0, 4 | records |

---

## 13. Owner question (draft; filed by the orchestrator only if WP0's research does not settle it)

**Draft Q: How does a 5.0.14 transport unload in motion?** Three engine behaviours that no data field states:

- **U-1.** After an Unload All (in place or At) has started, does a later non-queued order (a Move) end the
  unload, or does the transport keep dropping as it flies (a "moving drop")? *Default: the new order ends the
  unload; passengers still aboard stay aboard (D-4, P-9).*
- **U-2.** Does Unload All At fly to the clicked point and drop from 3 away on the way in, or stop at 3 from the
  point and drop there? Is the 3 measured from the transport's edge or centre? Does pointing it at the transport
  itself unload in place? *Default: flies to the point, drops from 3 measured from the edge, and pointing at
  itself unloads in place (D-4, D-8).*
- **U-3.** In which order do passengers leave (loading order, or some other), and does a transport with no ground
  below ever give up? *Default: by unit id, and it gives up after 50 ticks in reach (today's rule) (D-5, D-6).*

Proposed measurement: in the 5.0.14 editor's unit tester, load a Medivac with 8 Marines in a known order, issue
Unload All At to a point 15 away and watch where and when each lands; repeat with a Move issued after the first
drop; repeat over a cliff. Blocking: no. Every default is reversible by D-9's one-line changes.

Not an owner question: the load range, the period, capacity and placement follow the data (§2) or keep today's
rule.

---

## 14. Out of scope and decisions recorded (Q0002)

| # | Item | Why | Brought back by |
|---|---|---|---|
| F-1 | The Bunker, Command Center, Overlord (Ventral Sacs) and Nydus transports (B-309) | No analogue carries a transport capability; each needs its own mechanic (Bunker range bonus and fire from inside, Command Center `LoadAll` and worker filter, Overlord upgrade requirement, Nydus shared hold and `InitialUnloadDelay`) | Their own plans; `TransportSpec` gains the fields they need |
| F-2 | `LoadPeriod`, `InitialLoadDelay`, `InitialUnloadDelay`, `SearchRadius`, `LoadAll` | No shipped analogue sets them (S1–S7); they would be untested fields | The first transport that sets one |
| F-3 | Unloading a chosen passenger (`UnloadUnit`, the cargo panel) | Hidden button in 5.0.14 (S2, S3); our HUD has no cargo panel | A HUD cargo-panel plan |
| F-4 | The drop animation (actor `Unload Drop Anim`) | Presentation only, needs media (charter §1.2: no fake animation) | A media plan |
| F-5 | `NotWidowMineTarget` (S4), the Disruptor's Purification Nova cargo effects (S6, S7) | Neither mechanic is modelled on a passenger | The plans that model them |
| F-6 | `balancemulti`'s Siege Tank unload delay (S10) | Outside the project's 5.0.14 chain | A chain decision by the owner, if ever |
| F-7 | Warp Prism Phasing mode loading and unloading (S8) | The mode is not modelled (B-69) | The phasing plan reuses `TransportSpec` |
| D-r1 | Passengers leave in id order | No source for the game's order (U-3); keeps today's rule and needs no new hashed sequence | §13 answer |
| D-r2 | One card entry (targeted) for every shipped carrier; a click on a selected carrier unloads in place | 5.0.14's Medivac and Warp Prism cards (S8) | — |
| D-r3 | `UNLOAD_PATIENCE_TICKS` kept at 50, counted only in reach | Unsourced either way (U-3); counting in reach stops a carrier giving up in flight | §13 answer |

---

## 15. Risks

- **Reach measurement (U-2).** If the game measures `MaxUnloadRange` from the centre, our drops start about one
  carrier radius (0.75) early. Minor and recorded; a one-term change in D-4.
- **Tests that pin the old instant unload** (client and sim) change by design; each is rewritten to the cadence, not
  loosened.
- **Merge order with the autocast plan.** Both bump the schema and add an order tag. Whichever merges second
  re-numbers at build time and re-records goldens once more for the schema only.
- **Crowded drop zones.** Nearest-first placement under a resting carrier fills outward ring by ring; with eight
  large passengers the last may land up to `max_unload_range` away, as in the game's spread. Pushing then separates
  them (existing contact rules).

---

## 16. Material (scratch, not committed)

- `~/scratch/b65-plan/probe.sh`: the static probe of §8 (carriers in the catalog; transport orders and carrier slugs
  in goldens, matrix, scenarios, benches and sandbox; production callers of the orders).
- `~/scratch/b65/` (WP0, WP2): base records, the trace-identity probe's build and its comparison.

---

## As built

Built on branch `transport-build` from `main` `67c248e2` (after the autocast build), in §11's commit order. Evidence:
[`docs/evidence/2026-12-07-transport-unload-cadence.md`](../evidence/2026-12-07-transport-unload-cadence.md).

- **Numbers.** Checksum schema **80** and `UnitOrder` tag **29** (the next free after autocast's 79 and 28); bugs
  **B-308** and **B-309** as reserved.
- **WP0** (`b208b835`): B-65 points here; B-308 and B-309 registered. The research step settled none of U-1 to U-3
  (evidence §2); S-5 did not fire, the defaults stand, and §13's draft question goes to the orchestrator.
- **WP1** (`7af11d5d`): `TransportSpec` and its catalog checks (`TransportRefusal`, `CatalogError::InvalidTransport`),
  the two data rows, every reader migrated, `PassengerTooLarge` with its feed sentence, `BOARDING_REACH` removed and
  `PURSUIT_REAIM_GAP` (1.0) named. B-308 fixed by data. A selection's too-large passengers are left out of a `Load`
  like non-walkers; `PassengerTooLarge` refuses the command only when nobody else is left. When the passenger count
  (`max_cargo_count`) binds before the slots, `CarrierFull` carries free and needed places instead of slots. Goldens
  green unchanged at schema 79.
- **WP2** (`55570dd6`, then `25be3667`): the countdown, `UnloadAt`, schema 80; the trace-identity probe reproduced
  every golden checkpoint and pin at schema 79 and the matrix byte for byte (S-1 did not fire); goldens and pins
  re-recorded for the schema only, green on the four builds. Then the rules of D-3 to D-7. `transport_spec` returns
  the spec by value (it is `Copy`) rather than a reference. "At the point" (D-4 step 2) is read as: the carrier
  walked a leg that ended in reach; then it holds. No movement file changed (S-4 did not fire). The final matrix is
  byte-identical to the base (P-18). Throughput floor held on every row (S-7).
- **WP3** (`ce427fde`): `CommandMode::UnloadAt`; the card's Unload entry arms it; a click on a selected carrier orders `UnloadAll`,
  on another unit the ground under it, on the ground `UnloadAt`; Shift queues and keeps the mode (the shared
  targeting rule); the minimap takes the point.
- **WP4**: `DESIGN.md` B-65 and B-308 fixed, the Transport row and B-67's clause; pointers from the deviation-fixes
  plan (B-65 row, U-19) and round 9; this section; the evidence file.
