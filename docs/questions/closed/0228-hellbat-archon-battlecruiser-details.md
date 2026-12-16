# Q0228: Interim placeholders for the new Directorate units, and four engine details of the Hellbat, Archon and Battlecruiser analogues

- **Asked:** 2026-12-15 (plan [`2026-12-15-hellbat-archon-battlecruiser`](../../plans/2026-12-15-hellbat-archon-battlecruiser.md) §13)
- **Blocking:** no
- **Default until answered:** (a), U-65 (a), U-66 (a), U-67 (a), U-68 (a).
- **State (2026-12-15):** built on every default on branch `roster-build` (plan round B): the Brawler shows
  `shock_golem` and the Dreadnought `sky_bastion` as interim placeholders under the Directorate grant
  `Q0224 (b)` in `assets/media/interim_placeholders.ron`; U-65 to U-68 each have their test (plan As built). An
  answer (b) removes that grant and gates the two train entries and loadouts; (c) is Veo spending; a (b) for U-65 to
  U-68 changes one rule each.

## Question

Following your answer to Q0224 (b), the plan adds the Hellbat analogue (the Pyre Brawler), the Archon analogue
(the Twin-Soul Avatar) and the Battlecruiser analogue (the Star Dreadnought). None of them has media yet. The Archon
analogue belongs to the Cosmic Enclave, so your answer to Q0227 (b) already lets it use an interim placeholder: a
real, verified Veo atlas of another identity, marked interim in its provenance, audited as never verified, labelled
"interim placeholder" in the client, and replaced when your pipeline delivers its own clips. The other two belong to
the Automaton Directorate, which no answer has covered so far.

**Main choice.**
- **(a) Interim placeholders for the Brawler and the Dreadnought too (default).** Same rules as the Swarm, Coven and
  Enclave: a byte copy of a verified Directorate atlas, never the Hellion analogue's own for the Brawler (so a
  morph is seen to change the unit) and never the Enclave's capital ship for the Dreadnought.
- **(b) No placeholders for them.** They exist in the catalog, the simulation and the test battles, but the client's
  train buttons and the start loadouts leave them out until real media land. A Pyre Outrider can then not be seen
  to morph in play.
- **(c) Veo spending** for the two units, under the usual review rules.

**Engine details.** The 5.0.14 data do not state these; each default is one rule with its own test.
- **U-65.** When several templars are told to merge at once, they pair by least distance (lower ids first on a tie),
  and a unit left over keeps its current order. **(a) default.** (b) Pair them in selection order.
- **U-66.** The merged unit appears at the midpoint of the pair when they touch. **(a) default.** (b) At the first
  unit's position.
- **U-67.** The merging unit has full life and shields from the start (the data's `VitalStartFactor 1`) and can be
  struck during its 12 Normal s merge. **(a) default.** (b) It cannot be harmed until the merge ends.
- **U-68.** The Battlecruiser's move ability names no `FollowRangeSlop`, and the engine's own default is not in the
  data. The Dreadnought follows another unit with the world's slop of 1 like every unit, and bug B-223 closes as a
  kept minor deviation. **(a) default.** (b) It follows with slop 0 (one new optional field on archetypes).

**Recommendation:** (a), U-65 (a), U-66 (a), U-67 (a), U-68 (a).

## Answer


Main choice (a) — interim placeholders for the Pyre Brawler and Star Dreadnought too; U-65 (a), U-66 (a), U-67 (a), U-68 (a) — agreed on all (2026-12-16).
