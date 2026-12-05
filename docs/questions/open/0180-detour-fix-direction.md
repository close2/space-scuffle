# Q0180: Units walking away from the fight in the demo (B-292). Both fixes cured the video but broke other battles. How should we proceed?

- **Asked:** 2026-12-05 (follows your report on the demo video; plan `2026-11-28-unified-crowd-horizon` §18, Amendment 14)
- **Blocking:** no
- **Default until answered:** (a). Trace why the fixed versions stall the test battles, then propose one new rule. Nothing
  ships until it passes every bar.

## Background

You saw units in the demo video walk away from the battle. The cause is confirmed (B-292). Rear units on attack-move
have no target yet, because the enemy is about 7 away and their scan range is 5.5. Their own firing line blocks them,
and Horizon then lets them turn up to about 160° off their path. So they back away and walk round behind the line.
The old Solver pipeline did not do this.

We built three fixes from Amendment 14, each measured on its own. Each one cured the video but failed the battle matrix,
so all three were reverted. Nothing on `main` changed.

| Fix | Video | Problem elsewhere |
|---|---|---|
| Call for help also reaches attack-move units (as you described SC2) | not cured alone | 7 fights time out: after answering a call and killing its target, a unit resumes its old attack-move to a point out of sight of the last enemies, and both sides then wait until the clock runs out |
| Turn cap of about 60° for units blocked only by allies | nearly cured | Battle 41: rear Hydralisk analogues stand idle behind their line while the Void Ray analogue kills a friend (without the cap they walk round and survive) |
| The same cap for units chasing a target out of range | cured | 6 more time-outs; one harness family much worse |

Evidence: plan §18.10, `docs/evidence/2026-11-28-unified-crowd-horizon.md` §10.18, and the contact sheet in
`~/scratch/hz-detour/showcase/`.

## Options

- **(a) Trace and retry (default).** First trace why the fixed versions stall. Some time-outs may be our test battles'
  own set-up: units whose attack-move ends out of sight of each other also stop in StarCraft II. Then propose one rule,
  measured the same way.
- **(b) Ship call for help as StarCraft II does it**, and treat those time-outs as test-battle set-up to fix in the
  battle data (for example, attack-move targets that end in sight of the enemy). The detour itself would then need
  (a) as well.
- **(c) Leave it.** B-292 stays recorded as a known Horizon difference for now.

**Recommendation: (a).**

## Update (2026-12-05): what the trace found

The trace (plan §19, Amendment 15) supports (a), with one rule and one test-battle fix:

- **Call-for-help time-outs are a test set-up artefact.** In Battle 31 each side attack-moves to a point behind the
  enemy. After the fight splits up, survivors walk on to their points out of sight and stop there, as StarCraft II
  units would. With both sides attack-moving to the middle, every time-out goes away.
- **The 60° cap was wrong.** One ally standing close blocks a whole ±60° cone, so a rear unit could never step
  sideways round it. StarCraft II units slide round along the tangent.
- **New rule, D-H7s.** An attack-moving unit blocked by allies may turn up to about 93° from its waypoint; more only
  if walls or enemies leave nothing within that. The 93° comes from two existing constants: it is the smallest turn
  that always leaves a way past any single ally.
- **Probe on development seeds:**
  - The demo's detour is gone.
  - Battle 41 is fixed: all six hydras survive.
  - Harness scenes are no worse.
  - In the demo's close lane fight, two of your rear pulse bots now wait at the edge of scan range instead of walking
    away, and the lane fight flips to the enemy (1 unit left).
- **Call for help reaching attack-movers is deferred.** With it, rear units become pursuers, and a separate pursuit
  defect (B-294) brings the detour back. It returns together with that fix.

What we do meanwhile, under (a): build D-H7s, ship it only if it passes every bar, and re-time the demo if its lane
fight flips. If you would rather hold B-292 until call for help and B-294 land together, say so here.

## Update (2026-12-05): D-H7s built and reverted

We built D-H7s and the battle-31 data fix (plan §19.12, evidence §10.19). The data fix stays. D-H7s did what the probe
said: the demo's detour is gone and all six of battle 41's hydras survive. But its waiting makes close fights last
longer, and in battle 41 that shows a front hydra standing just out of range for more than 100 ticks, boxed between two
friends it may not push. That hydra does the same on `main` for about 90 ticks; the longer fight only pushes it over
our stall bar. The stop rule we fixed in advance reverts the rule in that case, so D-H7s is reverted and B-292 stays
open. The boxed hydra is registered as a new bug (B-296). In the demo, D-H7s also flipped the close lane fight to the
enemy (1 unit left).

