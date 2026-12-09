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

---

## Amendment 1 (planning, 2026-12-08): B-314 (load order, self-targeted unload in motion) and B-309's Command Center, Planetary Fortress and Overlord transports

Written against `main` `d618564b` (checksum schema 80, `UnitOrder` tag 29 the last taken). It is planned, not
built; an `## As built (Amendment 1)` section follows its merge. Line numbers drift: search for the quoted symbol.

### A1.1 Why an amendment, and what it settles

- **B-314** (registered by the orchestrator on closing Q0193, 2026-12-08; on `main` once the docs branch merges):
  the owner's 5.0.14 notes say (1) a self-targeted Unload All drops passengers continuously while the transport
  keeps flying, and a later `Move` does not cancel it; (2) passengers leave in load order (cargo slot). This plan
  built the opposite defaults (D-4 "a non-queued order replaces the unload"; D-5 "ascending `EntityId`"; U-1,
  U-3). The fix changes D-4 and D-5 of this plan and nothing outside its subsystem.
- **B-309** (registered by this plan's WP0): five 5.0.14 transports have no capability. This amendment decides
  each (A1.3). The three it builds (Command Center, Planetary Fortress, the Overlord's transport form) need no new
  subsystem: they are rows of the `TransportSpec` this plan introduced, plus four fields, one carrier command
  (`LoadAll`), one release rule (a carrier that does not kill its cargo) and one upgrade effect. The two it defers
  (Bunker, Nydus) each need a subsystem of their own (fire from inside; a hold shared across a network) and get
  their own plans, as §14 F-1 said.

So this is an amendment, not a new plan: every change extends `TransportSpec`, `transport/orders.rs` or
`transport/lifecycle.rs`, which this plan owns. A full plan's level is kept (charter §6: it moves hashed state and
the checksum format).

**Brief correction.** The brief describes the Overlord's transport as depending on an upgrade. That was true before
Legacy of the Void (`liberty` AbilData:2929, `Load` requires `UseOverlordTransport`, the Ventral Sacs research).
In the project's 5.0.14 chain it is a **per-unit morph** into a separate unit type (`voidmulti` AbilData:822–823,
:1192–1218; A1.2 S17–S19), and A1.3 plans it as one. The Command Center's capacity, on the other hand, does depend
on an upgrade (Neosteel Armor, S16).

**Owner rules applied.** Charter §3.3 / C5: no rule names a unit; every carrier is a `TransportSpec` row, the
Overlord's form is a morph row, the Command Center's passenger rule is a list of slugs in data (the 5.0.14
`CValidatorUnitType`). Q0190 (a): a genuine 5.0.14 fix may restate a matrix battle with a trace; none is predicted
to move (A1.8). Q0002: each deferral is recorded in A1.13. Movement code is not touched (stop rule S-A3).

### A1.2 Sources (5.0.14.94342, chain `core → liberty → swarm → void → voidmulti`, as §2.1)

| # | Source | What it says |
|---|---|---|
| S13 | `core` AbilData:1192–1212 (`CAbilTransport default="1"`) | `Range 1`, `MaxUnloadRange 3`, `AllowPassengerSmartCmd 1`, `AllowSmartCmd 1`; `TargetSorts` `TSInterruptible` then `TSDistance` (the order `LoadAll` picks targets in); no `UnloadPeriod`, no `CargoDeath`, no `SearchRadius` (each 0 unless a row sets it) |
| S14 | `liberty` AbilData:1478–1505 (`CommandCenterTransport`) | `MaxCargoCount 5`, `MaxCargoSize 1`, `TotalCargoSpace 5`, `SearchRadius 8`; `Load` hidden, `LoadAll` face `CommandCenterLoad`, `UnloadAll` face `CommandCenterUnloadAll` (`ToSelection`), `UnloadAt` and `UnloadUnit` hidden; `AllowPassengerSmartCmd 0`, `AllowSmartCmd 0`; `LoadValidatorArray CommandCenterTransportCombine`; no `UnloadPeriod`; no `CargoDeath`; `DeathUnloadEffect RemoveCommandCenterCargo` |
| S15 | `liberty` ValidatorData:1267–1272; EffectData:1593–1598; UnitData:10415, :10426–10427 (CommandCenter), :10490 (CommandCenterFlying), :10701 (PlanetaryFortress); `swarm` AbilData:82–84 | The validator is `CValidatorUnitType SCV`. `RemoveCommandCenterCargo` kills the cargo only when `IsCommandCenterFlying`: a landed Command Center that dies sets its SCVs down alive. The Command Center and the Planetary Fortress carry the ability (the Orbital Command does not: no `AbilArray` names it). `swarm` adds `NotWidowMineTarget` only |
| S16 | `voidmulti` UpgradeData:254–271 (`TerranBuildingArmor`, Neosteel Armor) | Besides +2 structure armour: `Abil,BunkerTransport,MaxCargoCount` and `TotalCargoSpace` +2; `Abil,CommandCenterTransport,MaxCargoCount` and `TotalCargoSpace` **+5** |
| S17 | `liberty` AbilData:2922–2943 (`OverlordTransport`); `swarm` :185–187; `void` :290–292; `voidmulti` :822–826 | 8/8/8 slots, `UnloadPeriod 1`, `CargoDeath 1`, `UnloadAt` the card's unload button; `voidmulti` sets the `Load` button's requirement to `UseSingleOverlordTransport` (the `IsTransportOverlord` behaviour, `liberty` UnitData:945, which only the `OverlordTransport` unit has) |
| S18 | `voidmulti` AbilData:1192–1218 (`MorphToTransportOverlord`); UnitData:1186–1200 (Overlord card) | A `CAbilMorph` on the Overlord: cost 25 minerals and 25 gas, `Requirements HaveLair`, via `TransportOverlordCocoon` into `OverlordTransport`, `Abils`/`Stats` delay 21 Normal s (375 ticks exactly), `Interruptible`, `SuppressMovement` with `AbilClassEnableArray CAbilMove 1` and `CAbilStop 1` (the cocoon moves) |
| S19 | `liberty` UnitData:906–972 (`OverlordTransport`), :1695–1742 (`TransportOverlordCocoon`); `voidmulti` UnitData:2767–2777; UpgradeData:564–568 (`overlordspeed`) | Transport form: 200 life, `Radius 1`, `SeparationRadius 0.75`, `Speed` 0.914 and `Deceleration` 1.625 (`voidmulti`), Pneumatized Carapace sets its speed to 2.1445. Cocoon: 200 life, `LifeArmor 2`, `Speed 1.875`, `Sight 5`, `Radius 0.625` |
| S20 | `liberty` AbilData:1454–1477 (`BunkerTransport`); BehaviorData:1087–1095 (`BunkerWeaponRangeBonus`) | Bunker: `Range 0`, 4/2/4, `RequiresTerran`, `Biological` filter, `LoadCargoBehavior BunkerWeaponRangeBonus` (+1 weapon range to cargo, which fires out); no `CargoDeath` |
| S21 | `liberty` AbilData:3022–3049; `void` :707–742; `voidmulti` :798–811 | Nydus Network and Worm: `PlayerHold 1` (one hold per player across every network and worm), 255/8/1020, `LoadPeriod 0.25`, `InitialUnloadDelay 0.5`, `UnloadPeriod 0.5`, `MaxUnloadRange 4` |
| S22 | SC2Mapster mirror `Data__Abilities__Transport` (`~/scratch/sc2-wiki/sc2mapster/pages/`, secondary) | `LoadAll` "seeks and loads every target inside the radius" (`SearchRadius`, used by the Command Center); `Death Unload Effect` applies when the transport dies "and the Cargo Death flag is not enabled": all cargo is unloaded |
| S23 | starcraft-fandom mirror `Overlord__StarCraft_II_`, `Command_center`, `Bunker` (secondary) | LotV: "each overlord is upgraded individually … requires a lair"; Command Center holds 5 SCVs (10 with the upgrade); a destroyed Bunker's occupants "emerge unharmed" |
| S24 | Owner, Q0193 answer (2026-12-08) | Self-targeted Unload All drops continuously while flying and is not cancelled by a later `Move`; ground-targeted `UnloadAt` stops and unloads and a `Move` cancels it (as built); passengers leave by cargo slot / load order; the 50-tick give-up is fine |

