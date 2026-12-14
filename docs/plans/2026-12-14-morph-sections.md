# Blueprint: StarCraft II 5.0.14 morph sections — collision at the `Collide` section and the Defender zone's search, mark and break delay

This plan closes the parts of three kept minor deviations of the bug register (`DESIGN.md` §4, as it stands on branch
`batch2-build`) that need a timer inside a mode switch's channel. The batch-2 plan
([`2026-12-13-sc2-ability-mode-and-slop-gaps`](2026-12-13-sc2-ability-mode-and-slop-gaps.md) §14) left them out as
"recorded minor deviations whose fixes need per-unit section timers":

| Row | Gap | Found by |
|---|---|---|
| B-331 | The Viking analogue's lift-off keeps its ground collision until the `Stats` end (42 ticks); 5.0.14's `FighterMode` releases it at its `Collide` section (1.5 s, 27 ticks). Its `WaitUntilStopped 0` clause is already fixed (gaps D-6) and is restated | [`2026-12-08-liberator-defender-viking-landing`](2026-12-08-liberator-defender-viking-landing.md) D-6, §14 F-4 |
| B-332 | The Liberator analogue's zone is a containment test at each read; 5.0.14 searches every 0.25 s and marks for 0.3125 s. A broken zone starts the morph back at once; 5.0.14 waits 0.125 s. (Its `Arc 0` clause moves to the new row B-367, out of scope, §14) | the same plan, D-3, §14 F-4 |
| B-342 | Burrow-downs switch collision at the `Stats` end; 5.0.14 switches it at the `Collide` section, earlier on the Drone, Zergling, Baneling, Hydralisk, Queen and Ultralisk analogues. (Its `SuppressMovement` and friend-nudging clauses stay open, §14) | [`2026-12-08-zerg-burrow`](2026-12-08-zerg-burrow.md) D-7, F-5 |

The survey of every open row is in §14. It found no other open row in this subsystem with a data source. It registers
two rows for clauses that turned out to have their own cause: B-367 (a cast does not turn to face its target first,
which is the ability `Arc` of every targeted ability, not of Defender Mode alone) and B-368 (the `Facing` and `Abils`
sections, kept). The B-331 clause about Smart Servos' `Collide` delta, left open by Q0218 U-49, is closed here.

The rows share one subsystem: **what happens inside a mode switch's channel between its start and the `Stats`
section's end**. Today everything that changes with the stance changes at the end of the channel, and the zone is a
pure function of positions. Both fixes follow from one observation. The channel already carries its own clock: the
hashed `channeling_remaining_ticks`, with the fixed length the catalog and the owner's research give. The landing
glide (`landing.rs`) already reads its window from it. A `Collide` section is one more time on that clock, so it
needs **no new state**. Only the zone's search and its marks need memory across ticks: which units the last two
searches found, the next search's tick, and the break's countdown. These are the batch's only new hashed fields.

The rows land as **one batch**, with **one schema step** (92), **one golden re-record** and **one package gate**
(owner rule of 2026-12-12). The work packages are ordered for that. The `Collide` sections come first: they add no
state, and no pinned world is predicted to burrow a unit whose `Collide` comes early or to lift a Viking. Then the
Smart Servos delta. Last comes the zone, which carries the schema step and is the only change that can move a world
with a defending Liberator.

A full plan is required (charter §6): new mechanics (a section time inside a channel, a periodic search with marks, a
break delay), new hashed state and a checksum schema bump, and changes across `sim_types`, `sim_core` and the
catalog.

**Status of this document:** a stage 1 blueprint under charter §6. It was written on 2026-12-14 against `main` at
`d44da3cc` (checksum schema 89). It builds on branch `batch2-build` (plan `2026-12-13-sc2-ability-mode-and-slop-gaps`,
schema 91, round B under way), which builds on `gaps-build` (schema 90). Code is read from `batch2-build` `176c6614`.
- Line numbers drift, so search for the quoted symbol.
- Claims not confirmed while planning are marked **verify** and listed in §2.3; WP0 settles them before any code.
- Later decisions are appended as `## Amendment N (orchestrator, YYYY-MM-DD): <decision>`, numbered from 1.
- An `## As built` section follows the merge.
- **Base:** the build starts only after `batch2-build` is on `main` (its schema 91, `ModifyModeTiming`'s glide deltas,
  `researched_landing`, `researched_channel_ticks` and `catalog/landing_retiming.rs` are read here). If it is not,
  the builder branches from `batch2-build` and says so.

**Questions and standing rules.**

| Question or rule | State | Where in this plan |
|---|---|---|
| Charter §8: mechanics follow StarCraft II 5.0.14; an unnamed difference is a bug | Standing rule | §2, every D |
| Charter §3.3 / C5: no hardcoded identities; capabilities read from data | Standing rule | Every rule reads a field (`collide_ticks`, `leave_collide_ticks`, the collide deltas, `ModeZoneSpec::sampling`, `break_delay_ticks`); D-6 lists them |
| Charter §1.2: no fake media | Standing rule | D-7: no clip, prompt or look is added or requested |
| Q0002: scoping is the agent's call if written down | Standing rule | §14 |
| Q0061: implementation agents hand back after `cargo gate quick`; a verifier runs `cargo gate package` | Standing rule | §11 |
| Owner 2026-12-12: batch landings, one golden re-record, one package gate | Followed | §11 (rounds), §6 |
| Q0069: each `CAbilMorph` section drives its own subsystem; a mode's `cast_ticks` is the `Stats` section's end | Followed: this plan builds the `Collide` section's subsystem | D-1 |
| Q0197 (a): a morph with no `Stats` section ends at its `Actor` section | Read; the analogous reading for a missing `Collide` section is U-52's default | D-1, §13 |
| Q0162 and owner 2026-11-20: no fitting to test sets; judge on principled properties | Followed: every value is 5.0.14 data; no held-out set is read | §7, §8 |
| Q0190 (a): a genuine 5.0.14 fix may move a matrix battle; restate it with a trace | Followed: WP5 restates any moved world | §8, WP5 |
| Owner 2026-11-29: allies nudge attackers only in their band; Hold Position never moves; enemies never push | Followed: nothing here moves a body. A `Collide` section only changes which bodies touch a unit that is already anchored by its channel | D-1 |
| Q0216 answer (2026-12-12): "use the closest-to-SC2 behaviour for every item" | Followed as the guide for every Q0219 default | §13 |
| Nocturne Coven (plan [`2026-12-09-nocturne-coven-faction`](2026-12-09-nocturne-coven-faction.md)): derived rows copy every mechanic of their Swarm twin | Followed: the burrow rows' `collide_ticks` reach their twins through `faction_derivations.ron`, and `catalog/derivation.rs` carries the new fields in its exhaustive destructuring. The Coven has no Viking or Liberator twin | D-6, P-12 |
| Q0052 (sanctioned deviations) | Read; none touches these mechanics | — |
| Open questions in `docs/questions/open/` (read 2026-12-14: Q0210, Q0211, Q0214, Q0215, Q0218) | None bears on these rows. Q0218 U-49 is narrowed by D-2 (its `Collide` part becomes modelled) | D-2 |
| New owner question | [Q0219](../questions/open/0219-morph-section-engine-details.md) (engine details U-52 to U-57); the plan proceeds on its defaults | §13 |

---

## 1. Summary

