# Blueprint: The Autocast Switch — one player toggle for every automatic ability (B-94)

This plan settles bug B-94 of the register ("Charge's autocast cannot be switched off; the game's is a player toggle,
on by default") and the open end that plan
[`2026-12-02-morphs-larva-warpin-power`](2026-12-02-morphs-larva-warpin-power.md) left in AB6-6 and in the comment on
`Entity::auto_morph_disabled` ("never cleared (the autocast toggle is out of scope)"). It adds one general mechanic,
StarCraft II 5.0.14's ability `Flags AutoCast` (the player may switch the ability's automatic use on and off) and
`Flags AutoCastOn` (it is on when the unit is created), as catalog data on the archetype, one hashed per-unit switch
word, one instant `PlayerCommand`, a `PlayerView` list, and a right click on the command card.

It covers every 5.0.14 autocast ability that has a modelled analogue in our catalog (census in §2.3): the Zealot's
**Charge** (`psi_grey`'s attack dash) and the Gateway's **Transform to Warp Gate** (`warp_gate_dome`'s automatic
morph into `phase_gate_dome`). The Carrier's interceptor auto-build already has its own switch
(`UnitOrder::SetHangarAutoBuild`, plan [`2026-12-01-death-spawns-and-hangar-commands`](2026-12-01-death-spawns-and-hangar-commands.md)
D-7); this plan leaves its simulation alone and only gives its card entry the same right click (D-9, F-1).

A full plan is required (charter §6): it adds a player command, adds hashed state and bumps the checksum schema.

**Status of this document:** a stage 1 blueprint under charter §6, written on 2026-12-07 against `main` at
`50bd7b45` (checksum schema 78; B-283 and B-305 left it at 78). Code is read from that tree.
- Line numbers drift, so search for the quoted symbol.
- Claims not confirmed while planning are marked **verify**.
- Later decisions are appended as `## Amendment N (orchestrator, YYYY-MM-DD): <decision>`, numbered from 1.
- An `## As built` section follows the merge.

**Questions and standing rules.**

| Question or rule | State | Where in this plan |
|---|---|---|
| Charter §8: mechanics follow StarCraft II 5.0.14; an unnamed difference is a bug | Standing rule | §2, every D; B-307 (§13) |
| Charter §3.3: no hardcoded identities; mechanics are queried through capabilities read from data | Standing rule | D-1, D-2 (the switch names a capability kind, never a unit) |
| Q0002: scoping is the agent's call if written down | Standing rule | §13 |
| Q0061: implementation agents hand back after `cargo gate quick`; a verifier runs `cargo gate package` | Standing rule | §10 |
| Owner, 2026-11-20: no fitting to fixed seed sets; judge on principled properties | Followed: no tuned constant; every value is 5.0.14 data | §6, §7 |
| Q0052 (sanctioned deviations) | Read; nothing there touches autocast | — |
| Open questions in `docs/questions/open/` (0144, 0173, 0175, 0187, 0189, 0190) | Read 2026-12-07; none touches autocast, Charge or the Gateway morph | — |
| New owner question | None required: every choice here follows 5.0.14 data or is a recorded scoping call | §12 |

---

## 1. Summary

| Item | Today (`main` `50bd7b45`) | After this plan |
|---|---|---|
| Charge (`psi_grey`, `ArchetypeCapabilities::attack_dash`) | Always automatic once researched; no switch (B-94) | A per-unit switch, **on** at creation (5.0.14 `AutoCastOn`); off, the unit never dashes by itself (D-4) |
| Gateway → Warp Gate (`MorphSpec::autocast`) | Automatic; a finished back morph sets `Entity::auto_morph_disabled`, never cleared (AB6-6) | The same per-unit switch, **on** at creation; a finished back morph turns it off (as today), and the player may turn it on again (D-5) |
| Data | `MorphSpec::autocast: bool`; nothing on the attack dash | `ArchetypeCapabilities::autocasts: Vec<AutocastSpec>` (source, name, `on_at_creation`), at most 8; `MorphSpec::autocast` moves there (D-1) |
| Per-unit state | `Entity::auto_morph_disabled: bool` (hashed, schema 77) | `Entity::autocast: AutocastMask` (`u8`, one bit per declared autocast, hashed) replaces it (D-3) |
| Command | none | `UnitOrder::SetAutocast { ability: AutocastKey, on: bool }`, an instant game command (D-2, D-6) |
| View | none | `PlayerView::autocasts: Vec<AutocastView>` (D-7) |
| Client | Hangar auto-build and creep generation are separate card entries; no right click on the card | Right click on an entry whose ability is an autocast switches it; an autocast-only ability (Charge) gets its own entry; a lit border and "(auto)" show it on (D-8, D-9) |
| Checksum | Schema 78 | Schema **79** (provisional, the next free at merge): the mask replaces the bool; `UnitOrder` tag 28 (§5) |
| Shipped worlds | — | **No trace moves**: every unit starts with today's behaviour (both defaults are on, as today). Goldens and pinned checksums are re-recorded for the schema only, after a trace-identity probe (§7, S-1) |

---

## 2. What StarCraft II does

### 2.1 Sources

`SC2GameData` `5444e12f13`, layered core → liberty → libertymulti → swarm → swarmmulti → void → voidmulti →
balancemulti; local copies in `~/scratch/combat_wp3_data/<layer>/`. The census script is
`~/scratch/autocast-plan/census.py` (scratch, not committed). Secondary: the StarCraft Wiki and sc2mapster mirror in
`~/scratch/sc2-wiki/` (used for confirmation only; nothing is copied).

| # | Fact | Source |
|---|---|---|
| S1 | `Charge` is a `CAbilAugment` of `attack,Execute`, `Flags AutoCast 1` and `AutoCastOn 1`, cooldown 10, autocast validator `CasterNotHoldingPosition`, button `Requirements UseCharge`; `swarm` changes only its alignment | `liberty` AbilData:3825–3834 (AutoCast :3829, AutoCastOn :3830, Requirements :3827, validator :3834); `swarm` AbilData:473–475 |
| S2 | The Zealot carries `Charge` and shows it on its card at row 2, column 0 | `liberty` UnitData:3166 (Zealot), :3207 (`AbilArray Link="Charge"`), :3215 (`LayoutButtons Face="Charge"`) |
| S3 | A `CAbilAugment`'s autocast admits only visible enemies (`AutoCastFilters Visible;Player,Ally`) | `core` AbilData:140–147 (:146) |
| S4 | `UpgradeToWarpGate` (a `CAbilMorph` on the Gateway): `Flags AutoCast 1`, `AutoCastOn 1`, autocast validator `NotHaveUpgradeToWarpGateAutoCastDisabler` | `voidmulti` AbilData:1133–1138 (:1134, :1135, :1136); `balancemulti` AbilData:975–981 (:976, :977, :978); the morph itself `liberty` AbilData:3255–3279 |
| S5 | The Gateway carries it on its card (row 2, column 0) | `liberty` UnitData:4426 (`AbilArray`), :4438 (`LayoutButtons Face="UpgradeToWarpGate"`) |
| S6 | `MorphBackToGateway`'s `Finish` applies `UpgradeToWarpGateAutoCastDisabler` | `balancemulti` AbilData:594–601 (:597); `voidmulti` AbilData:703 |
| S7 | `UpgradeToWarpGateAutoCastDisabler` is a hidden buff of `Duration 2` (Normal s) whose `PeriodicEffect` is `UpgradeToWarpGateAutoCastOff`; its validator blocks the autocast while the buff is on the Gateway | `balancemulti` BehaviorData:490–496 (:493, :494); `voidmulti` BehaviorData:549–555; validator `balancemulti` ValidatorData:155–158, `voidmulti` ValidatorData:160–163 |
| S8 | `UpgradeToWarpGateAutoCastOff` is a `CEffectIssueOrder` on the caster for `UpgradeToWarpGate` with `CmdFlags SetAutoCast 1` (and no `SetAutoCastOn`) | `balancemulti` EffectData:796–802 (:800); `voidmulti` EffectData:914–921 (:918) |
| S9 | Secondary: an issue-order effect with "Set Auto Cast" switches the ability's autocast **off** and the player can switch it back on by hand; "Set Auto Cast On" would switch it on | sc2mapster mirror, `Data__Effects__Issue_Order.wikitext`:64–65 |
| S10 | Secondary: the Zealot's Charge is autocast by default and can be turned off | StarCraft Wiki mirror, `Zealot__StarCraft_II_.wikitext`:130 |
| S11 | Carrier `CarrierHangar` `InfoArray Ammo1` `Flags AutoBuild 1` (a switchable autocast), `AutoBuildOn 1` | `liberty` AbilData:2083–2098 (:2094); `voidmulti` AbilData:1296–1300 (:1298) |

### 2.2 The rules that follow

1. **An autocast is a per-unit switch.** `AutoCast` makes the switch exist; `AutoCastOn` sets it at creation. The
   switch belongs to the unit (S9: an effect issues it as an order to that unit; the player switches it back by
   hand), so it is per unit, not per player.
2. **Defaults:** Charge on (S1), Transform to Warp Gate on (S4).
3. **Switched off, the ability is never used by itself.** Every other rule of the ability stays: Charge's window,
   cooldown and hold-position validator (S1), and the Gateway's research requirement and idle test. A manual use is
   not affected: a Gateway with its autocast off still morphs when ordered (as today, `MorphSpec::requires_upgrades`).
4. **A finished back morph switches the Gateway's autocast off** (S6 to S8), and the player may switch it on again
   (S9). Why 5.0.14 needs the disabler at all is itself evidence for D-3's rebind rule: a Gateway that a Warp Gate
   becomes again would otherwise have its autocast at its default, on, and morph straight back.
5. **The 2-second window.** For 2 Normal s after the back morph (35.714 ticks, 36 updates) the disabler's validator
   blocks the autocast and its periodic effect switches it off. How often the periodic effect runs is an engine
   default the data do not set (**verify**). This plan models the net effect (off at the finish) and records the
   window as a minor deviation (D-5, B-307).
6. **Switching off does not stop what already runs:** a `Charging` buff already applied keeps running until the
   weapon fires or it expires (the switch gates only the autocast, S1); a morph job already queued keeps running.

### 2.3 Census: every 5.0.14 autocast ability against our catalog

Every `CAbil*` with `Flags AutoCast` in any layer, with the unit that carries it in 5.0.14 (`AbilArray`, last layer
wins) and our analogue. "Default" is `AutoCastOn`.

| 5.0.14 ability | Carrier (5.0.14) | Default | Our analogue | Disposition |
|---|---|---|---|---|
| `Charge` (S1) | Zealot | on | `psi_grey` `attack_dash` | **In scope** (D-4) |
| `UpgradeToWarpGate` (S4) | Gateway | on | `warp_gate_dome` morph into `phase_gate_dome` | **In scope** (D-5) |
| `CarrierHangar` `AutoBuild` (S11) | Carrier | on | `mothership_carrier` `hangar` | Already switchable (`SetHangarAutoBuild`); simulation unchanged, client right click only (D-9, F-1) |
| `MedivacHeal` (`liberty` AbilData:1272–1300, AutoCast :1281, On :1282) | Medivac (`liberty` UnitData:5475, :5487) | on | `repair_shuttle` | Heal not modelled (B-69); the heal plan declares `on_at_creation: true` through D-1's `Ability` source (F-2) |
| `Repair` (`liberty` AbilData:1136–1163, AutoCast :1142, no AutoCastOn) | SCV (`liberty` UnitData:4763, :4772) | **off** | `welder_drone` | Repair not modelled (B-69); off by default when it lands (F-2) |
| `ShieldBatteryRechargeEx5` (`voidmulti` AbilData:881–902, :883, :884; `balancemulti` :737–740) | Shield Battery (`voidmulti` UnitData:1556; `balancemulti` :1462) | on | `harmonic_recharge_dome` | Restore not modelled (its row has `abilities: []`); F-2 |
| `ImmortalOverload` (`voidmulti` AbilData:585–591, :586, :587) | **none**: the Immortal's `AbilArray` never links it; its card button (`voidmulti` UnitData:778) keeps the `Passive` type of the slot it overrides (`liberty` UnitData:10772) and shows the `BarrierDamageResponse` behaviour | — | `void_goliath` `barrier` | No switch in 5.0.14: the Barrier is a behaviour chain (plan `2026-11-05-sc2-deviation-fixes` Amendment 19). Nothing to do |
| `Corruption` (`voidmulti` AbilData:285–288) | none in 5.0.14: the Corruptor's slot 0 is `CausticSpray` (`voidmulti` UnitData:263–266; `liberty` :11243 was `Corruption`) | — | `sky_leviathan` | Not a 5.0.14 ability |
| `SapStructure` (`liberty` AbilData:915–928, AutoCast :919, off) | none in 5.0.14: the Baneling's building attack is `VolatileBurstBuilding`, a `CAbilBehavior` with `Flags Toggle` (Enable / Disable Building Attack; `libertymulti` AbilData:269–283; card `voidmulti` UnitData:2162–2167) | — | `volatile_tick` | Not an autocast but a behaviour toggle, the family of `SetCreepGeneration`. Our Baneling acquires structures by itself, which 5.0.14's does only with the toggle on: **B-306** (new), own plan (F-3) |
| `BurrowBanelingUp`, `BurrowHydraliskUp`, `BurrowRoachUp`, `BurrowZerglingUp`, `BurrowQueenUp`, `BurrowUltraliskUp`, `BurrowInfestorTerranUp` (`liberty` AbilData:2578, 2665, 2711, 2758, 2999, 3210, 2804), `BurrowRavagerUp` (`void` :360) | the burrowed forms of those units | off | none: no analogue burrows those units (B-38, B-69). The burrowing analogues (`burrow_scorpion`'s `BurrowLurkerMPUp`, `swarm` AbilData:1675; the Infestor's `BurrowInfestorUp`, `liberty` :3087) carry no `AutoCast` flag | F-4 (a future `Mode` source) |
| `LockOn` (`voidmulti` AbilData:654–668: **AutoCast 0**, AutoCastOn 0) | Cyclone | — | none | Not an autocast in 5.0.14 |
| `WidowMineAttack` (`swarm` :1504–1520), `SwarmHostSpawnLocusts` (`swarm` :684–694), `RavenRepairDroneHeal` (`voidmulti` :1497–1502), `OracleStasisTrapActivate` (`void` :1542–1552) | Widow Mine, Swarm Host, Raven's Repair Drone, Stasis Ward | on | none | No analogue |
| `MULERepair` (`liberty` :507–521) | MULE (`liberty` UnitData:1980) | off | none (no MULE) | No analogue |
| `TornadoMissile`, `LocustTrain`, `SpawnInfestedTerran`, `PulsarBeam`, `PulsarCannon`, `Siphon`, `BypassArmor`, `DefilerMPUnburrow`, `LockOnAir`, `NexusShieldRecharge`, `NexusShieldOvercharge`, `ShieldBatteryRechargeChanneled` | campaign or superseded; no 5.0.14 melee unit's last-layer `AbilArray` links them (**verify** for the last three) | — | none | No analogue |
| `Shatter`, `HerdInteract`, `TowerCapture`, `CritterFlee`, `PickupScrap*`, `PickupPallet*`, `XelNagaHealingShrine`, `MassiveKnockover` | Force Field, critters, Xel'Naga Tower, map pickups | — | none | Neutral or map entities, no player switch |

`ButtonData` is not among the local copies; the card layouts above (`UnitData` `CardLayouts`) stand in for it.

---

## 3. Diagnosis (on `main` `50bd7b45`, read from the code)

- **Charge.** `SimWorld::attack_dash_ready` (`world/attack_dash.rs`) starts a dash whenever the window holds and the
  `attack_dash` ability is unlocked; nothing per unit can stop it. The module doc already cites `AutoCastOn` (S1).
- **Warp Gate.** `note_auto_morph` (`world/upkeep.rs`) skips a structure with `Entity::auto_morph_disabled()`; the
  flag is set by the back morph's finish (`production/morph.rs`, `entity.auto_morph_disabled |= disables_autocast`),
  kept across archetype switches and never cleared. `MorphSpec::autocast` (`sim_types/src/morph.rs`) marks the
  automatic morph; `catalog/morphs.rs` validates it (structure, queue job, not a back morph).
- **Precedents.** Two switches exist, each with its own instant order: `SetHangarAutoBuild` (hashed in
  `HangarState::auto_build`) and `SetCreepGeneration` (hashed in `Entity::generating_creep`). Both are admitted by
  `admit_game_command` (`economy/mod.rs`) after `validate_selection`, visit recipients in ascending id, ignore Shift
  and never enter a queue. This plan follows that path exactly (D-6).
- **Client.** The card is egui (`battle_hud/panels.rs` draws, `card.rs` derives, `actions.rs` applies). Slots react
  to a primary click and a key; nothing reads a secondary click. The command panel lies outside the world's hit
  rectangle (`HudGeometry`), so a click on it never reaches `battle_input::right_presses`.

---

## 4. Design decisions

### D-1. The data: one list of autocasts per archetype

```rust
/// One ability of this archetype the unit may use by itself, behind a per-unit switch the player
/// toggles (5.0.14 `Flags AutoCast`; plan `2026-12-07-autocast-toggle` D-1). Catalog data, not hashed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AutocastSpec {
    /// The capability whose automatic use the switch gates.
    pub source: AutocastSource,
    /// The command card's name for the ability (StarCraft II's button name), display data only.
    pub name: String,
    /// Whether the switch is on when the unit is created (5.0.14 `Flags AutoCastOn`).
    pub on_at_creation: bool,
}

/// The capability an autocast gates, as authored (RON). Resolved once at load into [`AutocastKey`].
pub enum AutocastSource {
    /// The archetype's `attack_dash` capability (5.0.14 `Charge`).
    AttackDash,
    /// The archetype's queued morph into the archetype with this slug (5.0.14 `UpgradeToWarpGate`).
    Morph(String),
}

/// An autocast's identity in commands, state and views: a capability kind, never a unit identity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum AutocastKey {
    AttackDash,
    Morph { into: UnitTypeId },
}
```

- `ArchetypeCapabilities::autocasts: Vec<AutocastSpec>` (`#[serde(default)]`), resolved at load into a
  `UnitArchetype` table of `(AutocastKey, on_at_creation)` in authored order (the switch word's bit order, D-3).
  Units author it under `capabilities`; structures author it beside `morphs` on the row, which the structure loader
  maps into the capabilities as it maps `morphs` (**verify** the loader's shape).
- `MorphSpec::autocast: bool` is **removed**: the automatic morph is now the one an `AutocastSource::Morph` names.
  One place says "this ability is automatic", whatever the capability.
- **Validation** (typed `CatalogError` variants, new file `catalog/autocasts.rs`):
  - at most 8 entries (the mask is a `u8`); no two with the same source; `name` not empty;
  - `AttackDash` requires `capabilities.attack_dash`;
  - `Morph(slug)` requires a morph into `slug` on this archetype that is a queue job (`queue: true`), is not a
    `back_morph`, on a structure (today's `morphs.autocast` checks move here, with their tests).
- **Future sources** (F-2, F-4) add a variant (`Ability(index)`, `Mode(name)`) and a validation arm; no command,
  state or view changes.
- **Why not a field on each capability.** `AttackDashSpec` and `MorphSpec` would each need a name and a default, and
  the command, the mask and the card would need one path per capability. A single list is the archetype's autocast
  buttons, as 5.0.14's `AutoCast` flag sits on abilities of every class.

### D-2. The command

```rust
/// Switch the autocast `ability` of each selected unit that declares it on or off (5.0.14's right
/// click on an autocast button; plan `2026-12-07-autocast-toggle` D-2, D-6). An instant command: it
/// never enters an order queue, cancels no order, and Shift is ignored.
SetAutocast {
    /// Which autocast.
    ability: AutocastKey,
    /// On or off.
    on: bool,
},
```

The command carries the target state, not "toggle", so it is idempotent and a replay reads the same whatever the
units' states were; the client computes it (D-8). A mixed selection is fine: every recipient whose archetype declares
`ability` takes it, the rest are skipped, as the hangar commands do.

### D-3. The state: one hashed switch word per unit

- `Entity::autocast: AutocastMask` (a `u8` newtype; bit `i` is the archetype's `i`-th autocast, on when set). It
  **replaces** `Entity::auto_morph_disabled`.
- **Creation:** every entity is created with the mask of its archetype's `on_at_creation` bits (spawn, construction
  foundation, training, warp-in, hatch, death spawn, scenario placement; all go through `Entity::new` or its
  constructors, **verify** the list). Bits at or beyond the archetype's count are zero (invariant, debug-checked).
- **Archetype switch** (`Entity::rebind_archetype`, a morph's finish): the new mask takes, for each autocast of the
  target archetype, the source's bit when the source declares the same `AutocastKey`, else the target's
  `on_at_creation`. Rule 4 of §2.2 is the evidence: a Gateway a Warp Gate becomes again starts at its default unless
  something switches it off.
- **Back morph** (`production/morph.rs`): after the rebind, a finished declared reverse (`MorphSpec::back_morph`)
  clears, on the target, the bit of the `AutocastKey::Morph { into: source }` it reverses, if the target declares it
  (rule 4; S6 to S8). This is today's `auto_morph_disabled |= disables_autocast`, keyed by data.
- `AutocastMask` offers `is_on(index)`, `with(index, on)`, `at_creation(&[...])` and `rebind(from, to)`; it lives in
  `sim_types` (no engine dependency) beside `AutocastKey`.

### D-4. Charge reads its switch (B-94)

`attack_dash_ready` gains one condition: the unit's autocast bit for `AutocastKey::AttackDash` is on. An archetype
with `attack_dash` but no `AttackDash` autocast never dashes by itself (no manual Charge exists yet, F-5); validation
does not require the entry, so a future capability without a switch stays expressible, but the shipped row carries
it (P-12). Switching off neither ends a running dash nor touches its cooldown (rule 6).

### D-5. The Gateway morph reads its switch

`note_auto_morph` replaces `entity.auto_morph_disabled()` and `morph.autocast` with: the first morph of the
archetype named by an `AutocastSource::Morph` whose bit is on and whose `requires_upgrades` the owner meets. A manual
`UnitOrder::Morph` ignores the switch (rule 3). The 2-second disabler window (rule 5) is not modelled: a player who
switches the autocast on within 36 ticks of a back morph's finish gets it at once, where 5.0.14 would block it for
the rest of the window or switch it off again. Recorded as **B-307**, a minor deviation kept (§13); modelling it
needs a hashed timer per Gateway (stop rule S-4 if it turns out to be needed).

### D-6. Admission and the tick

- `route_command` sends `SetAutocast` to `admit_game_command`, which calls a new
  `SimWorld::admit_autocast_command(player, recipients, key, on)` in `world/autocast.rs`, after the shared checks of
  the match state and the selection (`validate_selection`: invalid player, empty selection, missing, foreign, dead
  or loaded recipient).
- Recipients are sorted and deduplicated (the hangar's PERFORMANCE RATIONALE applies: one small allocation per
  command, never per tick), visited in ascending id; each **completed** recipient whose archetype declares `key`
  takes `on`. A morphing structure takes it too (the switch acts only when the structure is idle).
- **Receipt:** `GameCommandReceipt::Accepted { recipients }` counting the units that declare the key, including
  those already in the state (idempotent). **Refusal:** `GameCommandError::Autocast(AutocastRejection::NoAutocast)`
  when no completed recipient declares it. Research is not checked: the switch is the unit's, and the client locks
  the entry until the research (D-8).
- **Tick order:** commands are processed before production and upkeep (`update_production_and_buffs`, where the
  automatic morph is noted) and before `trigger_attack_dashes`, so a switch given for tick T acts on tick T.
- `Entity::order_kind`-style classifiers and the client's admission mirror (`battle_pipeline/commands.rs`, the arms
  beside `SetCreepGeneration`) gain the arm; the compiler lists every exhaustive match on `UnitOrder`.

### D-7. What is published

`PlayerView::autocasts: Vec<AutocastView>` (`#[serde(default, skip_serializing_if = "Vec::is_empty")]`):
`AutocastView { entity, on: AutocastMask }` for each of the viewer's living, completed, uncarried units whose
archetype declares at least one autocast, sorted by entity, filled into the retained buffer by
`record_autocasts` beside `record_creep_generation`. Never another player's. A record whose units declare none keeps
its serialized bytes.

### D-8. The command card

- **Right click.** `CardSlot` gains `secondary: Option<CardAction>` and `autocast: Option<bool>` (the state shown).
  `panels.rs` records `response.secondary_clicked()` into `HudIntent` as the slot's secondary action; `actions.rs`
  applies it like a primary one. A locked slot issues nothing by either button (the card's D-8 invariant is kept), so
  an autocast cannot be pre-set before its research; the tooltip names the lock.
- **Which slots.** For each `AutocastKey` the selection's archetypes declare (union, D-7 of the card):
  - `Morph { into }`: the existing morph entry gains the secondary action and the state; its primary stays the
    morph.
  - `AttackDash`: a new entry named by the spec's `name`, after the cast entries, locked `NeedsResearch` while the
    `attack_dash` ability is locked (as the overclock entry reads its unlock). Its primary action is the switch too,
    since no manual Charge exists (F-5); its key fires the primary, as every key does.
- **State and target.** `on` shown = every selected unit declaring the key has it on (`PlayerView::autocasts`); the
  action sends `SetAutocast { ability, on: !shown }` to the whole selection, as the hangar switch does.
- **Look.** An autocast that is on draws the slot with the accent stroke and "(auto)" after its caption; text is
  cached in `SlotText` and rewritten only when the slot changes (the card's no-allocation invariant).
- **Feed.** `battle_pipeline/status.rs` gains the sentence for `AutocastRejection::NoAutocast`.

### D-9. The Carrier's entry (client only)

The "Build interceptor" entry gains the secondary action `SetHangarAutoBuild { enabled: !all_on }` and the autocast
look, which is the 5.0.14 convention for `AutoBuild` (S11). The separate "Auto-build: On/Off" entry stays, so no
existing card test or key moves (F-1).

---

## 5. Determinism and checksum

- **Integer state only:** a `u8` per entity; no float, C7 unchanged.
- **Schema 79** (provisional, the next free at merge; 78 is the larva and half-unit supply schema on `main`):
  - `Entity::autocast` (one `u8`) replaces `auto_morph_disabled` (one `bool`) at the same position in the entity's
    field list (`checksum/encoding.rs`, after `warp_charge`);
  - `UnitOrder` tag 28, `SetAutocast`: the key's tag (0 `AttackDash`; 1 `Morph`, then the target `UnitTypeId`) and
    the `bool`. The order never enters a queue, but the encoding is total, as tag 24 (`SetCreepGeneration`) is.
  - The doc comment of `CHECKSUM_SCHEMA_VERSION` gains the schema 79 paragraph.
- **Order independence:** admission visits ascending ids and writes only each recipient's own mask. The movement
  order rotation probe gives identical checksums for offsets 0, 1 and 7 on every test world of §6.
- **Goldens.** The bytes change (a `u8` for a `bool`), the trace must not. Before re-recording, WP1 runs the
  **trace-identity probe** (§7): a scratch-only build whose encoding writes the legacy `bool` (true exactly when a
  back morph has switched an automatic morph off, which no shipped world does) and schema 78 must reproduce every
  golden checkpoint and pinned checksum byte for byte. Then `golden_replay.ron`, `golden_replay_orders.ron`, the
  sandbox constant (`sim_fixtures`) and the pinned Horizon checksums (`horizon_pocket_tests`, `horizon_wp21_tests`,
  `horizon_wp23_tests`, and any other pinned checksum the gate reports) are re-recorded **for the schema only**, on
  native debug and release and `wasm32-wasip1` debug and release (the determinism jobs).
- **Throughput:** one bit test per dash candidate and per idle structure noted for an automatic morph. No row of the
  release benchmark can move measurably; WP1 reports the `64x64, 400` row.
- **wasm / dependencies:** none new.

---

## 6. Acceptance: principled properties (fixed before implementation)

Worlds are constructed with the shipped catalog unless stated; "Zealot analogue" and "Gateway analogue" are the
shipped rows, used only in P-12 to P-14 and in the measured rows. P-1 to P-11 use scratch archetypes (an attack
dasher and a structure with a queued autocast morph and its reverse), built with the `grant` pattern of
`spellcaster_pipeline_tests.rs`, so no property but the data ones names a unit.

| # | Property | Test |
|---|---|---|
| P-1 | Creation: every unit's mask equals its archetype's `on_at_creation` bits, for each creation path of D-3 | `autocast_tests::units_start_with_their_archetypes_defaults` |
| P-2 | Off: a dasher ordered to attack a visible enemy through the dash window never dashes while off (every tick's speed equals its base speed), on the same scripted approach on which the default dashes | `…::a_dasher_switched_off_never_dashes` |
| P-3 | Off then on: the dash starts on the first tick the window holds after the switch (the switch tick itself if the window holds then) | `…::switching_on_dashes_at_the_next_window` |
| P-4 | Switching off during a dash ends nothing: the buff lasts as without the switch, and the cooldown counts the same | `…::switching_off_does_not_end_a_running_dash` |
| P-5 | Morph off: an idle, powered, researched structure stays itself for 1,000 ticks; a manual `Morph` is admitted and runs; on again, it queues the morph in that tick's upkeep | `…::an_automatic_morph_waits_for_its_switch` |
| P-6 | Back morph: its finish leaves the reversed morph's bit off (today's `warp_in_tests` case, re-keyed); `SetAutocast` on turns it on and the structure morphs again | `…::a_back_morph_switches_off_and_the_player_switches_on` (replaces AB6-6) |
| P-7 | Rebind: keys declared by both archetypes keep their bit; others take the target's default; bits beyond the target's count are zero | `sim_types` unit test of `AutocastMask::rebind`; `entity::rebind_tests` |
| P-8 | Admission: a mixed selection switches exactly the completed recipients declaring the key, in ascending id, each once (a selection listed in reverse and with duplicates gives the same world); the receipt counts them; none declaring it → `NoAutocast`; foreign, dead, loaded → the shared refusals; the order queue and current order of every recipient are untouched; `queue: true` behaves as `false` | `…::admission_switches_only_declaring_units` and siblings |
| P-9 | Same tick: a switch given for tick T acts on T's dash and automatic morph | `…::a_switch_acts_in_its_own_tick` |
| P-10 | Checksum: two worlds differing only in one bit of one mask differ in checksum; tag 28 digests differ for both keys and both states; schema 79 | `checksum/encoding.rs` unit tests |
| P-11 | Validation: more than 8 entries, a duplicate source, an empty name, `AttackDash` without the capability, `Morph` naming no morph, a non-queue morph, a back morph, or a mobile unit's morph are each refused with their typed error | `catalog/autocasts.rs` unit tests |
| P-12 | Shipped data: the Zealot analogue declares `(AttackDash, "Charge", on)` and the Gateway analogue `(Morph("phase_gate_dome"), "Transform to Warp Gate", on)`, with the §2.1 citations; no other row declares one | `catalog_reference_values_tests::autocasts_follow_starcraft` |
| P-13 | Runtime data (charter §3.3, C6): an edited `units.ron` whose Charge row has `on_at_creation: false` loads in the same binary, and in a world built from it a researched Zealot analogue does not dash until `SetAutocast` on | `runtime_catalog_tests::an_edited_autocast_default_changes_the_dash` |
| P-14 | Shipped behaviour: `attack_dash_tests` and `warp_in_tests` pass unchanged except for the re-keyed back-morph assertion (P-6) | existing files |
| P-15 | View: `PlayerView::autocasts` lists exactly the viewer's living, completed, uncarried declaring units with their masks, sorted; never an enemy's; empty and skipped in a world without such units (a serialized view of a world without them is byte-identical to the base) | `player_view` tests in `autocast_tests` |
| P-16 | Determinism: identical checksums for movement order rotations 0, 1 and 7 on the worlds of P-2 to P-6 | each test |
| P-17 (measured) | Every shipped world is trace-identical to the base: the trace-identity probe (§5) reproduces every golden checkpoint and pinned checksum at schema 78; the matchup matrix at its seeds of record gives the same winner, survivors and end tick for every battle; harness seeds 1 to 1,000 give the same family digests | WP1 evidence |

**Client (WP2), in `card.rs` and `actions.rs` unit tests:**

| # | Property |
|---|---|
| C-1 | A selection of a researched Zealot analogue shows a Charge entry with "(auto)" and the accent; its primary and secondary action are `SetAutocast { AttackDash, on: false }`; unresearched, it is locked `NeedsResearch` and neither click issues anything |
| C-2 | A mixed selection where one unit is off shows the entry off and sends `on: true` to the whole selection |
| C-3 | A Gateway analogue's morph entry keeps its primary `Morph`, gains the secondary `SetAutocast { Morph { into }, on: !shown }`, and shows the state |
| C-4 | The Carrier's build entry gains the secondary `SetHangarAutoBuild { enabled: !all_on }`; the existing hangar tests (`hc11` and siblings) pass unchanged |
| C-5 | A secondary click is recorded from the panel, applied once, and never reaches the world's right-press reader (no smart command is issued for that frame) |
| C-6 | Deriving the card stays allocation-free once warm with autocast entries present (`sync_steady_state_tests` subject; the card's own warm-derive test) |
| C-7 | Every `AutocastRejection` has a feed sentence (the existing exhaustive status test) |

---

## 7. Worlds that move (expected)

- **Traces: none.** Both shipped autocasts default on, which is today's behaviour; no shipped scenario, fixture or
  golden script issues `SetAutocast` or finishes a Gateway back morph. The only state change on a shipped world is
  the encoding of the mask.
- **Battles:** no winner, survivor or end tick can change (P-17).
- **Goldens:** re-recorded **for the schema only** (78 → 79), after the probe of §5 proves the trace unchanged.
- **Client views:** a view with a Zealot or Gateway analogue gains `autocasts`; any pinned serialized view that holds
  one changes by that list only (**verify**: no such pin is known).
- **No fitting.** There is no constant to tune; every bar is byte identity of the trace or a property.

---

## 8. Stop rules (fixed in advance)

| # | Condition | Action |
|---|---|---|
| S-1 | The trace-identity probe differs from any schema-78 golden checkpoint or pinned checksum, or a matrix battle or harness family differs | Stop; report the first difference with its trace. The plan predicts none |
| S-2 | A dasher with its switch off dashes, or one with it on fails to dash where the base did | Stop |
| S-3 | A structure with its switch off morphs by itself, or a manual morph is refused because of the switch | Stop |
| S-4 | Any cross-tick state beyond the mask is needed (for example the 2-second window, B-307) | Stop; amend the plan (the schema stays the one next free) |
| S-5 | A determinism difference between the four builds or between movement order rotations | Stop |
| S-6 | Throughput below the release benchmark's bar on any row | Stop; report the row |
| S-7 | A right click on the card also reaches the world (a smart command, a selection change) | Stop |
| S-8 | Any production code names a unit, structure or ability identity to decide an autocast (C5) | Stop; the rule must read `AutocastSource` |

---

## 9. Client consequences

D-8 and D-9. No new asset, flipbook or shader; the accent stroke is the card's existing selection colour. The
`skirmish_match_tests` subject (a skirmish won through input alone) is unaffected: it issues no switch.

---

## 10. Work packages (commit order)

Base: `main` at or after `50bd7b45`. WP1 touches `world/upkeep.rs`, `production/morph.rs` and `entity.rs`, which
the morphs plan's follow-ups also touch; the orchestrator checks that no other package edits them while WP1 runs.
Each implementation package hands back after `cargo gate quick` and the tests it changed; a verifier runs
`cargo gate package` on the final tree (Q0061). Builds use `CARGO_TARGET_DIR=/home/spacescuffle/cargo-target/<worktree>`.

### WP0: records and base (XS; docs and scratch)

- `DESIGN.md` §4: B-94's row points to this plan. Register two rows, numbers provisional (the next free at merge):
  - **B-306:** "The Baneling analogue (`volatile_tick`) acquires structures by itself. 5.0.14's Baneling acquires
    with `VolatileBurst`, whose `AcquireFilters` exclude `Structure` (`liberty` WeaponData:474); its structure
    weapon `VolatileBurstBuilding` is enabled only while the player's Enable Building Attack toggle is on (a
    `CAbilBehavior` with `Flags Toggle`, `libertymulti` AbilData:269–283; behaviour `void` BehaviorData:590–595;
    `void` WeaponData:198–203; card `voidmulti` UnitData:2162–2167), off at creation. What an explicit attack on a
    structure deals with the toggle off is not yet read (**verify**)." Owner: an own plan (F-3).
  - **B-307:** "After a Warp Gate analogue morphs back, a player may switch the Gateway analogue's automatic morph
    on at once; 5.0.14's `UpgradeToWarpGateAutoCastDisabler` blocks it for 2 Normal s (36 ticks) and its periodic
    order switches it off again (S7, S8; the period is an engine default, **verify**)." Minor deviation, kept
    (D-5).
- Base records in `~/scratch/autocast/` on `main`: the matrix results at their seeds of record and the harness
  family digests for seeds 1 to 1,000 (P-17).

### WP1: the switch (M; `sim_types`, `sim_core`, data; B-94)

Two commits:

1. **Data, state, readers and schema 79.** D-1 (types, loader, validation, data rows for `psi_grey` and
   `warp_gate_dome`, `MorphSpec::autocast` removed and its checks moved), D-3 (mask, creation, rebind, back morph),
   D-4, D-5, the `UnitOrder::SetAutocast` variant with its encoding (admission still answers `UnsupportedOrder`), §5.
   Before re-recording: the trace-identity probe (scratch only, never committed) and P-17's comparison against WP0.
   Then the goldens and pinned checksums for the schema. Tests: P-1 to P-7, P-10 to P-14, P-16.
2. **Admission and the view.** D-6, D-7, `AutocastRejection` and its feed sentence (the client's `status.rs`
   arm, so the workspace builds). Tests: P-8, P-9, P-15.

Gate catalog: a new path rule "autocast" in `crates/gate/suites.ron` (paths `crates/sim_types/src/autocast.rs`,
`crates/sim_core/src/catalog/autocasts.rs`, `crates/sim_core/src/world/autocast.rs`; targets
`sim_core/autocast_tests`, `sim_core/attack_dash_tests`, `sim_core/warp_in_tests`,
`sim_core/runtime_catalog_tests`, `client/lib`), and `sim_core/autocast_tests` added to the "morph model" rule's
targets.

### WP2: the card (S; `client`)

D-8, D-9. Tests C-1 to C-7. No simulation file changes.

### WP3: bookkeeping (XS; docs)

- `DESIGN.md`: B-94 **fixed** (commits, evidence); the "Abilities and spells" or "Production and research"
  subsystem row gains one clause (autocasts are per-unit switches from data); B-306 and B-307 as registered.
- Pointers: plan `2026-12-02-morphs-larva-warpin-power` AB6-6 and D-11 → this plan; plan
  `2026-12-01-death-spawns-and-hangar-commands` D-7 → D-9 here.
- This plan's `## As built`; `docs/plans/README.md` row → `Done`.
- Evidence file `docs/evidence/2026-12-07-autocast-toggle.md`: the census (§2.3) with the script's output, the
  probe's result, P-17's comparison.

---

## 11. File ownership

| File | WP | Change |
|---|---|---|
| `crates/sim_types/src/autocast.rs` (new), `lib.rs`, `commands.rs` (`ArchetypeCapabilities::autocasts`, `UnitOrder::SetAutocast`), `morph.rs` (`autocast` removed), `player_view.rs` (`AutocastView`) | 1 | D-1, D-2, D-3, D-7 |
| `crates/sim_core/src/catalog/autocasts.rs` (new), `catalog/morphs.rs`, `catalog/validation.rs`, the structure row loader | 1 | D-1 |
| `crates/sim_core/src/entity.rs` | 1 | D-3 (field, creation, rebind) |
| `crates/sim_core/src/world/attack_dash.rs`, `world/upkeep.rs`, `production/morph.rs` | 1 | D-4, D-5, D-3 back morph |
| `crates/sim_core/src/world/autocast.rs` (new), `world/commands.rs`, `economy/mod.rs` | 1 | D-6 |
| `crates/sim_core/src/player_view.rs` | 1 | D-7 |
| `crates/sim_core/src/checksum.rs`, `checksum/encoding.rs` | 1 | §5 |
| `assets/catalog/units.ron`, `assets/catalog/structures.ron` | 1 | D-1 data |
| `crates/sim_core/tests/autocast_tests.rs` (new), `runtime_catalog_tests.rs`, `catalog_reference_values_tests.rs`, `warp_in_tests.rs`, `morph_tests.rs` (literals), golden fixtures and pinned checksums | 1 | §6, §5 |
| `crates/gate/suites.ron` | 1 | path rule |
| `crates/client/src/battle_hud/card.rs`, `actions.rs`, `panels.rs`, `catalog.rs`, `model.rs`; `battle_pipeline/commands.rs`, `battle_pipeline/status.rs` | 1 (status arm), 2 | D-6 mirror, D-8, D-9 |
| `DESIGN.md`, this plan, `docs/plans/README.md`, evidence | 0, 3 | records |

---

## 12. Owner question

None required. The defaults are 5.0.14's (S1, S4); the right click is 5.0.14's convention; the two judgement calls
(Charge's entry switches on a left click too while no manual Charge exists; a locked entry cannot be pre-switched)
are scoping calls recorded in §13 and are easy to change in the client alone.

---

## 13. Out of scope and decisions recorded (Q0002)

| # | Item | Why | Brought back by |
|---|---|---|---|
| F-1 | Folding `SetHangarAutoBuild` and `HangarSpec::auto_build`/`auto_build_toggle` into `SetAutocast` | Same behaviour, a second replay-visible order and a schema change for no gain; the client already gives it the same right click (D-9) | A later cleanup plan; `AutocastSource::Hangar` would be the arm |
| F-2 | Medivac Heal (on), SCV Repair (off), Shield Battery restore (on) | The mechanics are not modelled (B-69; `harmonic_recharge_dome` has no ability) | The plan that models each adds an `AutocastSource::Ability(index)` entry with the §2.3 default |
| F-3 | The Baneling's Enable / Disable Building Attack | A `CAbilBehavior` toggle (weapon enable and acquire filters), not an autocast; B-306 | Its own plan, on the `SetCreepGeneration` pattern |
| F-4 | Autocast unburrow | No analogue of the 5.0.14 units that carry it burrows (B-38, B-69) | The burrow plan adds an `AutocastSource::Mode` entry |
| F-5 | Manual Charge (left click then target, `CAbilAugment` `Execute`) | No manual dash exists; until it does, Charge's entry switches on either click (D-8). UI only | A manual-Charge note; the entry's primary becomes a targeted mode |
| F-6 | The 2-second disabler window | Needs a hashed timer per Gateway for a rare case; B-307, minor deviation kept | S-4 if needed; otherwise its own note |
| D-r1 | The switch admits regardless of research; the card locks the entry until it | The switch is the unit's state; 5.0.14 hides the button behind its requirement (S1, S4) | — |
| D-r2 | An autocast-only entry and the morph entry share the card's position keys; no hotkey switches an autocast | 5.0.14 binds no key to the autocast toggle | — |

---

## 14. Risks

- **Rebind default (D-3).** If some future morph should keep a switch across archetypes that declare different
  keys, the rule resets it; the only shipped switch across a morph is the Gateway's, which rule 4 settles.
- **Pinned views.** A test that pins a serialized `PlayerView` with a Zealot or Gateway analogue changes (§7); it is
  re-pinned in WP1 with the reason, not tuned.
- **Mixed selections on the card.** Showing "on" only when all are on mirrors the hangar switch; a player may need
  two clicks on a mixed group. Accepted; 5.0.14 resolves it by the active subgroup, which the card does not model.

---

## 15. Material (scratch, not committed)

- `~/scratch/autocast-plan/census.py`: lists every `Flags AutoCast` / `AutoCastOn` by ability, class, layer and
  line (§2.3).
- `~/scratch/autocast/` (WP0, WP1): base records, the probe's build and its comparison.

---

## As built

Built on branch `autocast-build` from `main` `bc378b95` (schema 78; no schema had landed since planning, so this plan
takes **79**; the `UnitOrder` tag is **28**, the next free; the transport plan takes the one after). Register numbers
**B-306** and **B-307** were free and are registered (B-308 and B-309 stay reserved for plan
`2026-12-07-transport-unload-cadence`). [Evidence](../evidence/2026-12-07-autocast-toggle.md).

| WP | Commit | What |
|---|---|---|
| WP0 | `d182cde0` | B-94 points here; B-306, B-307 registered; base records in scratch |
| WP1 (1) | `ddfbf0e4` | D-1, D-3, D-4, D-5, §5: types, data, validation, switch word, readers, schema 79; probe, goldens and pins |
| WP1 (2) | `38f27260` | D-6, D-7: admission, `AutocastRejection`, `PlayerView::autocasts`, the feed's sentence, gate rule |
| WP2 | `62b750c3` | D-8, D-9: the card's right click, autocast entries, the look |
| WP3 | this commit | records |

No stop rule fired (evidence §5). Decisions taken while building, each recorded under Q0002:

- **D-1, resolution at use.** Keys are resolved through the catalog's slug index when read
  (`UnitCatalog::autocast_key`, `autocast_index`), not stored in a table at load: a catalog edited after load
  (`get_mut`, as tests grant capabilities) would leave a stored table stale, while the slug index rebuilds itself. The
  switch word is created and rebound from the authored lists alone (sources compare by capability, morph slugs without
  case), so the entity needs no catalog. Validation errors are one typed `CatalogError::InvalidAutocast { definition,
  entry, refusal: AutocastRefusal }`.
- **D-7, a lock mask in the view.** `AutocastView` also carries `locked: AutocastMask` (skipped when zero): the
  autocasts whose ability still needs research the viewer lacks (the attack dash's unlock; the morph's
  `requires_upgrades`). No other view field says whether the attack dash is researched, and D-8's lock needs it. The
  switch itself is never locked (D-r1).
- **D-9, the hangar's build entry** shows its switch by the selection stroke and the right click, without " (auto)" in
  its caption, so `hc11` and its siblings pass unchanged (C-4); the separate Auto-build entry names the state in words.
- **P-14.** The scratch dashers of `attack_dash_tests`, `structure_radius_tests` and `terrain_radius_tests` now
  declare their `AttackDash` autocast (on at creation): by D-4 an archetype without the entry never dashes by itself,
  and each scratch row is cloned from a shipped unit without one. No assertion changed. `morph_tests`' `strip_morphs` also drops morph autocasts, which name the morphs it strips.
- **Test placement.** `autocast_tests` needs the command, so P-1 to P-6 landed with the second WP1 commit; the first
  carried P-7, P-10 to P-12 and P-14. The gate rule "autocast" landed with `autocast_tests`.
- **Throughput.** `64x64, 400`: +0.084 % instructions per tick (callgrind), far inside S-6.