The census of §2.3 is re-run by `~/scratch/transport2-plan/probe.sh` (A1.14).

### A1.3 B-309's scope, transport by transport

| 5.0.14 transport | Analogue | Decision | Why |
|---|---|---|---|
| `CommandCenterTransport` on the Command Center | `foundry_core_dome` | **Build** (A1.6) | Rows of `TransportSpec` plus `LoadAll`, a passenger list, the smart-command flags and the release on death; no new subsystem |
| the same on the Planetary Fortress | `planetary_bulwark_dome` | **Build** (A1.6) | Same ability (S15); its morph from the Command Center keeps the cargo |
| Neosteel Armor's +5 Command Center slots | `neosteel_armor` (`upgrades.ron`) | **Build** (A1.6 D-A9) | One upgrade effect read by the spec query; the Bunker's +2 waits for the Bunker |
| `OverlordTransport` via `MorphToTransportOverlord` | `amber_pollen_dome` → new transport form via a new cocoon | **Build** (A1.7) | Two archetype rows and one morph row on the existing morph system (plan `2026-12-02-morphs-larva-warpin-power`); no media, as for every Swarm-only row (that plan's Q-C: no client match fields the Swarm; the cocoon rows of `units.ron` carry none) |
| `BunkerTransport` | `fortress_bunker_dome` | **Defer** (F-A1) | Without passengers firing out with +1 range (S20) a Bunker that only holds units would misrepresent it (charter §1.2). Firing from inside is a combat subsystem: target acquisition and weapon origin at the carrier, a range behaviour on cargo, cargo that cannot be hit |
| `NydusCanalTransport`, `NydusWormTransport` | `subterranean_network_dome` (no worm analogue) | **Defer** (F-A2) | `PlayerHold` (S21) is a per-player hold shared by every network and worm, plus the worm's summon and emergence, `LoadPeriod` and `InitialUnloadDelay`: a subsystem of its own |

B-309 stays open for the Bunker and the Nydus after this amendment; its row is restated (WP-A0).

### A1.4 Diagnosis on `main` `d618564b` (read from the code)

- `step_unload_toward` (`transport/orders.rs`) collects passengers by scanning `entities` in ascending id, and
  `set_one_passenger_down` takes the first with ground: **id order** (B-314 (2)). Nothing records when a passenger
  boarded; `load_transport_prevalidated` (`transport/mod.rs`) only sets `transport_carrier`.
- `UnitOrder::UnloadAll` is a task order at the front of the queue; a non-queued `Move` replaces the queue, so the
  unload ends (B-314 (1)). A queued `Move` waits until the carrier is empty.
- `transport_spec` returns the archetype's spec unchanged; no upgrade can change a carrier's slots.
- Structures' capabilities are built in `catalog.rs` with `transport: None` (the `StructureDef` conversion); no
  structure can be a carrier.
- `reap_transport_groups` (`transport/lifecycle.rs`) kills every passenger of a dead carrier: `CargoDeath` is
  assumed for all.
- `unload_spot` bounds a landing by `max_unload_range` from the carrier's **centre**. For a 5×5 structure of radius
  2.75 that leaves only the four cell centres 3 away on the axes: everything else within 3 lies under its own
  footprint. A structure carrier needs the bound from its edge (D-A7).
- The client's `context_order.rs` orders `Load { carrier }` when a selected walker right-clicks a friendly carrier
  with room. With the Command Center a carrier, a worker right-clicking its own town hall would board instead of
  returning cargo; 5.0.14 forbids that with `AllowSmartCmd 0` / `AllowPassengerSmartCmd 0` (S14).

### A1.5 B-314: the design

#### D-A1. Load order: a hashed boarding sequence

- `SimWorld::next_boarding_seq: u64` (hashed, world header) and `Entity::boarding_seq: u64` (hashed; 0 when not
  aboard). `load_transport_prevalidated`, the one commit point of every boarding (`Load`, `LoadUnit`, `LoadAll`),
  stamps the passenger with the counter and increments it (checked; overflow is a `TransportInvariant`, unreachable
  in practice). `unload_transport_prevalidated` sets it back to 0.
- **D-5 is replaced:** passengers leave in **ascending `boarding_seq`** (first aboard, first out). The collected
  buffer in `step_unload_toward` is sorted by `boarding_seq` before `unload_step` (at most `max_cargo_count`
  entries, on the retained buffer; no allocation). D-6's skip rule (a passenger without ground is passed over for
  the next) is unchanged.
- The sequence is world-wide rather than per carrier so that one counter orders every boarding exactly as it was
  committed, including two boardings of one carrier on one tick.
- "Cargo slot" and load order agree as long as no passenger leaves from the middle of the hold. Ours never do (no
  `UnloadUnit`, §14 F-3); when a passenger is passed over for want of ground the later one leaves first, as D-6
  already says. Q-A U-6 asks about slot reuse.

#### D-A2. Self-targeted Unload All is carrier state, not an order

