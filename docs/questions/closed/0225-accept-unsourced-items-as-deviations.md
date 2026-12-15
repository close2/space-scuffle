# Q0225: Accept six unsourced behaviours as recorded minor deviations?

- **Asked:** 2026-12-14 (open-bug survey `docs/evidence/2026-12-15-open-bug-survey.md` P-6; filed by the orchestrator)
- **Blocking:** no
- **Default until answered:** (a). Nothing changes: the six rows stay open as research items and B-176's `Move`
  half stays deferred.

## Question

Six rows of the bug register ask what StarCraft II 5.0.14 does where the game data do not say, and no secondary
source settles it. Our behaviour today is a reasonable reading in each case:

- **B-5:** whether damage point and backswing hold an automatically attacking unit.
- **B-89:** whether the Liberator analogue's anti-air weapon turns on the `Liberator` turret (ours is a hull weapon).
- **B-96:** what happens to an order queued behind a switch into an anchoring mode.
- **B-315:** what Blink's and Shadow Stride's `TeleportFlags TestCliff` tests (sc2mapster marks it unknown).
- **B-339:** whether a permanently cloaked unit (the Dark Templar) is concealed while it warps in (ours: from
  creation).
- **B-351:** what collision `PeonDisableCollision` removes on Terran and Protoss builds (not modelled).

Options:

- **(a) Keep them open as research** (default).
- **(b) Accept each as a recorded minor deviation** that keeps today's behaviour, with a pointer to reopen it when a
  source appears. B-176's `Move` half then becomes a short note: refuse a non-queued `Move` to a unit whose settled
  stance is anchored (sourced: `liberty` UnitData:5172–5174), and keep the queued case with B-96.
- **(c) Name a source** (a replay, an editor test, a reference) for any item, and that item is planned against it.

**Recommendation:** (b), with (c) for any item you know the answer to.

## Answer


(b) Accept all six unsourced behaviours (B-5, B-89, B-96, B-315, B-339, B-351) as recorded minor deviations (reopen if a source appears; settle B-176's Move half) — agreed (2026-12-15).
