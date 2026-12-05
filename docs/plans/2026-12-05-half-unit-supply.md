# Blueprint: Half-Unit Supply, the Zergling Pair and the Baneling Morph (Q0178 (b), B-86)

**Status:** stage 1 blueprint under charter §6, written 2026-12-05 by a planning agent on branch
`half-supply-plan`, cut from `morphs-wp7` `11a46576` (schema 78, not on `main`; `main` is `83d540bc`, schema 77).
Owner answer [Q0178](../questions/closed/0178-zergling-pair-and-half-supply.md): build (b) after larva, so that
`main` sees **one** checksum schema step and **one** golden re-record, larva and half supply together. This plan
therefore builds on the morphs line and merges to `main` with plan
[`2026-12-02-morphs-larva-warpin-power`](2026-12-02-morphs-larva-warpin-power.md) WP7, under schema 78.

Closes the last open part of **B-86** (the Zergling pair and the Baneling morph). Supersedes owner answer Q0135 (a)
for the Baneling only (the Baneling analogue was trained whole at its nest at its morphed total; it becomes a morph,
as Q0178 (b) asks). No new bug number is needed (B-301 onwards stay free); no owner question is filed.

Game data: `~/scratch/combat_wp3_data/` (`5444e12f13`), layered core → liberty → libertymulti → swarm → swarmmulti →
void → voidmulti → balancemulti, as the morphs plan reads it. Times convert as Normal s × 25 / 1.4 and are stored
exact (`SimScalar`), as the morphs plan's WP2, WP4 and WP7 do.

---

## 1. Summary

| | `morphs-wp7` today | After this plan |
|---|---|---|
| Supply | `u32` whole units everywhere: rows, ledger, cap, jobs, morphs, errors, view, snapshot, client | `sim_types::Supply`, an exact count of **half** units in a `u32`; authored as `1`, `2`, `0.5`; shown as `12.5` |
| Zergling analogue (`razor_mantis`) | One per egg, 50 minerals, 1 supply (Q0178 (a) default) | Two per egg (`LarvaTrain` Train2), 25 minerals and 0.5 supply each; the egg costs 50 and 1 |
| Baneling analogue (`volatile_tick`) | Trained whole at `caustic_nursery_dome` for 50/25, 1 supply, 786 ticks (Q0135 (a)) | `morph_only`; a 25/25, 0-supply morph of one Zergling analogue through a new `baneling_cocoon` row, 357.143 ticks (358 updates), requires the nest, heals at the end; totals 50/25/0.5 |
| Baneling Nest analogue | Trains `volatile_tick`, has a rally | Trains nothing, no rally (5.0.14 `BanelingNest` has no train ability and no `Rally`) |
| Checksum | Schema 78 = WP7's larva fields | Schema 78 = WP7's larva fields **and** supply as half counts; one re-record of the goldens and pins on the combined branch |

---

## 2. What StarCraft II 5.0.14 does

