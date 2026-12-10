# Blueprint: Graviton Beam, Neural Parasite and Microbial Shroud (B-70; B-69's remainder)

This plan settles the spells that the bug register still lists as missing after plan
[`2026-11-05-sc2-deviation-fixes`](2026-11-05-sc2-deviation-fixes.md) Amendment 31 (A31.10 leaves them to "its own
plan"):

- **B-70:** the Phoenix analogue (`flying_saucer`) has no Graviton Beam.
- **B-69 (part):** the Infestor analogue (`mycelium_shaman`) has neither Neural Parasite nor Microbial Shroud. Every
  other B-69 item (permanent cloak, the Ghost's and the other casters' spells) stays in B-69.

Two of the three need a mechanism the simulation lacks: **a spell channel held by the caster** (Graviton Beam and
Neural Parasite), **a status that lifts a unit into the air plane** (Graviton Beam), and **a status that hands a unit
to another player** (Neural Parasite). The third, Microbial Shroud, is a persistent area like Blinding Cloud and needs
only **a status that scales the damage of air attackers**.

A full plan is required (charter §6): a new mechanic (channels), new hashed state, a checksum schema, a new player
order and work that spans `sim_types`, `sim_core` and `client`.

**Status of this document:** a stage 1 blueprint under charter §6, written on 2026-12-08 against `main` at
`63c02a2a` (checksum schema 80, `UnitOrder` tags to 29). Code is read from that tree.
- Line numbers drift, so search for the quoted symbol.
- Claims not confirmed while planning are marked **verify** and listed in §2.3; WP0 settles each before code.
- Later decisions are appended as `## Amendment N (orchestrator, YYYY-MM-DD): <decision>`, numbered from 1.
- An `## As built` section follows the merge.

**Questions and standing rules.**

| Question or rule | State | Where in this plan |
|---|---|---|
| Charter §8: mechanics follow StarCraft II 5.0.14; an unnamed difference is a bug | Standing rule | §2; every D; the bug rows proposed in §16 |
| Charter §3.3, C5: no hardcoded identities; mechanics are capabilities read from data | Standing rule | Every D reads `AbilitySpec`, `StatusSpec`, `ArchetypeCapabilities` or an effect tree, never a unit (D-12) |
| Charter §1.2 and Q0182 (placeholder media only as an interim step while real media is planned) | Standing rule | §10 |
| Q0174 (b): no Swarm video spending; Swarm media waits for the owner's pipeline | Standing rule | §10: the Infestor analogue gets no paid clip |
| Q0190 (a): a genuine 5.0.14 fix may restate matrix battles, each with a trace | Standing rule | §8: no battle is predicted to move; if one does, the restatement procedure there applies |
| Q0002: scoping is the agent's call if written down | Standing rule | §14 |
| Q0061: implementation agents hand back after `cargo gate quick`; a verifier runs `cargo gate package` | Standing rule | §11 |
| Q0162: no fitting to the test set | Followed: every value is 5.0.14 data; no constant is tuned; no held-out set is used | §7, §8 |
| Owner movement rules (allies nudge attackers only within their weapon band; Hold Position never moves; enemies never push) | Standing rule | D-4: Horizon is unchanged; a lifted unit is a ghost body, a controlled unit pushes and is pushed by its current owner's rules |
| Q0052 (sanctioned deviations) | Read; nothing there touches these spells | — |
| Open questions in `docs/questions/open/` (0144, 0173, 0175, 0187, 0194, 0195, 0196) | Read 2026-12-08; none touches channels, ownership or these units' spells | — |
| Plan `2026-12-08-liberator-defender-viking-landing` (planned, not built: schema 81 and `UnitOrder` tag 30 provisional, `Entity::locomotion` D-7) | Read; this plan takes **the next free schema and order tag at its merge** (81 and 30 provisional, shared with the other builds in flight), and composes with D-7 whichever lands first (D-5) | §6, D-5, WP1 |
| Plan `2026-11-05-sc2-deviation-fixes` Amendment 31 (branch `b68-build`, in flight) | Read; this plan uses its `StatusSpec::suppress_attack` (D-31-4) and `UnlockAbility` rows; R7 deletes the Microbial Shroud research row, so the ability here is ungated | D-6, D-9, WP2 |
| Plan `2026-12-08-zerg-burrow` (being planned) | Neural Parasite's interaction with burrow is deferred to it | §14 |
| Plan `2026-11-28-unified-crowd-horizon` | Read; **not amended**: no Horizon code changes (D-4). If stop rule S-3 fires, the amendment is its next, Amendment 31 (§35), WP83, S-H100, evidence §10.46 | D-4, §9 |

---

## 1. Summary

| | Today | After this plan |
|---|---|---|
| Phoenix analogue | No ability | **Graviton Beam**: 50 energy, range 4; a channel of up to 10 Normal s (179 ticks) that lifts one ground, non-massive, non-structure unit of any owner but itself into the air plane, stuns it, removes it from collision and makes it a target for anti-air weapons only; the caster cannot fire and regains no energy while it channels |
| Infestor analogue | Fungal Growth | Fungal Growth; **Neural Parasite** (researched): 100 energy, range 8, a tentacle missile then a channel of up to 15 Normal s (268 ticks) during which the target enemy unit (ground or air) belongs to the caster's player; it breaks beyond 13; **Microbial Shroud**: 75 energy, range 9, a cloud of radius 3.5 for 15 Normal s that halves the weapon damage ground units under it take from air attackers |
| Spell channel | None (only the mode channel of Siege Mode and the Lurker's burrow) | `AbilitySpec::channel: Option<ChannelSpec>`; a hashed `Entity::channel`; the channel ends on its own effect's end, a new order, the new `UnitOrder::CancelChannel`, caster or target death, the target leaving reach or being hidden, and (when the spec says so) the target leaving sight |
| A unit's combat plane | `UnitArchetype::mover_type` (and a stance's, once the landing plan lands) | A status may set the plane (`StatusSpec::plane`); every targeting, hit, splash, search and sight reader reads `Entity::combat_plane`; movement, collision and pathing keep the body's own layer |
| A unit's owner | Fixed from spawn | A status may transfer control (`StatusSpec::transfers_control`); `Entity::controlled_from` (hashed) keeps the original owner; supply stays with the original owner; hangar members follow their carrier |
| Damage from air | Not distinguished | `StatusSpec::air_weapon_damage_factor`; projectiles carry the attacker's plane at launch |
| Horizon movement | — | **Unchanged** (D-4) |
| Checksum | Schema 80 | The next free at merge (81 provisional): `Entity::channel`, `Entity::controlled_from`, `ActiveProjectile::attacker_plane` |

---

## 2. What StarCraft II does

### 2.1 Sources

Tags: **[DATA]** SC2GameData `5444e12f13` (5.0.14), read as data from `~/scratch/combat_wp3_data/<layer>/<Kind>Data.xml`;
`layer Kind:N` is line N of that file. The layers apply in order `core`, `liberty`, `libertymulti`, `swarm`,
`swarmmulti`, `void`, `voidmulti`, `balancemulti`; a later layer's field replaces an earlier one, an indexed field
replaces only its index and an unindexed array entry appends (spellcaster plan A10.1). **[WIKI]** the local mirror
`~/scratch/sc2-wiki/` (secondary; its text is never copied into shipped files). **[INF]** this plan's reading.
Time: 1 Normal second = 25 / 1.4 = **17.857143 ticks**; a speed of v per Normal second is v × 1.4 / 25 per tick.

**Graviton Beam (`GravitonBeam`, the Phoenix).**

| # | Fact | Source | Tag |
|---|---|---|---|
| G1 | Ability `CAbilEffectTarget GravitonBeam`: energy 50; range 4; `TargetFilters` "Ground,Visible; Self, Neutral, Massive, Structure, Destructible, Invulnerable" (allies allowed, the caster excluded); `AllowMovement`, `NoDeceleration`, `ReExecutable`; `CancelableArray Channel`; `UninterruptibleArray Channel`; `RangeSlop 4`; no cooldown. No later layer overrides it | `liberty` AbilData:743–763 | [DATA] |
| G2 | The ability runs the effect of its own name (no `Effect` field; the `CAbilEffect` default) [INF]: `CEffectCreatePersistent GravitonBeam` at the target unit, `Channeled`, `InitialEffect GravitonBeamInitialSet`, `PeriodCount 80`, `PeriodicPeriodArray 0.125`, `PeriodicEffectArray GravitonBeamPeriodicSet`, `PeriodicValidator GravitonBeamValidators`, creation validators `NotFrenzied`, `NoGravitonBeamInProgress` | `liberty` EffectData:1295–1307 | [DATA]; the default link [INF] |
| G3 | 80 × 0.125 = **10 Normal s = 178.571429 ticks**; period **2.232143 ticks** | G2 | arithmetic |
| G4 | `GravitonBeamInitialSet`: `DisableCasterEnergyRegenApplyBehavior`, `DisableCasterWeaponsApplyBehavior`, `InstantUnburrow`, `GravitonBeamHeightBehavior`, `GravitonBeamHaltTerranBuild`, `AttackCancel` | `liberty` EffectData:1259–1268 | [DATA] |
| G5 | `DisableEnergyRegen` (on the caster): energy regeneration −0.5625 per Normal s (= **−0.0315 per tick**, exactly the analogue's +0.0315), `Channeling`. `DisablePhoenixWeapons` (on the caster): `WeaponDisableArray IonCannons` (its only weapon), `Channeling` | `liberty` BehaviorData:468–481; EffectData:1286–1293 | [DATA] |
| G6 | `GravitonBeamHeight` (on the target): `Channeling`; `Height 3.75`, `HeightTime Start 1` (1 Normal s), `Stop 0.25`; **`PlaneDelta Ground −1, Air +1`**: the unit leaves the ground plane for the air plane while the channel lasts | `liberty` BehaviorData:526–535 | [DATA] |
| G7 | `GravitonBeamPeriodicSet` = `GravitonBeamDummy` (a 0-damage effect with `ResponseFlags Acquire, Flee`, `Visibility Visible`) + `GravitonBeamBehavior`, which applies buff `GravitonBeam`: `Duration 0.5` (**8.928571 ticks**), `DisableAbils`, `SuppressMoving`, `SuppressTurning`, `Stun`, `SuppressAttack`, `SuppressCloak`, `SuppressCollision`, `SuppressDetection`, `SuppressPassenger`, `SuppressRadar`, `Uncommandable`; disables the unit's creep, power, resource and spawn behaviours | `liberty` EffectData:1269–1277, :797–805; BehaviorData:491–525 | [DATA] |
| G8 | `AttackCancel` issues `stop` to the target (an `IssueOrder` with no `WhichUnit`: the target) [INF for the default]; `InstantUnburrow` makes a burrowed target leave burrow at once (`void` :2527–2529 for the Lurker: `LurkerMPUnburrow`) | `liberty` EffectData:2954–2957, :384–388; `void` EffectData:2527–2533 | [DATA]; default [INF] |
| G9 | Periodic validator `GravitonBeamValidators` after `libertymulti`: `NotDead`, `CasterNotDead`, `NotFrenzied`, `NotVortexd`, `NotFrenzied`, **`TargetIsVisible`**; no energy test (the `liberty` `CasterHasEnergyAndNotDead` at index 0 is replaced) | `liberty` ValidatorData:724–729; `libertymulti` ValidatorData:8–14 | [DATA]; the merge [INF] per §2.1's layer rule |
| G10 | `NoGravitonBeamInProgress`: the target has no `GravitonBeam` buff (`Compare LE`, value 0); `NotFrenzied` is the Ultralisk's `Frenzy`, which is massive anyway | `liberty` ValidatorData:1562–1565, :2902–2905; `libertymulti` ValidatorData:21–23 | [DATA] |
| G11 | The Immortal's barrier is disabled while its unit has `GravitonBeam` (`BarrierDamageResponse` `DisableValidatorArray NotGravitonBeamd`) | `voidmulti` BehaviorData:580; `balancemulti` BehaviorData:520 | [DATA] |
| G12 | Lifted units "can be hit by anti-air weapons, including other phoenixes"; massive units (Ultralisk, Colossus, Archon, Thor) cannot be lifted | `starcraft-fandom` Phoenix:185; Ground:111 | [WIKI] |

**Neural Parasite (`NeuralParasite`, the Infestor).**

| # | Fact | Source | Tag |
|---|---|---|---|
| N1 | Ability: energy **100** (`libertymulti` replaces 50); range **8** (`voidmulti` replaces 7); `TargetFilters` after `libertymulti` "Visible; Self, Player, Ally, Neutral, Structure, Heroic, Stasis, Invulnerable": **enemy units, ground or air**; `Effect NeuralParasiteLaunchMissile`; `RangeSlop 5`; `UninterruptibleArray Cast, Channel, Finish`; `CancelableArray Channel`; requirement `UseNeuralParasite`; no `AllowMovement`, no `NoDeceleration` | `liberty` AbilData:946–963; `libertymulti` :182–188; `swarm` :1098–1104; `voidmulti` :789–797; `balancemulti` :649–656 | [DATA] |
| N2 | Research `NeuralParasite` at the Infestation Pit, 110 Normal s (already `neural_parasite`, `upgrade_id` 82, in `upgrades.ron`, with no effect) | `swarm` AbilData:1071–1078; A31 R8 | [DATA] |
| N3 | `NeuralParasiteLaunchMissile`: ammo `NeuralParasiteWeapon`, mover `InfestorNeuralParasite`; `Channeled`; `PointFallback 0` (the missile is lost with its target); validators `NotWarpingIn`, `NotFrenzied`, `HasNoCargo`, `NotPointDefenseDrone`, `NotHeroic` (`voidmulti`); impact `NeuralParasitePersistentSet` | `liberty` EffectData:1002–1017; `voidmulti` EffectData:316–319; `balancemulti` :242–245 | [DATA] |
| N4 | Mover `InfestorNeuralParasite`: guidance, acceleration 20, `MaxSpeed` 12 (= **0.672 per tick**) until `Outro 4,5` from the target, then acceleration 20 to `MaxSpeed` 40 | `liberty` MoverData:111–125 | [DATA] |
| N5 | `NeuralParasitePersistent` (at the caster), `Channeled`, `InitialEffect NeuralParasite` (applies buff `NeuralParasite` to the missile's target), period 0.5 (**8.928571 ticks**), `PeriodCount 30` (`libertymulti`, `swarmmulti`, `void`): **15 Normal s = 267.857143 ticks**; periodic validator `NotDead`, `NotHidden`, `NotFrenzied`, `CasterNotDead`, `TargetIsNeuralParasited` | `liberty` EffectData:975–984, :1018–1023; `libertymulti` EffectData:157–161; ValidatorData:15–20; `liberty` ValidatorData:219–224 | [DATA]; the period count as the duration [INF] (S-7 below) |
| N6 | Buff `NeuralParasite`: **`Player Caster`** (the unit belongs to the caster's player), `Channeled`, `Duration 15`; `SuppressPassenger`; disables `CAbilSpecialize`, `CAbilTransport`, `ArchonWarp`; removed if the target becomes hidden, frenzied or vortexed (or stasis-trapped, `void`); `InitialEffect ApplyNeuralAcquireToAllChildren` (`voidmulti`, `balancemulti`): its magazine children (a Carrier's Interceptors) change player too | `liberty` BehaviorData:557–576; `libertymulti` :94–98; `void` :156–159; `voidmulti` BehaviorData:153–170, EffectData:21–25 | [DATA] |
| N7 | `NeuralParasiteDrone` keeps a controlled Drone controlled while it morphs (a controlled worker may build) | `liberty` BehaviorData:1442–1457; `starcraft-fandom` Infestor:129 | [DATA]; [WIKI] |

**Microbial Shroud (`AmorphousArmorcloud`, the Infestor).**

| # | Fact | Source | Tag |
|---|---|---|---|
| M1 | Ability: energy 75, range 9, `AllowMovement`, `NoDeceleration`, no requirement (commented out), `Effect AmorphousArmorcloudCP` | `voidmulti` AbilData:833–846; `balancemulti` :690–703 | [DATA] |
| M2 | `AmorphousArmorcloudCP` at the target point: initial and periodic `AmorphousArmorcloudSearch`, period 0.5 (**8.928571 ticks**), `PeriodCount 30` (**15 Normal s**) | `voidmulti` EffectData:1573–1579 | [DATA] |
| M3 | Search radius **3.5**; filters "Ground; Neutral, Air, Structure, Missile, Dead": **ground units of every player but neutral**, no structures | `voidmulti` EffectData:1580–1585 | [DATA] |
| M4 | Buff `AmorphousArmorcloud`: `Duration` **0.625** (`balancemulti`, over `voidmulti`'s 5) = **11.160714 ticks**; `DamageResponse ModifyFraction 0.5`, `Kind Spell` off (weapon damage only), validator `TargetIsNotGround` (filters "-;Ground"), chance 1 | `voidmulti` BehaviorData:190–200; `balancemulti` :136–146; ValidatorData:700–702 | [DATA] |
| M5 | "reducing the damage they take from air units by 50%"; radius 3 → 3.5 and energy 100 → 75 in patch 4.11.3; research dropped in 4.12 | `starcraft-fandom` Infestor/Development:86–88 | [WIKI] |

**Channels in general.**

| # | Fact | Source | Tag |
|---|---|---|---|
| C1 | `Cancelable Channel` "allows the phase where a persistent effect is being channelled to be cancelled" (the Cancel button) | `sc2mapster` Data/Abilities/Effect - Target:116–125 | [WIKI] |
| C2 | `Uninterruptible` names "stages at which the ability is unable to be stopped by external influences eg. abilities which stun/disable abilities" | `sc2mapster` Data/Abilities/Effect - Target:192–193 | [WIKI] |
| C3 | The `Daze` state "stuns the unit without disrupting channelled effects": a stun otherwise disrupts them | `sc2mapster` Data/Behaviors/Buff:343 | [WIKI] |
| C4 | `RangeSlop` (default 1, `core` AbilData:41) is the reach the target may leave beyond `Range` before the channel ends; `RangeUseCasterRadius` (default on, `core` :48) measures from the caster's edge | `core` AbilData:41, :48 | [DATA] for the fields; the break reading [INF] |
| C5 | A buff with `Channeling` / `Channeled` lasts only while the channel that applied it lasts | G5, G6, N6 | [INF] |
| C6 | `Re-executable` "allows the ability to be automatically cast again on the same target as soon as possible unless ordered otherwise. Used by healers" | `sc2mapster` Data/Abilities/Effect - Target:305 | [WIKI] |

### 2.2 The rules that follow

1. **A channel belongs to the caster.** It starts when the cast commits and ends when the effect it holds ends, or
   earlier: (a) the caster dies; (b) the target dies or becomes hidden (loaded); (c) the target's edge distance from
   the caster's edge exceeds `cast_range + range_slop` (Graviton Beam 8, Neural Parasite 13); (d) for Graviton Beam,
   the target is no longer visible to the caster's player (G9); (e) the caster's player gives it a non-queued order
   (C2: uninterruptibility guards against external influences, not the owner's orders; **verify** V-1); (f) the Cancel
   command (C1). A stun does **not** end an uninterruptible channel (C2, C3), but an effect that issues `stop` to the
   caster does (G8's `AttackCancel` is an order).
2. **What the channel holds ends with it** (C5): the channelled persistent, a channelled missile still in flight, and
   every channelled status the caster's channel applied (the lift, the control, the caster's own weapon and regen
   statuses). Non-channelled statuses run out on their own: the `GravitonBeam` disable lingers up to 8.93 ticks.
3. **Graviton Beam** lifts at once (G4, G6) and disables from its first period, 2.23 ticks later (G7); the lifted unit
   is in the air plane: anti-air weapons and air-plane searches reach it, ground weapons and ground-only searches
   do not (G12). It is stunned, uncommandable, revealed, not a detector, cannot board, does not collide, and its
   barrier does not absorb (G11). The caster stays where it is, cannot fire and regains no energy (G5).
4. **Neural Parasite** flies a tentacle missile; on impact the target belongs to the caster's player for up to 268
   ticks. It cannot board or carry, and its magazine members follow it (N6). The Infestor analogue stands while it
   channels (no `AllowMovement`, N1).
5. **Microbial Shroud** is a 15 s cloud whose searches give every ground non-structure unit of a player under it a
   status that halves weapon damage from air attackers; spell damage is not reduced (M4).

### 2.3 Verify items (settled by WP0 before any code)

| # | Item | Default this plan builds |
|---|---|---|
| V-1 | A non-queued order from the owner ends an uninterruptible channel; a queued order waits for it | As stated (rule 1e); the Cancel command is the order-free way out |
| V-2 | A stun on the caster does not end the channel (C2, C3); `stop` issued by an effect does | As stated |
| V-3 | Microbial Shroud's fraction applies to the strike's amount **before armour** (a damage response sees one amount before it is split across shields and life) and its validator tests the **attacker's** plane | As stated; a test pins the order by a case where the two orders differ |
| V-4 | A controlled unit's supply stays with its original owner | As stated (D-7) |
| V-5 | A controlled unit's upgrades are its current player's (5.0.14 upgrades are per player) | As stated (D-7) |
| V-6 | A lifted unit's sight follows the air rule (it sees up cliffs) | As stated: sight reads the combat plane (D-5) |
| V-7 | The break distance is edge to edge, as the cast range | As stated |
| V-8 | `ReExecutable` on Graviton Beam re-casts on the same target after the channel ends (C6) | **Not modelled**; proposed bug B-324 (minor) |
| V-9 | `NeuralParasitePersistent`'s 30 periods are the control's duration (the buff's own 15 s agrees) | As stated |
| V-10 | A controlled unit cannot be parasitised again (5.0.14 lists no `NotNeuralParasited` validator on the launch; a second buff's `Player Caster` would hand it back) | Refused (allows less; recorded as a minor detail if the reading holds) |

WP0 reads, for each item, the sc2mapster and starcraft-fandom mirror pages and any other written source it can find,
records the finding with its source in the evidence, and, where the finding differs from the default, stops for an
amendment (S-7). It does not run the game.

---

## 3. Diagnosis (on `main` `63c02a2a`, read from the code)

- **No spell channel.** The only channel is the mode channel: `Entity::channeling_remaining_ticks` and
  `pending_ability` (`entity.rs`), started by `begin_mode_channel`, counted down in `upkeep_entity`
  (`world/upkeep.rs`). Nothing persists on a caster once `commit_cast` runs (`world/abilities.rs`); nothing breaks a
  channel on range, death or an order.
- **A unit's plane is fixed.** Every combat reader takes `arch.mover_type`: `weapon_against` (`catalog.rs`) at its six
  call sites in `target_acquisition.rs`, `can_attack` (`entity.rs`), the hit and splash planes in
  `combat_resolution.rs`, `shares_combat_plane` (`combat.rs`), `is_air` in `effects/filter.rs` (which already reads a
  mode's `mover_type_override`), and sight in `world/vision.rs`. `UnitModeSpec::mover_type_override` is refused by
  validation as having no simulation effect.
- **A unit's owner is fixed.** No production code writes `Entity::owner` after spawn. The supply ledger
  (`production/mod.rs`, `captured_supply_used`), transport (`transport/mod.rs`, `transport/lifecycle.rs`) and hangar
  (`hangar/phase.rs`) assume it; vision, acquisition, collision friendliness and command admission re-read it every
  tick.
- **No damage factor.** `apply_weapon_hit` → `strike_through_barrier` → `mitigate_weapon_strike` → `apply_damage`
  (`combat_resolution.rs`, `combat.rs`) has no status-based factor. `HitSource` knows the attacker's id and
  `EffectSource`, but a projectile does not carry its attacker's plane.
- **Statuses** (`StatusSpec`, `sim_types/src/effects.rs`) already have `stun`, `reveal`, `suppress_detection`,
  `suppress_collision`, `suppress_boarding`; A31 adds `suppress_attack`. `passes_through_units` (`entity.rs`) makes
  a unit with `suppress_collision` a **ghost body**: "no collision pair and no obstacle anyone steers or is pushed
  around, in either contact pipeline". Horizon's pair gathering skips ghosts (`horizon_pass.rs`,
  `horizon_primitives.rs`, `horizon_band.rs`), as does the legacy pipeline (`collision.rs`). Abduct's `abducted`
  status already uses stun plus `suppress_collision`, so a stunned ghost standing on the ground is a shipped state.
- **Ability slots:** `Entity::ability_cooldowns` has four slots; the Infestor analogue will use three.
- **Catalog:** `flying_saucer` has no `abilities`; `mycelium_shaman` has Fungal Growth only; the research
  `neural_parasite` exists with no effect; `microbial_shroud` research still exists on `main` (A31 R7 deletes it).

---

## 4. Design decisions

### D-0. One channel mechanism, read from data

A channel is a property of an ability, not of a unit or a spell:

```rust
/// A channelled ability (5.0.14 `CAbilEffect` with a `Channeled` effect; plan
/// `2026-12-08-control-spells` D-0). Catalog data, not hashed.
pub struct ChannelSpec {
    /// `RangeSlop`: how far, in world units beyond `cast_range` (edge to edge), the target may go
    /// before the channel ends.
    pub range_slop: SimScalar,
    /// `CancelableArray Channel`: the Cancel command ends it.
    pub cancelable: bool,
    /// `UninterruptibleArray Channel`: a stun on the caster does not end it.
    pub uninterruptible: bool,
    /// The channel also ends when the target is not visible to the caster's player
    /// (a `TargetIsVisible` periodic validator).
    pub requires_target_visible: bool,
}
```

`AbilitySpec::channel: Option<ChannelSpec>` (default `None`). Validation: only on a `TargetEntity` ability whose
effect is `AbilityEffectSpec::Effect`, and its effect tree must contain exactly one channelled `Persistent` (D-2).

The caster's state, hashed:

```rust
/// A spell channel in progress (plan `2026-12-08-control-spells` D-0).
pub struct SpellChannel {
    /// The ability slot that started it.
    pub ability_index: u8,
    /// The unit it holds.
    pub target: EntityId,
    /// The tick the cast committed.
    pub started: Tick,
}
```

`Entity::channel: Option<SpellChannel>`. It is set in `commit_cast` when the ability has a `channel`, before the
effect tree runs, so every node the tree creates sees it.

### D-1. When a channel ends

`world/channels.rs` (new) runs `end_broken_channels` once per tick in phase order **after** effects step and
**before** movement and acquisition, over entities in id order. A channel ends, with a typed `ChannelEnd` reason
published for tests and the feed, when (rule 1):

| Reason | Test |
|---|---|
| `Finished` | its channelled persistent has made its last pulse (`step_persistents` reports it); while a channelled missile is still in flight there is no persistent yet, and its impact creates it |
| `CasterDied` | the caster is dead or gone |
| `TargetLost` | the target is dead, gone or hidden (`Entity::is_hidden`) |
| `OutOfReach` | the target's edge distance from the caster's edge exceeds `cast_range + range_slop` |
| `OutOfSight` | `requires_target_visible` and the target is not visible to the caster's player (the vision query the cast admission uses) |
| `Stunned` | the caster is stunned and the spec is not `uninterruptible` (no shipped ability) |
| `Ordered` | the caster's owner gave a non-queued order (D-3) |
| `Cancelled` | `UnitOrder::CancelChannel` (D-3) |
| `Stopped` | an effect issued `stop` to the caster (`CancelOrders { stop_channel: true }`, D-2) |

**Teardown** (rule 2), in this order, all in the tick the channel ends: remove the persistents created under this
caster whose def is `channelled`; remove the missiles in flight launched under it whose def is `channelled`; remove,
from every unit, the statuses applied by this caster whose spec is `channelled` (removal runs the status's normal
removal path, so a control transfer is undone by D-7); clear `Entity::channel`; the caster's queued orders then run.
"Applied by this caster" is `EffectContext::caster`, which every persistent, missile and status already stores; no new
field links them. Teardown searches the effect world linearly, as `Search` does; a channel ends at most once per caster
per tick, so this is not a per-tick cost.

A channelling caster is held: `Entity::is_action_locked` gains `|| self.channel.is_some()`, so it does not move,
acquire, fire or cast, and its non-queued orders wait as they do under a stun (the order itself ends the channel the
same tick, D-3). It stays a normal body for collision (pushable by the existing rules; Hold Position semantics are
untouched).

### D-2. Effect-tree extensions

All in `sim_types/src/effects.rs` and the flattened `catalog/spells.rs`; every new field has a default, so the shipped
trees are unchanged:

- `PersistentDef::channelled: bool` and `LaunchMissileDef::channelled: bool` (5.0.14 `Flags Channeled`): validation
  allows them only in the tree of an ability with a `channel`, at most one channelled persistent per tree.
- `StatusRefDef::unit: EffectUnit` (`Target` default, `Caster`): 5.0.14 `WhichUnit Caster` on `CEffectApplyBehavior`
  (G5).
- `CancelOrdersDef::stop_channel: bool` (default false): the target's own spell channel ends (`Stopped`), as 5.0.14's
  `IssueOrder stop` (G8) does; today's `CancelOrders` (Abduct) keeps it, as `CEffectCancelOrder` does (C2).
- `TargetFilter::without_cargo: bool` (5.0.14 `HasNoCargo`, N3) and `TargetFilter::not_warping: bool`
  (`NotWarpingIn`, N3), each read in `effects/filter.rs`.
- `TargetFilter::without_status: Option<String>` becomes `without_statuses: Vec<String>` (the shipped uses, such as
  Abduct's `abduct_mark`, migrate; no behaviour changes), and it also sees an archetype's **innate statuses** (D-9).
  Neural Parasite needs two (`frenzy`, `neural_parasite`).

`EffectAnchor` gains no variant: Neural Parasite's persistent sits at the caster in 5.0.14 (N5) only to be found by
its destroy effect; here the channel ends it, so it is anchored to the target unit like Graviton Beam's, and its
location carries no search (recorded, not a behaviour difference).

### D-3. The Cancel command and orders during a channel

- **`UnitOrder::CancelChannel`**, an instant order like `SetAutocast`: it never enters the queue; it ends the channel
  of each selected unit whose ability is `cancelable` (`Cancelled`) and does nothing to a unit that is not channelling.
  Admission is the owner's as for every order. Tag: the next free at merge, **30 provisional** (the landing plan's
  `SwitchMode` also claims 30; whichever merges second takes the next).
- **A non-queued order** to a channelling caster replaces its queue as today and ends its channel (`Ordered`) in the
  same tick; the new front order runs from the next tick (V-1). **A queued order** (Shift) is appended and runs when
  the channel ends. A re-cast of the same ability on another target is an ordinary non-queued order: it ends the
  channel and casts anew. 5.0.14's `ReExecutable` re-cast is not modelled (V-8, B-324).

### D-4. A lifted unit and the Horizon pipeline (Horizon unchanged)

The lifted unit carries two statuses: `graviton_lift` (channelled; the plane, D-5) and `graviton_beam` (refreshed each
period; stun, uncommandable, no collision and the rest, D-6). For the movement phase this is **exactly the state an
abducted unit is in after landing**: `stun` makes `locomotion` stand it still with its orders waiting, and
`suppress_collision` makes it a ghost body that Horizon, the legacy pipeline and the steering perception all skip.
Its body keeps its ground layer, class and radius; `MotionPolicy` is not consulted for its plane, because it does not
move. Nothing in `movement/` reads `Entity::combat_plane`.

Consequences, each a property in §7:

- Walkers pass under a lifted unit with no deflection and no contact; a lifted unit is not pushed.
- When the lift ends, the unit is on the ground at its position, still a stunned ghost for up to 9 ticks
  (`graviton_beam`'s linger); when that ends it is an ordinary body and any overlap is resolved by the existing
  contact solver from the next tick, as after an Abduct landing.
- The 0.125 s gap at the start (lifted at the cast, disabled from the first period) leaves the unit in the air plane
  but not yet stunned for 2 ticks. `AttackCancel` has cleared its orders, so it stands; an order its owner sends in
  that window is admitted and may move it for those ticks, as 5.0.14's data allows ([INF]; the body is still a
  ground body with collision until the first pulse).

**Horizon stays unchanged.** If the WP2 census finds any movement, steering or Horizon code that reads a ghost's
neighbours or plane differently from an abducted ghost, it stops (S-3); the fix would then be an amendment to the
Horizon plan (§35, WP83, S-H100), not code here.

A **controlled** unit (Neural Parasite) is an ordinary body whose owner changed. Horizon reads `party.owner` each
tick, so the owner rules apply from the first tick of control: it pushes and is pushed as its new owner's unit, and
"enemies never push" holds against its old owner's units. Its order queue is cleared at the transfer (D-7), which
resets its per-order movement memory as a player's Stop does.

### D-5. The combat plane

```rust
impl Entity {
    /// The plane targeting, hits, splash, searches and sight see this unit in: a status's plane
    /// (5.0.14 `PlaneDelta`, e.g. Graviton Beam's lift) over the stance's or archetype's own
    /// (plan `2026-12-08-control-spells` D-5).
    pub fn combat_plane(&self, arch: &UnitArchetype) -> TargetPlane;
}
```

- `StatusSpec::plane: Option<TargetPlane>` (default `None`), folded into `StatusModifiers::plane` (the last
  applied by status order; validation allows at most one status with a `plane` per effect tree, and no shipped tree
  stacks two).
- **Readers.** Every combat and sight reader of the target's plane goes through `combat_plane`:
  `weapon_against`'s six call sites, `can_attack`, the hit and splash planes, `shares_combat_plane`, `is_air`
  (`effects/filter.rs`), and `world/vision.rs`'s cliff rule (V-6). Movement, collision class, pathing, transport,
  creep and production keep the body's own layer.
- **Composition with the landing plan's D-7.** If `Entity::locomotion(arch)` exists when WP2 starts, `combat_plane`
  is `status plane` else `locomotion(arch).mover_type` mapped to a plane; the D-7 census already sorts readers into
  "live unit" and "archetype in the abstract", and WP2 moves the combat subset of the live readers to `combat_plane`.
  If it does not exist yet, `combat_plane` reads `arch.mover_type` (and a mode's `mover_type_override` where
  `is_air` already does), and the landing plan's WP3 then composes it the same way. WP2's evidence lists every
  reader it routes.
- `CliffWalker` (the Colossus analogue) stays in both planes unless a status sets one; no shipped status lifts it
  (it is massive).

### D-6. Graviton Beam's data

`statuses.ron`:

```ron
(name: "graviton_lift",            // GravitonBeamHeight, liberty BehaviorData:526-535
 duration_ticks: 178.571429,       // the channel's length; the channel ends it first
 channelled: true, plane: Some(Air),
 presentation: [Lifted],
 lift: Some((height: 3.75, rise_ticks: 17.857143, fall_ticks: 4.464286))),   // Height, HeightTime Start 1, Stop 0.25
(name: "graviton_beam",            // GravitonBeam, liberty BehaviorData:491-525
 duration_ticks: 8.928571,         // Duration 0.5
 stun: true, suppress_attack: true, reveal: true, suppress_collision: true,
 suppress_detection: true, suppress_boarding: true, uncommandable: true,
 presentation: [Stunned]),
(name: "graviton_caster",          // DisablePhoenixWeapons + DisableEnergyRegen, liberty BehaviorData:468-481
 duration_ticks: 178.571429, channelled: true,
 suppress_attack: true, energy_regen_delta_per_tick: -0.0315),
```

New `StatusSpec` fields: `channelled`, `plane`, `uncommandable` (command admission refuses every order to the unit
with a typed `CommandRejection::Uncommandable`; an AI or a queued order already in the queue was cleared by the
lift's `CancelOrders`), `energy_regen_delta_per_tick` (added to the archetype's regeneration in `upkeep_entity`, the
sum clamped at 0; 5.0.14's `VitalRegenArray`), and the presentation-only `lift` (not folded, not hashed).
`suppress_attack` is A31's D-31-4 field; if A31 WP3 has not merged when WP2 starts, WP2 adds it exactly as D-31-4
specifies and A31 rebases onto it.

The Phoenix's `DisablePhoenixWeapons` names its one weapon; `suppress_attack` on the caster is the same for a
one-weapon unit, and validation refuses a `suppress_attack` caster status on an archetype with two weapon slots
unless a later plan adds per-weapon disabling (recorded).

`ability_effects.ron`:

```ron
(name: "graviton_beam", node: Persistent((         // CEffectCreatePersistent GravitonBeam, liberty EffectData:1295-1307
    anchor: TargetUnit, channelled: true,
    require: Some((without_statuses: ["graviton_beam"])),         // NoGravitonBeamInProgress
    initial: Some(Use("graviton_beam_initial")),
    periodic: Some(Use("graviton_beam_pulse")),
    period_ticks: 2.232143, count: 80))),          // PeriodicPeriodArray 0.125, PeriodCount 80
(name: "graviton_beam_initial", node: Set((children: [   // GravitonBeamInitialSet, :1259-1268
    ApplyStatus((status: "graviton_caster", unit: Caster)),
    CancelOrders((force_unburrow: true, stop_channel: true)),     // InstantUnburrow + AttackCancel
    ApplyStatus((status: "graviton_lift")),
]))),
(name: "graviton_beam_pulse", node: Set((children: [     // GravitonBeamPeriodicSet, :1269-1273
    Damage((amount: 0.0, responses: (acquire: true, flee: true))),  // GravitonBeamDummy, :797-805
    ApplyStatus((status: "graviton_beam")),
]))),
```

`units.ron`, `flying_saucer`'s first ability:

```ron
(name: "Graviton Beam", target_kind: TargetEntity, energy_cost: 50.0, cooldown_ticks: 0,
 cast_range: 4.0,                                   // Range 4, edge to edge, liberty AbilData:743-763
 target_filter: Some((alliance: AnyButSelf, planes: [Ground], structures: Exclude,
                      without_attributes: [Massive])),
 channel: Some((range_slop: 4.0, cancelable: true, uninterruptible: true, requires_target_visible: true)),
 stops_without_deceleration: true, casts_while_moving: true,   // NoDeceleration, AllowMovement
 effect: Effect("graviton_beam")),
```

The target filter's `planes: [Ground]` reads `combat_plane`, so a lifted unit is not a target again (with
`NoGravitonBeamInProgress` for the lingering disable). `Visible` is the existing cast-admission vision rule.
`HaltTerranBuild` is covered by `CancelOrders` for a builder the catalog has (verify in WP2; if a constructing
builder keeps building, WP2 files a bug rather than building a halt). The creep, power, resource and spawn
behaviour disables of G7 have no ground mobile source in the roster (WP2 confirms by census; recorded).

**Barrier (G11).** `BarrierSpec::disabled_by_statuses: Vec<String>` (default empty; 5.0.14's `DisableValidatorArray`
on the barrier's behaviour); `void_goliath`'s barrier lists `"graviton_beam"`. While the unit has a listed status the
barrier neither triggers nor absorbs; its cooldown and an already raised barrier's timer run on.

### D-7. Control transfer (Neural Parasite)

- `StatusSpec::transfers_control: bool` (5.0.14 `Player Caster`). When such a status is **applied** to a unit whose
  `controlled_from` is `None`, the unit's owner becomes the status context's owner (the caster's player at the cast)
  and `Entity::controlled_from = Some(original owner)` (hashed). When it is **removed** (expiry, teardown, death of the
  unit), the owner returns to `controlled_from` and the field clears. A second transfer while controlled (its
  original owner's Infestor analogue casting back) is refused by the target filter (`without_statuses`; V-10);
  validation requires `transfers_control` statuses to be `channelled`.
- **At each transfer, both ways:** the unit's order queue, hold, current target, route, weapon swing and tracked
  targets are cleared as a player's Stop clears them (the existing `cancel_orders_for_effect` plus the tracked-target
  release a command does); in-flight missiles keep their owner and land as launched; every unit that had it as an
  acquired target re-validates on its next acquisition (the existing per-tick owner reads).
- **Supply (V-4):** the ledger sums each unit under `Entity::supply_owner()` = `controlled_from.unwrap_or(owner)`;
  `captured_supply_used` / `captured_supply_provided` and every supply reader switch to it. A controlled unit that
  dies refunds its original owner's supply.
- **Upgrades (V-5):** the live readers (`upgrades_of(owner)`) already follow the current owner. Values captured from
  upgrades at spawn (`Entity::max_hp` and any other WP3's census finds) are re-derived at each transfer by the routine
  that applies them on research completion; if no such routine exists for a captured value, WP3 stops (S-5).
- **Hangar members follow** (N6): at each transfer, the carrier's hangar members (in flight or docked) change owner
  with it, so the hangar's owner-equality link holds. A member launched while controlled is created for the current
  owner and returns with the carrier. Capability-driven: it reads `ArchetypeCapabilities::hangar`.
- **What a controlled unit cannot do:** board a transport (`suppress_boarding`); load or unload as a transport
  (`StatusSpec::suppress_transport`, checked by the transport admission; 5.0.14 disables `CAbilTransport`); start a
  morph, a warp-in or construction (`StatusSpec::suppress_morph`, checked by morph and production admission; 5.0.14
  disables only `CAbilSpecialize` and lets a Drone build, N7, so this refusal is recorded as bug B-326). It may move,
  attack, cast its own spells with its own energy and switch modes.
- **Vision, acquisition, collision, selection** re-read the owner each tick and need no change in `sim_core`; the
  client prunes selections (D-11).

`statuses.ron`:

```ron
(name: "neural_parasite",          // NeuralParasite, liberty BehaviorData:557-576; libertymulti :94-98
 duration_ticks: 267.857143,       // Duration 15
 channelled: true, transfers_control: true,
 suppress_boarding: true, suppress_transport: true, suppress_morph: true,
 presentation: [Controlled]),
```

`ability_effects.ron`:

```ron
(name: "neural_parasite", node: LaunchMissile((         // NeuralParasiteLaunchMissile, liberty EffectData:1002-1017
    to: TargetUnit, channelled: true,
    speed: 0.672,                                      // InfestorNeuralParasite MaxSpeed 12 (B-325)
    view: Tether,
    impact: Use("neural_parasite_hold")))),
(name: "neural_parasite_hold", node: Persistent((      // NeuralParasitePersistent, :975-984; libertymulti :157-161
    anchor: TargetUnit, channelled: true,
    initial: Some(ApplyStatus((status: "neural_parasite"))),
    period_ticks: 8.928571, count: 30))),              // PeriodicPeriodArray 0.5, PeriodCount 30
```

`units.ron`, `mycelium_shaman`'s second ability (appended; Fungal Growth keeps index 0):

```ron
(name: "Neural Parasite", target_kind: TargetEntity, energy_cost: 100.0, cooldown_ticks: 0,
 cast_range: 8.0,                                   // voidmulti AbilData:790
 target_filter: Some((alliance: Enemy, planes: [Ground, Air], structures: Exclude,
                      without_attributes: [Heroic], without_statuses: ["frenzy", "neural_parasite"],
                      without_cargo: true, not_warping: true)),
 channel: Some((range_slop: 5.0, cancelable: true, uninterruptible: true, requires_target_visible: false)),
 effect: Effect("neural_parasite")),
```

and in `upgrades.ron`, `neural_parasite`'s effects gain `UnlockAbility { target_slug: "mycelium_shaman", ability:
"Neural Parasite" }` (the form A31's rows use).

### D-8. Microbial Shroud

- `StatusSpec::air_weapon_damage_factor: SimScalar` (default 1), folded as a product into `StatusModifiers`.
- `ActiveProjectile::attacker_plane: TargetPlane` (hashed): the attacker's `combat_plane` at launch. A hitscan or
  melee strike reads the attacker's `combat_plane` at the strike. `HitSource` gains `attacker_plane`.
- In `strike_through_barrier`, after the barrier and **before** `mitigate_weapon_strike` (V-3), a strike whose
  `attacker_plane` is `Air` against a unit whose factor is not 1 is multiplied by the factor (fixed point,
  `saturating_mul`); a factor of exactly 1 skips the multiply, so every existing strike is bit-identical. Splash
  strikes (`land_area_hits`) take the same path. Spell `Damage` nodes are not affected (M4: `Kind Spell` off).
- A `CliffWalker` attacker is in both planes and so is **not** an air attacker (5.0.14's `TargetIsNotGround` fails
  for a unit with the ground plane).

Data:

```ron
// statuses.ron
(name: "microbial_shroud",         // AmorphousArmorcloud, balancemulti BehaviorData:136-146
 duration_ticks: 11.160714,        // Duration 0.625 (balancemulti over voidmulti's 5)
 air_weapon_damage_factor: 0.5),   // DamageResponse ModifyFraction 0.5, Kind Spell 0, TargetIsNotGround
// ability_effects.ron
(name: "microbial_shroud", node: Persistent((        // AmorphousArmorcloudCP, voidmulti EffectData:1573-1579
    anchor: TargetPoint,
    initial: Some(Use("microbial_shroud_search")), periodic: Some(Use("microbial_shroud_search")),
    period_ticks: 8.928571, count: 30))),
(name: "microbial_shroud_search", node: Search((     // AmorphousArmorcloudSearch, :1580-1585
    radius: 3.5, filter: (alliance: Any, planes: [Ground], structures: Exclude),
    child: ApplyStatus((status: "microbial_shroud"))))),
// units.ron, mycelium_shaman's third ability
(name: "Microbial Shroud", target_kind: TargetPosition, energy_cost: 75.0, cooldown_ticks: 0,
 cast_range: 9.0, stops_without_deceleration: true, casts_while_moving: true,
 effect: Effect("microbial_shroud")),
```

`alliance: Any` includes the caster's own units and enemies (M3 excludes only neutral); neutral units are not in
the search's population today (**verify** in WP4 that `Search` with `Any` finds no neutral unit). A lifted unit is in
the air plane and is not shrouded.

### D-9. Innate statuses (the Ultralisk's `Frenzy`)

`ArchetypeCapabilities::innate_statuses: Vec<String>` (default empty; 5.0.14 `BehaviorArray` buffs a unit always
has). They are never instances, carry no state and are not hashed; `Entity::has_status(name, arch)` is true for an
active **or** innate status, and `TargetFilter::without_statuses` uses it. `stag_behemoth` gains `innate_statuses:
["frenzy"]`; `statuses.ron` gains `(name: "frenzy", innate_only: true)` (validation: an `innate_only` status has no
modifier and is never applied by an effect). Its only reader in this plan is Neural Parasite's filter; Graviton
Beam's `NotFrenzied` is covered by `Massive`, as Concussive Shells' is (`ability_effects.ron` note).

### D-10. Admission and publication of the channel

- `PlayerView::channel_states: Vec<ChannelStateView { entity, ability_index, target, cancelable }>` for the viewer's
  units; the card shows **Cancel** (5.0.14's `Cancel` button) while a selected unit channels a cancelable ability.
- `published_actions.rs` publishes `CancelChannel` with the same admission the tick applies (the admission parity
  tests cover it).
- `RenderSnapshot`: a `LinkView` from caster to target for each channel in progress (the existing link for a
  unit-anchored persistent that reaches a tether is reused; a Graviton channel's link has no missile phase), the
  Neural Parasite missile as a `Tether` spell missile, the Microbial Shroud area as an `AreaView` (automatic from
  `facts.area_radius`), and `StatusFlags::lifted` and `controlled` with `StatusKind::Lifted` and `Controlled`.

### D-11. Client

- **Lifted units** are drawn raised by the status's `lift.height` in world units, easing up over `rise_ticks` from
  the tick the status first appears and down over `fall_ticks` after it goes; a shadow stays on the ground. Picking
  uses the raised position. This is a transform of the unit's own clip, not new media.
- **Controlled units** draw in their current owner's team colour (the snapshot's owner already changes) with a
  `Controlled` status look; a selection of the viewer's that holds a unit the viewer no longer owns drops it the frame
  the snapshot shows the change; the controller may select and command it.
- **Cancel** on the card (D-10); the hotkey is the card's existing cancel key.
- **Looks** in `effects.ron` through the effect framework: `graviton_beam` (link), `neural_tentacle` (missile and
  link), `microbial_shroud` (area), `lifted` and `controlled` (status). These are authored effect looks of the
  shipped framework, reviewed as every look is (Q0080's rounds); they are not video.
- The battle and preview synchronisation stays allocation-free in steady state (`sync_allocation_count_tests.rs`,
  `sync_steady_state_tests.rs`).

### D-12. No identity in code

Every rule reads `ChannelSpec`, `StatusSpec`, `BarrierSpec`, `TargetFilter`, `ArchetypeCapabilities` or an effect
tree. The words "Phoenix", "Infestor", "Graviton", "Neural", "Shroud" and the slugs appear only in data, comments
citing 5.0.14, and tests (C5).

---

## 5. What is published

Summarised from D-10: `RenderSnapshot` gains `StatusFlags::lifted`, `StatusFlags::controlled`, two `StatusKind`
variants and channel links; the Neural Parasite missile and the Shroud area use the existing views. `PlayerView`
gains `channel_states`. The feed gains channel-end lines for the caster's owner ("Channel broken: out of range" and
the like, one per `ChannelEnd` reason except `Finished` and `Ordered`).

---

## 6. Determinism and checksum

- **New hashed state:** `Entity::channel` (`Option<SpellChannel>`: ability index u8, target id, start tick),
  `Entity::controlled_from` (`Option<PlayerId>`), `ActiveProjectile::attacker_plane` (one byte). Encoded with the
  existing `fields!` macros; the "every field moves the checksum" tests in `effects/state.rs` and `entity.rs` extend to
  them.
- **Not hashed:** `ChannelSpec`, the new `StatusSpec` and filter fields, `innate_statuses`, `BarrierSpec`'s new field
  (catalog data); `StatusModifiers` (a cache, as today); presentation.
- **Schema:** the next free at merge, **81 provisional**, shared with the other builds in flight (the landing plan also
  names 81). WP1 takes it for the whole branch; WP3 and WP4 extend the encoding under the same number while the branch
  is unmerged. Every golden and pinned checksum is re-recorded **for the schema only** (§8).
- **Order tag:** `CancelChannel` takes the next free tag at merge, **30 provisional**.
- **Arithmetic:** fixed point throughout; the edge distance test is the cast range's existing squared comparison;
  the damage factor is one `saturating_mul`; no float enters a hashed value. Channels end in entity-id order within a
  tick; teardown removes in effect-world order. Both are platform independent.
- The determinism jobs (Linux, Windows, macOS ARM64, `wasm32-wasip1`, debug and release) run unchanged.

---

## 7. Acceptance: principled properties (fixed before implementation)

All in `crates/sim_core/tests/` against the shipped catalog unless marked; units are named by slug only in tests.
Tick values are those of §2.1; the tables of pulse ticks are `round_half_up(k × period)` as the existing persistent
tests compute them.

**Channels (`spell_channel_tests.rs`, WP1; a test catalog from `sim_fixtures` until WP2 ships data, then the shipped
one).**

| # | Property |
|---|---|
| P-1 | A channel starts on the commit tick and ends on its persistent's last pulse; `Entity::channel` is `None` afterwards and the caster's queued order runs on the next tick |
| P-2 | Each `ChannelEnd` reason fires in its own world: caster killed; target killed; target loaded; target walked beyond `cast_range + range_slop` (ends on the first tick beyond, not before: a target at exactly the reach keeps it); target out of the caster's player's sight when required; Cancel; a non-queued move; `stop_channel` |
| P-3 | A stun on the caster (Abduct, a test stun status) does not end an uninterruptible channel; with `uninterruptible: false` it does |
| P-4 | Teardown removes exactly the channelled statuses, persistents and missiles of that caster, and no other caster's (two casters channel on two targets; one is cancelled) |
| P-5 | A channelling caster does not move, acquire, fire or cast; it is pushed as a stunned unit is |
| P-6 | `CancelChannel` on a unit not channelling changes nothing (byte-identical checksum); on a channelling unit it is admitted by client and tick alike |
| P-7 | Every new hashed field moves the checksum (extends the existing field census tests) |

**Graviton Beam (`graviton_beam_tests.rs`, WP2).**

| # | Property |
|---|---|
| P-10 | 50 energy paid; range 4 edge to edge; refused on a structure, a massive unit, an air unit, the caster, an already lifted unit; allowed on an own and an allied ground unit |
| P-11 | At the commit tick the target is in the air plane: a ground-only weapon (the Zealot analogue) drops it as a target and cannot acquire it; an anti-air weapon (a second `flying_saucer`, the Hydralisk analogue) acquires and hits it; a ground-only search (Blinding Cloud) misses it; an air-plane search (Psionic Storm) hits it |
| P-12 | From pulse 1 (tick 2) to tick 188 (= 179 + 9) the target is stunned, uncommandable (a command is refused with `Uncommandable`), revealed, cannot board, does not collide; the lift ends at tick 179 |
| P-13 | The caster fires no Ion Cannons and gains no energy from the commit to the end; it fires and regenerates from the tick after |
| P-14 | A burrowed Lurker analogue (detected) is unburrowed at once and lifted; a sieged tank stays sieged and cannot fire |
| P-15 | The Immortal analogue's barrier does not absorb while `graviton_beam` lasts |
| P-16 | **Horizon:** ground walkers on a line through the lifted unit's position pass under it with no deflection and no contact; it is not displaced by them; after tick 188 the overlap is resolved by the contact solver as after an Abduct landing (the same assertion helpers as `abduct_tests.rs`) |
| P-17 | Moving the Phoenix analogue away ends the channel (`Ordered`); an out-of-reach break at 8 is tested by displacing the caster |
| P-18 | A channelling Infestor analogue lifted by Graviton Beam loses its Neural Parasite channel (`Stopped`, via `stop_channel`); one abducted keeps it unless the pull carries it out of reach |

**Neural Parasite (`neural_parasite_tests.rs`, WP3).**

| # | Property |
|---|---|
| P-20 | Refused before the research and with under 100 energy; range 8; refused on a structure, a heroic unit, an own or allied unit, a transport with cargo, a warping unit, the Ultralisk analogue (innate `frenzy`); allowed on an air unit and on a massive non-frenzied unit (the Thor analogue) |
| P-21 | The tentacle flies at 0.672 per tick; control starts on the impact tick and lasts 268 ticks; the owner, the supply ledger (unchanged for both players) and the controlled unit's vision follow D-7 |
| P-22 | The controller can move, attack and cast with the unit; its original owner's commands are refused; it cannot board, load or unload, or morph |
| P-23 | The channel breaks beyond 13 (the controller walks it away), on the Infestor analogue's death, on Cancel; control returns on the break tick and the unit has no orders |
| P-24 | A controlled Carrier analogue's interceptors (in flight and docked) change owner with it and back; the hangar invariant holds throughout |
| P-25 | A controlled unit killed by its original owner's units refunds the original owner's supply; the ledger invariant holds every tick of the test |
| P-26 | A tentacle whose target dies in flight is removed without effect and ends the channel (`TargetLost`) |

**Microbial Shroud (`microbial_shroud_tests.rs`, WP4).**

| # | Property |
|---|---|
| P-30 | 75 energy; range 9; 31 searches on `round_half_up(k × 8.928571)`, k = 0 … 30; radius 3.5; ground non-structure units of both players are shrouded, air units and structures are not; the status lingers 12 ticks after the last search that found the unit |
| P-31 | A Mutalisk-analogue strike on a shrouded zero-armour unit deals half; the same strike on an unshrouded unit is unchanged (bit-identical to `main`) |
| P-32 | A ground attacker's strike, a Colossus analogue's (`CliffWalker`) strike and a spell's damage (Psionic Storm) on a shrouded unit are unchanged |
| P-33 | V-3's order: against a unit with life armour 1 and no shields, an air strike of 6 deals (6 × 0.5) − 1 = 2, not (6 − 1) × 0.5 = 2.5 |
| P-34 | A projectile launched by an air attacker that lands after its attacker died is still halved (the plane is carried) |
| P-35 | The Immortal analogue under a shroud: barrier first, then the factor, then armour |

**Catalog and charter (WP2–WP4).** `catalog_reference_values_tests.rs` gains each value of §2.1 with its source;
the C5 and C6 checks pass with no allowlist change; `runtime_catalog_tests.rs` loads the new fields.

**Client (WP5).** `published_actions` admission parity for `CancelChannel`; snapshot tests for the new flags,
links and areas; a selection test (D-11); the synchronisation allocation and steady-state tests; one GPU capture
each of a lifted unit, a controlled unit and a shroud (through the GPU harness, `with-gpu-lock` per capture).

---

## 8. Worlds that move (predicted)

No shipped scenario, matrix battle, golden replay, clash or AI casts any of the three spells, and the autocast table
gets no entry. The new data adds abilities after every existing index, and every new status or filter field defaults
to today's behaviour; the damage factor skips its multiply at 1.

| World | Prediction |
|---|---|
| Golden replays, pinned checksums | Re-recorded **for the schema only**; the state at every checkpoint is unchanged (WP1's evidence shows the decoded state diff is empty) |
| Matrix battles (38a and 38b hold the Infestor analogue, whose Fungal Growth keeps index 0; the golden replay holds a Phoenix analogue that never casts) | Byte-identical outcomes and traces |
| Harness and `PlayerView` digests that include `cast_states` of a Phoenix or Infestor analogue | Move by the new cast-state rows only; each listed in WP2–WP4's evidence with the row that moved |
| Throughput bench | Within noise; the per-tick channel pass is a no-op over entities with `channel: None` |

If any other world moves, stop rule S-1 applies. If a movement is then traced to a genuine 5.0.14 correction (for
example `combat_plane` routing a reader that read the wrong plane before), it is restated under Q0190 (a) with a
trace showing the corrected behaviour, as the evidence's own section, before the WP continues.

---

## 9. Stop rules (fixed in advance)

| # | Trigger | Action |
|---|---|---|
| S-1 | Any world of §8 moves beyond the schema re-record before WP5 | Stop; trace; restate under Q0190 (a) only if the trace shows a genuine 5.0.14 correction, else fix |
| S-2 | A factor of 1 or an absent `channel` changes any hashed value | Stop; the identity is a bar |
| S-3 | WP2's census finds movement, steering or Horizon code that treats a stunned ghost differently from an abducted one, or P-16 fails | Stop; amendment to the Horizon plan (§35, WP83, S-H100, evidence §10.46), not a change here |
| S-4 | The supply ledger invariant fails under a transfer and `supply_owner` does not fix it | Stop; amendment |
| S-5 | A value captured from upgrades has no re-derivation routine (D-7) | Stop; amendment |
| S-6 | The throughput bench loses real time on any scenario, or the client sync allocates | Stop |
| S-7 | A verify item (§2.3) resolves against its default | Stop before the WP that depends on it; amendment |
| S-8 | The landing plan's D-7 merges mid-build and `combat_plane` cannot compose as D-5 says | Stop; amendment with the orchestrator |

---

## 10. Client consequences, presentation and media

- **No new clip is generated.** A channelling caster plays its existing Idle clip (the Phoenix analogue hovers; the
  Infestor analogue stands). That is the **interim** under Q0182: acceptable while real channel clips are planned,
  not final. It is registered as presentation bug **B-327** (proposed) so it is not forgotten.
- **Enclave (`flying_saucer`):** a real "channel" clip would be paid Veo spending. This plan spends nothing; the
  draft question §13 asks the owner.
- **Swarm (`mycelium_shaman`):** no spending (Q0174 (b)); its channel clip waits for the owner's Swarm pipeline.
- The lift is a transform and the control a team colour; the beam, tentacle, shroud and status marks are effect
  looks of the shipped framework (D-11), reviewed under Q0080's rounds. None imitates video.

---

## 11. Work packages (commit order)

Each WP hands back after `cargo gate quick` and the tests it adds (Q0061); a verifier runs `cargo gate package` on the
final tree after `git merge origin/main`. One building agent at a time (charter §4.3).

### WP0: records and verify items (XS; docs and scratch)

Settle V-1 to V-10 (§2.3) from written sources into `docs/evidence/2026-12-08-control-spells.md`; record the census of
`arch.mover_type` readers (D-5) and of upgrade-captured values (D-7) as lists to be completed by WP2 and WP3. File
B-324 to B-327 (numbers re-checked at filing) in `DESIGN.md` §4. Stop on S-7.

### WP1: channels, the Cancel command and the schema (M; `sim_types`, `sim_core`; B-70 and B-69 base)

`ChannelSpec`, `SpellChannel`, `Entity::channel`, `world/channels.rs` (`end_broken_channels`, teardown), the effect-tree
fields of D-2 (`channelled`, `unit`, `stop_channel`, `without_cargo`, `not_warping`), `UnitOrder::CancelChannel`,
`PlayerView::channel_states`, the schema bump with goldens re-recorded for the schema only, P-1 to P-7 on a test
catalog. No shipped data changes.

### WP2: the combat plane and Graviton Beam (M; `sim_types`, `sim_core`, data; B-70)

`StatusSpec::plane`, `uncommandable`, `energy_regen_delta_per_tick`, `lift` (presentation), `suppress_attack` if A31
has not landed; `Entity::combat_plane` and the reader routing of D-5 with its census; `BarrierSpec::disabled_by_statuses`;
the Phoenix analogue's data; P-10 to P-18; catalog reference values.

### WP3: control transfer and Neural Parasite (M; `sim_types`, `sim_core`, data; B-69)

`StatusSpec::transfers_control`, `suppress_transport`, `suppress_morph`; `Entity::controlled_from`; `supply_owner`;
upgrade re-derivation; hangar members follow; innate statuses (D-9); the Infestor analogue's Neural Parasite, its
`UnlockAbility` row and the Ultralisk analogue's `frenzy`; P-20 to P-26.

### WP4: Microbial Shroud (S; `sim_types`, `sim_core`, data; B-69)

`air_weapon_damage_factor`, `ActiveProjectile::attacker_plane`, `HitSource::attacker_plane`, the hook of D-8; the
Infestor analogue's Microbial Shroud; P-30 to P-35. Independent of WP1 to WP3 except the schema it shares.

### WP5: card and presentation (M; `client`, `effects.ron`)

D-10's publication in the client, D-11's lift transform, selection pruning, the Cancel button, the five looks, the
client tests and the three GPU captures (`~/scratch/spells-build/`).

### WP6: bookkeeping (XS; docs)

`DESIGN.md`: Abilities row (the three spells shipped, the Cancel command), B-70 fixed, B-69 narrowed (Neural Parasite
and Microbial Shroud removed), the bug rows' states; plan `2026-11-05-sc2-deviation-fixes` A31.10 note; this plan's
row to `Done`; `## As built`.

---

## 12. File ownership

| WP | Files |
|---|---|
| WP0 | `docs/evidence/2026-12-08-control-spells.md`, `DESIGN.md` (§4 rows), this plan |
| WP1 | `crates/sim_types/src/{commands.rs, effects.rs, player_view.rs}`, `crates/sim_core/src/{entity.rs, world/abilities.rs, world/channels.rs (new), world/commands.rs, world/mod.rs or world.rs (phase order), effects/*.rs, catalog/spells.rs, catalog/validation.rs, checksum.rs, checksum/encoding.rs, player_view.rs}`, `crates/sim_core/tests/spell_channel_tests.rs` (new), golden fixtures |
| WP2 | `crates/sim_types/src/{effects.rs, commands.rs}`, `crates/sim_core/src/{entity.rs, catalog.rs, combat.rs, combat_resolution.rs, target_acquisition.rs, effects/filter.rs, effects/modifiers.rs, world/vision.rs, world/upkeep.rs, world/commands.rs}`, `assets/catalog/{units.ron, statuses.ron, ability_effects.ron}`, `crates/sim_core/tests/{graviton_beam_tests.rs (new), catalog_reference_values_tests.rs}` |
| WP3 | `crates/sim_types/src/effects.rs`, `crates/sim_core/src/{entity.rs, production/mod.rs, production/morph.rs, transport/*.rs, hangar/*.rs, effects/*.rs, world/upgrade_stats.rs}`, `assets/catalog/{units.ron, statuses.ron, ability_effects.ron, upgrades.ron}`, `crates/sim_core/tests/neural_parasite_tests.rs` (new) |
| WP4 | `crates/sim_types/src/effects.rs`, `crates/sim_core/src/{combat_resolution.rs, entity.rs (projectile), effects/modifiers.rs}`, `assets/catalog/{units.ron, statuses.ron, ability_effects.ron}`, `crates/sim_core/tests/microbial_shroud_tests.rs` (new) |
| WP5 | `crates/sim_types/src/{presentation.rs, snapshot.rs}`, `crates/sim_core/src/{world/snapshot.rs, world/presentation.rs, published_actions.rs}`, `crates/client/src/{battle_selection.rs, effects/*.rs, battle_hud/*}`, `assets/catalog/effects.ron`, client tests |
| WP6 | `DESIGN.md`, `docs/plans/README.md`, `docs/plans/2026-11-05-sc2-deviation-fixes.md`, this plan |

`movement/` is owned by no WP: Horizon is unchanged (S-3).

---

## 13. Owner question (draft; filed by the orchestrator, not by this plan)

**Q0198 (filed 2026-12-08): Paid channel clips for the Phoenix analogue?** Graviton Beam ships with the Phoenix analogue
(`flying_saucer`, Enclave) playing its Idle clip while it channels: the interim Q0182 allows, recorded as B-327. A real
"channel" clip would be one Veo generation of the Enclave set (cost per the media ledger's current rate, **verify**
at filing). Options: (a) no spend; the interim stays until an Enclave media batch is planned for other reasons;
(b) generate the one clip now under the existing Enclave media pipeline; (c) generate channel clips for every caster
with a channel or a cast pose in one batch later. **Default until answered: (a).** The Infestor analogue's clip is not
asked: Swarm spending is stopped (Q0174 (b)). Recommendation: (a) or (c); a single clip is the costliest per use.

---

## 14. Out of scope and decisions recorded (Q0002)

- **Neural Parasite and burrow** (a burrowed target, a burrowed Infestor casting, the `NotHidden` break on burrow):
  deferred to plan `2026-12-08-zerg-burrow`, which owns burrow for the roster. Until then no Infestor analogue burrows,
  and a burrowed Lurker analogue is a valid Neural Parasite target only when detected (the existing `Visible` rule);
  whether its control survives the burrow toggle is that plan's call.
- **Graviton Beam's `ReExecutable`** (V-8): not modelled, B-324.
- **The tentacle's two mover phases** (N4): one constant speed, B-325 (needs the target-relative phase end that B-52's
  Missile Turret row also lacks).
- **A controlled worker building or a controlled unit morphing** (N7): refused, B-326.
- **The caster channel clips**: interim, B-327 and §13.
- **Per-weapon disabling** (5.0.14 `WeaponDisableArray`): `suppress_attack` is used, valid for the one-weapon Phoenix
  analogue; validation refuses it on a two-weapon caster until a plan needs it.
- **Matrix demonstration battles** for the three spells: not added. Behavioural tests carry the acceptance; a later
  plan may add battles with pre-registered bars.
- **AI or autocast use** of the spells: none (5.0.14 autocasts none of them).
- **Kill credit and score** for a controlled unit's kills: not modelled anywhere in the simulation.
- **`GravitonBeamHaltTerranBuild`**, the creep/power/resource/spawn disables: covered by `CancelOrders` or not
  applicable to the roster (WP2 census); a gap found becomes a bug row.

---

## 15. Risks

| Risk | Mitigation |
|---|---|
| The landing plan and this one both route plane readers | D-5's composition rule; S-8; the second to merge rebases and its evidence lists the merged reader set |
| Schema and order-tag collisions with builds in flight | Both numbers are taken at merge; the plan names them provisional |
| Owner changes break an invariant nobody listed | WP3's census of every `owner` reader (production, transport, hangar, tracked targets, client); P-25 runs the ledger check every tick |
| Teardown misses an item created under the channel | P-4; teardown keys on `EffectContext::caster` and the def's `channelled` flag, both validated at load |
| Ability slots: the Infestor analogue uses three of four; burrow will need more | Recorded for the burrow plan; `ability_ready` treats slots past 3 as having no cooldown, which none of these abilities has |
| V-3 resolves the other way | P-33 pins the order; S-7 stops before WP4 |

---

## 16. Proposed numbers (verified on `origin/main` `63c02a2a`; re-checked at filing)

| Item | Number | Content |
|---|---|---|
| Bug | B-324 | Graviton Beam's `ReExecutable` re-cast not modelled (minor, V-8) |
| Bug | B-325 | Neural Parasite's tentacle flies one constant speed, not `InfestorNeuralParasite`'s two guidance phases (minor; a target-relative phase end) |
| Bug | B-326 | A controlled unit cannot build, warp or morph; 5.0.14 lets a controlled Drone build (`NeuralParasiteDrone`) |
| Bug (presentation) | B-327 | Casters channel with their Idle clip (interim, Q0182) |
| Question | Q0198 | §13 |
| Schema | 81 (provisional, next free at merge) | §6 |
| `UnitOrder` tag | 30 (provisional, next free at merge) | `CancelChannel` |

---

## 17. Material (scratch, not committed)

`~/scratch/spells-plan/`: nothing beyond this plan; the 5.0.14 data is read in place from `~/scratch/combat_wp3_data/`
and the wiki mirror from `~/scratch/sc2-wiki/`.

## Amendment 1 (WP0 implementation agent, 2026-12-09; for the orchestrator to confirm): numbers at WP0

WP0 ran on `main` `b7faf1cd`, where the landing plan has taken schema 83 and `UnitOrder` tag 31 (`SwitchMode`) and
`kprime-land` holds schema 84. This plan takes **checksum schema 85** and **`UnitOrder::CancelChannel` tag 32** (§6,
§16). B-324 to B-327 were free and are filed as proposed. Every verify item of §2.3 holds its default (evidence §1);
S-7 does not fire. The landing plan's `Entity::locomotion(arch)` exists on `main`, so D-5's first case applies at
WP2.

## Amendment 2 (WP1 implementation agent, 2026-12-09; for the orchestrator to confirm): WP1 as built

Decisions taken while building WP1, each recorded under Q0002 so it can be brought back:

1. **`StatusSpec::channelled: bool`** (5.0.14 `BuffFlags Channeled` / `Channeling`) is added in WP1. D-1's teardown and
   D-7's validation read "a status whose spec is `channelled`", which §4 D-2 did not list. Catalog validation refuses
   an ability without a `channel` whose tree reaches a channelled status, persistent or missile.
2. **`SpellChannel::pending_end: Option<ChannelEnd>`** (hashed) is a fourth field of D-0's struct. A non-queued order
   (`Entity::commit_order`), the Cancel command and an effect's `stop_channel` note their reason on the channel, and
   the pass ends it; teardown never runs inside a command dispatch or an effect walk, whose effect world it would
   change under the walk. The first reason noted in a tick wins.
3. **The pass runs twice a tick**: after the effect sub-steps (D-1's place) and again at the start of the reap
   phase, so a caster or target that died in the weapons phase ends its channel before the reap removes the entity
   (otherwise the channel would vanish with its caster and its channelled statuses would outlive it). Both runs are a
   flag scan over entities when nobody channels.
4. **When the next order runs.** D-1's pass precedes the unit tasks and movement, so a caster's queued or new order
   runs in the tick its channel ends (P-1's "next tick" is read as the next phase); a non-queued order given in tick
   T ends the channel in T and moves the caster in T, as any order does.
5. **A Shift order to a channelling unit with an empty queue** waits for the channel (`Entity::queues_behind`), at
   every place a command tests "queued onto a busy unit" (casts, mode switches, the tracked-target release); before,
   an empty queue made Shift act as non-queued, which would have ended the channel against V-1.
6. **`ChannelEnd` order of tests**: caster dead, a noted reason, target lost, stunned, out of reach, out of sight,
   finished. `OutOfSight` applies to a target of another player only (own units are always seen).
7. **`Finished`** is read from the effect world: the channel ends when no channelled persistent or channelled missile
   whose context's caster is the channelling unit remains. A tree that leaves nothing channelled (its validator
   refused the persistent) ends its channel in the tick of the cast.
8. **`TargetFilter::without_status` → `without_statuses`** (D-2's last item) is left to WP3 with the innate statuses
   (D-9), which it serves; WP1 adds `without_cargo` and `not_warping` only.
9. **`ChannelEndRecord`** (`SimWorld::channel_ends`, unhashed, cleared each tick) publishes each end for tests and the
   feed. **`GameCommandError::NoCancelableChannel`** refuses a Cancel that reaches no cancelable channel; the client's
   status line and its submission rule (`CancelChannel` goes to units with a channel) gained the arm their exhaustive
   matches need; WP5 builds the card.
10. **Schema 85, `CancelChannel` tag 32** (Amendment 1). The goldens and pins are not re-recorded on this branch until
    its base carries `kprime-land`'s schema 84; the latency probe (evidence §4) shows the state is unchanged.

## Amendment 3 (WP2 implementation agent, 2026-12-09; for the orchestrator to confirm): WP2 as built

WP2 restarted after the census's S-3 under `Horizon` plan Amendment 36 (§40, D-H18), merged from branch `b312-plan`.
Decisions taken while building it, each recorded under Q0002 so it can be brought back:

1. **`Entity::combat_plane(arch)` returns a `MoverType`**, not D-5's `TargetPlane`: a status's `TargetPlane::Air`
   reads as `MoverType::Air` and `Ground` as `Ground`; without one it is `locomotion(arch).mover_type` exactly. Every
   reader it replaces passes a `MoverType` to the weapon choice (`weapon_against`, `pick_weapon`,
   `primary_weapon_reaches`) or the hit plane, and D-5's own rule "a `CliffWalker` stays in both planes unless a status
   sets one" needs the `MoverType`. `StatusModifiers::plane` folds to the plane of the bearer's plane-setting status
   listed last in `statuses.ron` (the table is sorted by status id), independent of application order; validation
   lets an ability's tree apply at most one.
2. **Readers routed** (evidence §6 lists them by line): `can_attack`; `is_air` (`effects/filter.rs`, so searches,
   validators and the cast filter); acquisition's nine weapon choices and ranks (`target_acquisition.rs`, the victim's
   and helpers' view of an attacker's plane included); the weapon phase's target snapshot, the projectile's target,
   the hit plane, the area and splash planes and levels, the guided-missile retarget (`combat_resolution.rs`) and the
   bounce's (`combat_resolution/bounce.rs`); the sight source's plane (`world/vision.rs`, V-6); the drawn weapon aim's
   target plane (`world/snapshot.rs`); and D-H18's six (`locomotion.rs` ×3, `strafe.rs`, `frontier.rs`, `follow.rs` via
   `can_attack`). **Left on the body's layer**: `power.rs` `threatens` (whether a candidate's weapon reaches the
   *chooser*: a lifted unit is stunned and chooses nothing, and its `frontier.rs` caller is outside D-H18's six),
   the watchtower's occupancy (a ground body's footprint), `snapshot.rs` `air_share` (the drawn altitude; WP5 draws the
   lift from `LiftSpec`), and every movement, collision, landing, transport, creep, production and attack-dash reader.
3. **`uncommandable`** drops the bearer from a command as a housed unit is dropped (`world/commands.rs`); a command
   left with no recipient is refused with **`GameCommandError::Uncommandable`** (D-6's `CommandRejection::Uncommandable`
   names no existing type). The client's status line gained its message.
4. **`energy_regen_delta_per_tick` is read as the unit catalog reads `energy_regen_per_tick`** (an `f32` through
   `SimScalar::from_f32_lossy`, `SimScalar::deserialize_as_f32_rate`), so `-0.0315` cancels the Phoenix analogue's
   `0.0315` exactly; parsed as an exact decimal it left one raw unit of regeneration per tick.
5. **P-12 restated**: the disable holds **to tick 187**, not 188. The last pulse (tick 179) applies `graviton_beam`
   for 8.928571 ticks, which runs out at 187.93; the engine's statuses expire on that exact tick, as every shipped
   status does. "188 = 179 + 9" rounded the linger up. At tick 188 the contact solver acts (P-16 sees it).
6. **`graviton_beam_pulse`'s dummy damage** carries `visibility: Visible(reveal_ticks: 54)` (G7: `GravitonBeamDummy`
   `Visibility Visible`, liberty EffectData:801; the reveal is `AttackReveal`'s 3 Normal s as for every visible
   effect); D-6's sketch left the field out.
7. **Presentation**: `graviton_lift` raises no `StatusKind` until WP5 adds `Lifted`; `graviton_beam` presents
   `Stunned`. `LiftSpec` holds `SimScalar`s (no float in `sim_types` beyond the listed boundaries) and is checked
   positive at load.
8. **`NoGravitonBeamInProgress`** is the persistent's `require: (without_status: Some("graviton_beam"))`; WP3's
   `without_statuses` migration (Amendment 2, item 8) will carry it over.
9. **`BarrierSpec` is no longer `Copy`** (it holds `disabled_by_statuses: Vec<String>`); the barrier's disable is read
   per strike from the bearer's status table (`combat_resolution.rs` `active_barrier`), so a disabled barrier neither
   raises nor absorbs while its cooldown and raised window run on (`BarrierState::tick` is unchanged).
10. **Load rules added**: an ability's tree applies at most one plane-setting status; a tree that suppresses its
    caster's attack is refused on an archetype with two weapon slots (`CatalogError::InvalidStatusUse`); a barrier's
    disabling statuses exist (`UnknownStatus`); a `lift` is positive (`InvalidStatus`).
11. **P-10's allied target** is an own one: the simulation has no alliance between players, so `AnyButSelf` admits
    own and enemy units and the property tests both.
12. **Verify items of D-6**: `GravitonBeamHaltTerranBuild` is covered: the stop ends a constructing builder's
    `Construct` order and the foundation stops (`graviton_beam_tests::a_lifted_builder_stops_raising_its_foundation`).
    G7's creep, power, resource and spawn disables have no ground mobile source in the roster (census, evidence §6). No
    bug is filed.

## Amendment 4 (WP3 implementation agent, 2026-12-09; for the orchestrator to confirm): WP3 as built

Decisions taken while building WP3, each recorded under Q0002 so it can be brought back:

1. **Control is settled at one place.** `SimWorld::refresh_status_modifiers`, which every insertion and removal of a
   status already calls (application, expiry, `RemoveStatus`, channel teardown), then calls `settle_control`
   (`effects/control.rs`): a unit carrying a `transfers_control` status of another player passes to that status's
   context owner and remembers its own in `Entity::controlled_from`; with none left, its owner returns. A unit's death
   returns it through the reap's channel pass (Amendment 2, item 3), which ends the channel whose target died before
   the reap removes the unit. A second transfer while controlled changes nothing (the filter refuses it, V-10).
2. **The reset at each transfer is the owner's Stop** (`Entity::stop_for_control_transfer`: `commit_order(Stop)` plus
   the engaged target), so a channelling unit that changes hands ends its own channel (`Ordered`) as a Stop would;
   the tracked turret target is released. A hangar unit's target and launch channel are cleared as the hangar phase
   clears them for a target it may no longer attack.
3. **Upgrade re-derivation (V-5, S-5).** The census of upgrade-captured values completes WP0's list with one more: a
   docked hangar member's life record, which a launch already clamps to the launching owner's maximum, so it needs no
   routine. `Entity::max_hp` and `hp` are re-derived at each transfer as research moves them: by the difference of
   `effective_max_hp` between the two owners, the life by the same amount, within the new maximum and at least the
   smallest positive life (a transfer never kills). S-5 does not fire.
4. **Supply (V-4).** `Entity::supply_owner()` is read by the ledger check, the reap's death group, the production
   phase's job start and completion and job cancellation, the unit-morph cancel, the structure-morph completion, the
   egg hatch, the lost-warp refund and the foundation's completion. A controlled unit's products and refunds go to the
   player who paid; for every uncontrolled unit it is its owner, so nothing changes there.
5. **Suppressions.** `StatusSpec::suppress_transport` and `suppress_morph` fold into `StatusModifiers`. A recipient
   under them is dropped from the orders they suppress, as an uncommandable one is: transport orders as a carrier
   (`LoadUnit`, `LoadAll`, `UnloadAll`, `UnloadAt`), and `Morph`, `WarpIn`, `Build`, `Construct`, `Produce` and
   `Research` (the plan's "morph and production admission"); a command left with no recipient is refused with
   **`GameCommandError::SuppressedOrder`**, which also refuses a `Load` naming such a carrier. The automatic morph of
   an autocast skips such a unit. Boarding stays `suppress_boarding`'s.
6. **`TargetFilter::without_statuses`** replaces `without_status` (Abduct's two uses and Graviton Beam's
   `NoGravitonBeamInProgress` migrate unchanged). The resolved filter keeps the statuses inline
   (`StatusList`, at most `MAX_FILTER_STATUSES` = 4, a typed load error beyond; performance rationale at the type), so
   flattened nodes stay `Copy` and a cast or a zone resolves its filter without allocating. Zone filters are now
   checked at load like ability filters.
7. **Innate statuses (D-9).** `ArchetypeCapabilities::innate_statuses` names `innate_only` statuses; validation
   refuses an innate name that is not one, an `innate_only` status with any non-default field
   (`StatusSpec::neutral` is the comparison), and an `ApplyStatus` or `RemoveStatus` of one
   (`CatalogError::InvalidInnateStatus`). The filter reads them through `effects::filter::has_status`.
8. **A channel timer.** `neural_parasite_hold` pulses 30 times with no periodic effect (5.0.14's only periodic effect
   destroys the persistent itself). The load rule "periodic is set exactly when count is at least 1" now allows a
   channelled persistent with a count and no periodic effect; every other persistent keeps the rule.
9. **Presentation.** `neural_parasite` raises no `StatusKind` until WP5 adds `Controlled`, as `graviton_lift` waits
   for `Lifted` (Amendment 3, item 7).
10. **Status and effect ids move by name order.** Ids are dense in name order (spells catalog invariant), so
    `frenzy` shifts the ids of the statuses named after it and `neural_parasite(_hold)` those of the effects named
    after them and every inline node. Hashed state that holds such an id moves at the schema; the behaviour does not
    (relative order is kept). The latency probe (evidence §7) checks the goldens and pins.
11. **Movement.** A controlled unit pushes and is pushed by its current owner's rules with no Horizon change: contact,
    steering and frontier read `Entity::owner` per tick, and the transfer's Stop restarts the unit's movement memory.
    D-H18 is not extended.
12. **P-20's warping target** is covered by the filter's unit test (`effects::filter::tests`), which sets a warp on an
    entity; a full warp-in setup in the integration test would add nothing the filter clause does not decide.

## Amendment 5 (WP4 implementation agent, 2026-12-10; for the orchestrator to confirm): WP4 as built

Decisions taken while building WP4, each recorded under Q0002 so it can be brought back:

1. **The attacker's plane is a `MoverType`**, as `Entity::combat_plane` returns (Amendment 3 item 1), not D-8's
   `TargetPlane`: `HitSource::attacker_plane` and the hashed `ActiveProjectile::attacker_plane` (a `MoverType` tag,
   after `chain`, schema 85). Only `MoverType::Air` is an air attacker; a `CliffWalker` (D-8's last bullet) and a
   `CliffJumper` are not. A hitscan, melee or line strike reads its attacker's combat plane when the shot is
   dispatched (`SimWorld::attacker_plane`); a missile carries the plane of its release; a bounce's missiles carry
   the first missile's.
2. **`strike_through_barrier` takes the `HitSource`** in place of its weapon, so the hook reads the attacker's plane
   without an eighth argument (clippy's `too_many_arguments`). The factor is applied to what the barrier lets
   through, before shields and armour (V-3, P-35); a factor of exactly 1 returns the strike unchanged
   (`StatusModifiers::air_weapon_damage`), so S-2 holds. Upgrade-unlocked weapon hit effects
   (`run_weapon_hit_effects`) and spell `Damage` nodes are effect trees, not weapon strikes, and are never scaled
   (M4: `Kind Spell` off).
3. **Excluded `Air` (`TargetFilter::without_air_plane`).** D-8's data reads M3's filter "Ground; Neutral, Air,
   Structure, Missile, Dead" as `planes: [Ground]`, which admits a `CliffWalker`. In 5.0.14 the Colossus has both
   `PlaneArray` entries (`liberty` UnitData:4064-4065), so the excluded `Air` refuses it: the Colossus is never
   shrouded. The filter gains `without_air_plane` (default `false`; only `microbial_shroud_search` sets it), which
   refuses a unit whose combat plane shares the air plane (`shares_combat_plane(Air, plane)`); a lifted unit is
   refused already by `planes`. Without it the Colossus analogue would take half damage from air attackers, a
   difference from 5.0.14 (§8 of the charter).
4. **D-8's verify item: `Search` with `Any` finds no neutral unit.** It holds: no entity can be owned by
   `PlayerId::NEUTRAL`, since every spawn goes through `prepare_spawn_after`, which refuses an owner without a
   player slot (`ProductionInvariant::InvalidPlayer`, `production/mod.rs`). So `alliance: Any` is M3's "every
   player but neutral" exactly.
5. **Validation.** `air_weapon_damage_factor` must not be negative (`CatalogError::InvalidStatus`); it is read as an
   exact decimal like `move_speed_factor`. The factor is folded as a product (`StatusModifiers`), so two shrouds
   would multiply; the search applies one status, refreshed, so no shipped tree stacks two.
6. **Ids shift by name order** (as Amendment 4 item 10): the status `microbial_shroud` shifts `neural_parasite`,
   `psionic_storm` and `shadow_stride_attack_delay`; the effects `microbial_shroud(_search)` shift those named after
   them and every inline node. Hashed state holding such an id moves at the schema; the behaviour does not.
7. **Presentation.** `microbial_shroud` raises no `StatusKind` and the cloud draws no area until WP5 adds their looks
   (as `graviton_lift` and `neural_parasite` wait; Amendments 3 and 4).
8. **Tests.** P-30 to P-35 compare the first hit in a world with the shroud against the same hit in one without, so a
   unit's own regeneration in that tick cancels; P-33 uses the Marauder analogue (life armour 1, no shields) under
   the Mutalisk analogue's glaive, where the two orders differ by a quarter of the raw damage. P-34 kills the
   Mutalisk analogue while its glaive flies. P-35 sets the Immortal analogue's raised barrier to 3 hit points left.

## Amendment 6 (WP5 implementation agent, 2026-12-10; for the orchestrator to confirm): WP5 as built

Decisions taken while building WP5, each recorded under Q0002 so it can be brought back:

1. **One link per channel.** The snapshot writer adds a `LinkView` from each channelling unit to the unit its channel
   holds, with the ability as its source (`world/snapshot.rs` `write_channel_links`), unless the effect views already
   join the two for the same ability. The Neural Parasite tentacle in flight is a `Tether` missile's link and the
   channel keeps that same link (same ends and source) once it lands, so the client holds one `neural_tentacle` look
   across both phases (its link slot is keyed by ends and source). A Graviton channel's link is this one alone. The
   writer changes no authoritative state; the goldens are unchanged (`control_spells_snapshot_tests.rs`).
2. **Presentation kinds are data.** `StatusKind::Lifted` and `Controlled` with `StatusFlags::lifted` and `controlled`;
   `statuses.ron` gives `graviton_lift` `presentation: [Lifted]` and `neural_parasite` `presentation: [Controlled]`.
   `microbial_shroud` raises no kind: the cloud's area look shows where it holds (D-11's five looks have no shroud mark).
3. **The lift is a client pass** (`client::raised::status_lift`), run once per completed snapshot right after the
   raised-body lift (tick driver and the session's initial snapshot), so previous, current and interpolated records
   share one altitude and picking, bars, effect anchors and tethers follow the raised body. `StatusLifts` converts each
   status's `LiftSpec` once; `LiftTracks` (sorted by entity, buffer reserved and retained) steps a track's level by
   `1 / rise_ticks` per tick while the entity bears a lifting status and by `1 / fall_ticks` after, drops it on the
   ground, and draws `height × (3l² − 2l³)`; several lifting statuses take the highest. `ground_z` is untouched, so the
   shadow and the air indicator stay on the ground. A status that returns during the fall rises from there.
4. **Selection pruning keeps control groups.** `BattleSelection::leave_unowned` drops a selected unit whose presented
   owner is not the selection's on that frame (called after `depart` in `sync_live_battle_system`); its control groups
   keep it, as they keep a housed unit, so it is there again when control returns. Orders already skip a recipient the
   player does not own (`battle_pipeline/commands.rs`).
5. **Cancel.** `CardLabel::CancelChannel` ("Cancel", `CardAction::Order(UnitOrder::CancelChannel)`) appears while any
   selected unit's `ChannelStateView` is cancelable, after the morph cancel. "The card's existing cancel key" is read as
   the cancel entries' rule: like Cancel build and Cancel morph it takes its position's key (Q0115); Escape keeps
   cancelling a command mode.
6. **Admission parity.** `published_actions.rs` publishes animation states, not commands; the Cancel button's parity is
   `ChannelStateView::cancelable == SimWorld::channel_is_cancelable` for every listed channel, tested on both shipped
   channels before and after Cancel (`control_spells_snapshot_tests.rs`), and the view lists every channel the viewer
   holds.
7. **Feed lines (§5).** `BattleSession::channel_ends` collects `(caster owner, ChannelEnd)` per tick from
   `SimWorld::channel_ends`; the feed writes one line for the viewer per reason except `Finished` and `Ordered`
   (`status::channel_end_text`). A caster already removed from the world when the tick ends has no owner to read, so a
   channel ended by its caster's death (`CasterDied`, ended in the reap's pass) gives no line: the death is the news.
   Carrying the owner on `ChannelEndRecord` would be a simulation change, out of WP5's scope.
8. **Looks** (`effects.ron`, no new texture): `graviton_beam` (Link: alpha body and additive cold-blue light, pulses
   scrolling to the caster), `neural_tentacle` (Link: Abduct's structure in an opaque dark violet, grip shrinking with
   a short tentacle), `microbial_shroud` (Area: thin pale grey-green haze, `Critical` edge ring on `AreaRadius`, billows
   by `shroud_billow`), `lifted` and `controlled` (Status: held shells with a beating rim, cold blue and violet), named in
   `defaults.status` (`Lifted`, `Controlled`) and in the casters' blocks (`flying_saucer`: Graviton Beam;
   `mycelium_shaman`: Neural Parasite, Microbial Shroud). Ramps `graviton`, `graviton_body`, `parasite`, `shroud`,
   `shroud_edge`. They await Q0080's review rounds like every look.
9. **`area_link_gpu_tests.rs` stages its WP10 looks only** (`STAGED_LOOKS`: storm, cloud, Abduct's tongue): it copied
   every area and tether ability a shipped block names onto one caster, so the new blocks would have queued casts behind
   a channel and run its tongue measures on the beam.
10. **GPU captures** (`client/tests/control_spells_gpu_tests.rs`, class `Gpu` in `suites.ron`): an ignored parent run
    with `SPACE_SCUFFLE_CONTROL_SPELLS_OUT` set, one child through `gpu_run` (the harness holds the GPU lock), three
    scenes on open ground with the abilities copied onto a presentable ground type (the shipped casters have no media).
    The child asserts the lifted record is drawn the lift's height above `ground_z`, the controlled record is the
    viewer's with the flag, and the cloud is presented; captures `lifted.png`, `controlled.png`, `shroud.png`.

## As built

Built on branch `spells-build`, 2026-12-09 to 2026-12-10, from `main` `b7faf1cd`; `origin/main` `351f8af7`
(`kprime-land`, schema 84) merged at `d82da438`. Evidence:
[`docs/evidence/2026-12-08-control-spells.md`](../evidence/2026-12-08-control-spells.md).

| WP | Commit | What |
|---|---|---|
| WP0 | `fe76dcdd` | Verify items V-1 to V-10 settled (all at their defaults), the censuses begun, B-324 to B-327 filed; Amendment 1 (schema 85, `CancelChannel` tag 32) |
| WP1 | `0f679ae3`, `6db82c58`, `d5c18bf9` | Channels, `UnitOrder::CancelChannel`, `PlayerView::channel_states`, the schema; Amendment 2 |
| WP2 | `e5ce8d3c`, `5fb9f77a`, `8579743a` | The D-4 census (S-3 fired; Horizon Amendment 36, D-H18), the combat plane and Graviton Beam; Amendment 3 |
| WP3 | `faa2a2e2`, `ac7bf67e` | Control transfer and Neural Parasite, innate statuses; Amendment 4 |
| WP4 | `ab22c34b`, `19dc7d5b` | Microbial Shroud; Amendment 5 |
| — | `d82da438`, `9e8cc0b6` | `origin/main` merged; goldens and pins re-recorded at schema 85 (evidence §4) |
| WP5 | `d6894007`, `fc1db444` | Channel links, `Lifted`/`Controlled`, the client lift, selection pruning, Cancel, feed lines, five looks, three GPU captures; Amendment 6 |
| WP6 | this commit | `DESIGN.md` (Abilities row, B-70 fixed, B-69 narrowed), plan `2026-11-05-sc2-deviation-fixes` A31.10 note, the index row, this section, evidence §9 |

Measured so far: goldens native and `wasm32-wasip1`, debug and release, green at schema 85 after the re-record; every
latency probe (WP1 to WP4) reproduced every golden and pin with the new hashed fields unhashed, so no golden or pinned
world moves in behaviour (S-1, S-2 hold there). **Pending:** the heavy records of §8 (matrix at the seeds of record,
harness seeds 1 to 1,000 × 14 families, the throughput bench rows) through `~/scratch/spells-build/RUN.sh` against
`351f8af7`, which must show matrix and harness byte-identical and the bench within noise (S-1, S-6), and the package
gate. The index row moves to `Done` when both are green. B-326 stays open and B-327 open as the interim; B-324 and B-325
are kept minor deviations.
