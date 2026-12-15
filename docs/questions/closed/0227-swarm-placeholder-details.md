# Q0227: Interim placeholders for the Swarm only, or for the Coven and Enclave too? (and two engine details)

- **Asked:** 2026-12-15 (plan [`2026-12-15-swarm-playable`](../../plans/2026-12-15-swarm-playable.md) §13)
- **Blocking:** no
- **Default until answered:** (a), U-63 (a), U-64 (a).
- **Defaults built** (branch `swarm-build`, 2026-12-15): (a) placeholders are Swarm only (WP2); U-63 (a) the tumor's ground opens at the burrow's `Stats` end (WP4, `world/footprint_switch.rs`); U-64 (a) a press from larva of several hatcheries goes by the hatchery card's rule (WP5, `battle_hud::card::hatch_recipient`). Each is one rule with its own test, so another answer changes one rule.

## Question

Following your answer to Q0223 (b), the plan makes the Sylvan Swarm playable on interim placeholders. Each
placeholder is a real, verified Veo atlas of another identity, marked interim in its provenance record. The audit
never counts it as verified, and the client labels it "interim placeholder". Each one is replaced when your
pipeline's own clips for that identity are baked (grey matting plan WP-H4d). Q0223 named the Swarm only.

**Main choice.**
- **(a) Swarm only (default).** The Nocturne Coven and the Cosmic Enclave stay unplayable until their own media land
  (WP-H4b and WP-H4c).
- **(b) Extend placeholders to the Coven and the Enclave**, with a standard start loadout each. This is a data change
  plus two loadouts. The Enclave's warp-in and power cards would then get live tests as well.

**Engine details** (the 5.0.14 data do not state them; each default is one rule with its own test):
- **U-63.** If the data name no section of the tumor's burrow that switches its footprint, its ground opens at the
  burrow's end (the `Stats` section), the way Q0197 (a) reads a missing section. **(a) default.** (b) Open it at
  the `Collide` section (0.5556 s of 1 s).
- **U-64.** When larva of several hatcheries are selected, a train press goes to the hatchery with the most standing
  larva not yet ordered, the lowest id on a tie. This is the hatchery card's existing rule. **(a) default.** (b)
  Always the hatchery of the larva clicked first.

**Recommendation:** (a), U-63 (a), U-64 (a).

## Answer


Main choice (b) — extend interim placeholders to the Nocturne Coven and Cosmic Enclave as well (with standard start loadouts); U-63 (a) — ground opens at burrow's end (`Stats`); U-64 (a) — hatchery with most unassigned standing larva (lowest id on tie) — agreed (2026-12-15).
