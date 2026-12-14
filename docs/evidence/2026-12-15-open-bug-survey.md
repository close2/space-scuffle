# Evidence: survey of the open rows of the bug register (2026-12-15)

This file lists every row of `DESIGN.md` §4 ("Known deviations from StarCraft II (bugs)") that is still open on
`origin/main` `10c7d593`. For each row it gives the subsystem, why the row is open, and whether anything has changed
since the last plans left it out. Those plans are batch 2
([`2026-12-13-sc2-ability-mode-and-slop-gaps`](../plans/2026-12-13-sc2-ability-mode-and-slop-gaps.md) §14), morph
sections ([`2026-12-14-morph-sections`](../plans/2026-12-14-morph-sections.md) §14), cast facing
([`2026-12-14-cast-facing`](../plans/2026-12-14-cast-facing.md) §14) and partial-knowledge navigation
([`2026-12-14-partial-knowledge-navigation`](../plans/2026-12-14-partial-knowledge-navigation.md) §14). The survey
asks one question: do at least about four rows that are now sourced and unblocked share a subsystem, so that one
batch plan could take them? **They do not**, so no plan is written (§3). §4 lists what would unblock the most rows.

**Method.** The register's 285 rows were parsed from `DESIGN.md` on `10c7d593` and read by their last cell
(Package). A row is closed when that cell marks it fixed, closed, not a bug or not a deviation and names no open
remainder. It stays in the list below when it says open, narrowed, partly fixed, deferred, kept or interim, or names
only a plan or work package. Rows marked "fixed in the shipped `Horizon` pipeline; open if `Solver` is selected in
data" (B-220, B-225) are listed under `Solver`, so that nothing open in any selectable pipeline is missed. Branch
`nav-build` is landing B-374 only. On landing it also registers B-289 (`refine`'s oscillation) and B-376
(provisional, the open-corner proptest case), and it restates B-154, B-258, B-267 and B-286 with their measured
costs; those six rows are listed with navigation (§2.4). Owner questions were read in `docs/questions/open/` and
`closed/` on the same tree.

## 1. Counts by reason

| Reason | Rows | Count |
|---|---|---|
| Deferred behind Horizon (crowd stages, owner questions Q0187 follow-up, Q0204, Q0211, Q0215) | B-13, B-241, B-242, B-265, B-272, B-273, B-275, B-294, B-300, B-310, B-311, B-312, B-313, B-318, B-328, B-359 | 16 |
| `Solver` (contact-solver) figures or crowd steering with no 5.0.14 data | B-103, B-144, B-145, B-152, B-158, B-188, B-189, B-190, B-191, B-193, B-220, B-225, B-264 | 13 |
| Navigation algorithm, measured cost (Q0221, Q0222) | B-154, B-258, B-267, B-286 | 4 |
| Movement engine (deviation-fixes WP16), behind Horizon's settled pipeline | B-49, B-50, B-92 | 3 |
| Unsourced (the data do not state the behaviour) | B-5, B-89, B-96, B-176 (`Move` half, behind B-96), B-315, B-339, B-351 | 7 |
| No analogue in the roster | B-68 (Hellbat), B-69 (Archon), B-223 (Battlecruiser) | 3 |
| Waiting on media or looks (Q0174 (b), Q0144, Q0182, Q0198; charter §1.2) | B-63a, B-108, B-235, B-261, B-317, B-327, B-345 | 7 |
| Swarm playability (client selection, creep-bound mover; Q0182) | B-281, B-282 | 2 |
| Waiting on an owner question's default | B-352 (Q0208 U-33) | 1 |
| Kept deviation (owner or plan) | B-153, B-274, B-342, B-368 | 4 |
| Test infrastructure (flakes) | B-117, B-118, B-127, B-130, B-262 | 5 |
| Not reproduced | B-293 | 1 |
| **Total open on `main`** | | **66** |

## 2. The rows

"Changed?" says whether anything has moved since the row was last left out: an owner answer, a landed plan, or a
new measurement. "No" means the reason given by batch 2's §14 (and repeated by the morph and cast-facing plans) still
holds on `10c7d593`.

### 2.1 Horizon crowd stages (16)

| Row | Subsystem | Why open | Changed? |
|---|---|---|---|
| B-13 | Call for help (radius, flee, leash, abandon time) | Unsourced values; restated by Horizon §18–§19, returns with B-294's fix | No |
| B-241 | Waypoint leg checked only on the centre line | Narrowed under `Horizon`; the remainder waits on the Horizon stages | No |
| B-242 | Wall riding at zero clearance | Fix planned as `movement-work-on-solver` WP-W3; Horizon-dependent | No |
| B-265 | Battle 27 zergling engaged share below `Solver` | A floor (0.177 / 17.6) holds it; Horizon §11.12–§11.13 | No |
| B-272 | Doorway head-on walkers cast no shadow | `D-H7k` reverted under S-H14; needs a new traced mechanism | No |
| B-273 | `enemy-press` completes fewer walkers | Open, to trace (Horizon Amendment 10) | No |
| B-275 | Idle front at an unreachable goal pressed into the wall | `D-H7m` reverted under S-H18 | No |
| B-294 | Out-of-reach pursuer detours behind its own line | Cause 1 waits on **Q0211** (trial G, default (b): not built) | No answer |
| B-300 | Wall bumps rounding a corner | **Q0187**: answered (c), but the follow-up (after `D-H9`'s landing stopped) is unanswered; default (b) withholds `D-H9` | No answer to the follow-up |
| B-310 | Ally nudge of engaged melee degrades touch-range crowds | Deferred behind B-359 | No |
| B-311 | Two friends' closing walks never parted | Traced (Amendment 31); a later stage | No |
| B-312 | Targetless boxed attack-mover rocks until give-up | Trial K′ / W′ line; **Q0204** (give up after 10 s, default (a)) unanswered | No answer |
| B-313 | Battle 26 zerglings engage less than under `Solver` | Floor 0.3372 / 28.70 (Amendment 30) | No |
| B-318 | Ring walker rocks beside an unenterable corner point | Deferred behind B-359 | No |
| B-328 | Enemy clamp re-closes a rolled-back friend pair | A later amendment | No |
| B-359 | Walker cannot pass a gap that admits it by < 0.07 | Trials Z and Z′ stopped; **Q0215** (a third rule?, default (a): deferred) unanswered | No answer |

### 2.2 `Solver` figures and crowd steering (13)

The shipped pipeline is `Horizon`. These rows were measured under the contact solver (`Solver`, still selectable in
data) or the older steering; none cites 5.0.14 data. Batch 2 left them to the crowd and contact-solver plans.

| Row | Subsystem | Why open | Changed? |
|---|---|---|---|
| B-103 | Edge-of-crowd step reversals | Crowd-edge plans; open | No |
| B-144 | Steering side flips for a crossing friend | Open; parked-body-aim D-5 | No |
| B-145 | Aim flip between ticks | Aim flip fixed; Viking walk-end residual open | No |
| B-152 | Reversals beside rounded obstacles at a narrow gap | Resource-footprints F-3, out of its scope | No |
| B-158 | Give-ups with room in gap and crossing scenes | Narrowed to B-189 | No |
| B-188 | Oscillation above T1 | Contact-solver Amendment 17 | No |
| B-189 | Give-ups and completion below T4 | Contact-solver Amendment 17 | No |
| B-190 | Ring give-ups with room (E1) | Contact-solver Amendment 17 | No |
| B-191 | Friend overlap above T7 | Contact-solver Amendment 17 | No |
| B-193 | Enemy contact moves engaged units | Reduced, not fixed, under `Horizon` per Q0155 (a) | No |
| B-220 | Friend pair with a terrain-held share never resolved | Fixed under `Horizon`; open only if `Solver` is selected | No |
| B-225 | Allies move an in-band attacker radially | Fixed under `Horizon`; open only if `Solver` is selected | No |
| B-264 | Side rule's tangent flips under `Solver` | Q0160; judged by harness zig-zag figures | No |

### 2.3 Movement engine (3)

| Row | Subsystem | Why open | Changed? |
|---|---|---|---|
| B-49 | Which radius spaces units (`separation_radius` unread) | Deviation-fixes WP16; needs Horizon's settled pipeline | No |
| B-50 | Melee packing around a solid enemy by our own rule (Q0035) | WP16 | No |
| B-92 | `LateralAcceleration` not modelled | WP16; cast-facing §14 confirmed it is a movement rule | No |

### 2.4 Navigation (4 on `main`; 2 more with `nav-build`)

| Row | Subsystem | Why open | Changed? |
|---|---|---|---|
| B-154 | TA* visit cap discards a better channel | Partial-knowledge-navigation plan: dominance withdrawn (WP2–WP4 reverted on `nav-build`); **Q0221** (cost bar, default (d)) and **Q0222** unanswered | Yes: restated with its measured cost (254 of 7,680 corpus routes shorter uncapped, up to 7.16 %) when `nav-build` lands |
| B-258 | Partial-knowledge clamp takes a far exit | Same plan (D-5); not landed | Restated, still open |
| B-267 | Route check refuses later legs of a returned route | Same plan; the four routes are retry fallbacks | Restated, still open |
| B-286 | Legal-only retry's cap turns legal routes into fallbacks | Same plan; second cause B-289 | Restated, still open |
| (B-289) | `refine` oscillates to its round bound | Registered by `nav-build`; three stopped amendments | New on landing |
| (B-376) | Open-corner proptest case (`D-H8`) | Registered by `nav-build`, provisional | New on landing |

### 2.5 Unsourced (7)

| Row | Subsystem | Why open | Changed? |
|---|---|---|---|
| B-5 | Damage point and backswing holding an auto-attacker | Not in the data | No |
| B-89 | Liberator anti-air weapon on the `Liberator` turret | Research item | No |
| B-96 | Order queued behind a switch into an anchoring mode | Research item | No |
| B-176 | Simulation admits `Move` for a sieged tank (client refuses) | `AttackMove` half fixed; `Move` half deferred to stance-checked-orders D-8, whose queued case depends on B-96. The non-queued refusal is sourced (`liberty` UnitData:5172–5174), but one row is not a batch | No |
| B-315 | `TeleportFlags TestCliff` on Blink and Shadow Stride | sc2mapster marks the flag unknown | No |
| B-339 | Dark Templar concealed while it warps in | Data put `Cloaked` on the type with no construction condition | No |
| B-351 | `PeonDisableCollision` on Terran and Protoss builds | What collision it removes is not sourced | No |

### 2.6 No analogue in the roster (3)

| Row | Subsystem | Why open | Changed? |
|---|---|---|---|
| B-68 | Smart Servos on the Hellbat | No Hellbat analogue; every other clause fixed (batch 2 WP2 shipped the Viking part) | No |
| B-69 | The Archon merge | No Archon analogue (cloak/Thor plan F-3); every other clause fixed | No |
| B-223 | Battlecruiser `FollowRangeSlop` | Verified, but there is no Battlecruiser analogue, so nothing can differ | No |

### 2.7 Media, looks and Swarm playability (9)

| Row | Subsystem | Why open | Changed? |
|---|---|---|---|
| B-63a | Creep | Fixed in the simulation; open for the Swarm media (Q0173) | See below: Q0173 (a) was overtaken by Q0174 (b) |
| B-108 | Mode transition looks | Seal sweep and anchor polish (effect-visualization Amendment 9) | No |
| B-235 | Brood Lord escorts not drawn | **Q0144 answered (b)** (a Veo clip, 2026-11-27), but Swarm spending stopped under **Q0174 (b)** (2026-12-04) | Answer exists; blocked by the later Q0174 (b) |
| B-261 | Studio-backdrop matte hollows dark parts | Branch only, never on `main`; closed by matte-v2 WP-M4 | No |
| B-317 | No teleport look for Blink and Shadow Stride; no Lunge status mark | Looks not made | No |
| B-327 | Casters channel with their Idle clip | Interim under Q0182 and Q0198 (a) | No |
| B-345 | Burrowed stances have no clips of their own | Interim; Swarm media on hold (Q0174 (b)) | No |
| B-281 | Larva conjoined selection | Client selection model (morphs plan D-15); Swarm not selectable (Q0182) | No |
| B-282 | Larva walk plain ground (residual: no creep-bound mover) | Partly fixed (the wander keeps to creep); a pushed or carried larva is not held to creep | No |

**Answered questions still in `open/`.** Q0144 (b), Q0173 (a) and Q0175 (a) have text under `## Answer` but were
never moved to `closed/`. All three wait on the Swarm media that Q0174 (b) stopped and Q0182 (b) schedules: Q0175 (a),
walkable burrowed Creep Tumors (creep plan AB-35, no §4 row), is tied to that media by Q0182's answer. Q0187 holds an
answer (c) and an unanswered follow-up. The README's rule 2 ("act on answered questions") cannot be carried out for
the first three until the Swarm media question is settled. Proposal P-1 (§4) asks it.

### 2.8 Owner default, kept deviations, flakes, not reproduced (11)

| Row | Subsystem | Why open | Changed? |
|---|---|---|---|
| B-352 | Ramp side walls for cliff walkers and jumpers | Deferred under **Q0208** U-33's default (unanswered) | No answer |
| B-153 | A fogged, removed node is gone for every player's routes | Minor deviation kept by the owner (Q0188 (b)) | No |
| B-274 | `surround-moving` give-ups | Minor deviation recorded (enemies never push) | No |
| B-342 | Roach, Ravager and Infestor halt at the burrow channel's start | Kept; narrowed by morph sections D-5; `SuppressMovement` unsourced (U-57) | No (narrowed 2026-12-14, already counted by the morph plan) |
| B-368 | `Facing` and `Abils` morph sections | Kept (morph sections §14; cast facing left it for the Siege Tank analogue) | No |
| B-117 | `effect_gpu_tests` soft-depth flake | Open until a second occurrence (tiered-test-gates §3.5: two in a week is a bug) | No second occurrence recorded since 2026-11-11 |
| B-118 | `smog_bouncing_bubbles_tests` lane timeout | Same rule | No second occurrence recorded since 2026-11-11 |
| B-127 | `stance_gpu_tests` siege child timeout | Same rule | No second occurrence recorded since the row was filed |
| B-130 | `concealment_gpu_tests` on CI lavapipe | Open until the next occurrence keeps its log | No occurrence recorded |
| B-262 | `attack_snapshot_gpu_tests` / `skirmish_match_tests` on CI | Open until 30 runs of `main` pass without a new flake | Not settled here. Since 2026-12-03, `main` has 70 successful CI runs, 86 cancelled and 8 failed (5 in gate shards 2/3 and 3/3, 3 in Windows determinism); `gh run view --log-failed` no longer returns their logs, so the failing targets are not known |
| B-293 | Corner rocking between two funnel waypoints | Not reproduced on `main` `d4eafcc4` (Horizon Amendment 22); the mechanism's other shapes are B-294 and B-304 | No |

## 3. Is there a batch? No

No subsystem holds four or more rows that are both sourced and unblocked:

- The two largest groups, **Horizon (16)** and **`Solver` (13)**, have no 5.0.14 data. They are judged by the
  movement harness against bars, and the Horizon rows wait on four unanswered owner questions (Q0187 follow-up,
  Q0204, Q0211, Q0215).
- **Navigation (4, 6 with `nav-build`)** is owned by the partial-knowledge-navigation plan. Its dominance work was
  withdrawn on measured cost and waits on Q0221 and Q0222.
- **Unsourced (7)** cannot be planned against the data. The only sourced clause, B-176's non-queued `Move`, is a
  single rule.
- **Roster (3)** needs new unit rows, and with them media (charter §1.2), which Q0174 (b) has stopped.
- **Media and Swarm playability (9)** wait on Q0174 (b) / Q0182.
- The rest are kept deviations, flakes, one owner default (B-352) and one row not reproduced.

The nearest candidate, the Swarm-playability group, is sourced but blocked: B-281's conjoined larva selection, B-282's
creep-bound mover and Q0175 (a)'s walkable burrowed tumor are all in the 5.0.14 data. The owner tied them to the
Swarm media (Q0182 (b)), and Q0174 (b) has stopped that media. Planning them now would build behaviour that no
shipped match can reach.

## 4. Proposals for the orchestrator: what would unblock the most rows

Ordered by rows unblocked. Proposed question numbers start at Q0223 (the next free number: `open/` ends at Q0222 and
`closed/` at Q0220). None is filed here; see "Acted on" below.

| # | Proposal | Kind | Rows it unblocks |
|---|---|---|---|
| P-1 | **Ask the owner (proposed Q0223): resume Swarm media, or allow placeholder video to make Swarm playable now?** Q0174 (b) (2026-12-04) stopped Swarm spending and waits for the owner's own pipeline. Q0182's owner clarification (2026-12-05) allows placeholder video as an interim step towards real video. Options: (a) keep waiting (default); (b) integrate Swarm with placeholder clips under Q0182's clarification, then plan the Swarm-playability batch (B-281, B-282 residual, Q0175 (a)'s walkable tumor, the card tests); (c) resume Veo spending within the $99.62 left. After (b) or (c), close Q0144, Q0173 and Q0175 into one Swarm plan | Owner question | B-63a, B-235, B-281, B-282, B-345, and Q0144, Q0173, Q0175 (5 rows, 3 questions); with (c) also B-327's Swarm casters |
| P-2 | **Restate or retire the `Solver`-only rows.** `Horizon` is the shipped pipeline. Re-measure B-103, B-144, B-145, B-152, B-158, B-188–B-191, B-193, B-264 on the movement harness's development range under `Horizon`, with the same meters and no change to code. Close each row whose defect does not appear under `Horizon`, and restate the rest with `Horizon` figures. B-220 and B-225 then close by the same rule, or a note records that `Solver` stays selectable only for comparison and its rows are not bugs of the shipped game. An orchestrator note plus one measurement round (development seeds only; no held-out set) | Measurement round, no code | Up to 13 |
| P-3 | **Put the four Horizon questions to the owner together.** Q0187's follow-up (default (b)), Q0204 ((a)), Q0211 ((b)) and Q0215 ((a)) each hold back one or more crowd stages, and B-310 and B-318 wait behind Q0215. One summary note, with the trial figures already in the plan, lets the owner answer them in one sitting | Owner nudge (questions exist) | B-294, B-300, B-312, B-359, then B-310, B-318 (6) |
| P-4 | **Close the three lane flakes by their own rule.** B-117, B-118 and B-127 are open "until a second occurrence within a week" (tiered-test-gates §3.5). None has recurred in over four weeks. A short note closes them as one-off flakes, and a new occurrence files a new row. B-130 keeps its own rule (the next occurrence keeps its log). For B-262, read the five gate-shard failures on `main` since 2026-12-03 from the gate stamps under `~/scratch`, or wait for the next 30 green runs, then close or restate | Short note | 3 (4 with B-262) |
| P-5 | **Ask about the roster (proposed Q0224): add Hellbat, Archon and Battlecruiser analogues?** Each needs rows, media and a roster plan. Default: no; the three rows stay as "no analogue" | Owner question | B-68, B-69, B-223 (3) |
| P-6 | **Ask the owner to accept the unsourced items as recorded (proposed Q0225),** or name a source. B-5, B-89, B-96, B-315, B-339 and B-351 each keep today's behaviour as a recorded minor deviation, with a pointer to reopen when a source appears. B-176's `Move` half then becomes a short note: refuse a non-queued `Move` to a recipient whose settled stance is anchored, which the data source, and keep the queued case under B-96. Default: the items stay open as research | Owner question, then a short note | 6, plus B-176 |
| P-7 | **Land `nav-build`, then let Q0221's answer decide** whether the dominance plan resumes with a cost allowance or B-154, B-258, B-267 and B-286 become kept deviations with their measured costs | Orchestrator (questions exist) | 4 (+ B-289) |
| P-8 | **Housekeeping.** B-261 has never been on `main`: move it to the matte-v2 plan's own records and drop it from §4. B-293 was not reproduced and its mechanism is tracked by B-294 and B-304: close it as not reproduced. B-352: nudge Q0208 (U-33) | Short note | 2 (+1) |

Taken together, P-1 to P-8 could clear or move about 45 of the 66 rows. Only P-2 and P-4 can run without the owner.

**Acted on (orchestrator decisions, 2026-12-14, branch `plan-batch3`).**

- P-1, P-5, P-6: filed as Q0223, Q0224 and Q0225 in `docs/questions/open/`, each non-blocking with a default that
  changes nothing until answered. Q0223 uses the 2026-12-08 ledger ($93.00 of $230.00 left), not the $99.62 above.
- P-4: B-117, B-118 and B-127 closed as one-off flakes by their own rule, with the evidence in each row. B-262 stays
  open with this survey's note (eight failed CI runs, their logs unread). B-130 keeps its own rule.
- P-8: B-293 closed as not reproduced. B-261 moved out of the register to the matte plan's §13, with a one-line
  pointer row in `DESIGN.md` §4. **Q0208 (U-33) is still waiting** for an answer; B-352 stays deferred under its
  default. Q0144, Q0173 and Q0175 stay in `open/` (their answers wait on Q0174 (b); Q0223 asks it).
- With these, 61 of the 66 rows remain open on the branch.

## 5. Owner questions waiting

Each line names the rows (or the build) its answer unblocks.

| Question | Asks | Default | Unblocks |
|---|---|---|---|
| Q0187 (follow-up) | Resume `D-H9` after its landing stopped? | (b) withheld | B-300 |
| Q0204 | Give up a boxed attack-move after 10 s? | (a) | B-312 |
| Q0211 | Build trial G's ranged straight approach? | (b) not built | B-294 (cause 1) |
| Q0215 | A third rule for B-359's narrow gap? | (a) deferred | B-359, then B-310 and B-318 |
| Q0208 | Cliff-mover engine details (U-33, ramp side walls) | U-33's default | B-352 |
| Q0221 | Cost allowance for the exact channel choice | (d) | B-154, B-258, B-267, B-286 (and B-289) |
| Q0222 | Add two traced model gaps to S-N2's causes | (a) | The navigation build's WP3–WP4 under S-N2; with Q0221, the same four rows |
| Q0223 | Swarm media: wait, placeholders, or resume Veo | (a) wait | B-63a, B-235, B-281, B-282, B-345, B-327 (Swarm casters); Q0144, Q0173, Q0175 |
| Q0224 | Hellbat, Archon, Battlecruiser analogues | (a) none | B-68, B-69, B-223 |
| Q0225 | Accept six unsourced items as deviations | (a) research | B-5, B-89, B-96, B-315, B-339, B-351; then B-176's `Move` half |
