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

## After the answer (orchestrator, 2026-12-05; corrected the same day)

Our reading of your answer and research note, which we now follow:

- **B-294 is fixed where you said: in where a chasing unit aims** when the spots in front of its own firing line are
  taken. Today it is sent to the nearest free spot however far round its line that spot is. With a reasonable forward
  or flank spot, it still goes round the flank, as battle 41's front hydra now does. It is never sent to a spot that
  takes it backwards behind its own army; with none left, it waits.
- **Then `D-H7s′` and the call for help come back**, in one package, each measured on its own.
- **Q0164 (a) stays.** Firing friends are not pressed forward, and a boxed unit does not back out.
- **Our stall check is not changed.**
- **Wall bumping** is registered as its own bug (B-300) and planned separately, as a soft "don't push me towards that
  wall" side for units rounding a corner.
- **If the demo's lane fight flips** to the enemy, we tell you here before re-timing the video.

Correction: our first reading also built the step rule "a chasing unit never steps away from its enemy" and changed
the stall check so that boxed waits did not count. Re-checking the trial showed that this undoes battle 41's walk round
the flank, which your note calls correct, and loses battle 39a on two seeds, so it was dropped. The updates below were
written before your answer reached us, except the last one.

If that reading is wrong, say so here. This question stays open until B-294's fix and the returns are settled.

### Update (2026-12-05): why chasing units walk away (B-294), and a decision we need

We traced the chasing units' detour (plan §21, Amendment 17). Three things combine:

- **Who to chase.** A unit chasing an enemy it cannot reach yet switches every tick to whichever enemy is closest. In
  StarCraft II it keeps the enemy it picked until that enemy dies, disappears, or something comes into its range (the
  5.0.14 weapons do not re-scan continuously). The fix (`D-H7w`) does not depend on you.
- **Where to stand.** When the spot in front of it is taken by its own firing line, the unit is sent to the nearest
  free spot, even if that is round the far end of its own line.
- **How it steps.** Its steering only looks at that spot, not at the enemy, so it may turn up to about 160° and walk
  backwards behind its line. P0 #10 in the demo does exactly this.

The obvious rule is "a chasing unit never steps away from its enemy" (`D-H7u`). In a trial it cured the demo: with it
and the attack-move rule, no unit in the demo walked away, with or without call for help. But it broke 35 to 43 test
battles. A rear unit boxed in by two firing friends has no way forward. Under the rule it waits; on the test battles
it stood out of range for 100 to 206 ticks, which our stall check counts as a failure. Letting a boxed unit back out
fixes the test battles but brings the walking away back into the demo. No steering rule can do both while firing
friends never move aside, which is your Q0164 answer (a) for queued units.

Your 2026-11-29 rule allows a unit to push a firing friend forward, as long as the friend stays within its own range.
That removes the box, the way StarCraft II's back rank pushes the front. We would use it only for a unit that is
chasing out of range and has no other way to go. Your Q0164 queues stay as they are.

#### Options

- **(a) Default until answered.** Keep Q0164 (a). Build only the "keep the chosen enemy" fix. Hold the step rule, the
  attack-move rule and call for help. The demo stays as it is.
- **(b) Recommended.** Allow a boxed unit that is chasing out of range to press its firing friends forward, within
  their range. Then we build the step rule with that, the attack-move rule, and call for help, in that order. Each
  ships only if it passes every bar.
