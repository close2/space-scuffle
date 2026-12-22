# Q0273: The clean-room yield is fixed; should the crowded-choke bar now be judged without it?

- **Asked:** 2026-12-21 (building agent `cleanroom-wp16`, plan `docs/plans/2026-12-20-cleanroom-movement.md` Amendment 23)
- **Blocking:** no
- **Default until answered:** (a)

## Question

Q0272 (default (a)) asked for a yield that remembers its friend. It is built: a unit that gives way to a friend now
waits only for that friend, only while the two block each other, and for at most two seconds; units that wait for
their own reason (queueing, standing rows) are held exactly as before, which is why the surround case that broke the
last attempt is unchanged. Every other scene set is unchanged or within all its limits, and the test seed passes.

In the 400-unit choke scene, waiting now takes 117 unit-ticks (before the first fix 3,380). The scene reads worst unit
23 reversals and maximum overlap 0.870 (limits 15 and 0.75; before this round 30 and 0.889). The worst unit reverses
over two thousand ticks of being pushed in the crowd, and only one of its 23 reversals is near a wait: what remains
is the crowd pushing moving bodies, not the yield.

Options:

- **(a) Recommended:** keep this fix; keep B-425 open but reword it as the crowd's contact pushing in `big_choke`, to
  be judged with the contact layer at WP-C8.
- **(b)** Keep this fix and close B-425: the yield's causes are fixed, and the choke limits become WP-C8's bars.
- **(c)** Revert to the previous round (worst 30, overlap 0.889).

## Answer

(a) (owner, 2026-12-21).

## Resolution

Carried out as (a): the fix is kept; B-425 stays open and records the residual as the crowd's pushing, not the yield (`691639caf`).
