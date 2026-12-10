# Evidence: Zerg burrow, the Burrow research and Tunneling Claws (B-38, R9)

Plan [`2026-12-08-zerg-burrow`](../plans/2026-12-08-zerg-burrow.md). Branch `burrow-build`, built on the shared VM
(AMD Radeon RX 580, radv). Scratch material lives under `~/scratch/burrow-build/`; the paths below are relative to
it. This file is the plan's WP5 record; the sections marked **pending** are filled by the comparison run that
follows the package.

## 1. WP0 base records and WP1's comparison (P-20, P-22)

`RUN.sh` recorded `main` `b7faf1cd` (the base) and the WP1 head `8ae12a09` under the gate lock: the matrix at the
seeds of record, the harness families for seeds 1 to 1,000, the clash digests, the showcase scenario tests and
callgrind instructions per tick of every throughput row (`run/`, `cg/`; the report is `run/compare.txt`).

- **P-20 (S-1):** every matrix file (`matrix.csv`, `matrix.md`), all fourteen harness families (arc, corner,
  corridor, cross, deep-queue, enemy-press, gap, hallway, hold-line, lanes, mirror, stutter, surround-moving, wedge)
  and the clash outputs are **identical**; the showcase tests pass on both trees (3 of 3).
- **P-22:** callgrind instructions per tick, WP1 head against the base, fourteen rows: the largest rise is
  +0.462 % (row 05, 400 units on `showcase_canyon`), every row within the 1 % bar.

## 2. WP2 and WP3 (P-9, the Lurker trace, P-20, P-22)

- **P-9** (plan Amendment 2): forty walkers' positions are equal on every tick with and without eight burrowed movers,
  under `Horizon` and under `Solver`, and every mover arrives within 1.5 × its straight-line time without a standing
  tick (`burrowed_motion_tests.rs`, release, 12 of 12 with Amendment 3's P-10, P-11 and P-11b; logs `a3_green.log`,
  `a3_red.log` for the same tests red without the authored landing).
- **The shipped Lurker analogue** (Amendment 4 A4.3): battle `21_lurker_vs_6_marines` traced on the base binary
  and on the WP2 tree with the landing search, seeds of record and 1 to 20: identical per-tick and per-unit files on
  all 24 seeds (`wp2probe/base`, `a3probe/new`); every switch found its site at the unit's own position.
- **S-1 pins** on each head, release: golden replay, checksum state, Horizon pocket, WP21, WP23, `sim_fixtures`
  (`s1_pins.log`, `wp2_s1_pins.log`, `a3_s1_pins.log`, `wp3/sim_core1.log`): green.
