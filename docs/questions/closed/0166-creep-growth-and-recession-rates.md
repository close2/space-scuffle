# Q0166: Creep's growth and recession speeds are not in StarCraft II's data. May we use our defaults?

- **Asked:** 2026-12-02 (plan `2026-12-02-creep`, D-4, D-5, §12)
- **Blocking:** no
- **Default until answered:** (a).

## Background

You asked us to build creep. StarCraft II's game data (5.0.14) gives creep's areas exactly: the shape around a Hatchery, a Creep Tumor and an Overlord. It also gives each source's growth period (Hatchery 0.352 s, Tumor and Overlord 0.63 s) and a decay time (1.05 s). It does not say *how many cells* grow or vanish per period. That part is engine code, not data.

Forum measurements say a source adds "a fixed number of tiles per second", that more sources fill faster, and that Overlord creep disappears in about 45 s.

## Options

- **(a) Our default.**
  - Each source claims one new cell per period, nearest first. A Hatchery's creep is full in about 126 s.
  - Creep left without a source recedes one cell per 1.05 s, farthest first. An Overlord's patch is gone in about 52 s, against the forum's ~45 s.
  - Every rate is data (`assets/catalog/creep_rules.ron`), so changing it later needs no code.
- **(b) You give measured values** (for example from a replay or the editor), and we enter them as data.
- **(c) Something else.**

**Recommendation: (a).** It follows the data we have, and it can be calibrated later without touching code.

## Answer

(a) Our default — agreed. Use 1 cell per SC2 growth period nearest-first and 1 cell per 1.05 s farthest-first for decay, keeping every rate data-driven in `assets/catalog/creep_rules.ron` so it can be tuned later without code changes.

## Resolution

Carried out as the default. Creep plan `2026-12-02-creep` WP1 (merged in e1f0d552) put every rate in
`assets/catalog/creep_rules.ron`, converted from game-data seconds (Normal speed) to ticks at 25 ticks per Faster
second:
- growth: one cell per source period (town hall 0.352 s = 6.29 ticks, others 0.63 s = 11.25 ticks), after a
  26.79-tick delay for the overlord's source only;
- decay: one cell per 1.05 s = 18.75 ticks.

WP2 grows nearest-first and recedes farthest-first from those rows, so the rates stay tunable without code changes.
Closed 2026-12-02 by the orchestrator.