- **The `Collide` section (B-331, B-342).** `UnitModeSpec` gains `collide_ticks: Option<u16>` and
  `leave_collide_ticks: Option<u16>`: the tick of the entering or leaving channel, counted after its random extra, at
  which the unit's body takes the collision class of the stance the switch leads to. `None` keeps today's rule: the
  class changes with the stance at the channel's end (U-52). `collision_class_of` reads the channel's clock through
  one helper shared with the landing glide. Nothing else changes at that tick: plane, weapons, sight, cloak, orders
  and targetability still change at the `Stats` end (Q0069, U-54). Data: the Drone analogue 15 of 21 ticks, the
  Zergling 10 of 18, the Baneling 10 of 18, the Hydralisk 10 of 21, the Queen 10 of 12, the Ultralisk 17 of 20, and
  the Viking's lift-off 27 of 42. The Lurker, Roach, Ravager and Infestor analogues and the Observer have `Collide`
  equal to `Stats` and author nothing. No new state.
- **Smart Servos' `Collide` delta (B-331; Q0218 U-49).** `ModifyModeTiming` gains `collide_ticks_delta` and
  `leave_collide_ticks_delta`. `smart_servos`' Viking effect gains `leave_collide_ticks_delta: -27`, because 5.0.14
  subtracts 1.5 s from `FighterMode`'s `Collide` delay, which leaves it at 0. With the research the lifting Viking
  releases the ground at once, then takes off in 18 ticks.