D-9's third alternative is taken, in the form S24 states.

- `Entity::unload_here: Option<UnloadHere>` (hashed): `UnloadHere { idle_ticks: u16 }`. While it is `Some`, the
  carrier sets passengers down **at its own current position**, one per `unload_period_ticks` (D-3's
  `unload_cooldown`, shared), **whatever its order queue holds**.
- `UnitOrder::UnloadAll` stays the order a player issues (the card's click on a selected carrier, a structure's
  Unload All button, a queued `UnloadAll`). When it reaches the front of the queue it **sets `unload_here` and
  finishes at once** through `finish_task_gliding` (no stop, no event). Consequences:
  - a non-queued `Move` (or `AttackMove`, `Patrol`, `HoldPosition`, `Follow`, `ScanMove`) issued afterwards does
    not end the drop: the carrier flies the new order and drops as it goes (S24);
  - a Shift-queued `Move` behind `UnloadAll` starts on the next tick, and the drops continue along its path (Q-A
    U-5 asks; the default follows from the state model);
  - `UnloadAll` with nothing behind it leaves the carrier idle, gliding to rest by its deceleration (B-39), dropping
    as before: P-3 holds unchanged.
- **The stream step.** A new pass `step_unload_here` runs in the task phase, right after `update_unit_tasks` and
  before movement (`world.rs` `step_into`), over carriers in ascending id with `unload_here` set, through the
  shared `unload_step` with `target = None` (one drop at most per tick for a period ≥ 1; D-A8 for period 0). It
  allocates nothing (the passenger buffer is the retained one).
- **What ends it** (each clears `unload_here`):
  1. the hold is empty (cleared on the tick of the last drop; no event);
  2. a non-queued `Stop` (5.0.14's `stop` ability is the one that cancels a unit's commands; default, Q-A U-4);
  3. a ground-targeted `UnloadAt` reaching the front of the queue (it owns the drops from then on; the shared
     countdown keeps the period);
  4. a load order involving the carrier being admitted (`Load` targeting it, `LoadUnit` or `LoadAll` issued to
     it), so a carrier never drops a unit it is picking up (default, Q-A U-4);
  5. the carrier's death (it has no state left), or a morph of the carrier (A1.6 D-A10);
  6. no ground for anyone on `UNLOAD_PATIENCE_TICKS` (50) consecutive ticks **while the carrier is at rest**
     (zero velocity and no goal): it ends with the existing `NoUnloadSpace` event, passengers aboard. `idle_ticks`
     counts those ticks and resets on any drop or any tick the carrier moves. A moving carrier never gives up, since
     it may yet pass over ground (S24 keeps the 50-tick guard; this keeps it for the resting case, P-7).
- **Ground-targeted `UnloadAt` is unchanged** (S24: it flies to the point, stops and unloads, a later `Move`
  cancels it).
- **Client.** No input change: the unload mode's click on a selected carrier already issues `UnloadAll` (D-8).
  `CarrierView` gains `unloading: bool` (`unload_here.is_some()` or an `UnloadAt` at the front), so the HUD can show
  a carrier still dropping after its order changed. It is presentation only.

#### D-A3. What does not change

D-3 (the countdown belongs to the carrier), D-4's `UnloadAt` rules, D-6's skip and the 50-tick patience of
`UnloadAt`, `finish_task_gliding`, the placement search (except its bound, D-A7) and every movement file.

### A1.6 B-309: the Command Center and the Planetary Fortress

#### D-A4. `TransportSpec` gains five fields

```rust
/// Whether passengers die with the carrier (`CargoDeath`); otherwise they are set down when it dies.
pub cargo_death: bool,
/// Whether a right click boards (`AllowSmartCmd` and `AllowPassengerSmartCmd`; both are set or cleared
/// together by every 5.0.14 transport).
pub smart_load: bool,
/// Radius of `LoadAll`'s search, world units, gap between the carrier's and the passenger's edges
/// (`SearchRadius`); `None` when the carrier has no Load All.
pub load_all_radius: Option<SimScalar>,
/// The only archetypes that may board (a `CValidatorUnitType` load validator); empty means any.
pub passenger_types: Vec<UnitTypeId>,
/// Whether the card's unload button is the targeted Unload All At (`UnloadAt` shown) rather than an
/// untargeted Unload All (`UnloadAll` shown); D-A11.
pub targeted_unload: bool,
```

- `passenger_types` is authored as slugs and resolved at load (an unknown slug is a typed `CatalogError`), as the
  catalog resolves other slug lists. It makes the spec `Clone` rather than `Copy`: `transport_spec` returns the
  effective spec by value (D-A9), built from a borrowed archetype spec.
- `unload_period_ticks` may now be **0** (S13: the Command Center and the Bunker set no `UnloadPeriod`); D-1's
  validation drops its `≥ 1` bound and D-A8 gives 0 its meaning.
- Existing rows gain the fields explicitly (`cargo_death: true`, `smart_load: true`, `load_all_radius: None`,
  `passenger_types: []`, `targeted_unload: true`), each with its S-citation (S2, S3, S13).
- Structures may carry a spec: the structure row (`StructureDef` in `catalog.rs`) gains `transport:
  Option<TransportSpecDef>`, carried into its `ArchetypeCapabilities`; validation is D-1's plus the new fields'
  (`load_all_radius > 0` when set).
- **Data** (`structures.ron`, each value cited):
  - `foundry_core_dome` and `planetary_bulwark_dome`: `cargo_space 5`, `max_cargo_count 5`, `max_cargo_size 1`,
    `load_range 1.0`, `max_unload_range 3.0`, `unload_period_ticks 0`, `cargo_death false`, `smart_load false`,
    `load_all_radius Some(8.0)`, `passenger_types ["welder_drone"]` (the SCV analogue), `targeted_unload false`
    (S13–S15).

#### D-A5. Admission reads the new fields

- A passenger whose archetype is not in a non-empty `passenger_types` is refused at admission and at the door with
  a new `GameCommandError::PassengerNotAccepted { carrier, passenger }` (with its feed sentence), as
  `PassengerTooLarge` is (WP1 of this plan). In a multi-unit `Load` it is left out like a too-large passenger.
- `smart_load` is a client rule only: `context_order.rs` offers no right-click `Load` or `LoadUnit` involving a
  carrier whose spec has `smart_load: false`, so a worker right-clicking its town hall keeps its current meaning
  (return cargo, gather). The simulation still admits explicit `Load` commands to such a carrier (5.0.14 keeps
  `Load` as a command, hidden on the card).

#### D-A6. `UnitOrder::LoadAll`: the carrier calls passengers in

