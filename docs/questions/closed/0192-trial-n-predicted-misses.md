# Q0192: Trial N (`D-H13`, the fix of the ally-nudge cost B-310) is predicted to miss two bars by small margins. Accept them in advance?

- **Asked:** 2026-12-08 (plan [`2026-11-28-unified-crowd-horizon`](../../plans/2026-11-28-unified-crowd-horizon.md) Amendment 29, §33.8; evidence §10.45; follows Q0095)
- **Blocking:** no. The probe (`WP81`) runs either way; only the build (`WP82`) depends on the answer.
- **Default until answered:** (b). The predicted misses count as misses; the build does not run and B-310 stays open.

## Question

Your ally nudge (Q0095) now shows a cost in the test scenes: an attacker walking round a melee ring to a free point
pushes an engaged ring member along the ring ahead of it, onto the very point it was making for. The ring ends short
and the queue behind stands with room (`arc`: ticks stuck with room 10,114 → 27,094; `deep-queue` 122,077 → 425,777).

Rule `D-H13` keeps the nudge for every ally that needs room at that spot (your Q0095 case is unchanged) but stops an
ally from sliding a member *towards* the point that ally is itself walking to. In planning it restored the rings:
stuck with room 27,094 → 12,633 (`arc`) and 425,777 → 89,634 (`deep-queue`), and more attackers reach their target.
Battle 26 keeps its zergling wins on all 24 seeds, with fewer zerglings left.

The plan records two predicted misses of the bars it carries over, both from more attackers reaching and walking round
rings, and none tuned for:

- **Give-ups in choke scenes rise by one** (`corridor` 314: a fifth attacker beyond a full ring of four gives up; the
  scene's done count is unchanged).
- **Path length, mean finishing time and moving-overlap columns rise** in `arc`, `deep-queue`, `enemy-press` and
  `surround-moving` (e.g. `arc` mean finishing tick 98,646 → 102,541 while 580 more attackers finish; `deep-queue`
  largest moving overlap 0.063 → 0.093, still below the nudge-off figure).

Each is traced on its worst scene in the probe. A trace showing a unit stalled with a reachable point, a Hold Position
unit moved or a member pushed out of its band still fails the trial.

Separately, the crush of two idle enemies in `enemy-press` turned out not to be the nudge's: they flee from their
attackers into each other against the map edge. It is filed as B-311 with its own fix to come.

Options:

- **(a) Accept these predicted misses in advance**, exactly as recorded (give-ups +1 at `corridor` 314; the listed
  columns at or below the plan's predicted values). Any other miss still stops the trial.
- **(b) No advance acceptance (default).** The probe runs; if the misses appear, the build waits for you.

**Recommendation:** (a). Both misses come from the fix working (more attackers reach their rings), and the probe's
traces still guard against real stalls.

## Answer

(a) Accept these predicted misses in advance — agreed (give-ups +1 at `corridor` 314 and the listed column shifts at or below the plan's predicted values). Any other miss, or any trace showing a real stall with a reachable point / Hold Position unit moved / out-of-band push, still stops the trial.

## Resolution (orchestrator, 2026-12-08)

Acted on: the misses listed in the question count as accepted for trial N, exactly as worded: `corridor` 314 give-ups +1, and the listed columns at or below §33.8's predicted values. Any other miss, or a trace showing a stall with a reachable point, a Hold Position unit moved or an out-of-band push, still stops the trial. The `WP81` probe (branch `hz-wp81`, running) reads its verdict with this acceptance. `WP82` (the build) runs once the probe passes and trial K′'s outcome (`WP80`, building) is on `main` (§33.11).