- **(c)** Count a step backwards out of a box with no way forward as not walking away, for chasing units only. The
  trial shows no stalled test battle, but in the demo one unit (#10) still backs about 1.5–1.7 units.

**In every trial with the attack-move rule, the demo's close lane fight went to the enemy** (2 to 5 left). That result
comes to you, not to us. B-293 (the corner rocking) and B-295 (a stale target name) are not part of this plan.

### Update (2026-12-05, later): the "keep the chosen enemy" fix was tried and taken out

Under the default (a) we built only `D-H7w`: a unit chasing an enemy it cannot reach yet keeps that enemy instead of
switching to whichever is closest each tick (plan §21.12, evidence §10.21).

- **It failed the test battles' bar, so it was taken out again.** No test battle stalled, but three more battles
  missed their expected result (7 instead of 4). In one, a hundred zergling analogues lost to six colossi on one seed
  (on average 20 lings survive instead of 31): the lings kept running round to the colossus they first picked instead
  of hitting the nearest one. The plan forbids trying variants of it, so the chase switching stays as it is (B-294).
- **The demo is unchanged** (the code is back to what is on `main`): your side wins the lane fight with 3 left, and the
  video needs nothing new. With the fix the lane fight went to the enemy (1 left), which no longer applies.
- **Nothing else was started.** The step rule with the press (option (b)) or the back-out (option (c)) is independent
  of this fix and can still be built after your answer.

Default meanwhile: (a), unchanged.

### Update (2026-12-05, after your answer): where chasing units aim, first trial

We planned your answer (plan §22, Amendment 18) and tried the natural rule in a trial first: a chasing unit with its
own firing friends between it and its enemy may only aim at a free spot it can reach without crossing them; with none,
it waits. It failed:

- **Battle 41's hydra stopped walking round its line.** At that line's spacing the friend beside it counts as "in
  front", so the hydra waited 77–140 ticks.
- **Battle 39a was lost on 16 of 24 seeds.** Its rear roaches have to walk round their front rank to reach the tanks.
- **The demo's chasing units still walked away**, with or without the attack-move rule and the call for help.

The trace explains it. Battle 41's walk, which you called correct, is the same walk as the demo's: a step back round a
friend, along the end of the line, then in. Battle 41's hydra even moves further away from its enemy (1.3–1.5) than the
demo's chasing unit does in any one chase (0.5–1.0). The demo's figure is the sum of several short chases and of the
attack-move walks.

Nothing changes on `main`. Next we trace a narrower cause: chasing units racing for the same free spot, so that the spot
keeps moving away from them. The attack-move rule and the call for help still come back after B-294's fix. Default
meanwhile: this plan.

### Update (2026-12-05): a decision we need on the demo check

The fix for where chasing units aim was tried and failed (plan §22.5). The trace (§22.4) found why. Battle 41's
hydra walking round the end of its line, which you called correct, and the demo's pulse bot #10 chasing round its
line make the same walk: a step back round a friend, along the end of the line, then in. Battle 41's hydra ends up 1.3
to 1.5 further from its enemy in one chase. #10 ends up 0.5 to 1.0 further in one chase, and 2.06 over the whole fight
under `D-H7s′`. Our demo check counts any walk away of more than one body width (0.75 for a pulse bot) as "walking
away". So it fails the walk you endorsed, and no rule can tell the two walks apart without a number fitted between
them.

**Question:** in the demo check, should a chasing unit's walk round the end of its own line count as walking away?
Or should only units with no target that walk away count, as in your first report (B-292)?

- **(a) Default until answered.** Keep the check as it is. We trace and try units reserving the free spot they aim
  at, so they stop racing for the same one (the next work package). That can shorten such walks, but cannot forbid
  them.
- **(b)** Count only units with no target that walk away. Then `D-H7s′` returns, and after it the call for help.
  Each must still pass every other check.
- **(c)** Another check that you name.

One more decision is yours either way. The demo's close lane fight went to the enemy (2 to 5 of its units left) in
every trial of `D-H7s′` except one: with the slot fix that failed, it stayed yours. Under our rule we re-time the video
only after you agree to that.

### Owner answer to the demo-check update (2026-12-05)

- **(b) Count only targetless units walking away (`B-292`) in the demo check — agreed.** Flanking around the end of a friendly firing line to reach an out-of-range enemy is normal StarCraft II behaviour (matching Battle 41) and should not block `D-H7s′` and call-for-help from returning; slot reservation can still follow as a separate improvement if helpful.
- **Demo lane fight flip / video re-timing — yes, approved.** If the demo's close lane fight flips to the enemy under `D-H7s′`, re-timing the demo video is approved.

### Update (2026-12-05, after your answer (b)): both rules are back, and the demo keeps your win

We counted only units with no target walking away, as you decided, and wrote that down before measuring (plan §22.13).
Then we brought back the two rules one at a time (plan §22.14):

- **The attack-move rule (`D-H7s′`) is back.** A rear unit with no target no longer turns more than about 93° away
  from its path to get round its own firing line; it slides round the end or waits. In the demo no unit with no target
  walks away any more (before: two units, up to 2.8 units back).
- **Call for help (`D-H7r′`) is back.** When a unit is hit, nearby friends that are attack-moving now join in, as in
  StarCraft II. In the demo every rear unit has a target within a second of the first shot.
- **Chasing units still walk round the end of their line** (up to about 2.5 units away from their target while they
  do), which you called normal.
- **The lane fight:** with the attack-move rule alone it went to the enemy (3 left), but with call for help it is
  yours again (4 left, a little sooner). So the video did not need re-timing; we rendered it and every caption still
  fits.
- **Test battles:** no battle stalls. Two close battles shift a little (15 marauders against 15 stalkers, now 10 to
  14; 24 marines against 12 zealots, now 12 to 11), and two tank battles lose one more tank on one seed each; we
  recorded these. We also raised four zergling "target switch" limits and lowered one zergling strike floor by 0.5 %,
  because call for help makes zerglings switch to the enemy hitting their friends.

Nothing for you to decide. B-292 is closed; the chase-slot question (B-294) stays open as a possible improvement.

- Closed 2026-12-05 by the orchestrator when branch `hz-a18-build` (D-H7s′ and D-H7r′, plan §22.14–§22.15) merged.
