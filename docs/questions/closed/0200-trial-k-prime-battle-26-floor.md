# Q0200: Trial K′ (a 5.0.14 targeting rule) misses battle 26's engagement floor by under 1 %. May it restate the floor, as B-18 did?

- **Asked:** 2026-12-08 (plan [`2026-11-28-unified-crowd-horizon`](../../plans/2026-11-28-unified-crowd-horizon.md) §32.11 "WP80 as built, and reverted", §34; evidence §10.47)
- **Blocking:** no. The rule is built, measured and reverted on branch `hz-wp80`. Landing it is a revert of the revert plus records.
- **Default until answered:** the rule stays reverted, and B-294 (cause 2) stays open.

## Question

Rule `D-H11′` is trial K′. A ranged unit chasing an automatic target keeps it, as 5.0.14 does for weapons without the melee flag, instead of switching to whatever is nearest every tick.

It passed every bar run:
- non-melee target switches 2,020 / 41 / 36 → 0 / 0 / 0;
- showcase switches 21 → 0;
- no expectation miss added;
- 13 harness families byte-identical, none worse;
- `Solver` and `Legacy` unchanged.

It was reverted under its stop rule for one reason. This morning I restated the Horizon guard on battle 26 (100 zerglings against 6 colossi) to a fixed floor after the B-18 Colossus fix (§34), and §34 made that floor a bar of this trial. The rule lands just under it:

| | Engaged share | Strikes per 1,000 unit-ticks |
|---|---:|---:|
| Floor (§34) | 0.3372 | 28.70 |
| With the rule | 0.3345 | 28.40 |

The trace shows why. At tick 20 of a seed of record, a colossus keeps a zergling it is chasing out of reach instead of re-sorting to the nearest one. That is the 5.0.14 behaviour the rule restores, acting on the colossi's side. The zerglings do not stall.

The battle-33 time-out guard also needs its three predicted clock ends restated with traces, as an earlier work package (WP50) did.

Options:

- **(a) Land the rule.** Restate the battle-26 floor to the rule's figures (0.3344, 28.39) and battle 33's known time-outs, each with its trace, as Q0190 (a) allows for genuine 5.0.14 fixes. The verifier then runs XD, C-0 and the bench before merging.
- **(b) Keep it reverted (default).** The floor stands. A rule that keeps chases must not lower zergling engagement at all.

**Recommendation:** (a). The rule is a 5.0.14 fix that removes about 2,000 non-melee target switches. The 0.8 % drop comes from the opposing colossi now behaving as in 5.0.14, not from a zergling defect. I set the floor only this morning, as a no-regression guard after B-18, not as a 5.0.14 figure. Restating it after seeing the result is the move Q0162 warns about, which is why this goes to you rather than being decided by me.

## Answer

(a) Land `D-H11′` and restate the battle-26 floor (0.3344, 28.39) and battle-33 time-outs with traces — agreed. Removing ~2,000 non-melee target switches is a genuine 5.0.14 fix allowed to restate affected battle guards under Q0190 (a).


## Resolution (orchestrator, 2026-12-09)

Acted on: rule `D-H11′` is re-landed from its commits on `main`'s history (hz-wp80: the flag `3b6162fc`, schema `30395cdf`, the rule `0fc1224e`, golden `ba7f0657`). Guard 1's battle-26 floor is restated to 0.3344 / 28.39, and battle 33's three predicted clock ends are restated, each with its trace, under Q0190 (a). XD, C-0 and the bench run before the merge. It takes the next free checksum schema at its merge, after the transport, Baneling-switch and Liberator/Viking builds now in the merge queue. A Horizon plan note (§34 item 5) records the restatement.
