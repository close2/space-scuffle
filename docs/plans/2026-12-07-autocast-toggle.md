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
| F-4 | Autocast unburrow | No analogue of the 5.0.14 units that carry it burrows (B-38, B-69); plan [`2026-12-08-zerg-burrow`](2026-12-08-zerg-burrow.md) built the burrows without it, registered as **B-343** | The burrow plan adds an `AutocastSource::Mode` entry |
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

---

## Amendment 1 (orchestrator, 2026-12-08): the Baneling analogue's Enable Building Attack switch (B-306)

Written on 2026-12-08 against `main` `68e77054` (checksum schema 80, `UnitOrder` tags to 29). It settles B-306,
which F-3 left to "an own plan on the `SetCreepGeneration` pattern", and the row's **verify** item.

### A1.1 Why an amendment and not a plan of its own

The 5.0.14 toggle (`CAbilBehavior VolatileBurstBuilding`, `Flags Toggle`) is not an `AutoCast` ability, but what it
does in the data is exactly rule 3 of §2.2: switched off, the unit never uses the capability **by itself** (its
weapon never acquires a structure), and a player's explicit use is unaffected (an attack order on a structure
detonates as before, A1.2 rule 3). The switch is per unit (each Baneling carries the ability and the behaviour), it
has a creation default (off), the player sets it for the selection (`Flags ToSelection`), and it lives across nothing
but the unit's own life. D-1 to D-3 already model such a switch, keyed by a capability kind: one more
`AutocastSource` variant, its reader, and a weapon field the reader lifts are the whole change. A separate order
(`SetCreepGeneration`'s pattern) would add a second hashed per-unit bool, a `UnitOrder` tag, a view list and a card
path that duplicate D-2, D-3, D-7 and D-8. F-3's "own plan" predates the built mask; this amendment supersedes it.

Consequences for the numbers the brief reserved: **no `UnitOrder` tag** is taken (30 stays free; the order is
`SetAutocast`, tag 28); **no per-entity field** is added (the switch is a bit of `Entity::autocast`); the schema
steps once, to **81 provisional** (the next free at merge), for one weapon field and one key tag (A1.5).

### A1.2 What StarCraft II 5.0.14 does

Sources as §2.1 (`SC2GameData` `5444e12f13`, layers in `~/scratch/combat_wp3_data/<layer>/`); the last layer that
sets a field wins.

| # | Fact | Source |
|---|---|---|
| B1 | `VolatileBurst` (the Baneling's unit weapon): `TargetFilters Ground,Visible;Missile,Stasis,Dead,Hidden,Invulnerable` (structures **admitted**); `AcquireFilters Ground,Visible;Self,Player,Ally,Neutral,Structure,Missile,Stasis,Dead,Hidden,Invulnerable` (structures **excluded**); no `Effect` of its own, so the `CWeaponLegacy` default `Effect ##id##` fires the effect set `VolatileBurst` (B8) | `liberty` WeaponData:463–475 (TargetFilters :466, AcquireFilters :474); default `core` WeaponData:33–39 (:37) |
| B2 | `VolatileBurstBuilding` (the structure weapon): the same range 0.25, period 0.833, damage point 0, `AllowedMovement Moving`, `NoDeceleration`, `Melee`; `TargetFilters` as B1; `AcquireFilters Ground,Visible;Self,Player,Ally,Neutral,Missile,Stasis,Dead,Hidden,Invulnerable` (**no** `Structure` exclusion: it acquires units and structures alike); `Effect VolatileBurst` | `libertymulti` WeaponData:43–58 (AcquireFilters :51, Effect :57); `swarm` :200–214 |
| B3 | Net enable state in 5.0.14: `VolatileBurst` enabled (`Options Disabled 0`), `VolatileBurstBuilding` disabled (`Options Disabled 1`). `swarm` had inverted both (and the behaviour, B4); `swarmmulti` and `void` set them back | `libertymulti` WeaponData:45; `swarm` :197–199; `swarmmulti` :135–140; `void` :198–203; `voidmulti` :365–374 (markers only) |
| B4 | Behaviour `VolatileBurstBuilding` (a hidden buff): `WeaponEnableArray VolatileBurstBuilding`, `WeaponDisableArray VolatileBurst`. While it is on the unit, the structure-acquiring weapon replaces the unit weapon; off, the reverse | `libertymulti` BehaviorData:22–29; `swarmmulti` :204–209; `void` :590–595 (the brief's citation) |
| B5 | The ability `VolatileBurstBuilding`: `CAbilBehavior`, `Flags Toggle 1`, `Transient 1` (it interrupts no order), `CmdButtonArray On` = `EnableBuildingAttack`, `Off` = `DisableBuildingAttack`, both `Flags ToSelection`; `BehaviorArray VolatileBurstBuilding`. `swarm` swapped the faces; `swarmmulti` and `void` restore them | `libertymulti` AbilData:269–284 (Toggle :277, Transient :278); `swarm` :1341–1352; `swarmmulti` :373–376; `void` :894–897 |
| B6 | Off at creation: the Baneling's `AbilArray` links the ability and its `WeaponArray` both weapons, but no `BehaviorArray` applies the behaviour (`voidmulti` clears the array: `<BehaviorArray/>`), and a `CAbilBehavior` applies its behaviour only when its `On` command runs | `libertymulti` UnitData:98–112 (:105, :106); `swarmmulti` :796–798; `voidmulti` :2161–2163, :2191; `balancemulti` :2014–2016 |
| B7 | The card: `EnableBuildingAttack` at row 2, column 1 and `DisableBuildingAttack` at row 2, column 2 | `voidmulti` UnitData:2166–2167; `balancemulti` :2018–2019 |
| B8 | Both weapons fire the same effect set `VolatileBurst`: `VolatileBurstU2` (80, structures only, `SearchFilters Ground,Structure;…`, `ArmorReduction 0`), `VolatileBurstU` (16, +19 Light, non-structures), the cliff fallback set, then `Suicide` | `liberty` EffectData:1739–1765, :1052–1064 (Amount :1058); `voidmulti` :1025–1028, :2333–2358 |
| B9 | Secondary: the toggle was introduced in patch 1.4 so that Banelings stop preferring buildings over units; Banelings do not target buildings by accident when ordered against units | StarCraft Wiki mirror, `Baneling__Development.wikitext`:34; `Baneling.wikitext`:181 (confirmation only) |

**The rules that follow.**

1. **The switch changes acquisition only.** B1 and B2 differ in nothing but `AcquireFilters` (and their enable
   state); both fire B8's effect set. Off (the default), the unit's weapon never acquires a structure by itself; on,
   it acquires units and structures alike, ranked as any weapon ranks them (threat, then attack target priority).
2. **Off at creation** (B6), for every Baneling, including one just morphed from a Zergling.
3. **The verify item of B-306, answered: an explicit attack on a structure with the switch off detonates in full.**
   `VolatileBurst`'s `TargetFilters` admit structures (B1); `AcquireFilters` govern automatic acquisition only, so a
   player's attack order on a structure is carried out by the unit weapon, and its effect set deals `VolatileBurstU2`'s
   80 to the structures within 2.2 (B8). Our `structure_strike` (80, +5 per level, ignores armour) already models
   this: the existing explicit-attack path is right and stays untouched (property A-3 pins it).
4. **Switching is instant and interrupts nothing** (`Transient`, B5): an order in progress continues.
5. **The selection takes the command** (`ToSelection`, B5): `SetAutocast`'s admission (D-6) already applies to every
   declaring recipient.

### A1.3 Diagnosis (on `main` `68e77054`)

- `volatile_tick` has one weapon, `target_flags (bits: 255)` (every attribute, `STRUCTURE` included) and a
  `structure_strike` of 80 (`assets/catalog/units.ron`, the row's weapon). Acquisition
  (`SimWorld::scan_candidates`, `target_acquisition.rs`) admits any candidate whose attributes intersect
  `target_flags`, so the Baneling analogue acquires structures by itself: B-306.
- `WeaponSpec` has no acquisition filter separate from `target_flags`: in all of 5.0.14 only `VolatileBurst`'s
  `AcquireFilters` exclude `Structure` (a search of every layer's WeaponData; B1 is the one hit).
- Three places choose an automatic target: `scan_candidates` (seek, hold, track, a weapon's own target, a tracked
  turret target), `call_for_help` (the victim's answer and its allies', `AttackOrigin::Acquired`), and nothing else.
  Retaliation's flight test (`apply_combat_retaliation_prevalidated`, `victim_can_hit`) asks whether the victim's
  weapon *can strike* the attacker, not whether it acquires it.
- No shipped world puts a Baneling analogue near an enemy structure: `volatile_tick` is `morph_only`; it appears in
  three matrix battles (`11a_2_banelings_vs_5_marines`, `11b_2_banelings_vs_marauder`,
  `32_30_marines_vs_15_banelings`), all against units only, and in no scenario, golden script, sandbox or harness
  family (the harness uses scratch archetypes). No client AI morphs one.

### A1.4 Design decisions

**D-A1. An acquisition exclusion on the weapon (data).** `WeaponSpec::acquire_excludes: AttributeFlags`
(`#[serde(default)]`, empty): attributes a target may carry that this weapon strikes when ordered but never acquires
by itself (5.0.14 `AcquireFilters` exclusions beyond `TargetFilters`). Authored on `volatile_tick`'s weapon as
`acquire_excludes: (bits: 64)` (`STRUCTURE`) with the B1 citation. Validation (typed `CatalogError`, in the weapon
checks of `catalog/validation.rs`): `acquire_excludes` is a subset of `target_flags` (an exclusion of something the
weapon cannot strike is meaningless). Every other weapon keeps it empty: no behaviour changes elsewhere.

**D-A2. A switch that lifts it.** `AutocastSource::AcquireExcluded` and `AutocastKey::AcquireExcluded`: while the
unit's bit is on, its weapons also acquire what their `acquire_excludes` names (B4: the behaviour swaps in the weapon
without the exclusion). `same_capability` gains the arm (two `AcquireExcluded` are the same capability). Validation
in `catalog/autocasts.rs`: the archetype has at least one weapon (ground, air or a mode's) with non-empty
`acquire_excludes` (`AutocastRefusal::NoAcquireExclusion`). The row declares

```ron
autocasts: [(
    // 5.0.14 VolatileBurstBuilding: CAbilBehavior Flags Toggle (libertymulti AbilData:269-284), off at
    // creation (no BehaviorArray applies it, voidmulti UnitData:2191); plan 2026-12-07-autocast-toggle A1.
    source: AcquireExcluded,
    name: "Building Attack",
    on_at_creation: false,
    toggle: Some((enable: "Enable Building Attack", disable: "Disable Building Attack")),
)],
```

**D-A3. A toggle's look (display data).** `AutocastSpec::toggle: Option<ToggleNames>` (`#[serde(default)]`;
`ToggleNames { enable: String, disable: String }`, neither empty, validated): an ability the player switches with a
left click on a button that names the action (5.0.14 `CAbilBehavior` `Flags Toggle` with `On`/`Off` command buttons,
B5, B7), rather than a right click on an `AutoCast` button. It is presentation data only: the simulation reads the
source and the bit, never `toggle`. Which sources may carry it is not restricted.

**D-A4. The reader: one acquisition predicate.** A `pub(crate)` helper in `target_acquisition.rs`,
`acquire_lifted(entity, arch) -> bool`, evaluated **once per scanning unit**, read as
`lifted`: whether the archetype declares `AcquireExcluded` and the unit's bit for it is on
(`UnitCatalog::autocast_index`, then `Entity::autocast().is_on`). A candidate is then refused when
`!lifted && weapon.acquire_excludes.intersects(target_arch.attributes)`, on the weapon `weapon_against` chose, after
the existing `target_flags` test. It is applied in:
- `scan_candidates`, so every automatic choice it serves (seek, hold, track, own weapon target, tracked turret
  target) excludes the attributes;
- `call_for_help`'s `can_answer`, for the victim and its allies (their answer is an `Acquired` attack);
- `decide_acquisition`'s `reachable_current` for an `Engagement::Acquired`, `Hold` or `Track` target (the `licensed`
  test gains the exclusion for those engagements), so an automatic attack on a structure the weapon may no longer
  acquire is no longer held: the best candidate replaces it, or, with none, the automatic attack ends and the order
  below it resumes (`without_candidate` gains that arm beside the fog arm). **An explicit attack
  (`Engagement::Explicit`) is never touched** (rule 3).

Not applied in: the weapon phase and pursuit (they strike what the order names: rule 3), retaliation's flight test
(the victim can strike the attacker, so it is not helpless: see A1.9 D-r3), and splash (B8's area damage hits every
structure in reach whatever the switch).

**PERFORMANCE RATIONALE** (to be carried in the code): Why: `scan_candidates` is the hottest loop of acquisition.
What: the switch is read once per scanning unit, and per candidate the test is one `AttributeFlags` intersection on
a field that is empty for every weapon but one. Trade-off: the helper's result is threaded through `ScanScope`
rather than re-derived per candidate.

**D-A5. Switching, the tick and the view.** Admission, receipts and refusals are D-6's, unchanged
(`AutocastRejection::NoAutocast` when no recipient declares the key). Commands run before acquisition (phase 4), so a
switch given for tick T acts on T's acquisition. `PlayerView::autocasts` lists the viewer's Baneling analogues (they
now declare one autocast); `AutocastView::locked` is never set for this key (no research gates it).

**D-A6. Creation and morphs.** D-3 holds as built: `AutocastMask::at_creation` gives off; the Zergling analogue's
morph into `volatile_tick` rebinds to the target's default (off), as the Zergling declares no such key; a burrowed
stance (plan `2026-12-08-zerg-burrow`, a mode) keeps the mask unchanged.

**D-A7. The card.** For a key whose spec carries `toggle`: an entry after the cast entries (as `AttackDash`'s),
captioned `enable` when the selection's shown state is off and `disable` when on (D-8's "on = every declaring unit
on"); its **primary** action is `SetAutocast { AcquireExcluded, on: !shown }`; no secondary action and no "(auto)"
look (B5 is not an autocast button). Captions are cached in `SlotText` (the card's no-allocation invariant). 5.0.14
lays out two buttons (B7); whether it shows both at once or only the applicable one is not in the data read
(**verify** against `ButtonData` if a copy is found); one entry naming the action is a recorded UI call (D-r1 below).

### A1.5 Determinism and checksum

- **Integer state only;** no new per-entity state.
- **Schema 81** (provisional, the next free at merge; plan `2026-12-08-liberator-defender-viking-landing` WP1 also
  claims 81, so whichever merges second takes the next):
  - `WeaponSpec::acquire_excludes` (a `u16`) after `target_flags` in `fields!(WeaponSpec { … })`
    (`checksum/encoding.rs`);
  - `AutocastKey` tag **2**, `AcquireExcluded` (no payload); tags 0 and 1 unchanged;
  - the `CHECKSUM_SCHEMA_VERSION` doc comment gains the schema 81 paragraph.
- **Trace-identity probe (before re-recording):** a scratch-only build whose encoding omits the new field and states
  schema 80 must reproduce every golden checkpoint and pinned checksum byte for byte (no shipped world has a Baneling
  analogue near a structure, A1.3). Then the goldens, the sandbox constant and the pinned Horizon checksums are
  re-recorded **for the schema only**, on native debug and release and `wasm32-wasip1` debug and release.
- **Order independence:** the predicate reads only the scanning unit, its own mask and the catalog; the movement
  order-rotation probe gives identical checksums for offsets 0, 1 and 7 on A-1 to A-6's worlds.
- **Throughput:** WP-A1 reports every release benchmark row (callgrind instructions per tick); a row more than 0.5 %
  above base is stop rule SA-4.

### A1.6 Acceptance: properties (fixed before implementation)

Mechanism tests use scratch archetypes (a melee suicide weapon with `acquire_excludes: STRUCTURE` and the
`AcquireExcluded` autocast, built with the `grant` pattern); only A-8 and A-9 name the shipped row.

| # | Property | Test |
|---|---|---|
| A-1 | Off (default): an attack-moving or idle excluder beside an enemy structure and no enemy unit never acquires it for 500 ticks (no `Acquired` attack, no damage to the structure); an attack-mover walks on to its point | `autocast_tests::an_excluder_switched_off_ignores_structures` |
| A-2 | Off, with an enemy unit and a structure in scan range: it acquires the unit, even when the structure is nearer or of higher attack target priority | `…::an_excluder_takes_the_unit_over_the_structure` |
| A-3 | Off, explicit attack on a structure: it walks, detonates and the structure takes `structure_strike` (80, armour ignored); the order is never dropped for the exclusion | `…::an_explicit_attack_on_a_structure_detonates` (B-306's verify) |
| A-4 | On: the same world as A-1 acquires and detonates on the structure; with a unit and a structure in range the choice is the ordinary ranking (as a weapon without exclusion) | `…::switched_on_it_acquires_structures` |
| A-5 | Switched off while running at a structure under an `Acquired` attack: the next acquisition drops the attack (or engages the best unit candidate); an explicit attack in the same state continues | `…::switching_off_drops_an_automatic_structure_attack` |
| A-6 | Call for help: an idle excluder (off) whose ally is struck by an enemy structure does not answer; on, it answers | `…::help_is_answered_only_when_switched_on` |
| A-7 | Validation: `acquire_excludes` outside `target_flags`; `AcquireExcluded` on an archetype with no excluding weapon; a `toggle` with an empty name; each refused with its typed error | `catalog` unit tests |
| A-8 | Shipped data: `volatile_tick`'s weapon excludes exactly `STRUCTURE` and the row declares `(AcquireExcluded, "Building Attack", off, toggle)` with the A1.2 citations; no other row declares an exclusion or the key | `catalog_reference_values_tests::the_building_attack_switch_follows_starcraft` |
| A-9 | Morph and creation: a Zergling analogue morphed into the Baneling analogue starts off; `SetAutocast` on switches the selection; the receipt counts it | `…::a_morphed_baneling_starts_off` |
| A-10 | Runtime data (C6): an edited `units.ron` with `on_at_creation: true` loads in the same binary and its Baneling analogue acquires a structure without a command | `runtime_catalog_tests::an_edited_building_attack_default_acquires_structures` |
| A-11 | Checksum: tag 2 digests differ from tags 0 and 1 in both states; two worlds differing only in one weapon's `acquire_excludes` differ; schema 81 | `checksum/encoding.rs` unit tests |
| A-12 | Determinism: identical checksums for movement-order rotations 0, 1 and 7 on A-1 to A-6 | each test |
| A-13 (measured) | Trace identity on every shipped world: the probe of A1.5; the three matrix battles at their seeds of record give the same winner, survivors and end tick; harness seeds 1 to 1,000 give the same family digests | WP-A1 evidence |

**Client (WP-A2), `card.rs` unit tests:** C-A1 a Baneling analogue selection shows "Enable Building Attack" with
primary `SetAutocast { AcquireExcluded, on: true }` and no secondary; switched on, "Disable Building Attack" and
`on: false`; C-A2 a mixed selection (one on) shows Enable and sends `on: true` to all; C-A3 the warm derive stays
allocation-free with the entry present; C-A4 a secondary click on the entry issues nothing.

### A1.7 Worlds that move (predicted)

- **None.** No shipped world puts a Baneling analogue within scan range of an enemy structure (A1.3), so its
  acquisition is unchanged everywhere; A-13 proves it. Goldens and pinned checksums change **for the schema only**.
- **Matrix battles with Baneling analogues** (`11a`, `11b`, `32`): predicted unchanged (no structure in them). If
  one moves, it is stop rule SA-1 first: the trace's first difference is read; if it is this amendment's 5.0.14
  rule working as intended, the battle is restated with that trace under Q0190 (a) (claim, expectation and the
  evidence line, as the `32_…` battle's comment does), never tuned.
- **Client views:** a view with a Baneling analogue gains its `autocasts` record (**verify**: no pinned view holds
  one).

### A1.8 Stop rules (fixed in advance)

| # | Condition | Action |
|---|---|---|
| SA-1 | The probe differs from any schema-80 golden checkpoint or pinned checksum, or a matrix battle or harness family differs | Stop; report the first difference with its trace (restate under Q0190 (a) only after the orchestrator reads it) |
| SA-2 | An excluder switched off acquires a structure by any path, or an explicit attack on a structure is refused, dropped or deals other damage than before | Stop |
| SA-3 | Any production code names a unit, weapon or ability identity for this rule (C5) | Stop; the rule reads `acquire_excludes` and `AutocastSource` |
| SA-4 | A release benchmark row more than 0.5 % above base | Stop; report the row |
| SA-5 | Any new per-entity hashed state turns out to be needed | Stop; amend |
| SA-6 | A determinism difference between the four builds or between rotations | Stop |

### A1.9 Work packages, file ownership and out of scope

Base: `main` at or after `68e77054`. Each implementation package hands back after `cargo gate quick` and the tests it
changed; a verifier runs `cargo gate package` (Q0061). If plan `2026-12-08-liberator-defender-viking-landing` WP1 is
in flight, the orchestrator sequences the two schema steps (A1.5).

- **WP-A0 (XS; docs, scratch):** B-306's row points here; base records in `~/scratch/b306/` (matrix results at the
  seeds of record, harness digests 1 to 1,000, release benchmark rows).
- **WP-A1 (S–M; `sim_types`, `sim_core`, data):** D-A1 to D-A6, §A1.5. Every `WeaponSpec` struct literal (11 files
  today: `sim_types/src/weapon.rs`, `sim_core/src/catalog.rs`, `combat_resolution/bounce.rs` and eight test files;
  the compiler lists them) gains `acquire_excludes: AttributeFlags::empty()`. The probe, then goldens and pins for
  the schema. Tests A-1 to A-13. The gate rule "autocast" gains `crates/sim_core/src/target_acquisition.rs` only if
  the catalog does not already route it to `autocast_tests` (**verify** in `crates/gate/suites.ron`).
- **WP-A2 (S; `client`):** D-A7, the `AcquireExcluded` arms in `battle_hud/catalog.rs` and `card.rs`; C-A1 to C-A4.
- **WP-A3 (XS; docs):** B-306 **fixed** with commits and evidence (`docs/evidence/2026-12-07-autocast-toggle.md`
  gains an Amendment 1 section: the probe, A-13, bench rows); this plan's As built gains an Amendment 1 table; the
  README row's notes gain it.

| File | WP | Change |
|---|---|---|
| `crates/sim_types/src/autocast.rs` (`AutocastSource`/`AutocastKey::AcquireExcluded`, `ToggleNames`, `AutocastSpec::toggle`), `weapon.rs` (`acquire_excludes`) | A1 | D-A1 to D-A3 |
| `crates/sim_core/src/catalog.rs` (`WeaponSpecDef`), `catalog/validation.rs`, `catalog/autocasts.rs` | A1 | D-A1, D-A2, A-7 |
| `crates/sim_core/src/target_acquisition.rs` | A1 | D-A4 |
| `crates/sim_core/src/checksum.rs`, `checksum/encoding.rs` | A1 | §A1.5 |
| `assets/catalog/units.ron` (`volatile_tick`) | A1 | D-A1, D-A2 |
| `crates/sim_core/tests/autocast_tests.rs`, `catalog_reference_values_tests.rs`, `runtime_catalog_tests.rs`, the `WeaponSpec` literals, goldens and pins | A1 | §A1.6 |
| `crates/client/src/battle_hud/card.rs`, `battle_hud/catalog.rs` | A2 | D-A7 |
| `DESIGN.md`, this plan, `docs/plans/README.md`, evidence | A0, A3 | records |

**Out of scope and decisions recorded (Q0002).**

| # | Item | Why | Brought back by |
|---|---|---|---|
| D-r1 | One card entry naming the action, not two buttons | B7 lays out two; which are shown at once is a `ButtonData` question; one entry is the creep switch's established look (`CardLabel::CreepGeneration`) | A `ButtonData` copy, then a client note |
| D-r2 | An exclusion field plus a lifting switch, not two weapons with enable and disable arrays | B1 and B2 differ only in `AcquireFilters` and fire one effect set (B8); two weapons would duplicate every field and need a weapon-enable state per unit | A unit whose toggled weapons differ in more than acquisition |
| D-r3 | Retaliation's flight test is unchanged: a Baneling analogue switched off and struck by a structure is not helpless and does not flee | The data read do not say whether 5.0.14's `Flee` response reads `AcquireFilters`; the unit *can* strike its attacker (B1 `TargetFilters`) (**verify**) | A source showing the flight reads acquisition |
| D-r4 | A-5: an automatic attack on a structure ends when the switch goes off | 5.0.14's weapon swap (B4) leaves an acquired order on a target its new weapon would not acquire; whether the engine keeps it is not in the data. Dropping it keeps invariant 3 of acquisition (automatic targets are only what the weapon may acquire). Owner question below | Q0199 (draft) |
| F-A1 | **Explode** (B-344, numbered B-322 in the burrow plan's draft, `CAbilEffectInstant Explode`, `liberty` AbilData:460–464; on the Baneling's card at row 2, column 0, `liberty` UnitData:9346, :9355) | **Not in this amendment.** It is a separate instant self-cast (the effect set without a target), independent of acquisition; its main use is the burrowed Baneling's detonation, which needs plan `2026-12-08-zerg-burrow`'s stance ability list (D-2) and its WP3 rows. It needs a new ability effect kind (an instant self-cast that fires the weapon's detonation), not a switch | B-322: a short note on plan `2026-12-08-zerg-burrow` after its WP3, or that plan's amendment |
| F-A2 | `VolatileBurstBuilding`'s marker match (`voidmulti` WeaponData:370–374) | Markers stop several attackers committing to one target at once; not modelled for any weapon | — |

### A1.10 Owner question (draft; filed by the orchestrator)

**Q0199 (filed 2026-12-08): When a Baneling analogue's Building Attack is switched off while it runs at a structure it
acquired by itself, does it keep going?**

- **Blocking:** no. **Default until answered:** (a).
- **(a)** It stops: the automatic attack ends at the next acquisition (or it takes the best enemy unit in range),
  and an attack-move resumes. An attack the player ordered on the structure is never affected.
- **(b)** It keeps the target it already has until that attack ends; only new choices exclude structures.
- The 5.0.14 data swap the weapon (B4) but do not say what happens to an attack already acquired; (a) is what a player
  switching off expects and keeps one rule for every automatic target. Either is one arm in `decide_acquisition`.

### Amendment 1 as built

Built on branch `b306-build` from `main` `0b3b6c2c` (schema 80; no schema had landed since the amendment was written,
so it took **81**, the next free; no `UnitOrder` tag). The transport plan's Amendment 1 then landed on `main`
`d24eefad` with schema 81, so the merge renumbers this change to **82** and re-records goldens and pins once more for
the schema only. [Evidence](../evidence/2026-12-07-autocast-toggle.md) §6.

| WP | Commit | What |
|---|---|---|
| WP-A0 | (none) | B-306's row already pointed here; base records in `~/scratch/b306-build/` |
| WP-A1 | `51b4396f` | D-A1 to D-A6, §A1.5: the weapon field, the source and key, the toggle captions, validation, the acquisition reader, schema 81; probe, goldens and pins; A-1 to A-13 |
| WP-A2 | `c5139e85` | D-A7: the card's toggle entry; C-A1 to C-A4 |
| WP-A3 | `0d57e5a1` | records |
| merge | the merge with `main` `d24eefad` | schema 81 -> 82; probe at 81 on the merged tree; goldens and pins re-recorded; evidence §6.4 (SA-4) |

SA-1, SA-2, SA-3, SA-5 and SA-6 did not fire (evidence §6.2, §6.3; no production code names a unit: the reader
reads `acquire_excludes` and `AutocastSource::AcquireExcluded`; no per-entity state was added). SA-4 did not fire: no release
benchmark row is more than 0.5 % above base (largest Δ `64x64, 100`, +0.112 %; evidence §6.4). Decisions taken while building, each
recorded under Q0002:

- **D-A1, the authored form.** `WeaponSpecDef::acquire_excludes` is an `AttributeFlagsDef` defaulting to no bits
  (the catalog's RON reads no implicit `Some`), written `acquire_excludes: (bits: 64)` as the amendment shows. The
  subset check compares the authored bits, so an unknown bit is refused with it.
- **D-A4, the fast path.** `SimWorld::acquire_lifted` answers "no exclusion is in force": true at once when none of
  the unit's weapons (its own, or its active siege weapon) excludes anything, which is every unit but the Baneling
  analogue; otherwise the switch bit (`UnitCatalog::autocast_index`, `Entity::autocast`). Each scan's `ScanScope`
  carries it as `lifted`. The kept-target test sits beside `licensed` in `decide_acquisition` as
  `current_excluded` (from `automatic_target_excluded`, computed once and also handed to `without_candidate`, whose new arm drops the automatic
  attack) rather than inside `licensed`, which keeps its one-engagement meaning.
- **Test placement.** A-9 is `swarm_morph_tests::a_morphed_baneling_starts_off`, not in `autocast_tests`: it plays the
  shipped morph and reuses that file's field (rows found by their analogue, the nest built). A-8's
  `the_building_attack_switch_follows_starcraft` accepts the one authored weapon read twice (the loader copies
  `weapon` into `ground_weapon`), and `autocasts_follow_starcraft` (P-12) gains the Baneling row. C-A4 asserts that
  the entry has no secondary action, which is what the panel's right click asks (C-5).
- **Scratch worlds.** The armed scratch structure of A-6 carries its weapon on a turret, since a structure does not
  turn; the scratch excluder acquires offensively (the shipped row it is cloned from may be a worker's).
- **Gate rule.** Unchanged: any path under `crates/sim_core/` already selects every `sim_core` target, so
  `target_acquisition.rs` routes to `autocast_tests` (verified in `crates/gate/suites.ron`).