- New order (`UnitOrder` tag: the next free at build, **30 provisional**), admitted for carriers whose spec has
  `load_all_radius`; otherwise `NotCapable`. It is an instant order: when it reaches the front of the queue the
  carrier picks passengers and gives each a non-queued `Load { carrier }`, then finishes (no event).
- **Who** (S13 `TargetSorts`, S14, S22): the carrier owner's live, completed units within `load_all_radius` (gap
  between edges) that pass `passenger_types`, `max_cargo_size` and `can_board`, ordered by `TSInterruptible` then
  `TSDistance`. Every order of ours a boarding unit could hold is interruptible (`can_board` already excludes
  units that are morphing, constructing or carried), so the order is **centre distance, ties by ascending id**.
  Picked while their slots fit in the free `cargo_space` and the free count; a unit already holding `Load` to this
  carrier counts as picked and keeps its order.
- Admission ends an `unload_here` stream (D-A2 rule 4).
- The candidate scan is one pass over the owner's entities with a bounded retained buffer (at most `cargo_space`
  candidates kept, nearest first); no allocation once warm.

#### D-A7. Landing bound measured from the carrier's edge

- A passenger lands at most `max_unload_range` **from the carrier's edge** (its collision radius for a unit, its
  `radius` for a structure), as `UnloadAt`'s reach already is (D-4 step 1). The ring search covers rings 0 to
  ⌈`max_unload_range` + radius⌉: 7 rings and at most 13² = 169 cell centres for a 2.75-radius structure, 5 rings
  and 121 for the 1.0-radius Overlord form. The PERFORMANCE RATIONALE block of `unload_spot` is restated with these
  bounds (one search per drop, or per passenger in a period-0 drop of at most `max_cargo_count`).
- For the shipped Medivac and Warp Prism analogues (radii 0.75 and 0.875) the bound grows from 3 to 3.75 and
  3.875 from the centre.
  This changes only which far cell a crowded drop may use; nearest-first is unchanged, and no shipped world unloads
  (A1.8). It is 5.0.14's edge convention, applied to both reaches alike.

#### D-A8. Period 0: everyone down in one tick

A spec with `unload_period_ticks == 0` sets down, in one step, every passenger that has ground, in D-A1's order,
each placed after the previous one is committed (so they do not overlap). The countdown is not touched. Those
without ground stay aboard and the step counts as a no-ground tick only when nobody landed. (`UnloadPeriod` unset
on both structure transports, S13–S15; the engine's default of 0 is the plan's reading, Q-A U-9.)

#### D-A9. Neosteel Armor adds slots: an upgrade effect read by the spec query

- New `UpgradeEffect::ModifyTransport { target_slug, cargo_space_delta: u32, max_cargo_count_delta: u32 }`
  (validated: the target has a transport; `max_cargo_size ≤ cargo_space` stays true).
- `transport_spec(carrier)` returns the archetype's spec plus the deltas of every `ModifyTransport` among the
  owner's completed upgrades that targets the carrier's archetype. It reads the completed-upgrade state, which is
  already hashed, so no new state. Every reader (admission, door, `CarrierView::capacity`, the client) goes through
  it.
- **Data** (`upgrades.ron`, `neosteel_armor`, S16): `ModifyTransport` +5/+5 for `foundry_core_dome` and
  `planetary_bulwark_dome`. The Bunker's +2/+2 waits for the Bunker (F-A1).

#### D-A10. Death and morph of a carrier that keeps its cargo

- **Death.** Before `reap_transport_groups` forms death groups, a release pass sets down every passenger of each
  dead carrier whose spec has `cargo_death: false`, all in that tick, in D-A1's order, by D-A7's search around the
  carrier. Placement ignores the dead carrier's own footprint (**verify** how occupancy holds a dead structure
  until the reap; the pass must see its cells as free). A passenger with no ground dies with the carrier, as today
  (Q-A U-8). The landed Command Center's SCVs survive (S15: `RemoveCommandCenterCargo` acts only on the flying
  one, which we do not model, B-69 family).
- **Morph.** A carrier with passengers aboard may morph only into an archetype whose effective spec holds them
  (Command Center → Planetary Fortress keeps its five). A morph into an archetype without a transport, or with too
  few slots (Command Center → Orbital Command, S15), is refused at admission with a new
  `GameCommandError::MorphWithCargo { entity }` while anyone is aboard (default, Q-A U-7). A morph clears
  `unload_here`.

#### D-A11. The card (client)

- 5.0.14's structure cards show `LoadAll` and an untargeted `UnloadAll` (S14, S15); the Medivac, Warp Prism and
  Overlord cards show the targeted `UnloadAt` (S8, S17). The fifth field `targeted_unload: bool` says which. The
  card's Unload entry is `CardAction::Mode(CommandMode::UnloadAt)` when it is true (as built) and a direct
  `UnitOrder::UnloadAll` to the selection's carriers when it is false.
- A carrier with `load_all_radius` shows a Load entry issuing `UnitOrder::LoadAll` (5.0.14 position: row 2,
  column 0 on the Command Center, S15; the Unload All entry at row 2, column 1). The entries keep the card's
  existing slot rules; the Command Center's train, rally and morph entries do not move (**verify** against
  `card.rs`'s slot table; stop rule S-A8 if the skirmish's input path changes).

### A1.7 B-309: the Overlord's transport form

- **Two archetype rows** in `units.ron` (slugs provisional; the build may rename them within the Swarm theme):
  - `amber_ferry_dome` ("Amber Ferry Balloon"; `sc2_analogue` "Overlord (transport)"), `amber_pollen_dome`'s row
    with S19's differences: `max_speed` 0.914 × 0.056 = **0.05118**, `deceleration` 1.625 × 0.003136 (as the
    Overlord row), `separation_radius` 0.75, its `creep_generation` kept (S19: `GenerateCreep` on its card), and
    `transport: Some((8, 8, 8, load 1.0, unload reach 3.0, 18 ticks, cargo_death true, smart_load true,
    load_all_radius None, passenger_types [], targeted_unload true))` (S17).
  - `amber_ferry_cocoon` (the `TransportOverlordCocoon` analogue): S19's values (200 life, armour 2, sight 5,
    radius 0.625, speed 1.875 × 0.056 = 0.105), no weapon, no transport, never built, as the other cocoon rows.
  - `unit_type_id` the next free at build (55 and 56 on `main` `d618564b`). No `veo_prompts` and no media, as every
    Swarm-only row (A1.3).