Nothing on `main` changes except battle 31's attack-move points. A next attempt needs B-296 fixed first, or your
ruling that a stall which exists on `main` and is only made longer by the rule does not count against it. Default
meanwhile: (a), unchanged.

## Update (2026-12-05): why the boxed hydra stands (B-296), and the next attempt

We traced the boxed hydra (plan §20, Amendment 16). It stands because the code that picks where a chasing unit should
go to get in range thought the spot right in front of it was free. It ignores every unit standing below the cliff,
because the Void Ray hovers over high ground and the check asks "is this unit on the same ground as the target?". So it
kept sending the hydra into a gap narrower than its body, between two friends that are firing and therefore do not
move aside. With the check asking "is this unit on the same ground as the spot it is blocking?" (no new numbers), the
hydra walks round its line instead. Among the test battles this changes battle 41 only, flags no stall, and with
D-H7s added back no run stalls and all six hydras survive (seeds 4, 7, 16 and 20 end at ticks 128-129 instead of 138-149).

Plan: ship that fix first; then bring D-H7s back, measured against the same bars as before. Our trial run says
D-H7s will probably still fail one bar in the demo: with the fix, chasing units now see that the spots in front of
their line are taken, and one of them (P0 #10) walks about 2 units sideways to a free spot past the end of its line.
That is B-294, the chasing units' own detour. If the real build confirms it, we plan B-294 next and bring D-H7s and
call for help back after it. In the trial the demo's close lane fight still goes to the enemy (3 left); that result
comes to you, not to us.

Two points for your information, with what we do meanwhile:

- Your 2026-11-29 rule would also let the hydra nudge its two firing friends apart (within their weapon range). Q0164
  chose waiting over nudging, and we keep that unless this fix fails.
- After the fix the hydra walks round to the far end of its line, where the friends behind it have already taken the
  free spots, so in this short fight it sometimes never gets to shoot. This is the same slot-choice problem as B-294
  and will be fixed with it.

Default meanwhile: (a), unchanged.

## Update (2026-12-05): the boxed hydra is fixed; D-H7s′ built and reverted, as predicted

We built both steps of the plan (plan §20.11, evidence §10.20):

- **The boxed hydra (B-296) is fixed and stays.** The check now asks whether a unit stands on the same ground as the
  spot it blocks. In battle 41 the front hydra walks round its line instead of standing in the gap; no test battle
  stalls, all six hydras survive on every seed, and the harness is no worse. Elsewhere it changes only battle 41, one
  harness family a little, the golden replay (re-recorded) and some details of the demo.
- **D-H7s′ (the 93° rule, corrected by one unit) was built and reverted again.** It failed the demo bar, as the trial
  said it would: one of your pulse bots (P0 #10), chasing an enemy out of its range, walks about 1.6 west to a spot past
  the end of its line (2.06 against a bar of 0.75). That is B-294, the chasing units' own detour, not the attack-move
  rule; under the rule the demo's lane fight went to the enemy (3 left).
- **The demo as shipped (with the fix only):** the lane fight is still yours (3 left, against 5 before) and every scene
  still shows what its caption says, so the video needs no re-timing. Units still walk away in it: two of your rear
  pulse bots on attack-move (B-292, about 1.2 and 2.8 units) and two chasing units (B-294, about 2.0 and 1.0).

Next, under (a): plan B-294 (where chasing units go when the spots in front of their line are taken), then bring back
D-H7s′ and call for help after it. Default meanwhile: (a), unchanged.

## Answer

(a) Fix it now — agreed: plan and fix B-294 (chasing-unit slot selection when front spots are full), then bring back D-H7s′ and call-for-help together.

**Research note on boxed units in StarCraft II (checked 2026-12-05):**
- In SC2, units blocked behind a friendly firing line **do not turn ~160° backwards** to walk behind their own army. Instead, they slide along the tangent / wait in place ("jitter" or stay boxed when physically hemmed in by collision radii) if no forward/sideways gap is open.
- However, when an **attacking/chasing unit** has a target out of range and a clear flanking path exists around the edge of a narrow firing line (so it is *not* completely boxed in on all sides), SC2 pathfinding **does** route it around the flank to form a natural arc/concave (matching what happened to Battle 41's hydras once B-296 was fixed).
- So the owner's intuition holds for the backward detour (boxed/rear units should never walk backwards away from the fight, which D-H7s′ addresses), while flanking around a narrow line toward an out-of-range target is expected when a reasonable forward/flank slot exists (B-294 bounds where those chasing slots are chosen so units don't detour far west/away).

**Additional owner note (wall bumping / corner push resistance, 2026-12-05):** Units still bump into walls in the demo video. Consider giving units a soft directional constraint / block ("do not push toward that side") when they know they are pathing around a corner and being pushed laterally would drive them against the wall.