| # | Fact | Source |
|---|---|---|
| H1 | Supply (`Food`) is a decimal; every 5.0.14 unit's `Food` is a whole number or −0.5. The −0.5 rows: Zergling, ZerglingBurrowed, Baneling, BanelingBurrowed, BanelingCocoon (and the campaign ScourgeMP). Providers are whole (6, 8, 10, 11, 15) | `liberty` UnitData:7558, :7632, :9315, :9393, :7322; `void` UnitData:2621; census of every `<Food>` in all eight layers (values −8 … 15) |
| H2 | `LarvaTrain` is a `CAbilTrain` with `MorphUnit Egg`, `KillOnCancel`, `KillOnFinish`, `WaitForFood 0`, `Range 4`; its **Train2** (24 Normal s, `HaveSpawningPool`) lists `<Unit value="Zergling"/>` **twice**: one egg makes two Zerglings | `liberty` AbilData:2472–2489 (Train2 :2485–2489) |
| H3 | Zergling: `CostResource Minerals 25`, `Food −0.5`, `CargoSize 1`, life 35 | `liberty` UnitData:7544, :7600, :7558, :7565, :7549 |
| H4 | Baneling: `CostResource` 50 minerals 25 gas (totals), `Food −0.5`, `CargoSize 2`, life 30 | `liberty` UnitData:9301, :9365–9366, :9315, :9323, :9306 |
| H5 | `MorphToBaneling` (`CAbilMorph`): button `Requirements HaveBanelingNest`; flags `BestUnit`, `DisableAbils`, `Interruptible`, `Produce`, `Rally`, `SuppressMovement`; `InfoArray Unit BanelingCocoon`, then `Unit Baneling` with `Abils`/`Actor`/`Stats` delay 20 and `Stats` `Finish` `PostMorphHeal`. No `RefundFraction` override, so the morph default −0.75 applies (morphs plan S1) | `voidmulti` AbilData:1695–1722; `core` AbilData:505–527 |
| H6 | BanelingCocoon: life 50, armour 2, regeneration 0.2734, `Food −0.5`, `AttackTargetPriority 10`, radius, separation and inner radius 0.375, ground plane, sight 5, Biological, `Speed 2.5` (suppressed by the morph), cost 50/25 | `liberty` UnitData:7313–7353 (:7317, :7318, :7319, :7322, :7323, :7327–7329, :7334, :7338, :7345, :7347, :7350–7351); `voidmulti` :75–83 (the card's cancel is `MorphToBaneling,Cancel`) |
| H7 | BanelingNest: abilities `BuildInProgress`, `que5`, `BanelingNestResearch`; no train ability and no `Rally` | `liberty` UnitData:12975–12977 |
| H8 | Morph increments are charged at the start and returned on cancel (morphs plan Amendment 1, V3); the Zergling → Baneling supply increment is −0.5 − (−0.5) = 0, so a supply-blocked player may still morph Banelings | H3, H4, morphs plan A1.2 |

**Ticks.** Zergling egg 24 × 25 / 1.4 = 428.571428571 (429 updates, as on `morphs-wp7`); Baneling morph
20 × 25 / 1.4 = 357.142857143 (**358** updates; morphs plan AB-4 finishes on update ⌈ticks⌉).
**Prices.** Pair: 2 × 25 − 0 = 50 minerals, 2 × 0.5 − 0 = 1 supply (unchanged from today's single analogue).
Baneling: 50 − 25 = 25 minerals, 25 − 0 = 25 gas, 0.5 − 0.5 = 0 supply; a running cancel returns 75 % rounded
down (`MorphSpec::refund_of`, morphs plan AB-5): 18 minerals, 18 gas.

**Verify (WP4, one written finding each; default used otherwise):** (V-a) how 5.0.14's top bar shows a
half supply (default: exact, "12.5 / 200"; presentation only); (V-b) where the second Zergling of a pair appears
when the egg's surroundings are crowded (default: D-6's atomic hatch).

---

## 3. Diagnosis: every supply reader and writer on `morphs-wp7`

Writers (state that holds supply, all hashed unless noted):

| Where | Field | Today |
|---|---|---|
| `sim_core::catalog::UnitArchetype` (and its RON row struct, `catalog.rs` :270–272, :2435–2436, :2822–2823) | `supply_cost`, `supply_provided` | `u32` |
| `sim_core::catalog` structure row (:3007, :3322–3323) | `supply_provided` (cost forced 0) | `u32` |
| `sim_core::world::PlayerResources` (`world.rs` :69–94) | `supply_used`, `supply_max`, `supply_provided_total` | `u32`, hashed |
| `sim_core::entity::Entity` (:724–726, :1022–1023) | `captured_supply_used`, `captured_supply_provided` | `u32`, hashed |
| `sim_core::production::ProductionJob` (`production/mod.rs` :74–76) | `reserved_supply` | `u32`, hashed |
| `sim_core::production::morph::MorphProgress` (:69) | `supply_delta` | `u32`, hashed |
| `sim_core::catalog::morphs::MorphIncrement` (:46) | `supply` | `u32`, derived |
| `sim_core::production::STANDARD_SUPPLY_CAP` (`production/mod.rs` :37) | 200 | `u32` |

Readers (arithmetic and comparisons):

- **Ledger and admission** (`production/mod.rs` `validate_supply_ledger` :362–413 and `prepare_spawn` :461–474;
  `production/lifecycle.rs` :237–303 cancel and reap, :357–404 job start, :426–568 invariants;
  `production/morph.rs` `charge_morph` :741–780, `structure_morph_supply` :784–800, begin/finish/cancel;
  `production/larva.rs` :141, :182–210 hatch; `production/warp.rs` :174–226; `production/construction.rs` (11
  sites: provider completion, cancel); `production/research.rs` :150; `transport/lifecycle.rs` :31; `world.rs`
  setup spawns :317, :344).
- **Errors** (fields `used`, `required`, `capacity`): `ProductionAdmissionError::Supply`
  (`production/mod.rs` :200), `MorphAdmissionError::Supply` (`morph.rs` :127), `WarpInAdmissionError::Supply`
  (`warp.rs` :136), `SimCoreError::SupplyCapExceeded { current, max }` (`error.rs` :52–58, no constructor today).
- **Catalog validation**: hangar members and strike/death spawns must cost no supply
  (`catalog/hangar_validation.rs` :228, `catalog/strike_validation.rs` :318 and the death-spawn rule), a warp product
  provides none (`catalog/warp.rs` :206), morph increments are nonnegative (`catalog/morphs.rs` :80–89, :181).
- **View and output**: `sim_types::PlayerStatusView::{supply_used, supply_max}` (`player_view.rs` :255–262),
  `CommandOptionView::supply` (:498), `sim_types::snapshot` player resources (:371–373), written by
  `sim_core/src/player_view.rs` :56–57, :434–479 and `world/snapshot.rs` :343–344.
- **Slots and counts derived from supply** (where a whole number is meant, not a supply amount):
  `transport/orders.rs` :52 (passenger slots = `supply_cost.max(1)`, B-64);
  `client/src/render_pool.rs` :146–160 (army term `A` = cap / cheapest trained cost);
  `client/src/effects/beams.rs` :654–675 (units per player = cap / cost); `sim_fixtures/src/harness/mirror.rs`
  :120, :155 (mirror pool `1..=4` and army size `(4 + r) / supply`).
- **Presentation**: `client/src/battle_hud/model.rs` :233–238 ("Supply {} / {}"), `card.rs` :297, :571, :1043–1044
  (", {} supply"), :2779; `battle_pipeline/status.rs` :171 ("not enough supply ({used} used, …)"), :323, :346;
  `battle_hud/queue.rs` (`supply_blocked`, a flag: unchanged); `client_diagnostics/src/runtime_capture/transport.rs`
  :45, :286–292, :366–369.
- **Tools and tests**: `sim_fixtures/src/sandbox.rs` :181–185 (`supply_provided > 0`); `harness/corpus.rs` :172
  (a RON string, `supply_cost: 1`: stays valid); `asset_baker/src/procedural_generator.rs` :240, :851
  (`supply_provided` zero or positive); `sim_core/benches/throughput.rs` :663 (max provider); about 40 test files
  build archetypes with `supply_cost: n` literals or compare supply numbers; `client/tests/support/skirmish_pilot.rs`
  :442–458.
- **Not readers**: there is no skirmish AI in the simulation; no scenario or loadout authors supply
  (`assets/scenarios/`, `start_loadouts.ron` name rows only); the matchup matrix, golden scripts and benchmark rows
  spawn units through setup, which captures supply but never refuses on it (`world.rs` :288–293: "Setup may begin
  over capacity"); no combat, targeting or movement code reads supply.

Authored data: `units.ron` supply costs 0, 1, 2, 3, 4, 6 and providers 0, 8; `structures.ron` providers 0, 6, 8,
15. All whole.

---

## 4. Design decisions

- **D-1 `Supply` is an exact count of half units.** New `sim_types::supply::Supply(u32)` (private field), the
  number of half supply units. Constants `ZERO`, `HALF`, `ONE`; `const fn whole(n: u32)`,
  `const fn from_halves(n)`, `halves()`, `is_zero()`, `ceil_whole() -> u32` (for counts derived from supply, D-8);
  `checked_add`, `checked_sub`, `checked_mul(u32)`, `saturating_sub`; `Add`/`Sub` are **not** implemented on
  authoritative paths (every ledger step is checked, as today), but `Ord`, `Default`, `Hash`, `Copy`. Rejected:
  `SimScalar` (Q32.32: exact for 0.5, but invites fractions no row may have, and its 8-byte encoding and
  multiplication rounding buy nothing); a whole/half pair (two fields for one quantity); hundredths (a granularity
  5.0.14 never uses, H1). Halves are the smallest unit 5.0.14 needs; a later need (none known) changes the scale
  in one type and is a schema step.
- **D-2 Authored as decimals, read exactly.** `Supply` deserializes, human-readable, through `deserialize_any`
  (the precedent is `SimScalar`'s visitor, `sim_types/src/math.rs` :55–140): an integer is whole units; a float is
  accepted only when finite, nonnegative, `v × 2` is an integer and fits `u32` (0.5, 1.5, 2.0; 0.25, 0.3, −1 and NaN
  are refused with a message naming the rule; the loader's error names the row and `supply_cost` or
  `supply_provided`). Binary formats carry the half count as a `u32`. Serialization, human-readable, writes a whole
  value as an **integer** and a half value as a decimal (`0.5`), so every existing RON row, every serialized
  snapshot string (`sim_types/tests/snapshot_serialization.rs` :711–771) and the harness's `supply_cost: 1` stay
  valid and byte-equal. The float is used only to read authored data (charter §3.1); `supply.rs` gets an exact
  C7 allowlist entry (`crates/workspace_checks/tests/charter.rs`) beside `math.rs`'s.
- **D-3 One type for the whole ledger.** Every field of §3's writer table, `STANDARD_SUPPLY_CAP`
  (`Supply::whole(200)`), every `Supply` error field and `SimCoreError::SupplyCapExceeded` become `Supply`;
  `validate_supply_ledger` sums `halves()` in `u64`. Structures' `supply_provided` is `Supply` too (whole in every
  row; one type keeps the ledger free of conversions). The admission rules are unchanged in form: a job, morph or
  warp that takes supply now is refused when `used + supply > max` and `supply > 0`; a pair at 199.5 / 200 is refused
  (`WaitForFood 0`, H2), a Baneling morph at 200 / 200 is admitted (its increment is 0, H8).
- **D-4 The view and the snapshot carry `Supply`.** `PlayerStatusView::{supply_used, supply_max}`,
  `CommandOptionView::supply` and the snapshot's player supply become `Supply` (`Default` is zero, so
  `PlayerStatusView`'s derive holds). `CommandOptionView` gains `count: u8`, the units one order makes (2 for the
  pair's egg, else 1), so the card can caption a pair (WP8 of the morphs plan uses it for larva entries).
- **D-5 Egg `count` is data on the morph.** `MorphSpec::count: u8`, serde default 1 (no existing row changes).
  Validation (`catalog/morphs.rs`): `count ≥ 1`; `count > 1` only on a morph with `hatch_range` (a morph that keeps
  its `EntityId` cannot become two units, D-4 of the morphs plan); `count × target` costs representable. The
  increment becomes **count × target totals − source totals** (minerals, gas and supply, each checked and
  nonnegative): `UnitCatalog::morph_increment(source, target, count)`; every caller passes `spec.count` (admission,
  `structure_morph_supply`, cancel, the view's option, the client card's price, the tests that call it). The
  Zergling egg authors `count: 2` (H2) and the Zergling analogue's row 25 minerals and 0.5 supply (H3), so the
  egg's price is the pair's, 50 and 1, as today.
- **D-6 A pair hatches atomically.** `hatch_egg` (`production/larva.rs` :171–239) generalises to `count` products:
  it prepares every product against the economy the one before it leaves (the first releases the egg's whole
  reservation, the egg's captured supply plus `supply_delta`; each captures its archetype's `supply_cost`, so a row
  edited in memory mid-egg still balances, as AB-2 of the morphs plan wants), finds every place through **one**
  `SpawnOccupancy` (so the second avoids the first) within the hatch range, and only then removes the egg and
  commits the products in order (consecutive `EntityId`s). If any place is missing, nothing is committed and the egg
  waits for the next update, as a single product does today. Each product takes the spawner's rally. Cancel is
  unchanged: 100 % of the 50 and the 1 supply return, the egg dies (Amendment 1 D-9).
- **D-7 The Baneling is a unit morph through a cocoon** (morphs plan D-5, WP4's pattern). `razor_mantis` gains
  `capabilities.morphs: [(into: "volatile_tick", via: Some("baneling_cocoon"), ticks: 357.142857143,
  requires_structures: ["caustic_nursery_dome"], heal_on_finish: true)]` (refund omitted: 75 %; immobile; no
  `count`). `volatile_tick` becomes `morph_only` at 50/25 and 0.5 supply; its `build_time_ticks` 786 is kept and
  unread (WP2's rule for morph-only rows). `caustic_nursery_dome` loses `trains_units` and its rally (H7) and keeps
  its research. New row `baneling_cocoon` (unit id 54, the next free on `morphs-wp7`; `sylvan_swarm`, not
  showcase, no weapon, no cost, no prompts or media, as WP4's cocoons): life 50, armour 2, regeneration 0.01531 per
  tick (0.2734 × 1.4 / 25), radius, separation and terrain radius 0.375, ground, speed 0, sight 5,
  `attack_target_priority` 10, Biological, `swarm_ground_carapace`. The cocoon row authors supply 0 like every
  WP4 cocoon: during a morph the unit's captured supply is the source's and the increment sits in `supply_delta`
  (morphs plan AB-3), so the row's own `Food` (−0.5, H6) is never read; recorded, not a deviation of behaviour.
- **D-8 Whole-number readers round up.** Where supply stood in for a count, the count is `ceil_whole()`:
  transport slots stay `ceil_whole().max(1)` (Zergling 1 as 5.0.14; Baneling 1 where 5.0.14 has 2: B-64,
  unchanged); the mirror harness keeps its pool and army sizes on `ceil_whole()`, so its corpus is unchanged (a
  test fixture, not a game rule). Where supply bounds a **number of units**, the bound divides in halves: the render
  pool's army term and the beams' units per player become `cap.halves() / max(cost.halves(), 2)` (a free unit counts
  as 1, as today), and the army term reads the **cheapest product a player can make**: `trains_units`, every unit
  morph's target (a larva's products included) and every `warp_train` product. On the shipped catalog this is the
  Zergling analogue at 0.5, so `A` goes from 200 to 400 (WP2).
- **D-9 Display is exact.** `impl Display for Supply` writes `12` or `12.5` with no allocation (digits into the
  formatter). The HUD shows "Supply 12.5 / 200", the card's tooltip ", 0.5 supply", the feed "not enough supply
  (199.5 used, 1 needed, 200 capacity)". Whole values print exactly as today. (V-a.)
- **D-10 No code names a unit (C5).** The pair is `count` data, the Baneling is morph data, the nest's change is
  data; the larva and morph machinery is generic. Rows change without recompiling (C6), proved in
  `runtime_catalog_tests.rs`.

Out of scope (each can be brought back): burrowed Zergling and Baneling (the burrow morphs, B-68's area); the
Baneling's cargo size 2 (B-64); the larva's card entries and captions (morphs plan WP8, which reads D-4's `count`);
5.0.14's display rounding, if V-a finds one (presentation; an amendment, not a schema change); a playable Swarm
start (morphs plan Q-C; swarm-media plan WP-S).

---

## 5. Determinism, checksum, goldens

**Encoding.** `impl Canonical for Supply` writes `halves()` as a `u32` (the `integers!` encoding of `u32`, four
bytes). The places are those that hash supply today (`checksum/encoding.rs` :335 `ProductionJob::reserved_supply`,
:347 `MorphProgress::supply_delta`, :399–400 `Entity::captured_supply_*`, :932–934 `PlayerResources`); the order of
fields does not change. Every world with any unit or provider therefore hashes new bytes (whole values double).
Integer arithmetic throughout: the four targets agree by construction.

**Schema.** No new number: **schema 78** on the combined branch is WP7's larva fields **plus** supply as half
counts. The doc comment of `CHECKSUM_SCHEMA_VERSION` (`checksum.rs` :232–237) gains one sentence: "and every supply
amount (`PlayerResources`, `Entity::captured_supply_used` and `captured_supply_provided`,
`ProductionJob::reserved_supply`, `MorphProgress::supply_delta`) is encoded as its count of half units (plan
`2026-12-05-half-unit-supply`)". `main` goes 77 → 78 once, when the combined branch merges.

**Latency proof (WP1, against `main`'s schema-77 lists; the WP7 scheme extended).**

1. **Commit P (proof tree, kept in history as WP7's `df7b9fc9` is):** WP1's whole tree with three switches: the
   `Supply` encoder writes `halves() / 2` and asserts `halves()` is even (every shipped value is whole until WP2);
   WP7's two larva fields are unhashed (WP7's switch); `CHECKSUM_SCHEMA_VERSION` is 77. Then `golden_replay` and
   `golden_replay_orders` reproduce `main`'s lists at every checkpoint on native debug and release and
   `wasm32-wasip1` debug and release; `DEFAULT_SANDBOX_CHECKSUM` and the 14 pins of `horizon_pocket_tests`,
   `horizon_wp21_tests`, `horizon_wp23_tests` and `movement_contact_tests` reproduce `main`'s values on native
   debug and release. This proves the type change, its arithmetic and every retyped reader moved no state.
2. **Commit R (re-record):** the encoder writes `halves()`, the larva fields are hashed, the schema is 78. Both
   goldens, `DEFAULT_SANDBOX_CHECKSUM` (`sim_fixtures/tests/fixture_tests.rs` :238) and the 14 pins are re-recorded
   for the schema bytes only (seeds and tick counts identical) and reproduce on all four builds. These values
   **replace** WP7's schema-78 values (`8_535_968_635_344_829_272` and its pins), which never reach `main`.
3. **WP2 and WP3 are expected to move no pin:** no golden script, sandbox role or Horizon pin spawns
   `razor_mantis`, `volatile_tick` or a larva product (the golden squads name other rows; the sandbox and contact
   tests pick the first matching row in catalog order, which is a lower id than the Zergling analogue's 34: the
   worker or Zealot analogue, ids 1 and 4; WP4 confirms by running them). If
   one moves, the WP stops (R-5), shows that a copied catalog with the Zergling analogue's old row and `count: 1`
   reproduces R's value, and re-records with that proof in its As built.
4. **At the merge to `main`** the orchestrator (or WP4) redoes step 1 against the `main` of that day, as WP7 did after
   `6081c7e1`: a `main` that re-recorded at 77 meanwhile is reproduced with the switches, then R is redone.

**Measured worlds.** The matchup matrix (61 battles × 24 seeds, including 9a, 10, 11a/b, 26 and 32 with
`razor_mantis` and `volatile_tick`), battles 31 and 33 and the showcase on nine seeds compare outcomes, which no
supply value reaches (setup never refuses on supply; nothing produces): byte-identical outcomes are required in every
WP. The mirror harness corpus is unchanged (D-8). Throughput rows are unchanged in content: `swarm_macro`'s egg
product is the lowest-id larva product without a requirement (the Drone analogue; the Zergling egg needs the pool).

---

## 6. Work packages (one building round each)

Branch line: each WP branches from the previous WP's head, starting at `morphs-wp7` `11a46576` (or its successor
if WP7 changes before WP1 starts); the morphs plan's WP8 and WP9 may run before or after on the same line; the line
merges to `main` as one, after WP4. Every WP: `cargo gate quick` and its tests, then the verifier's `package`.

- **WP1 `Supply` type and the whole ledger, latent** (L; mechanical breadth, one builder). D-1 to D-4, D-8's
  `ceil_whole` readers, D-9, §5 steps 1–2. No data changes (every row stays whole), so no behaviour moves.
  - `crates/sim_types/src/supply.rs` (new; `//!` docs, the C7 allowlist entry, `lib.rs` export); every §3 writer
    and reader retyped; `CommandOptionView::count` (always 1 in WP1); client HUD, card, feed, diagnostics capture;
    `asset_baker`, `sim_fixtures`, bench readers; every test literal (`Supply::whole(n)`).
  - Gate: rule "supply" in `crates/gate/suites.ron` (paths `crates/sim_types/src/supply.rs`,
    `crates/sim_core/src/production/**`, `crates/sim_core/src/world.rs`; targets `sim_types/lib`,
    `sim_core/production_supply_tests`, `sim_core/half_supply_tests`, `sim_core/runtime_catalog_tests`,
    `sim_core/golden_replay_tests`, `client/lib`).
  - **Tests, red first** (each fails before its code exists or with the code reverted):
    - `sim_types::supply` unit tests: RON `1` → 2 halves, `0.5` → 1, `2.0` → 4, `0` → 0; `0.25`, `0.3`, `-1`,
      `-0.5`, `1e12`, `inf`, `"1"` refused with the rule in the message; human-readable round trip writes `1` and
      `0.5`; binary round trip writes the half count; `Display` `0`, `0.5`, `12.5`, `200`; checked arithmetic at
      `u32` edges; `ceil_whole` 0 → 0, 0.5 → 1, 1 → 1, 1.5 → 2.
    - `checksum::encoding` unit tests: `Supply::from_halves(3)` encodes as `3u32`'s four bytes; an entity, a job,
      a morph and `PlayerResources` encode their supply as halves (red until the encoder switches in commit R);
      the schema-78 doc test.
    - `crates/sim_core/tests/half_supply_tests.rs` (new) on a copied catalog whose test unit authors
      `supply_cost: 0.5`, loaded at run time (C6): training two at 199 / 200 admits the first and refuses the second
      only when the sum passes 200 (199.5 admits, 200.5 refuses with `Supply { used: 199.5, required: 0.5,
      capacity: 200 }`); a refusal leaves the checksum unchanged; a reap releases 0.5; a cancel returns 0.5; a
      morph with a 0 increment is admitted at 200 / 200; `validate_supply_ledger` holds after every step; the
      player view shows `12.5`.
    - `runtime_catalog_tests`: a copied `units.ron` with `supply_cost: 0.5` loads and trains without
      recompiling; `supply_cost: 0.25` is refused at load naming the row and `supply_cost`; a structure row with
      `supply_provided: 7.5` loads.
    - Client unit tests: the resource line reads "Supply 12.5 / 200" and is rewritten only when a number changes;
      the card tooltip ", 0.5 supply"; the feed sentence with halves; `passenger_slots` 0.5 → 1, 1.5 → 2 (sim_core
      transport unit test); the mirror harness's `eligible` pool and army sizes for the shipped catalog equal the
      list recorded before the change (pinned ids and counts for seeds 0–23).
    - Steady state: `client/sync_steady_state_tests` and `client/sync_allocation_count_tests` unchanged and green
      (`Display` writes into the retained line).
  - Restated (no world moves, data unchanged): every test whose archetype literal or comparison names supply as a
    `u32`; `snapshot_serialization` strings stay byte-equal (D-2).
  - **Acceptance:** §5 steps 1 and 2 on four builds; matrix, battles 31 and 33, showcase on nine seeds and the
    mirror corpus byte-identical in outcome; `rg 'supply[a-z_]*: u32' crates` finds nothing; throughput within
    noise (§8).

- **WP2 The Zergling pair** (M). D-5, D-6, D-8's widened army term; data H2, H3.
  - `MorphSpec::count` (sim_types, serde default 1, RON round trip), validation in `catalog/morphs.rs`,
    `morph_increment(source, target, count)` and its callers, `hatch_egg` for `count` products, the view's `count`.
  - Data (`units.ron`, cited per line): `razor_mantis` `mineral_cost: 25`, `supply_cost: 0.5` (`liberty`
    UnitData:7600, :7558); the larva's Zergling morph `count: 2` (`liberty` AbilData:2485–2489), its comment
    rewritten (Q0178 (b)); the render-pool army term and beams bound per D-8.
  - **Tests, red first:** `crates/sim_core/tests/zergling_pair_tests.rs` (new): reference values (Train2's two
    units, 428.571 ticks, the pool requirement, `count` 2; the row 25 minerals and 0.5 supply; the egg's price
    50/0/1); an egg ordered at 13 / 14 charges 50 and 1 and the view shows 14 / 14; on update 429 two new units with
    consecutive ids appear within 4 of the egg, both walk to the spawner's rally, the egg is gone without a death
    event, supply is 14 / 14 with each unit capturing 0.5; one dies and the view shows 13.5 / 14; at 199.5 / 200 the
    egg is refused `Larva(Supply)` with the world equal to one that never asked; a cancel returns 50 and 1 supply and
    no larva; a crowded egg (units on every free place but one within 4) waits, hatches both the update a place
    frees, and never one alone; a pair in two lockstep worlds under two command orders agrees on every checksum
    (`determinism_lockstep_tests`). `catalog::morphs` unit tests: `count` 0 refused, `count` 2 without
    `hatch_range` refused, the increment of `count` 2 is twice the target less the source, an overflowing
    `count × cost` refused. `player_view_tests`: the larva's Zergling option is priced 50/0/1 with `count` 2, and the
    view/admission agreement holds for it. `runtime_catalog_tests`: `count: 3` in a copied catalog makes three.
    `render_pool` unit test: a catalog whose cheapest product is a larva morph at 0.5 gives `A` = 400;
    `beams::units_per_player` of a 0.5 unit is 400.
  - Restated: `larva_tests` assertions on the Zergling egg's hatch count (one → two); WP7's
    `catalog_reference_values_tests` for the Zergling row's cost.
  - **Acceptance:** no pin moves (§5 step 3), measured worlds as WP1.

- **WP3 The Baneling morph** (S). D-7; data H4–H7.
  - Data: `baneling_cocoon` (unit 54); `razor_mantis` morph into `volatile_tick`; `volatile_tick` `morph_only`,
    `supply_cost: 0.5`, its comment rewritten (B-86 closed, Q0178 (b) superseding Q0135 (a)); `caustic_nursery_dome`
    `trains_units: []`, rally removed.
  - **Tests, red first:** `swarm_morph_tests.rs` gains the Baneling to its reference table (357.143 ticks, 358
    updates, the nest, 75 %, heal, immobile, the cocoon, increment 25/25/0, totals 50/25/0.5, `morph_only`, no
    trainer) and the cocoon row (H6); a Zergling analogue at 200 / 200 morphs (0 supply) paying 25/25, is the cocoon
    with the same id, does not attack or walk, and on update 358 is the Baneling analogue at full life with supply
    still 200 / 200; refused `MissingPrerequisite` without the nest with the world equal to one that never asked; a
    cancel returns 18/18 and reverts at the same life fraction; one command to three Zergling analogues morphs one
    (Q0176 (a)); the nest trains nothing and `Produce` of the Baneling analogue to it is refused.
    `catalog_reference_values_tests`: `b86_the_baneling_carries_its_whole_cost_supply_and_time` becomes
    `b86_the_baneling_is_a_morph_of_one_zergling` (totals and morph); the cocoon joins the unit tables (attributes,
    vitals, sight, radius, terrain radius, acceleration; inner-radius count unchanged, 0.375 = radius);
    `weapon_catalog_rules_tests::b8_…` lists its priority 10.
  - Restated: `asset_baker/prompt_tests` golden gains the cocoon's fallback prompt lines (prompt texts only, never
    sent; no media requested: Q0174 (b)); client `battle_hud::catalog` tests that pick the first morph source by
    catalog order, if they now meet `razor_mantis`.
  - **Acceptance:** no pin moves; measured worlds as WP1 (battles 11a/b and 32 spawn `volatile_tick` directly and are
    unchanged).

- **WP4 Records, verification, census, merge proof** (S). V-a and V-b (written findings, sources saved under
  `~/scratch/half-supply-plan/`); `DESIGN.md` B-86 **fixed** (the pair and the Baneling, with this plan's commits),
  the B-239 and B-64 cross-references, the Production row ("supply counted in halves"); Q0135's closed file gets a
  one-line pointer to Q0178 (b); Q0178's Resolution completed (the orchestrator moves it); this plan's As built;
  throughput (§8); a final census on the then-current `main`; §5 step 4 if `main` moved.

---

## 7. Presentation and media

No media is made or requested (Q0174 (b)). The HUD, card and feed show halves (D-9). The cocoon has no clips; the
Swarm is not playable in the client (morphs plan Q-C), so no client match presents it. A morph card entry for the
Zergling analogue appears where Swarm units are presented (WP3 of the morphs plan's generic morph entries): "Morph
into Acid-Burst Beetle", 25/25, locked without the nest.

---

## 8. Throughput

`Supply` is a `u32` newtype: no per-tick cost. A hatch makes up to `count` spawns instead of one. No shipped
benchmark row trains a Zergling analogue. `cargo bench -p sim_core --bench throughput` in WP1 and WP4, alternated
with the base tree under the gate lock as WP7 did; more than 5 % beyond noise on any row stops and amends.

---

## 9. Risks and stop rules

- **R-1 A reader keeps whole-number meaning.** Every place where supply stood in for a count is listed in §3 and
  decided in D-8; WP1's grep acceptance (`supply[a-z_]*: u32`) and the review check them. Stop if a reader cannot be
  classified as an amount, a count or a bound.
- **R-2 The proof tree's encoder.** `halves() / 2` is exact only for whole values; its assertion makes an odd value
  fail loudly. Proof P must run on WP1's data (all whole).
- **R-3 `main` moves before the merge** (Horizon re-records at 77): §5 step 4.
- **R-4 RON integer versus float.** `ron` 0.8.1 reports `1` as an integer and `0.5` as a float through
  `deserialize_any`; `SimScalar` already relies on it. A row written `1.0` is accepted (exact).
- **R-5 A measured world or pin moves in WP2 or WP3:** stop, find the cause, amend before merging.
- **R-6 Morphs plan WP8 meets `count`.** WP8 reads `CommandOptionView::count`; if WP8 is built first, WP2 adds the
  caption and its test.

---

## 10. Owner questions

None filed. Q0178 (b) is the owner's decision; the display (V-a) and the crowded hatch (V-b) are presentation and
detail defaults the agent records (charter §8).

---

## 11. Records

`DESIGN.md`: B-86 fixed (WP4), B-64 note (Baneling slots stay 1, now from a 0.5 supply), the Production row. The
morphs plan's AB7-1 ("D-8's `count` is not authored") is superseded by D-5; WP4 adds a one-line pointer there.

---

## As built: WP1 (branch `half-supply`, 2026-12-05)

Commits `58bfea55` (proof tree P) and `1816a134` (switch R), on `morphs-wp7` `11a46576` (`main` `83d540bc` has only
documents since WP7's base `6081c7e1`).

### What was built

- **`sim_types::supply`**: `Supply` (half units in a private `u32`; `ZERO`, `HALF`, `ONE`, `MAX`; `whole`
  (saturating), `checked_whole`, `from_halves`, `halves`, `is_zero`, `is_whole`, `ceil_whole`, `checked_add`,
  `checked_sub`, `checked_mul`, `saturating_sub`; no `Add` or `Sub`); `Display` `12` / `12.5` without allocating, and
  `Debug` `Supply(12.5)`. Human-readable serde writes a whole value as an integer and a half as a decimal, and reads
  an integer as whole units and a decimal exactly; binary formats carry the half count. `AuthoredSupply` and
  `SupplyRefusal` (AB1-1). C7 allowlist entry: 4 float tokens.
- **Ledger and readers** (§3): every writer and reader retyped; `validate_supply_ledger` sums halves in `u64`;
  `STANDARD_SUPPLY_CAP = Supply::whole(200)`; `SimCoreError::SupplyCapExceeded` and the three `Supply` admission
  errors carry `Supply`. `CommandOptionView::count` (1 for every option in WP1). `PlayerStatusView` (view and
  snapshot) carries `Supply`. Transport slots `passenger_slots_of` = `ceil_whole().max(1)`; the mirror harness on
  `ceil_whole()`; the render pool's terms and the beams' bound divide in half units (a free unit counts as two
  halves). Client HUD, card tooltip and feed write `Supply` through `Display`; the diagnostics capture holds
  `[Supply; 3]`.
- **Checksum**: `impl Canonical for Supply` writes `halves()` as a `u32`. Schema 78's doc comment names the supply
  fields.
- **Gate**: rule "supply" (paths and targets as §6 WP1).

### Decisions (as built)

- **AB1-1 The loader names the row and field through `AuthoredSupply`.** A RON parse error names only a position, so
  catalog rows deserialize their supply fields into `AuthoredSupply`, which never fails on a refused value but keeps
  the `SupplyRefusal`; the row's conversion turns it into `CatalogInvalidValue { definition: <slug>, field:
  "supply_cost" | "supply_provided", reason }`. `Supply`'s own `Deserialize` is the same visitor, failing with the
  refusal's sentence ("a supply amount is a nonnegative whole or half number of units …").
- **AB1-2 Tests do supply arithmetic in half units.** With no `Add` or `Sub` on `Supply`, test helpers that sum or
  subtract supply read `halves()` (documented where they do) or compare `Some(a)` with `b.checked_add(c)`.
- **AB1-3 The proof tree fails `half_supply_tests` by design.** `world.step` computes the checksum, so a world holding
  an odd half count meets P's even-value assertion (R-2); those tests pass from R on.
- **AB1-4 Throughput is measured once, in WP4,** on the final tree against the base (§8); WP1 adds no per-tick work
  (a `u32` newtype).

### Checksum schema 78 and the proof

**Proof P (against `main` `83d540bc`'s lists, schema 77).** With `Supply` encoded as `halves() / 2` (asserted even),
WP7's `Entity::larva` and `Entity::larva_of` unhashed and `CHECKSUM_SCHEMA_VERSION` 77, carrying `main`'s two
fixtures, `DEFAULT_SANDBOX_CHECKSUM` (`5_914_798_419_035_761_667`) and its 14 pins: `golden_replay` and
`golden_replay_orders` reproduce at every checkpoint on native debug and release and `wasm32-wasip1` debug and
release; the sandbox constant and the 14 pins (`horizon_pocket_tests` 1, `horizon_wp21_tests` 8, `horizon_wp23_tests`
5; `movement_contact_tests` passes unchanged) reproduce on native debug and release.

**Re-record R.** Supply encoded as `halves()`, the larva fields hashed, schema 78. Both fixtures,
`DEFAULT_SANDBOX_CHECKSUM` (**`13_433_711_088_756_242_653`**) and the 14 pins re-recorded for the schema bytes only
(seeds, tick counts and checkpoints identical); they reproduce on all four builds (pins native). These replace WP7's
schema-78 values (`8_535_968_635_344_829_272` and its pins), which never reached `main`.

### Tests

- `sim_types::supply` (7): RON `1`, `0.5`, `2.0`, `0`, `12.5`; `0.25`, `0.3`, `-1`, `-0.5`, `1e12`, `inf`, `NaN`,
  `"1"`, `4294967295` refused with the rule; human-readable writes `1` and `0.5` and round-trips the `u32` edges;
  binary carries the half count; `Display`/`Debug`; checked arithmetic at the edges; `ceil_whole`.
- `checksum::encoding`: a supply encodes its half count; an entity's captured supply and `PlayerResources` hash in
  halves; the job and morph byte tests now use odd half counts (red on P: 4 failures, green on R).
- `half_supply_tests.rs` (4, a copied `units.ron` with the product at `0.5`, loaded at run time): two half jobs fill
  199 → 199.5 → 200 and a third is refused `Supply { used: 200, required: 0.5, capacity: 200 }` with the checksum
  unchanged; a whole unit at 199.5 is refused naming 199.5 (and the error's sentence); a cancel returns the half, the
  unit captures it and its death releases it, the view shows `12.5`; a morph with a 0 increment is admitted at 200 /
  200. The plan's "199.5 admits, 200.5 refuses with used 199.5" read inconsistently (199.5 + 0.5 fits); the tests
  cover both readings as above.
- `runtime_catalog_tests::supply_is_read_in_half_units_at_run_time`: `0.5` loads and trains at half a supply, a
  structure's `7.5` loads, `2.0` is exact, `0.25`, `0.3` and `-1` are refused naming the row and `supply_cost`.
- `transport::orders` unit test: slots 0 → 1, 0.5 → 1, 1 → 1, 1.5 → 2.
- `sim_fixtures/harness_tests::the_mirror_armies_are_those_recorded_before_half_supply`: the eligible ids and each
  army (type, count) of seeds 0–23, recorded on `c694ba4e` before the change.
- Client: the resource line reads "Minerals 50    Gas 0    Supply 12.5 / 200" and is not rewritten while no number
  changes; the card tooltip "25 minerals, 0.5 supply"; the feed "not enough supply (199.5 used, 0.5 needed, 200
  capacity)".
- Restated (no world moved): about 40 test files' archetype literals and supply comparisons.

## As built: WP2 (2026-12-05)

Commit `6ad8b375`.

- **`MorphSpec::count`** (serde default 1). Validation: `count ≥ 1`, above 1 only with `hatch_range`, `count` targets'
  costs representable (`morphs.count`). `UnitCatalog::morph_increment(source, target, count)`; admission,
  `structure_morph_supply`, the view and the client card pass the spec's count.
- **Atomic hatch** (`production/larva.rs`): the first product releases the egg's reservation and drops its provider
  contribution, each later one is prepared with `prepare_spawn_after` against the economy the one before leaves;
  every place comes from one `SpawnOccupancy`, which now also holds the places found for uncommitted products
  (`reserve_place`), so the second avoids the first; then the egg leaves and all products commit in id order, each
  taking the spawner's rally. A missing place commits nothing.
- **Data**: `razor_mantis` 25 minerals and 0.5 supply; the larva's Zergling morph `count: 2` (comments cite `liberty`
  UnitData:7600, :7558 and AbilData:2485-2489).
- **Bounds (D-8)**: the render pool's army term reads the cheapest product among trained units, unit-morph targets
  and warp-in products: `A` is 400 on the shipped catalog. A free unit counts as one whole supply, a half-supply unit
  as half (AB2-1).
- **AB2-1** D-8's formula `cap.halves() / max(cost.halves(), 2)` would count a half-supply unit as one; the plan's
  own result (`A` = 400) needs a free unit as 2 halves and any other at its halves, which is built.
- **AB2-2** The plan's `player_view_tests` larva option check is in `zergling_pair_tests`
  (`the_larva_offers_the_pair_at_the_eggs_price`), whose world has the larva; `player_view_tests` checks `count`
  for every shipped morph option.
- **No pin moved**: both goldens on all four builds, the sandbox constant and the 14 pins on native debug and
  release reproduce R's values.
- **Tests**: `zergling_pair_tests.rs` (6; red with `count: 1`: 5 fail; red without `reserve_place`: the crowded egg
  fails), `determinism_lockstep_tests::zergling_pairs_hatch_in_lockstep_under_two_command_orders`,
  `catalog::morphs` (count rules, increment of a pair, overflow), `sim_types::morph` (count default and round trip),
  `runtime_catalog_tests::an_edited_morph_count_hatches_that_many` (3), render pool `A` = 400 and a free unit's
  `A` = 200, beams 400 per half-supply unit. Restated: `larva_tests` (count per product, Train2 comment),
  `SC2_CORRECTED_COSTS` gains the Zergling's 25.

## As built: WP3 (2026-12-05)

- **Data** (`units.ron`, `structures.ron`, cited per row): `razor_mantis` gains the morph into `volatile_tick`
  through `baneling_cocoon` (357.142857143 ticks, 358 updates; the Baneling Nest analogue required; healed at the
  end; immobile; 75 %); `volatile_tick` is `morph_only` at 50/25 and 0.5 supply (build time 786 kept, unread);
  `baneling_cocoon` (unit 54: life 50, armour 2, regeneration 0.01531, radius and separation 0.375 with no
  `terrain_radius` as the inner radius equals the radius, ground, speed 0, sight and scan 5, priority 10,
  Biological, `swarm_ground_carapace`, no cost, no weapon, no media); `caustic_nursery_dome` trains nothing and has
  no rally (keeps `centrifugal_hooks`). No code changed.
- **AB3-1** The cocoon's turning rate is the core default 720 × 0.056 = 40.32, as the Ravager cocoon's; its row
  cites `liberty` UnitData:7313-7353 for the values the plan lists (H6).
- **No pin moved** (§5 step 3): both goldens on native debug and release and `wasm32-wasip1` debug and release,
  the sandbox constant and the 14 pins on native debug and release reproduce R's values (commit `f016a50c`).
- **Tests (red first: with WP2's data 16 fail across the three files)**: `swarm_morph_tests` gains the Baneling in
  its unit-morph and total tables and the cocoon in its cocoon table (so the shared morph, walk, layer and reference
  tests run it), and three tests: a Zergling analogue at 200 / 200 pays 25/25 and no supply, is the cocoon with the
  same id, never walks, has no weapon, and on its 358th update is the Baneling analogue at full life with 200 / 200
  and a captured half; without the nest the morph is refused with the world equal to one that never asked, a cancel
  after 100 updates returns 18/18 and reverts at the same life fraction (within one update's regeneration), and one
  command to three Zergling analogues morphs one (Q0176 (a)); the nest trains nothing, has no rally and refuses
  `Produce` of the Baneling analogue. `catalog_reference_values_tests::b86_the_baneling_is_a_morph_of_one_zergling`
  replaces `…_carries_its_whole_cost_supply_and_time`; the cocoon joins the attribute, vitals, sight, radius,
  terrain-radius and acceleration tables; `weapon_catalog_rules_tests::b8_…` lists its priority 10.
- **Restated**: `asset_baker/prompt_tests`'s golden gains the line `baneling_cocoon idle …` (a composed fallback
  prompt; never sent, no media requested, Q0174 (b)).

## As built: WP4 (2026-12-05)

- **Merges.** `morphs-wp7` `3c64e59a` (its package-gate fixes: the Queen card test's point cast and the larva
  radius in the reachability corpora; no simulation change) and `origin/main` `83d540bc` (documents only; conflicts
  in `DESIGN.md`, both sides kept, and Q0178, whose Resolution is completed). `main` has not moved since WP1's proof,
  which was made against `83d540bc`'s values, so §5 step 4 needs no new proof.
- **Records.** `DESIGN.md`: B-86 **fixed**, the B-64 note, the Production row; Q0135's closed file points to Q0178
  (b); Q0178's Resolution lists the commits (the orchestrator moves it to `closed/`); the morphs plan's AB7-1 points
  here; the plan index marks this plan Done.
- **V-a, V-b** (written findings in `~/scratch/half-supply-plan/findings.md`, with `LarvaTrain` saved beside it):
  the local 5.0.14 data holds no UI layout and the wiki mirror does not say how the counter shows a half, so D-9's
  exact "12.5 / 200" stands (presentation only); `LarvaTrain` gives both Zerglings one placement rule (Range 4) and
  nothing else, so D-6's atomic hatch stands.
- **Census.** No golden script, sandbox role, Horizon pin or benchmark row spawns `razor_mantis`, `volatile_tick`
  or a larva product other than the benchmark's Drone-analogue eggs: every pin reproduced after WP2 and WP3. The
  matchup matrix (`sc2_who_wins_matchup_matrix_tests`, release; battles 11a/b and 32 spawn `volatile_tick` by
  setup, which a `morph_only` row allows) passes, and the mirror harness's armies are pinned unchanged. A
  byte-for-byte comparison of the matrix's, battles 31 and 33's and the showcase's outcome traces against the base
  was not run (scoped out, AB4-1); setup reads no supply and no measured world produces, so no outcome can read the
  change.
- **AB4-1 Scoped out:** the trace-level outcome comparison above, and the separate WP1 throughput run (one run on
  the final tree instead, below). Either can be brought back.
- **Throughput** (`cargo bench -p sim_core --bench throughput`, release, medians of three; four runs of this tree
  alternated with four of `morphs-wp7` `3c64e59a`, each under the gate lock, load average 19 to 32). Ticks per
  second, this tree then the base:

| Scenario | half-supply | `morphs-wp7` |
|---|---:|---:|
| 64x64, 0 | 2969, 2825, 1504, 3034 | 3024, 3061, 3068, 3039 |
| 64x64, 100 | 673, 626, 253, 670 | 668, 684, 679, 685 |
| 64x64, 400 | 64, 62, 48, 70 | 60, 70, 71, 72 |
| 128x128, 400 | 167, 149, 163, 161 | 142, 155, 162, 166 |
| 256x256, 0 | 134, 110, 189, 187 | 152, 191, 191, 192 |
| showcase_canyon, 400 | 48, 52, 52, 53 | 31, 51, 52, 53 |
| 67 casters | 90, 97, 92, 97 | 79, 95, 96, 96 |
| 12 hangar units | 306, 321, 318, 325 | 305, 313, 323, 323 |
| 12 spawner units | 308, 325, 331, 326 | 307, 324, 331, 330 |
| 12 razed structures | 341, 375, 375, 360 | 358, 362, 369, 375 |
| 160 squad units | 245, 304, 304, 303 | 292, 289, 294, 304 |
| 6 creep sources | 67, 68, 68, 67 | 65, 65, 68, 68 |
| 20 power fields, 30 users | 189, 197, 201, 202 | 184, 196, 197, 201 |
| swarm_macro: 4 spawners, 30 eggs | 1233, 1217, 1255, 1256 | 1157, 1231, 1249, 1246 |

  The first two rounds put the 256x256 row 15–40 % low, and round 3 of this tree was slow on every 64x64 row (the
  host's load); rounds 3 and 4 put the 256x256 row level with the base (189, 187 against 191, 192). No row moves
  beyond the noise.
- **Gate.** `cargo gate quick` on the final tree (after one clippy fix, `assert_is_empty` in a WP3 test).