- **One morph row** on `amber_pollen_dome`: `into "amber_ferry_dome"`, `via Some("amber_ferry_cocoon")`, `ticks
  375.0` (21 Normal s), the cost increment 25/25 (S18; the morph pays the target's totals less the source's, so the
  transport row's costs are the Overlord's plus 25/25), `requires_structures ["canopy_grove_dome"]` (HaveLair; a
  Hive analogue meets it through `meets_requirement`'s forward morphs), `mobile_while_morphing: true` (S18), the
  refund and cancel values of the Brood Lord cocoon row, which is the same `CAbilMorph` shape (**verify** S18's
  `Cancelable` default against it).
- **Pneumatized Carapace** gains `ModifyUnitStat` for `amber_ferry_dome` with `move_speed_delta` (2.1445 − 0.914)
  × 0.056 = **0.0689** (S19).
- No sim code: the morph, the cocoon, the transport and the upgrade exist. The plain Overlord analogue stays a
  non-carrier, as 5.0.14's `UseSingleOverlordTransport` makes the plain Overlord's `Load` unusable (S17).
- `meets_requirement` will count the transport form as meeting a requirement on the Overlord analogue; no row
  requires it (WP-A3 checks with a grep).

### A1.8 Worlds predicted to move (restated with traces under Q0190 (a) if any does)

- **Probe** (`~/scratch/transport2-plan/probe.sh`, output `probe.out`, run on `d618564b`): no golden, matrix,
  scenario, benchmark or sandbox file issues `Load`, `LoadUnit`, `UnloadAll` or `UnloadAt`, spawns a Medivac or Warp
  Prism analogue, an Overlord analogue, researches `neosteel_armor` or scripts a morph. `golden_replay.ron` spawns
  a `foundry_core_dome` per player (lines 701–702); with no load order a carrier town hall behaves exactly as now
  (it carries nobody, and an empty carrier's death or morph takes the old path).
- **Traces: none predicted.** No battle's winner, survivors or end tick and no golden position, life or event moves.
  WP-A1 runs §6's trace-identity probe (new state left unencoded, old schema number) before re-recording; WP-A4
  compares the matchup matrix at its seeds of record byte for byte against WP-A0's records.
- **If anything moves** (stop rule S-A1): stop, find the tick and entity where the first difference appears, and
  report it with a trace. A difference that comes from one of these 5.0.14 fixes may then be restated with that
  trace (Q0190 (a)); anything else is a bug in the build.
- **Goldens and pins** are re-recorded for the schema only, on native debug and release and `wasm32-wasip1` debug
  and release.
- **Tests that change by design:** `unload_cadence_tests::passengers_leave_in_id_order` (→ load order),
  `…::a_new_order_ends_the_unload` (split: still true for `UnloadAt`, false for `UnloadAll`),
  `…::a_queued_move_follows_the_unload` (for `UnloadAll` the move starts at once), P-5's distance assertion (edge
  bound), card tests of the Command Center's entries, `context_order` tests where a worker right-clicks its town
  hall (must keep returning cargo), and catalog census tests that count carriers or unit rows.
- **Skirmish play:** a player can drop while flying (Unload, click the carrier, then Move), pull SCVs into the
  Command Center (Load) and pop them out at once (Unload All); a Command Center's death no longer kills SCVs inside.

### A1.9 Determinism and checksum

- **New hashed state:** `Entity::boarding_seq` (`u64`), `Entity::unload_here` (`Option<UnloadHere>`: a presence
  byte, then `idle_ticks` `u16`), both encoded after `unload_cooldown`; `SimWorld::next_boarding_seq` (`u64`) in
  the world header; `UnitOrder::LoadAll` (its tag, no payload). Catalog values (the new spec fields, the rows, the
  upgrade effect) are not hashed.
- **Schema: the next free number at merge, 81 provisional.** Trial K′ of the Horizon plan is building now and also
  names 81 provisionally; whichever merges second takes the next free number and re-records goldens once more for
  the schema only. The `UnitOrder` tag likewise (30 provisional). The `CHECKSUM_SCHEMA_VERSION` doc comment gains
  the paragraph.
- **Order independence:** boardings are stamped at their commit, in the existing deterministic step order;
  `step_unload_here` runs carriers in ascending id; `LoadAll` sorts by (distance, id); the death release runs dead
  carriers in ascending id, before the reap. Movement-order rotations 0, 1 and 7 give identical checksums on the
  worlds of P-A1 to P-A9.
- **Throughput:** `step_unload_here` touches only flagged carriers (none in any benchmark scenario); the spec query
  adds a scan of the owner's completed upgrades, read only by transport code. WP-A1 reports the `64x64, 400` row.
- **wasm / dependencies:** none new; no float enters state (`load_all_radius` is a `SimScalar` from the loader's
  checked conversion).

### A1.10 Acceptance: principled properties (fixed before implementation)

Worlds use the shipped catalog, or scratch archetypes made by editing a loaded catalog in the test (the `grant`
pattern), with values read back from the spec. File `crates/sim_core/tests/unload_cadence_tests.rs` unless stated;
new file `crates/sim_core/tests/structure_transport_tests.rs` for P-A10 to P-A17.

| # | Property | Test |
|---|---|---|
| P-A1 | Load order: passengers boarded in the order C, A, B (ids A < B < C) leave C, A, B; with a period of P, at T, T + P, T + 2P | `passengers_leave_in_load_order` (replaces `passengers_leave_in_id_order`) |
| P-A2 | Same-tick boardings leave in the order they were committed; `boarding_seq` is 0 again after landing | `same_tick_boardings_keep_their_commit_order` |
| P-A3 | Moving drop: a carrier given `UnloadAll` then, after its first drop, a non-queued `Move` 20 away keeps dropping one per P along its path; each passenger lands within the edge bound of where the carrier was on its drop tick; the carrier never slows for a drop | `a_move_does_not_cancel_unloading_here` |
| P-A4 | Queued: `UnloadAll` then Shift-`Move`: the move starts on the next tick and the drops continue along it | `a_queued_move_starts_at_once_and_the_drops_continue` |
| P-A5 | `UnloadAt` unchanged: a non-queued `Move` after its first drop ends it, the rest stay aboard (S24) | `a_move_still_cancels_unload_at` (the old `a_new_order_ends_the_unload`, narrowed) |
| P-A6 | Ends: `Stop`; an `UnloadAt` (which then drops at its point, the period unbroken); a `Load` targeting the carrier; emptying. After each, nobody else is dropped | `what_ends_unloading_here` |
| P-A7 | No ground at rest: a resting carrier over nowhere ends with `NoUnloadSpace` after `UNLOAD_PATIENCE_TICKS`; one flying over nowhere toward ground never gives up and drops once over ground | `load_orders_tests::a_carrier_over_nowhere_keeps_its_passengers_and_reports_it` (kept), `a_flying_carrier_unloading_here_never_gives_up` |
| P-A8 | Period outlives the stream: `UnloadAll`, a drop, `Stop`, `UnloadAll` → the next drop is not before T + P (P-8 for the stream) | `re_issuing_does_not_beat_the_period` (extended) |
| P-A9 | Edge bound: no passenger lands farther than `max_unload_range` + the carrier's radius from its centre, nor on illegal ground; on open ground the first lands at the carrier's position | `passengers_land_nearest_the_carrier` (bound restated) and `unload_spot` unit tests |
| P-A10 | Structure carrier: a `foundry_core_dome` given 5 workers by `LoadAll` holds them; `UnloadAll` sets all five down on the same tick on legal ground around it, within its edge bound | `a_command_center_loads_and_unloads_its_workers` |
| P-A11 | `LoadAll` picks the nearest eligible units within the radius, ties by id, up to free slots and count; units out of radius, of another type, too large or of another owner are not picked; a unit already on its way counts | `load_all_calls_the_nearest_eligible_units` |
| P-A12 | `passenger_types`: another archetype is refused with `PassengerNotAccepted` at admission and at the door; empty list accepts any | `only_listed_passengers_board` |
| P-A13 | Death without `CargoDeath`: the carrier dies with 5 aboard; all 5 stand on legal ground that tick, alive; with `CargoDeath` (the Medivac analogue) they die | `a_command_centers_workers_survive_its_death`; `transport_ownership_tests::carrier_death_mid_unload_kills_only_those_aboard` (kept) |
| P-A14 | Morph: Command Center → Planetary Fortress with 5 aboard keeps them; → Orbital Command is refused with `MorphWithCargo` while anyone is aboard and admitted once empty | `a_loaded_command_center_morphs_only_into_a_carrier` |
| P-A15 | Neosteel Armor: after its research the owner's Command Centers hold 10 (admission, door and `CarrierView::capacity`); the other player's still 5 | `neosteel_armor_adds_five_slots` |
| P-A16 | Period 0: one tick sets down everyone with ground; those without stay aboard; only a tick where nobody lands counts toward patience | `a_zero_period_sets_everyone_down_at_once` |
| P-A17 | Overlord form: an `amber_pollen_dome` without a Lair analogue is refused the morph; with one it pays 25/25, becomes the cocoon, may move, and after 375 updates is the transport form with an 8-slot spec; the plain Overlord analogue cannot be loaded (`NotCapable`) | `the_overlord_morphs_into_a_transport` (in `morph_tests` or this file) |
| P-A18 | Shipped data: the specs of the five carriers and the morph row equal A1.2's values with their citations; no other row has a spec; `neosteel_armor` carries the two `ModifyTransport` effects | `catalog_reference_values_tests::transports_follow_starcraft` (extended) |
| P-A19 | Runtime data (C6): an edited `structures.ron` with `max_cargo_count: 3` on the Command Center analogue loads in the same binary and refuses a fourth worker | `runtime_catalog_tests::an_edited_command_center_capacity_applies` |
| P-A20 | Validation: each new bound refused with its typed error (unknown passenger slug, `load_all_radius ≤ 0`, a `ModifyTransport` on a non-carrier) | `catalog/transport_validation.rs` unit tests |
| P-A21 | Checksum: worlds differing only in one `boarding_seq`, one `unload_here`, or `next_boarding_seq` differ; `LoadAll`'s digest differs from every other order's; the schema constant is the new one | `checksum/encoding.rs` unit tests, `checksum_state_tests` |
| P-A22 | Determinism: identical checksums for movement-order rotations 0, 1 and 7 on the worlds of P-A1 to P-A16 | each test |
| P-A23 (measured) | Every shipped world is trace-identical: the trace-identity probe reproduces every golden checkpoint and pin at schema 80 (or the base's number); the matrix at its seeds of record gives the same winner, survivors and end tick in every battle | WP-A1 and WP-A4 evidence |

**Client (WP-A4):**

| # | Property |
|---|---|
| C-A1 | A selected loaded Command Center analogue shows Unload All as a direct order (`UnloadAll`, no mode) and Load as `LoadAll`; a Medivac analogue keeps the targeted mode |
| C-A2 | A worker right-clicking its own Command Center with room returns cargo or gathers as before; it never boards (`smart_load: false`). A Marine analogue right-clicking a Medivac analogue still boards |
| C-A3 | `CarrierView::unloading` is true while a carrier drops after a `Move` replaced its order, and false once empty |
| C-A4 | `battle_card_path_tests`: load workers into the town hall by card, unload by card, see all land on one tick; a Medivac analogue unloads here, is ordered to move, and keeps dropping |
| C-A5 | Card derivation and battle sync stay allocation-free once warm with a carrier unloading here (`sync_steady_state_tests`, `sync_allocation_count_tests` subjects unchanged) |
| C-A6 | `PassengerNotAccepted` and `MorphWithCargo` have feed sentences (the exhaustive status test) |

### A1.11 Stop rules (fixed in advance)

| # | Condition | Action |
|---|---|---|
| S-A1 | The trace-identity probe differs from any golden checkpoint or pin at the old schema, or any matrix battle differs from WP-A0's record | Stop; report the first differing tick and entity with a trace. Restatement under Q0190 (a) only once the orchestrator has the trace |
| S-A2 | A carrier with a period ≥ 1 sets down two passengers in one tick, or drops are not exactly the period apart (P-A1, P-A3) | Stop |
| S-A3 | Any change is needed in a movement file (`movement/**`, locomotion, steering): the stream must ride the carrier's existing motion | Stop; amend D-A2 |
| S-A4 | Any rule names a unit or structure identity in production code (C5): the Command Center rule must read `passenger_types`, the Overlord must be a morph row | Stop |
| S-A5 | The new Swarm rows are required by a media, prompt or showcase check (charter §1.2) | Stop and escalate; author no stand-in media |
| S-A6 | A determinism difference between the four builds or between movement-order rotations | Stop |
| S-A7 | Throughput below the release benchmark's bar on any row | Stop; report the row |
| S-A8 | The Command Center's new card entries move an existing entry or change the input path of `skirmish_match_tests` | Stop; amend D-A11 |
| S-A9 | WP-A0's research finds a 5.0.14 source contradicting a default of Q-A (U-4 to U-9) | Stop before WP-A1; amend the decision it names |

### A1.12 Work packages (commit order) and file ownership

Base: `main` at or after `d618564b`, with the docs branch that registers B-314 merged. Each implementation package
hands back after `cargo gate quick` and its tests; a verifier runs `cargo gate package` on the final tree (Q0061).
`CARGO_TARGET_DIR=/home/spacescuffle/cargo-target/<worktree>`; workspace-scale cargo runs under
`flock ~/scratch/gate.lock`. Trial K′ touches `checksum.rs` and the goldens: the orchestrator merges the two one
after the other and the second takes the next free schema number.

- **WP-A0: records and base (XS; docs and scratch).** `DESIGN.md` §4: B-314 points here; B-309 restated (Command
  Center, Planetary Fortress and Overlord planned here; Bunker and Nydus open, their own plans). Research step for
  Q-A's items (the mirrors' transport, Command Center, Bunker and order pages; record findings in the evidence
  file); the orchestrator files Q-A as **Q0195** (next free) unless research settles every item. Base records in
  `~/scratch/transport2/`: matrix results at seeds of record, golden checkpoints and pins.
- **WP-A1: hashed state and B-314 (M; `sim_core`).** Two commits. (1) `boarding_seq`, `next_boarding_seq`,
  `unload_here`, `UnitOrder::LoadAll` (encoding and every exhaustive match; admission answers `NotCapable` until
  WP-A2), schema bump; trace-identity probe and S-A1 comparison; goldens and pins for the schema. Tests P-A21.
  (2) D-A1, D-A2: stamping, load order, `step_unload_here`, the end rules, `CarrierView::unloading`. Tests P-A1 to
  P-A8, P-A22 for those worlds; the rewritten D-5/P-9 tests.
- **WP-A2: structure carriers (M; `sim_types`, `sim_core`, data).** D-A4 to D-A10: the spec fields and their
  validation, structure specs, `passenger_types` and `PassengerNotAccepted`, `LoadAll`'s rules, D-A7's edge bound,
  period 0, `ModifyTransport` and the spec query, the death release, `MorphWithCargo`; data in `structures.ron` and
  `upgrades.ron`. Tests P-A9 to P-A16, P-A18 to P-A20.
- **WP-A3: the Overlord's transport form (S; data).** A1.7's rows and morph, Pneumatized Carapace's effect.
  Tests P-A17, P-A18's Overlord rows; grep that no row requires `amber_pollen_dome`.
- **WP-A4: client and measurement (S–M; `client`).** D-A5's `smart_load` rule, D-A11's card, `CarrierView` use;
  C-A1 to C-A6. Then the final tree's matrix comparison (P-A23) and the `64x64, 400` throughput row.
- **WP-A5: bookkeeping (XS; docs).** `DESIGN.md`: B-314 fixed; B-309 narrowed to the Bunker and the Nydus; the
  Transport row gains a clause (load order, unloading while flying, structure carriers, the Overlord's form). This
  amendment's `## As built (Amendment 1)`; `docs/plans/README.md` row; evidence file sections (probe, research,
  trace-identity probe, P-A1 and P-A3 tick tables, P-A23).

| File | WP | Change |
|---|---|---|
| `crates/sim_types/src/transport.rs`, `commands.rs` (`UnitOrder::LoadAll`, `GameCommandError` variants), `upgrades.rs` (`ModifyTransport`) | A1, A2 | D-A2, D-A4, D-A5, D-A9, D-A10 |
| `crates/sim_core/src/entity.rs`, `world.rs` (`next_boarding_seq`, the `step_unload_here` call), `world/commands.rs`, `hangar/commands.rs`, `economy/mod.rs` | A1 | D-A1, D-A2 |
| `crates/sim_core/src/transport/mod.rs`, `transport/orders.rs`, `transport/lifecycle.rs` (release pass), `transport/tests.rs` | A1, A2 | D-A1, D-A2, D-A5 to D-A8, D-A10 |
| `crates/sim_core/src/checksum.rs`, `checksum/encoding.rs`, golden fixtures, pinned checksums, `sim_fixtures` sandbox constant | A1 | A1.9 |
| `crates/sim_core/src/catalog.rs`, `catalog/transport_validation.rs`, `catalog/spells.rs` (error enum), `upgrades.rs`, `world/upgrade_stats.rs` (the effect's validation and query), `production/morph.rs` (`MorphWithCargo`) | A2 | D-A4, D-A9, D-A10 |
| `crates/sim_core/src/player_view.rs` | A1, A2 | `CarrierView::unloading`, effective capacity |
| `assets/catalog/structures.ron`, `upgrades.ron` | A2, A3 | data |
| `assets/catalog/units.ron` | A2 (existing rows' new fields), A3 | data |
| `crates/sim_core/tests/unload_cadence_tests.rs`, `structure_transport_tests.rs` (new), `load_orders_tests.rs`, `transport_ownership_tests.rs`, `runtime_catalog_tests.rs`, `catalog_reference_values_tests.rs`, `checksum_state_tests.rs`, the morph tests, census tests | A1–A3 | A1.10 |
| `crates/gate/suites.ron` | A2 | the "transport" path rule gains `structure_transport_tests` |
| `crates/client/src/battle_hud/card.rs`, `battle_hud/catalog.rs`, `battle_input/context_order.rs`, `battle_pipeline/commands.rs`, `battle_pipeline/status.rs`; `crates/client/tests/battle_card_path_tests.rs` | A1 (arm), A4 | D-A5, D-A11 |
| `DESIGN.md`, this plan, `docs/plans/README.md`, evidence | A0, A5 | records |

No movement file and no shader, asset or media file is in the list.

### A1.13 Out of scope and decisions recorded (Q0002)

| # | Item | Why | Brought back by |
|---|---|---|---|
| F-A1 | The Bunker's transport (S20) and Neosteel Armor's +2 Bunker slots | Its passengers fire out with +1 range and cannot be hit: a combat subsystem; a hold without it would misrepresent the Bunker | Its own plan ("garrison fire"); its spec is then one row of `TransportSpec` (`load_range 0`, 4/2/4, `cargo_death false`, `passenger_types` from a biological-and-faction rule, which that plan defines as data) |
| F-A2 | The Nydus Network and Worm (S21) | `PlayerHold` (one hold per player across structures), the worm's summon and emergence, `LoadPeriod`, `InitialUnloadDelay`: a subsystem | Its own plan; `TransportSpec` then gains a hold scope and the two delays |
| F-A3 | The flying Command Center (lift-off, `RemoveCommandCenterCargo`'s kill while flying) | Lift-off is not modelled | A lift-off plan |
| F-A4 | The Overseer morph of the transport form and `OverseerSiegeMode` | No Overseer analogue exists | An Overseer plan |
| F-A5 | `MedivacRapidDeployment` (`voidmulti` UpgradeData, `UnloadPeriod −0.5`) | A co-op talent (`UpgradeType:Talents`); no multiplayer structure researches it | Never in 5.0.14 multiplayer |
| F-A6 | `LoadTransportBehavior OverlordTransport`, `CCTransportDummy`, `CCLoadDummy`/`CCUnloadDummy` | Presentation or empty dummies (S14, S17) | — |
| D-A-r1 | A world-wide boarding counter rather than a per-carrier one | One counter orders every commit exactly, including same-tick boardings | Q-A U-6 |
| D-A-r2 | Death release: a passenger with no ground dies | No source; keeps the reap's single path | Q-A U-8 |
| D-A-r3 | `LoadAll` reads `TSInterruptible` as no-op (every order a boarding unit can hold is interruptible) | `can_board` already excludes the uninterruptible states | Q-A U-7 |

### A1.14 Owner question (draft Q-A; filed by the orchestrator as Q0195 unless WP-A0's research settles it)

**Q: Five engine details of 5.0.14 transports that no data field states.** Blocking: no. Each default is a
one-rule change with its test.

- **U-4.** What ends a self-targeted Unload All besides emptying? *Default: `Stop`, a ground-targeted Unload All
  At, and any load order involving the carrier end it; `Move`, Attack-Move, Patrol and Hold Position do not.*
- **U-5.** After a self-targeted Unload All, does a Shift-queued Move start at once (the drops continuing on the
  way) or wait until the transport is empty? *Default: it starts at once.*
- **U-6.** When a passenger boards after another has left, does it leave after everyone loaded before it (load
  order) or take the freed slot? *Default: load order.*
- **U-7.** The Command Center: does Load SCVs pick the nearest SCVs within 8 of its edge, mining ones included,
  up to free room? Is a Command Center with SCVs inside allowed to upgrade to an Orbital Command (and if so, do they
  pop out)? *Default: nearest first, all SCVs that can board; the upgrade is refused until it is empty.*
- **U-8.** When a Command Center (or Bunker) dies with units inside and there is no room around it, do they still
  come out? *Default: those with no ground die with it.*
- **U-9.** The Command Center and Bunker set no unload period: does everyone come out on the same game step?
  *Default: yes.*

Proposed check in the editor's unit tester: load a Medivac with 4 Marines in a known order, Unload All on itself,
then Move, Stop and Shift-Move in turn; load 5 SCVs into a Command Center, Unload All, then kill it with SCVs inside
against a wall.

### A1.15 Material (scratch, not committed)

- `~/scratch/transport2-plan/probe.sh` and `probe.out`: A1.8's static probe on `d618564b`.
- `~/scratch/transport2/` (WP-A0, WP-A1): base records and the trace-identity probe.

## As built (Amendment 1)

Built on branch `transport2-build` from `main` `91da0237`, `main` `712b7149` merged. Evidence:
[`docs/evidence/2026-12-07-transport-unload-cadence.md`](../evidence/2026-12-07-transport-unload-cadence.md) §9.

- **Numbers.** Checksum schema **81** and `UnitOrder` tag **30** (`LoadAll`), both free on `main` `712b7149` (trial
  K′'s 81 was reverted); unit ids **55** (`amber_ferry_dome`) and **56** (`amber_ferry_cocoon`), the next free. Q-A is
  [Q0195](../questions/open/0195-transport-engine-details-u4-u9.md); its defaults are built.
- **WP-A0** (`854767b1`): B-314 and B-309 restated in `DESIGN.md`; research settled none of U-4 to U-9 (S-A9 does not
  fire); base matrix recorded.
- **WP-A1** (`ea76d4aa`): D-A1 and D-A2 as written. Commit order differs from A1.12: the new state was committed
  unhashed (the probe form), every simulation package was built on it, the trace-identity probe ran on the whole
  amendment at schema 80 (a stronger probe than one per package), and the schema-81 commit (`8db743f0`) then hashed
  the state and re-recorded the goldens once. `step_unload_here` runs right after `update_unit_tasks`, so an
  `UnloadAll` that reaches the front drops on its own tick, as before. "At rest" for D-A2 rule 6 is zero velocity and
  a front order that does not walk (`Entity::order_walks`).
- **WP-A2 and WP-A3** (`027a3e54`, one commit; the data rows share `units.ron`):
  - `passenger_types` is an `Arc<[UnitTypeId]>` rather than a `Vec` (serde's `rc` feature), so the effective spec
    that `transport_spec` returns by value every tick and the view reads every frame never allocates (PERFORMANCE
    RATIONALE on the field).
  - A walker answering `Load` to a structure carrier approaches it as a worker approaches a depot
    (`approach_shape`, touching its contour), since the carrier's centre cell lies under its footprint; touching the
    chamfered 5×5 contour is within the boarding reach.
  - D-A10 death: a dead structure's footprint stays registered until the reap (verified), so its passengers land
    around it, never on its cells; the chamfered contour leaves its corner cells legal ground.
  - D-A10 morph: the existing `MorphAdmissionError::CarriesPassengers` (5.0.14 `HasNoCargo`) is narrowed to a target
    whose effective transport would not hold the cargo, instead of adding a second refusal `MorphWithCargo`; a
    carrier with a queued morph into a non-carrier takes nobody aboard at the door, so a structure morph admitted
    empty never completes with passengers it cannot hold.
  - The transport form's morph keeps `heal_on_finish` off: S18 names no `PostMorphHeal`. Its cocoon is `Biological`
    only and turns at 719.4726 (the local 5.0.14 copy, evidence §9.1).
  - Tests that picked "any carrier" to spawn as a unit now pick an air carrier; the town halls are carriers too.
- **WP-A4** (`de6af1ed`): D-A5's `smart_load` rule and D-A11's card. The card fills positions in order, so Load All
  and the untargeted Unload All come after the rally entries: the train, morph and rally entries keep their
  positions (S-A8 does not fire; 5.0.14's row 2 has no counterpart). Load All is hidden while the structure morphs.
- **Stop rules.** None fired: no world moved (S-A1), no structure carrier drops two per tick at a period ≥ 1 (S-A2),
  no movement file changed (S-A3), no rule names a unit (S-A4: the Command Center reads `passenger_types`, the
  Overlord's form is a morph row), the Swarm rows need no media (S-A5), the four builds and the rotations agree
  (S-A6), the card's existing entries do not move (S-A8), no source contradicts Q-A (S-A9). S-A7: evidence §9.4.
- **WP-A5:** this section, `DESIGN.md` (B-314 fixed, B-309 narrowed to the Bunker and the Nydus, the Transport row),
  `docs/plans/README.md`, evidence §9.