- **P-20 and P-22 for WP2 and WP3.** `RUN-wp3.sh 23bbf5b7` compared the WP3 head with `main` `351f8af7` under the
  gate lock (2026-12-10, 11:09 to 12:07 UTC), so it also covers WP2; its reports are `run-wp3/compare.txt` and
  `cg-wp3/report.txt`. WP4 changes no simulation behaviour (its one `sim_core` edit, `7c94b726`, renames a local),
  so the run on `23bbf5b7` stands for the plan's head.
  - **P-20 (S-1 for WP2, S-2 for WP3): no world moved.** Both matrix files, all fourteen harness families (seeds
    1 to 1,000) and the clash outputs (`pulse_bot`, `razor_mantis`, four seeds) are **identical**; the showcase
    scenario tests pass on both trees (3 of 3). The plan's §8 predicted no moved world, and Amendment 5 A5.2's
    first suspect (the authored class `burrow_mover` shifting the larva, tall-walker and flying-escort class
    indices) moved none of them.
  - **P-22 (S-6): every row within 1 %.** Callgrind instructions per tick, WP3 head against `351f8af7`, fourteen
    rows: the largest rise is +0.584 % (row 00, an empty 64-cell map: 2.116 M to 2.128 M); then row 04 (+0.580 %,
    an empty 256-cell map), row 02 (+0.577 %, 400 units) and row 05 (+0.556 %, 400 units on `showcase_canyon`);
    the busiest row, 11 (400 units, six creep sources), rises +0.352 % (113.254 M to 113.653 M); row 12 is flat
    (−0.001 %). The report's header line still names WP1's trees (a label the helper copied from `cg/`); the
    measured trees are `351f8af7` and `23bbf5b7` (`run-wp3/run.log`'s first line). This run counts instructions
    and does not time ticks: P-22's floor of 25 ticks per second is checked by the CI throughput job.

## 3. WP4: the card and the presentation (C-1 to C-6)

Tests (debug, 2026-12-10, on `1cab6cd8`):

| Property | Test | Result |
|---|---|---|
| C-1 one Burrow entry, locked "Requires Burrow" until researched, Unburrow when settled; a free burrower enables it alone; the switch reaches only the units that admit it | `client` lib: `card::tests::c1_*`, `commands::tests::a_burrow_sent_to_a_mixed_selection_reaches_only_the_unit_that_admits_it` | pass |
| C-2 the hall analogue offers Burrow at its price | `card::tests::c2_the_hall_offers_the_burrow_research_with_its_price` | pass |
| C-3 dig, mound and emerge on every burrowed stance; a trail on the two that move | `effect_catalog_tests.rs` `every_shipped_burrowed_stance_digs_stands_emerges_and_trails_when_it_moves`; `burrow_mover_gpu_tests.rs` (radv) | pass |
| C-4 a moving burrowed enemy hidden until detected | `battle_pipeline::fog` unit test | pass |
| C-5 rule M: no Stop, no Scan Move, Hold kept, Move refused with the selection's refusal; all taken once researched, and the unit walks underground | `card::tests::c5_*`, `commands::tests::a_burrowed_stance_rule_m_anchors_takes_its_orders_only_once_researched`, `status::tests::a_refused_placement_and_an_anchored_move_say_so` | pass |
| C-6 the burrowed stances without an atlas are drawn from their units' clips; no new media | `runtime_media_tests.rs` `burrowed_stances_without_an_atlas_are_drawn_from_their_units_clips` | pass |

**The radv picture (C-3).** `burrow_mover_gpu_tests.rs` on radv, the shipped skirmish at its default camera, the
player's own Roach analogue: standing; after a real Burrow command (its channel ended); after its motion research
and a real Move, the clock stopped while it moves. Published per shot (`wp4/c3/radv_burrow_mover_report.ron`):
concealment `None` / `Burrowed` / `Burrowed`, speed 0 / 0 / 0.125787 per tick (Tunneling Claws and Glial, P-16's
value), trails laid 0 / 0 / 5. The crops below (`wp4/c3/crop_*.png`; full shots `wp4/c3/radv_burrow_mover_*.png`):

![Standing, burrowed, moving](2026-12-08-zerg-burrow-c3-radv.jpg)

- **Burrowed:** the unit's own beetle clip sinks into the dark hollow with the heaped soil and clods of
  `burrow_mound` (B-345's interim look), as the plan asks.
- **Moving:** the body and its mound have travelled about 2.5 world units towards the Move target.
- **The trail is barely visible at this zoom.** Five `burrow_trail` instances were laid, but on the skirmish's
  light metal tiles at the default battle camera (a unit radius is about 15 px) the earth scar shows only as a
  faint line in the difference image of the burrowed and moving shots (`wp4/c3/zoom_diff.png`), and the dust layer
  (0.35 unit radii, about 5 px) is below the vocabulary's 6 px minimum screen size. The look itself was defined and
  tested on the effect lab's stage (plan `2026-11-09-effect-visualization` Amendment 2, R5); its legibility at battle zoom is
  a follow-up for the effect review, recorded in the plan's Amendment 6, not a WP4 result.

GPU targets also run on radv with the WP4 finders: `stance_gpu_tests.rs` (2 of 2) and `concealment_gpu_tests.rs`
(1 of 1); their pictures are in `wp4/stance_evidence/`.
