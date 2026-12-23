# Q0269: Keep the B-417 contact fix although one validation set misses the surround fill bar by 0.3 %?

- **Asked:** 2026-12-21 (building agent `cleanroom-wp12`, plan `docs/plans/2026-12-20-cleanroom-movement.md` Amendment 21)
- **Blocking:** no
- **Default until answered:** (a)

## Question

The clean-room pipeline (not the default) let a friend press a still unit into an enemy that can never move. B-414's
yield made such still units common in the melee surround scenes: on the development set the enemy overlap reached
0.143 of the radius sum, against the bar of 0.10 (B-417). Amendment 21 treats the immovable enemy as terrain in the
contact layer's last pass too. The unit gives way to it, and a friend then gives way to the unit. With the fix, the
development case's overlap is 0.000 in every arm and every Amendment 6 (a) bar holds on every set, with one
exception. With locomotion off (the `off` arm), validation seed 9,600,004's summed surround fill time is 55.9 s,
against a cap of 55.8 s (1.15 × the prototype's 48.5 s). The catalog and split arms pass (55.6 s). Separately, one
case's enemy overlap rose from 0.004 to 0.007, which breaks the pre-registered "no case's enemy overlap above the
reference's" rule.

The trace (evidence §12) shows that neither is a slowdown or a push. In the case whose fill time rose (9.6 → 11.2 s),
the fixed build has as many attackers as the reference, or more, at every sample from tick 475, and one more at the
end (47 against 46). The fill time is measured to 90 % of that end count, so the mark moved from 42 to 43
attackers. That case's enemy overlap fell from 0.032 to 0.005. The 0.007 overlap is a moving unit that the new rule
does not touch, reached on a different path.

Options:

- **(a) Recommended:** keep the fix. Record the fill miss as a measured effect of one extra attacker and the 0.007
  overlap as path noise. B-417 is closed.
- **(b)** Revert the fix. B-417 stays open: the development set's surround case keeps units 14 % deep inside enemies
  under catalog locomotion.

## Answer

(a) (owner, 2026-12-21).

## Resolution

Carried out as (a): the contact fix is kept and B-417 is closed (`3d4c77bbc`).