- **The zone's search and marks (B-332).** `ModeZoneSpec` gains `sampling: ZoneSampling { delay_ticks: 71,
  period_ticks: 4, mark_ticks: 6 }` (4 s, 0.25 s, 0.3125 s). The caster gains a hashed `Entity::zone_marks`: the
  countdown to the next search, and the units the searches marked with each mark's remaining ticks. From
  `delay_ticks + period_ticks` after the entering channel starts, and every `period_ticks` after that, upkeep marks
  each unit that passes the zone's filter with its centre inside the circle. `zone_admits` then reads the mark, not
  the position. A unit therefore stays a target for up to 6 ticks after it leaves, and becomes one up to 4 ticks
  after it enters.
- **The break delay (B-332).** `ModeZoneSpec::break_delay_ticks: 2` (0.125 s). A zone that breaks stops searching at
  once and ends its reveal. Its leaving channel starts 2 ticks later. Marks still running in those 2 ticks still
  admit a target (U-56).
- **Recorded, not fixed.** B-331's `WaitUntilStopped 0` clause was fixed by gaps D-6 (`glides_to_rest`), and its text
  is restated. B-332's `Arc 0` clause becomes **B-367**: no cast turns to face its target first, for any ability.
  That is a spellcaster mechanism, not a morph section (§14). The `Facing` and `Abils` sections are not modelled and
  are recorded as **B-368** (kept). B-342 keeps its `SuppressMovement` and friend-nudging clauses (U-57; plan
  `2026-12-08-zerg-burrow` Amendment 3).
- **Determinism.** The `Collide` sections add no state: the class is a function of hashed channel state, the catalog
  and the owner's completed upgrades. The zone adds one hashed field. Schema **92** is provisional (91 is
  `batch2-build`'s). Goldens and pins are re-recorded once, at WP5, after a trace-identity probe at WP3.
- **No new media.** No clip, prompt, look or shader.

---

## 2. What StarCraft II does

### 2.1 Sources

The data are StarCraft II 5.0.14.94342, from the SC2Mapster SC2GameData copy (commit `5444e12f13`) in
`~/scratch/combat_wp3_data/`. The layers run `core` → `liberty` → `libertymulti` → `swarm` → `swarmmulti` → `void` →
`voidmulti` → `balancemulti`; the latest layer that sets a value wins, and an element redefined without `parent` in a
later layer merges into the earlier one. `liberty AbilData:N` is line N of that layer's file. Time: 1 Normal s =
25 / 1.4 = 17.857 ticks. Channel and section times round to the nearest whole tick, half up, as the burrow rows'
channels do (plan `2026-12-08-zerg-burrow` §2.3). Effect periods and buff durations round half up as well (S-5 of the
deviation-fixes plan). The wiki mirror `~/scratch/sc2-wiki/` is secondary and is never copied into a shipped file.

**The `Collide` sections (B-331, B-342)**

| # | Source | What it says |
|---|---|---|
| C1 | `core` AbilData:505–530 (`CAbilMorph default`) | `Flags IgnoreCollision 1`, `IgnorePlacement 1`, `WaitUntilStopped 1`; no section is defined by default |
| C2 | `liberty` AbilData:1431–1453 (`FighterMode`) | `Collide` `Delay 1.5` (26.79 → **27** ticks); `Mover` `Delay 0.6`, `Duration 0.85`; `Stats` `Duration 2.333` (our 42); `Actor` 2.333; `RandomDelayMax 0.5` |
| C3 | `liberty` AbilData:1410–1430 (`AssaultMode`) | No `Collide` section; `Mover` `Delay 0.533`, `Duration 1.2` (our landing glide); `Stats` 2.34 |
| C4 | `liberty` AbilData:2554–2575 (`BurrowBanelingDown`) | `Collide` `Delay 0.5556` (9.92 → **10**); `Stats` `Delay 1` (our 18) |
| C5 | `liberty` AbilData:2598–2620 (`BurrowDroneDown`) | `Collide` `Delay 0.8332` (14.88 → **15**); `Stats` `Delay 1.1665` (our 21) |
| C6 | `liberty` AbilData:2641–2663 (`BurrowHydraliskDown`) | `Collide` `Delay 0.5556` (**10**); `Stats` `Delay 1.166` (our 21) |
| C7 | `liberty` AbilData:2734–2757 (`BurrowZerglingDown`) | `Collide` `Delay 0.5556` (**10**); `Stats` `Delay 1` (our 18) |
| C8 | `liberty` AbilData:2975–2997 (`BurrowQueenDown`) | `Collide` `Delay 0.5556` (**10**); `Stats` `Delay 0.6665` (our 12) |
| C9 | `liberty` AbilData:3188–3210; `voidmulti` :240–248 (`BurrowUltraliskDown`) | Final `Collide` `Delay 0.9375` (16.74 → **17**); `Stats` `Delay 1.1457` (our 20) |
| C10 | `liberty` AbilData:2688–2710 (`BurrowRoachDown`); `void` :337–359 (`BurrowRavagerDown`); `liberty` :3064–3086 (`BurrowInfestorDown`) | `Collide` equals `Stats` (0.5556, 0.5556, 0.5): nothing to author |
| C11 | `swarm` AbilData:1654–1674; `void` :149–155 (`BurrowLurkerMPDown`) | `Collide` and `Stats` both `Delay 1.8332`; Adaptive Talons subtracts 0.66 from both (`voidmulti` UpgradeData:780–783): equal before and after |
| C12 | `voidmulti` AbilData:1368–1410 (`ObserverMorphtoObserverSiege`, `ObserverSiegeMorphtoObserver`) | Every section 0.75 s, `Collide` included: nothing to author |
| C13 | Every burrow-up (`liberty` AbilData:2576–3232, `void` :360–382, `swarm` :1675–1685) | No `Collide` section (U-52) |
| C14 | `balancemulti` UpgradeData:738–783 (`SmartServos`; merges into `voidmulti` :788–833); batch-2 plan V1 | `Subtract` `Abil,FighterMode,InfoArray[0].SectionArray[Collide].DurationArray[Delay]` **1.5**: the lift-off's `Collide` delay falls to **0** |
| C15 | Q0069 (closed, answer 2) | "`Collide` updates collision flags at its time, `Stats` swaps the unit's `CUnit` identity": each section drives its own subsystem |
| C16 | `liberty` UnitData:6757–6826 (`VikingAssault`), :6827–6900 (`VikingFighter`); plan `2026-12-08-zerg-burrow` S5 | `VikingAssault` collides as `Ground`, `VikingFighter` as `Flying`. Burrowed types collide with `Burrow` (`RoachBurrow` for the burrowed Infestor) and share no flag with a ground unit |

**The Defender zone (B-332)**

| # | Source | What it says |
|---|---|---|
| Z1 | `void` EffectData:3013–3019 (`LiberatorTargetMorphOrderInitialSet`) | At the cast: applies the caster's behaviour, orders `LiberatorMorphtoAG`, creates `LiberatorTargetMorphDelayPersistent` at the point |
| Z2 | `void` EffectData:3020–3026 (`LiberatorTargetMorphDelayPersistent`) | `PeriodCount 1`, `PeriodicPeriodArray 4`, `ExpireEffect LiberatorTargetMorphPersistent`: the zone persistent is created **4 s** (71.43 → **71** ticks) after the cast. Its validator is commented out |
| Z3 | `void` EffectData:3027–3036 (`LiberatorTargetMorphPersistent`) | `PersistUntilDestroyed`, `PeriodicEffectArray LiberatorTargetMorphSearchArea`, `PeriodicPeriodArray 0.25` (4.46 → **4** ticks), `PeriodicValidator LiberatorMorphValidatorCombine`, `FinalEffect LiberatorInterruptedMorphDelayPersistent` |
| Z4 | `void` EffectData:3042–3048 (`LiberatorTargetMorphSearchArea`) | `CEffectEnumArea`, `Radius 5`, `SearchFilters Ground,Visible;Structure,Missile,Stasis,Dead,Hidden,Invulnerable`; applies `LiberatorTargetMorphAGAttackable` |
| Z5 | `void` BehaviorData:1025–1031 (`LiberatorTargetMorphAGAttackable`) | Hidden buff, `Duration 0.3125` (5.58 → **6** ticks), `MaxStackCountPerCaster 1` |
| Z6 | `void` EffectData:2985–2994, ValidatorData:659–664 (`LiberatorAGTargets`) | The AG weapon's launch requires the target to bear **this caster's** mark. Nothing else about the zone is read at launch |
| Z7 | `void` EffectData:3088–3093 (`LiberatorInterruptedMorphDelayPersistent`) | `PeriodCount 1`, `PeriodicPeriodArray 0.125` (2.23 → **2** ticks), `ExpireEffect LiberatorTargetAAMorphOrderSet` (removes the behaviour, orders `LiberatorMorphtoAA`) |
| Z8 | `voidmulti` EffectData:278–281, :1732–1735; `balancemulti` :1604–1611 | Both persistents reveal radius 5.5 at the point: the reveal lasts as long as a persistent does |
| Z9 | `void` ValidatorData:33–36, :630–664; `voidmulti` :266–268 (`LiberatorMorphValidatorCombine`) | The periodic validator: caster alive, carrying the behaviour, not abducted, not recalled, within 9 of the point, not ensnared. Its failure destroys the persistent, whose `FinalEffect` (Z7) runs |
| Z10 | `void` AbilData:1647–1669, `voidmulti` :647–653 (`LiberatorMorphtoAG`) | `Stats` 0.5 + 3.5417 s (our 73 ticks); `WaitUntilStopped 0` (built: gaps D-6) |

No source read states the following, so each goes to Q0219 (U-52 to U-57). What a missing `Collide` section means.
Where a section's time starts when the morph has a random delay. Whether a body that has switched its collision flags
changes anything else before `Stats`. When a persistent's first periodic effect runs. Whether the weapon may still
fire at marked units during the break delay. What `SuppressMovement` suppresses in a morph that already waits to stop.

### 2.2 The rules that follow

1. **Collide.** A switch whose morph has a `Collide` section ending before `Stats` gives the unit's body the
   collision class of the stance it leads to at that section's time. That class decides which bodies touch it. The
   unit stays anchored by its channel (`is_immobile`, `unpushable`), so no body is moved by the change. Ground units
   simply stop being blocked by a burrowing Zergling at tick 10 instead of 18 (C4–C9, C15).
2. **A missing section.** A morph with no `Collide` section switches collision with `Stats`, at the channel's end
   (U-52). That is today's behaviour for the landing Viking and every unburrow (C3, C13).
3. **The clock.** A section's time counts from the end of the switch's random extra. The extra is held first, as the
   landing glide counts it today (U-53).
4. **Only the contacts.** Until the `Stats` end the unit keeps its old plane for motion, terrain, targeting and
   weapons. A lifting Viking past its `Collide` tick is still a ground target, and ground weapons still hit it
   (U-54; liberator plan rule 7).
5. **Smart Servos.** The lift-off's `Collide` tick falls by 27 to 0 (C14). The research's `Mover` and `Actor` lines
   still change nothing, because take-off has no glide and the client draws the altitude across the channel (U-49,
   narrowed).
6. **The zone's search.** The zone searches its circle first `71 + 4 = 75` ticks after the entering channel starts,
   then every 4 ticks while it holds (Z2, Z3; U-55). Each search marks, for 6 ticks, every unit that passes the
   zone's filter with its centre within the radius (Z4, Z5). A mark found again is refreshed to 6. One mark is kept
   per caster.
7. **The zone's targets.** A zoned unit's weapons take a target only while the unit's mode has settled and the
   target bears its mark (Z6). Position is read only by the search.
8. **The break.** When the zone stops holding (Z9; the existing rule of `hold_mode_zones`), it stops searching and its
   reveal ends (Z8). After 2 ticks the unit starts its leaving channel (Z7). During those 2 ticks its running marks
   still admit targets (U-56). A Fighter Mode order given in the delay starts the leaving channel at once, as it does
   today.

### 2.3 Verify items (settled by WP0 before any code)

| # | Item | How settled |
|---|---|---|
| V-1 | Both contact pipelines (`Solver` and `Horizon`) form pairs by `CollisionClass::touches`, not by movement layer, so a ground-layer body with an air class is passed by ground bodies and touched by air bodies. If pairs are first split by layer, the lifting Viking's air contacts are not modelled and D-1 records that (ground release only) | Read `movement/mod.rs` (the body record at `collision_class_of`'s first caller), the pair search, and Horizon's contact step |
| V-2 | No per-unit or per-pair memory keyed by collision class survives a class change mid-channel in a way that reads stale state (the contact solver's per-pair state, Horizon's per-unit memory). `forget_layer_memory` runs at the stance's end as today | Read; one behaviour test (P-3) |
| V-3 | The channel clock of `landing.rs` (`placing`: `channel − (remaining − 1)` after this tick's countdown) can be factored into one helper, `switch_clock(entity, arch, research)`, that `collision_class_of` and `step_landings` both call, with the same tick convention | Read `landing.rs`, `movement/mod.rs`; the helper's unit test pins both conventions |
| V-4 | The census of §2.1 C2–C13 against every mode row in `units.ron` and `structures.ron` and the Coven derivation: the six burrow-downs and the lift-off are the only rows whose `Collide` precedes `Stats`, apart from the Creep Tumor analogue's structure burrow (§14, structure bodies) | Script in `~/scratch/morph-build/` |
| V-5 | `hold_mode_zones` runs in upkeep after the effect engine and before the next tick's combat phase, so a search at tick t is read by tick t + 1's launch, as 5.0.14's periodic effect precedes the next weapon check | Read `world/upkeep.rs` |
| V-6 | The zone's existing search reach (`within_distance` of the centre, the effect engine's `gather_search`) and filter (`passes_filter`, which reads the owner's visibility now) can run as one search over the spatial index without a new query type | Read `effects/` and `world/mode_zone.rs` |
| V-7 | WP0's counters over the pinned worlds (§8) | A release build, scratch only |

---

## 3. Diagnosis (on `batch2-build` `176c6614`, read from the code)

- **B-331, B-342.** `movement::authored_collision_class` reads `entity.active_mode`, so the class changes when
  `apply_mode_transition` sets the mode at the channel's end. `collision_class_of` adds the research override
  (`StanceResearch::class_override`), also by the active mode. `begin_mode_channel` sets `is_immobile` and
  `unpushable` for the channel. No field names a `Collide` time.
- **B-331 (`WaitUntilStopped 0`).** `UnitModeSpec::glides_to_rest` is `true` on `vector_interceptor`'s `assault_mode`
  (gaps D-6, WP6 `ab7e154c`). The row's clause is stale.
- **Smart Servos.** `ModifyModeTiming` re-times the channels, random maxima and (batch 2) the landing glide. It has
  no `Collide` delta; the comment on `smart_servos` records the `Collide` line as unmodelled (U-49).
- **B-332.** `mode_zone.rs` `zone_admits` tests `within_distance(point, target.position, radius)` and the filter at
  each read. `hold_mode_zones` breaks a zone and calls `break_mode_zone`, which clears `mode_zone` and starts the
  leaving channel on the same tick. `Entity::mode_zone: Option<SimVec2>` is the only zone state (hashed since schema
  83). The client reads the point from the snapshot.

---

## 4. Design decisions

### D-1. The `Collide` section (B-331, B-342)

```rust
/// Tick of the entering channel at which the unit's body takes the collision class of this
/// mode (5.0.14 `CAbilMorph` `Collide` section end, Q0069), counted after the channel's random
/// extra; whole ticks, rounded half up from Normal s. Less than `cast_ticks`. `None` (the
/// default) switches the class with the stance at the channel's end, as a morph with no
/// `Collide` section or one ending with `Stats` does (Q0219 U-52). Catalog data, not hashed.
#[serde(default)]
pub collide_ticks: Option<u16>,
/// The same for the leaving channel and the default stance's class; less than
/// `leave_cast_ticks`.
#[serde(default)]
pub leave_collide_ticks: Option<u16>,
```

- **One clock.** `world::switch_clock(entity, arch, research) -> Option<SwitchClock>` returns, for a unit channelling
  a `SwitchMode`, the mode, the direction, the researched fixed length and the ticks completed of it. Before the
  random extra has run out, that count is negative. `landing.rs`'s `placing` is rewritten on it (V-3), so the glide
  and the section read one convention.
- **The class.** `collision_class_of` gains one branch, taken only while `channeling_remaining_ticks > 0`. When the
  clock's direction has a researched collide tick `c` and the ticks completed are at least `c`, the class is that of
  the stance the switch leads to. It is resolved as for a settled unit: the stance's research override, else its
  authored class, else burrowed, else the archetype's, else by the **destination stance's** layer. One function,
  `stance_class(catalog, research, entity, arch, stance)`, serves both this branch and the existing settled path, so
  the rule is written once. Every reader of `collision_class_of` follows: movement and contacts, the placement
  search's occupancy (`landing.rs`, `spawns.rs`) and production exits.
- **Nothing else moves.** Plane, locomotion, terrain radius, targetability, weapons, sight, cloak, regeneration,
  orders and abilities keep reading the active mode and change at the channel's end (U-54). The unit stays anchored by
  its channel. `forget_layer_memory` still runs at the end, where `apply_mode_transition` compares the classes, and
  V-2 checks that nothing in between reads stale class memory.
- **Placement.** The burrow placement (zerg-burrow Amendment 3) is unchanged. The site is found at commit, the body
  glides in its window, and the site is checked again on the tick the stance applies. After the collide tick the
  gliding body already has its burrowed class, so it is no longer blocked by ground bodies, as in 5.0.14.
- **Interrupted channels.** A burrow-down cancelled after its collide tick (`CancelChannel`, gaps D-5) returns to the
  stance it was leaving. The class follows at once, because the branch reads only a running channel.
- **Data** (rule 1; each line carries its §2.1 citation as a comment):

  | Row (Swarm; its Coven twin follows) | Mode | Field | Value | Channel |
  |---|---|---|---|---|
  | `nectar_worker` | `burrowed` | `collide_ticks` | 15 | 21 |
  | `razor_mantis` | `burrowed` | `collide_ticks` | 10 | 18 |
  | `volatile_tick` | `burrowed` | `collide_ticks` | 10 | 18 |
  | `thorn_viper` | `burrowed` | `collide_ticks` | 10 | 21 |
  | `hive_matron` | `burrowed` | `collide_ticks` | 10 | 12 |
  | `stag_behemoth` | `burrowed` | `collide_ticks` | 17 | 20 |
  | `vector_interceptor` | `assault_mode` | `leave_collide_ticks` | 27 | 42 |

- **Validation** (`catalog/modes.rs`): a collide tick is less than its channel's ticks, and a mode whose switch
  changes no collision class may not author one (a `Collide` tick there would be dead data). The research-timed bound
  is D-2's.

### D-2. Smart Servos' `Collide` delta (B-331; U-49 narrowed)

```rust
/// Change of the entering channel's collide tick (`UnitModeSpec::collide_ticks`; 5.0.14's
/// `Collide` section `Delay`), in ticks; the mode must author one.
#[serde(default)]
collide_ticks_delta: i32,
/// Change of the leaving channel's collide tick (`UnitModeSpec::leave_collide_ticks`).
#[serde(default)]
leave_collide_ticks_delta: i32,
```

- `researched_collide_ticks(spec, leaving, timings, completed)` sits beside `researched_channel_ticks` in
  `world/abilities.rs`, and `switch_clock` reads it.
- Validation in `catalog/landing_retiming.rs` (renamed `catalog/section_retiming.rs`, since it now bounds every
  section): a non-zero delta needs the tick authored, and over every completed set the researched tick stays
  ≥ 0 and below the researched channel. The existing exact walk over completed sets is reused.
- Data (C14): `smart_servos`' `vector_interceptor` / `assault_mode` effect gains `leave_collide_ticks_delta: -27`.
  With the research, lift-off releases the ground at tick 0 of its 18. The comment's U-49 note is narrowed to the
  `Mover` and `Actor` lines.

### D-3. The zone's search and marks (B-332)

```rust
/// How a zone finds its targets (5.0.14 `LiberatorTargetMorphDelayPersistent`,
/// `LiberatorTargetMorphPersistent`, `LiberatorTargetMorphAGAttackable`). Whole ticks.
pub struct ZoneSampling {
    /// Ticks from the entering channel's start to the zone's creation (4 s → 71).
    pub delay_ticks: u16,
    /// Ticks between searches; the first search is one period after the creation
    /// (0.25 s → 4; Q0219 U-55). Positive.
    pub period_ticks: u16,
    /// Ticks a search's mark lasts (0.3125 s → 6). Positive.
    pub mark_ticks: u16,
}
```

- `ModeZoneSpec` gains `sampling: ZoneSampling` (required: the one zoned row states it) and `break_delay_ticks: u16`
  (D-4). Catalog data, not hashed.
- **State** (hashed, on the caster; `Entity::mode_zone` keeps the point, so the snapshot and the client do not
  change):

  ```rust
  /// A zoned unit's search clock and marks (plan `2026-12-14-morph-sections` D-3). Hashed.
  pub struct ZoneMarks {
      /// Ticks until the next search; counts while the zone holds.
      pub search_in: u16,
      /// Ticks until the leaving channel starts once the zone broke (D-4); `None` while it holds.
      pub break_in: Option<u16>,
      /// Units its searches marked, ascending id, each with the mark's remaining ticks (> 0).
      pub marks: Vec<(EntityId, u16)>,
  }
  ```

  `Entity::zone_marks: Option<ZoneMarks>` is set with `mode_zone` when the entering channel starts
  (`search_in = delay_ticks + period_ticks`, no marks) and cleared with it.
- **Upkeep** (`hold_mode_zones`, id order, after the effect engine; V-5). For each unit with zone marks: (1) every
  mark counts down by 1 and is dropped at 0; (2) while the zone holds, `search_in` counts down. At 0 it searches,
  marking or refreshing to `mark_ticks` every unit that passes the zone's filter with its centre within the radius
  (V-6), and resets to `period_ticks`; (3) the existing break test (D-4).
- **Targets.** `zone_admits(attacker, arch, target)` is true for an unzoned mode, as today. For a zoned unit it is
  true only when its mode has settled (no channel) and `target` holds a mark in its `zone_marks`, found by binary
  search. Acquisition, the explicit attack's continuation and the launch check all read it, as they do now.
- **Why marks on the caster.** 5.0.14 keeps the buff on the target, one per caster (Z5). Kept on the caster, the list
  is bounded by the units inside one circle. A target's death needs no clean-up: a missing id finds no entity. And
  `zone_admits` reads one entity's state.
- **Alternative rejected:** derive the marks from the targets' positions at the last two search ticks. That needs a
  position history for every unit, which is more state than the marks.

### D-4. The break delay (B-332)

- `ModeZoneSpec::break_delay_ticks: 2` (Z7).
- When the existing test in `hold_mode_zones` finds a broken zone, it no longer calls `break_mode_zone` at once. It
  sets `break_in = Some(break_delay_ticks)`. From then on the zone does not search, and `zone_reveal` returns `None`,
  because the reveal belongs to the destroyed persistent (Z8). Marks keep counting down and still admit targets
  (U-56).
- `break_in` counts down each upkeep. At 0, `break_mode_zone` runs as today: the point and the marks are cleared, and
  the leaving channel starts.
- A unit that dies, is carried or hides in the delay ends as today: it loses its zone with no channel. A Fighter Mode
  order in the delay starts the leaving channel at once and clears the zone (the existing `commit_switch` path).
- A zone broken during the entering channel (hidden or carried) also waits 2 ticks before its leaving channel, by the
  same path.

### D-5. Records (B-331, B-332)

- B-331's `WaitUntilStopped 0` sentence is replaced by "fixed by gaps D-6". The row closes once D-1 and D-2 are built.
- B-332's `Arc 0` sentence moves to the new row **B-367** (§14, §15). B-332 closes once D-3 and D-4 are built.
- B-342 is narrowed to its `SuppressMovement` clause (U-57) and its friend-nudging clause (Amendment 3), and stays
  open as a kept minor deviation.
- **B-368** records the `Facing` and `Abils` sections (kept, §14).

### D-6. What does not change, and identity

- No movement, steering, pathing or contact code changes beyond the class a body reports. No body is moved by a
  section (stop rule S-M3).
- No rule names a unit, mode, ability or upgrade. Every behaviour reads a field: `collide_ticks`,
  `leave_collide_ticks`, the two collide deltas, `ZoneSampling`, `break_delay_ticks`.
- Derived rows: the Coven twins of the six burrow rows carry `collide_ticks` through `faction_derivations.ron`.
  `derivation.rs` adds the two `UnitModeSpec` fields to its exhaustive destructuring, and `ModeZoneSpec`'s new fields
  too, though no Coven row is zoned.

### D-7. Presentation (client and player view)

- No published field is added. The zone ring (`battle_hud/zone_rings.rs`) still draws the point from the snapshot.
  Marks are hidden buffs in 5.0.14 (Z5) and are not shown. The burrowing unit's look is unchanged. No new button,
  look, clip, prompt or shader.

### D-8. Alternatives considered

| Alternative | Why not |
|---|---|
| A hashed per-unit "body switched" flag set by an upkeep step at the collide tick | The channel's countdown is already hashed. A flag would be a second copy of a derived fact that could disagree with it |
| A general list of sections on every mode (`sections: [(kind, delay, duration)]`) | Only `Collide` has a subsystem to drive that differs from `Stats` in our data (V-4). `Mover` is the landing glide, already modelled; `Facing` and `Abils` have no source for their effect (B-368). A general list would carry dead entries |
| Zone marks on the targets (as 5.0.14's buff) | Every unit would carry a list for a mechanic one row uses; on the caster the list is bounded by one circle |
| Keep B-332 as a kept minor deviation | The owner's Q0216 answer prefers the closest-to-SC2 behaviour, and the state is small |
| Model the burrow placement's friend nudging with the `Collide` work | Not sourced (5.0.14's `MoveBlockers` is a `CAbilMorphPlacement` flag for structures), and it would move bodies; Amendment 3 of the burrow plan decided against it |

---

## 5. What is published

Nothing new. The zone's point and the stance views are published as today.

## 6. Determinism and checksum

- **Hashed addition:** `Entity::zone_marks`, encoded after `mode_zone`: an option tag, then `search_in`, the
  `break_in` option, the mark count, and each `(id, remaining)` in ascending id.
- **Schema 92 provisional** (91 is `batch2-build`'s). It renumbers at WP3 if another plan lands first.
- The `Collide` sections add no state. The class is a pure function of the hashed `channeling_remaining_ticks`,
  `pending_ability` and `active_mode`, the catalog, and the owner's hashed completed upgrades.
- **One re-record.** WP3 adds `zone_marks` unencoded first and runs the trace-identity probe over WP1–WP3 at schema
  91: every golden checkpoint and pin must be identical. It then encodes the field at 92. Goldens and pins are **not**
  re-recorded there. WP5 re-records once, after any restatement. Between WP3 and WP5 the golden tests are red by
  design, so the round that builds WP3–WP6 hands back only after WP6 (§11).

---

## 7. Acceptance: principled properties (fixed before implementation)

| # | Property | Test (file `crates/sim_core/tests/morph_sections_tests.rs` unless named) |
|---|---|---|
| P-1 | A Zergling analogue burrowing beside a walking Marine analogue: the Marine's body is blocked by the Zergling's through tick 9 of the channel (after the random extra) and passes over it from tick 10. The Zergling is a ground target and is not concealed until tick 18 | `zergling_collides_at_its_section` |
| P-2 | For each of the six burrow rows, the class switches at its `collide_ticks` and the stance at its `cast_ticks`. For the Roach, Ravager, Infestor and Lurker analogues both happen at the channel's end, as before | `collide_ticks_per_row` |
| P-3 | A Viking analogue lifting off: ground units are blocked by it through tick 26, pass from tick 27, and a ground-only weapon hits it until tick 42. With V-1 holding, an air unit's body touches it from tick 27 | `viking_releases_ground_at_collide` |
| P-4 | With Smart Servos completed, the lift-off's class switches at tick 0 and the stance at 18; without it, at 27 and 42 | `smart_servos_collide` |
| P-5 | Validation refuses a collide tick at or beyond its channel, a collide tick on a mode whose class does not change, a collide delta on a mode without the tick, and a delta that takes the researched tick below 0 or to the researched channel | `catalog` unit tests in `catalog/modes.rs` and `catalog/section_retiming.rs` |
| P-6 | A burrow-down cancelled after its collide tick returns the body to the ground class on the cancel's tick | `cancelled_burrow_restores_class` |
| P-7 | `switch_clock` gives the landing glide the same window it had (the Viking's landing positions every tick are identical to the base's) | `landing_glide_unchanged` |
| P-8 | A Liberator analogue in Defender Mode with a Zergling analogue standing inside the circle: the first search falls 75 ticks after the entering channel starts and the first launch after it; a Zergling walking out is still fired on for up to 6 ticks after the last search that found it, and one walking in is first fired on after the next search (at most 4 ticks) | `zone_search_and_marks` |
| P-9 | A unit inside the circle that does not pass the filter (a structure, an air unit, a hidden unit) is never marked | `zone_filter_at_search` |
| P-10 | A Liberator pulled beyond its leash: the reveal ends on the break tick, the leaving channel starts 2 ticks later, and a target marked before the break is fired on in those 2 ticks if its mark lasts. A Fighter Mode order in the delay starts the channel at once | `zone_break_delay` |
| P-11 | The checksum encodes `zone_marks`; schema 92; the probe at WP3 shows every golden checkpoint and pin identical at 91 | `checksum_state_tests.rs`; evidence |
| P-12 | The Coven twins of the six burrow rows carry their `collide_ticks` | `faction_derivation_tests.rs` |
| P-13 | Determinism: the four builds and the movement-order rotations give identical results for the P-1, P-3, P-8 and P-10 worlds | determinism jobs |

---

## 8. Worlds that move (predicted)

WP0 counts, on every pinned world (goldens, the matrix at its seeds of record, the movement harness's development
range, the showcase scenarios): (a) a burrow-down channel of a row with a `collide_ticks`, with a body of another
class within contact reach between its collide tick and its end; (b) a lift-off of a Viking analogue; (c) a Defender
Mode channel started.

- WP1–WP2: events (a) and (b) are expected to be zero, because no scenario burrows those units or lifts a Viking (the
  Lurker analogue, which battle 21 burrows, authors nothing). So **no pinned world moves** (S-M1).
- WP3: checksums change by the schema only, unless (c) is non-zero. The matrix has no defending Liberator (liberator
  plan F-6). A showcase or scenario world with (c) moves by at most a few launches at the circle's edge. Each moved
  world is restated with a trace (Q0190 (a)) at WP5. A unit that stalls instead of engaging, or a Liberator that
  never fires on a target standing in its circle, is a bug (S-M4).

---

## 9. Stop rules (fixed in advance)

| # | Stop when | Then |
|---|---|---|
| S-M1 | Any golden checkpoint, pin or matrix battle differs after WP1–WP2 | Stop; report the first differing tick and entity with a trace. The plan predicts none |
| S-M2 | The trace-identity probe at WP3 differs at schema 91 outside worlds with event (c) | Stop; a field is read before it is hashed |
| S-M3 | D-1 needs a change in `movement/**` beyond the class `collision_class_of` returns, or moves a body | Stop; amend D-1 |
| S-M4 | After WP3 a Liberator in Defender Mode with a valid target standing in its circle does not fire within `period_ticks` plus its weapon's cycle | Stop; that is broken behaviour |
| S-M5 | V-1 finds pairs split by layer and the lifting Viking's air contacts cannot be reached without restructuring the pair search | Stop before WP1's Viking row; the orchestrator decides between recording the air half and amending |
| S-M6 | A media, prompt or showcase check requires a clip or look | Stop and escalate (charter §1.2); author no stand-in |
| S-M7 | Any production code names a unit, mode, ability or upgrade to decide a rule (C5) | Stop; read the spec |
| S-M8 | A determinism difference between the four builds or the rotations, a throughput row below 25 ticks/s, or callgrind `64x64, 400` above +2 % Ir per tick against the base | Stop; report the row |
| S-M9 | A verify item (§2.3) or a source read during the build contradicts §2.2 or a Q0219 default | Stop before the affected WP; the orchestrator amends |

---

## 10. Client consequences

None to build: the zone ring reads the point, and no published field changes. WP4 runs the client's zone and stance
tests on the new tree to confirm. The skirmish AI is not taught anything (F-M3). No asset, flipbook, shader or media
changes.

---

## 11. Work packages (commit order)

Base: `origin/main` once `batch2-build` has landed (else `batch2-build`, stated in the hand-back). Each
implementation round hands back after `git merge origin/main`, `cargo gate quick` and its targeted tests. A verifier
runs `cargo gate package` once, on the final tree (Q0061, owner 2026-12-12). Builds use
`CARGO_TARGET_DIR=/home/spacescuffle/cargo-target/<worktree>`, and any workspace `cargo test` runs under
`flock -o ~/scratch/gate.lock`.

**Rounds.** Round A (one agent, branch `morph-build`) builds WP0–WP2. They add no state, and goldens and pins must
stay identical (S-M1). Round B (one agent, the same branch) builds WP3–WP6 in order and hands back only after WP6,
because the golden tests are red between WP3 and WP5 by design (§6). Then one package gate.

### WP0: records, verify items and counters (XS; docs and scratch)
Settle V-1 to V-7 into `docs/evidence/2026-12-14-morph-sections.md` §1, with the V-4 census table. Register B-367 and
B-368 (§15). Restate B-331's and B-332's text (D-5), and point B-331, B-332 and B-342 at this plan in `DESIGN.md` §4.
Run the §8 counters on the base and record them.

### WP1: the `Collide` section (M; `sim_types`, `sim_core`, data)
D-1: the two fields, `switch_clock` (with `landing.rs` rewritten on it, P-7), `stance_class`, the branch in
`collision_class_of`, validation, and the seven data lines. P-1–P-3, P-5 (the authored half), P-6, P-7, P-12.
Narrow B-342 (D-5).

### WP2: Smart Servos' `Collide` delta (S; `sim_types`, `sim_core`, data)
D-2. P-4, P-5 (the research half). Close B-331.

### WP3: the zone's search, marks and break delay, and the schema (M; `sim_types`, `sim_core`, data, checksum)
D-3 and D-4 with `zone_marks` unencoded. Then the trace-identity probe at 91 (S-M2), then encode at **92**. P-8–P-11.
Run the §8 (c) counter and record every moved world.

### WP4: client check (XS; `client` tests only)
Run `zone_rings` and the stance tests. No production change expected; if one is needed, stop rule S-M9.

### WP5: the one re-record and the restatement (S; fixtures, evidence)
Re-record goldens and pins once. Restate each moved world with a trace (Q0190 (a)). Close B-332.

### WP6: bookkeeping (XS; docs)
`DESIGN.md` §4 rows fixed or narrowed, `## As built`, README row status and evidence link, Q0219's state.

---

## 12. File ownership

| WP | Files |
|---|---|
| WP0 | `docs/evidence/2026-12-14-morph-sections.md` (new), `DESIGN.md` §4 |
| WP1 | `crates/sim_types/src/commands.rs` (`UnitModeSpec`), `crates/sim_core/src/{movement/mod.rs,world/landing.rs,world/abilities.rs,world/stance_motion.rs,catalog/modes.rs,catalog/derivation.rs}`, a new `crates/sim_core/src/world/switch_clock.rs`, `assets/catalog/units.ron` (six burrow rows, `vector_interceptor`) |
| WP2 | `crates/sim_types/src/upgrades.rs`, `crates/sim_core/src/{upgrades.rs,world/abilities.rs,catalog/section_retiming.rs}` (renamed from `landing_retiming.rs`), `assets/catalog/upgrades.ron` |
| WP3 | `crates/sim_types/src/commands.rs` (`ModeZoneSpec`, `ZoneSampling`), `crates/sim_core/src/{entity.rs,world/mode_zone.rs,world/abilities.rs,world/upkeep.rs,catalog/modes.rs,catalog/derivation.rs,checksum.rs,checksum/encoding.rs}`, `assets/catalog/units.ron` (`sky_bastion`) |
| WP4 | `crates/client/tests/**` (run only) |
| WP5 | golden and pin fixtures, the evidence file |
| WP6 | `DESIGN.md`, `docs/plans/README.md`, this plan, `docs/questions/open/0219-morph-section-engine-details.md` |

---

## 13. Owner questions (filed)

[Q0219](../questions/open/0219-morph-section-engine-details.md), engine details **U-52 to U-57**. Blocking: no.
Each default is one rule with its own test, chosen as the closest reading of 5.0.14 (the owner's Q0216 answer):

- U-52: a morph with no `Collide` section switches collision with `Stats`, at the channel's end (the landing Viking,
  every unburrow), as Q0197 (a) reads a missing `Stats` section by the next section that is there (D-1).
- U-53: section times count from the end of the morph's random extra, which is held first (D-1; today's landing
  glide).
- U-54: a body past its `Collide` time changes only which bodies touch it; plane, targeting, weapons, sight and cloak
  wait for `Stats` (D-1).
- U-55: a persistent's first periodic effect runs one period after its creation, so the zone first searches 75 ticks
  after the cast; periods and durations round half up to whole ticks (4, 6, 71, 2) (D-3).
- U-56: during the 0.125 s break delay the weapon may still fire at targets whose marks last (the validator reads the
  mark only), and the reveal ends at the break (D-4).
- U-57: `SuppressMovement` is not modelled. The data name the flag, but not what it suppresses in a morph that
  already waits to stop. The only observable difference would be friendly pushes on a burrowing Roach, Ravager or
  Infestor, an unsieging tank, or a switching Viking or Liberator, each for a few ticks. B-342 keeps the clause.
  Option (b): a channel without the flag leaves the unit pushable by friendly bodies.

---

## 14. Out of scope and decisions recorded (Q0002)

**Rows surveyed.** Every open row of `DESIGN.md` §4 on `batch2-build` was read against this subsystem (a mode
switch's channel). Besides B-331, B-332 and B-342, the rows the batch-2 plan listed in its §14 keep the reasons given
there (Horizon, contact solver, navigation, media, unsourced research, test infrastructure, client selection). The
rows near this subsystem:

| Row(s) | Subject | Reason left out |
|---|---|---|
| B-332 (`Arc 0` clause) → **B-367** | A cast does not turn to face its target or point before it starts. 5.0.14's `CAbilEffect` carries an `Arc` (absent, an engine default, on most targeted abilities; `ArcSlop 11.25` in `core` AbilData:34–42; e.g. `LiberatorAGTarget` `Arc 0`, `SeekerMissile` 29.99, `MedivacHeal` 15) | A spellcaster mechanism that every targeted ability shares, not a morph section. It needs the engine default `Arc` (not in the data) and a turn phase in cast admission, which is its own plan. Registered and left out |
| **B-368** (new, kept) | The `Facing` section (`SiegeMode` `Duration 0.5` with a disabling effect at its start, `voidmulti` AbilData:914–920; `LiberatorMorphtoAG` 0.5) and the `Abils` section (`SiegeMode` `Delay 0.5`; `Unsiege`; Thor 2.5 = `Stats`) are not modelled. Our card and admission read the settled stance from the channel's start | No source states which facing a `Facing` section turns to, and an `Abils` delay only changes which buttons work during a non-interruptible channel that accepts no switch anyway. Kept minor deviation |
| B-342 (`SuppressMovement` clause) | Roach, Ravager and Infestor analogues "move into their burrow" | Unsourced behaviour (U-57); the census shows the flag also absent on `Unsiege` (`swarm` AbilData:352 sets 0) and on the Viking, Liberator and Observer morphs, so modelling it would change many channels on a guess |
| B-342 (friend nudging) | 5.0.14 nudges friendly bodies aside for a blocked burrow or unburrow | Unsourced engine behaviour that moves bodies; the burrow plan's Amendment 3 decided against it |
| `Mover` sections other than the landing glide | `FighterMode`'s `Mover` (altitude while taking off), `SiegeMode`'s `Mover` `Delay 0.5`, `LiberatorMorphtoAA`'s (0 in `voidmulti`) | No simulation subsystem: take-off keeps its position, and the tank and Liberator are anchored. The client draws altitude across the channel (presentation only, F-M2) |
| Structure modes (the Creep Tumor analogue's burrow, `BurrowCreepTumorDown` `Collide` 0.5556 of `Stats` 1) | A structure's body is its footprint in the navigation mesh, not a collision-class body | No class to switch |
| B-96, B-89, B-5 | Orders behind an anchoring switch, the Liberator's turret, backswing hold | Unsourced research items (unchanged) |
| B-97, B-333, B-340, B-343, B-344, B-362 | Burrow cancel, Abduct's Viking orders, gliding switches, unburrow autocast, Explode, the Drone's wait | Fixed by the gaps and batch-2 plans |

**Decisions.**
- F-M1: the `Collide` section switches only the collision class (U-54). A finer split of the 5.0.14 collision flags
  (`Land1`, `Land7`, `Flying` and the rest) is the collision-classes plan's model and is read as it stands.
- F-M2: the client's take-off altitude is not timed by the `Mover` section (presentation; no row: B-368 records the
  unmodelled sections).
- F-M3: the skirmish AI is not taught any new behaviour.
- F-M4: zone marks are not published or drawn (hidden buffs in 5.0.14).

---

## 15. Bug rows

Registered at WP0: **B-367** (casts do not face their target first; out of scope, §14) and **B-368** (`Facing` and
`Abils` sections, kept minor deviation). **B-369 and B-370 are reserved** for findings during the build (V-1, V-4).
B-331 and B-332 close at WP2 and WP5. B-342 is narrowed at WP1.

## 16. Risks

| Risk | Mitigation |
|---|---|
| The class branch in `collision_class_of` costs time in the per-tick body pass | It is taken only for channelling units (one integer test otherwise); S-M8's callgrind bar |
| `switch_clock` changes the landing glide's tick convention | P-7 pins the glide's positions to the base's |
| The zone's marks grow with a crowd in the circle | Bounded by the units within radius 5; the list keeps its capacity across searches |
| A broken zone's delay leaves a Liberator firing after its leash broke | That is 5.0.14's validator (Z6, U-56), at most 2 ticks; P-10 |
| The renamed retiming module breaks a batch-2 test path | WP2 moves its tests with it; `cargo gate quick` |

## 17. Numbers (verified on `origin/main` `d44da3cc`, `gaps-build` `01d123c3`, `batch2-build` `176c6614` and every local branch, 2026-12-14)

- Checksum schema **92** provisional (`main` at 89; `gaps-build` 90; `batch2-build` 91).
- Bugs: **B-367** and **B-368** registered at WP0; **B-369 and B-370 reserved**. B-364 is `batch2-build`'s, and B-365
  and B-366 are its reservations.
- Question: **Q0219**; engine details **U-52 to U-57** (Q0218 ends at U-51; the batch-2 Amendment 1 decided its
  proposed Q0219 without filing it).
- No new `UnitOrder` tag.
- Scratch: `~/scratch/plan-morph/` (planning), `~/scratch/morph-build/` (build records).

---

## As built (implementation agent, round A, 2026-12-14; before merge)

Branch `morph-build`, from `batch2-build` `59e44554` (batch 2's round A end, schema 90; `batch2-build` has not
landed, so §11's fallback base applies) with `plan-morph` `2105be99` and `origin/main` `b9aa96bc` merged
(`8b4b61e5`). WP0–WP2, latent: every golden checkpoint, pin, matrix battle and scenario is unchanged (S-M1 did not
fire). Evidence: [`2026-12-14-morph-sections`](../evidence/2026-12-14-morph-sections.md).

| WP | Commit | As built |
|---|---|---|
| WP0 | `2057831d` | V-1 to V-6 settled (evidence §1.2): pairs form by class in every pipeline (no S-M5); no class-keyed memory; V-4's census matches D-1 (B-369, B-370 unused). **V-5 differs in wording:** `hold_mode_zones` runs in upkeep before the same tick's weapons, so a search at tick t is read by tick t's launches, not t + 1's; recorded for round B (it fixes no period or duration of §2.2). V-7's counters (evidence §1.4): no pinned world has event (a), (b) or (c). B-367, B-368 registered; B-331, B-332 restated |
| WP1 | `93360a06` | D-1 as planned. `world/switch_clock.rs` (`switch_clock`, `SwitchClock::{destination, collided}`); `landing.rs`'s `placing` reads it (`completed + 1` before the countdown). `movement::collision_class_of` takes the `Collide` branch through `body_stance`; `stance_class` (research override, then `authored_stance_class`) serves both branches, and `StanceResearch::class_override_in` names the stance. Validation in `catalog/modes.rs` (`collide_sections`). Seven data lines. P-1–P-3, P-6, P-7 in `morph_sections_tests.rs`; P-5's authored half in `catalog/modes.rs`; the clock's unit test (V-3). **P-12 is in `coven_catalog_tests.rs`** (`each_derived_mode_keeps_its_twins_collide_ticks`), next to the twin map it reads, rather than `faction_derivation_tests.rs`, which names no shipped row. B-342 narrowed. Gate rule "morph sections" added to `crates/gate/suites.ron` |
| WP2 | `5f5b1cd6` | D-2 as planned. `researched_collide_ticks` in `world/abilities.rs`; `catalog/landing_retiming.rs` renamed `catalog/section_retiming.rs` with `validate_collide_retimings` (exact over every completed set: the tick ≥ 0, at least one tick of slack to the re-timed channel). `ModeTimingUnlock::of` keeps `UpgradeCatalog::from_definitions` under 100 lines. `smart_servos` gains `leave_collide_ticks_delta: -27`; its U-49 comment narrowed. P-4 and P-5's research half in `morph_sections_tests.rs`. B-331 fixed |

**Not run in this round:** the determinism jobs (P-13 is round B's, with the zone worlds), callgrind and the
throughput comparison (S-M8; the base bench ran only under the counter patch). The class branch costs one integer
test for a unit with no channel.

## As built (implementation agent, round B, 2026-12-14; before merge)

Branch `morph-build`: round A with `batch2-build` `8850f48a` (batch 2 final, schema 91) merged (`813e8357`;
`origin/main` `8da6ac85` contained). Batch 2's goldens and pins won the merge unchanged (round A added none).
WP3–WP6 as planned; no stop rule fired. Evidence: [`2026-12-14-morph-sections`](../evidence/2026-12-14-morph-sections.md)
§3.

| WP | Commit | As built |
|---|---|---|
| WP3 | `91ed8107`, `12b1f075` | D-3 and D-4 as planned. `ZoneSampling` and `ModeZoneSpec::{sampling, break_delay_ticks}` in `sim_types`; the Liberator analogue's row states 71, 4, 6 and 2. `world::mode_zone::ZoneMarks` (`search_in`, `break_in`, `marks`) is `Entity::zone_marks`, set and cleared with `mode_zone` (`commit_switch`, `break_mode_zone`, the type change). `hold_mode_zones` visits zoned units in id order without allocating: marks age, the break test runs, then a holding zone counts down and searches (the effect engine's reach and filter, one linear scan per search). `zone_admits` reads the mark; `zone_reveal` ends at the break. **V-5 note applied** (evidence §3.1): a search at tick t admits from tick t's launches, so a mark admits for exactly `mark_ticks` ticks. A dead or hidden unit loses its zone at once (evidence §3.1 reads D-4's two sentences together). Validation: a zero `period_ticks` or `mark_ticks` is refused (P-5's zone half, `catalog/modes.rs`). The Liberator plan's P-13 and P-16 (`defender_zone_tests.rs`) are restated for marks and the delay. P-8–P-10 in `morph_sections_tests.rs` (P-9's hidden unit is carried in the Bunker analogue); P-11 is `an_entity_hashes_its_zone_marks` in `checksum/encoding.rs`, beside the other per-field digest tests, rather than `checksum_state_tests.rs`. The probe at 91 (`91ed8107`) found every golden checkpoint and pin identical (S-M2 did not fire); `12b1f075` encodes the field at **92** |
| WP4 | — | The client's zone-ring, stance, battle-mode and stance GPU tests pass on the new tree; no production change (evidence §3.4) |
| WP5 | `0062e38d` | The one re-record at schema 92: three goldens and 16 pins, each moved by the schema alone (no world has event (c), and the probe was identical). No world restated. B-332 fixed |
| WP6 | the bookkeeping commit after `0062e38d` | `DESIGN.md` B-332 fixed; README row; this section; Q0219's state line (every default built) |

**Measured (evidence §3.4):** goldens in debug, release and `wasm32-wasip1`; callgrind `64x64, 400` +0.98 % per tick
against `8850f48a` (bar +2 %); throughput floor met (slowest 43 ticks/s). The four-build determinism jobs are CI's.
