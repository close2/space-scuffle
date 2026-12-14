# Q0217: Who gets the refund when a controlled unit's morph is cancelled?

- **Asked:** 2026-12-12 (plan [`2026-12-12-sc2-mechanic-gaps`](../../plans/2026-12-12-sc2-mechanic-gaps.md)
  Amendment 1; evidence F-W4; B-326)
- **Blocking:** no.
- **Default until answered:** (a), keep today's rule.

## Question

Since the mechanic-gaps batch, a unit under Neural Parasite may morph (for example a Zergling into a Baneling). The
controlling player pays the minerals and gas (Q0216 U-41). If that morph is then cancelled, today's rule refunds the
minerals and gas to the unit's **original owner**, because the morph in progress does not record who paid.

- *Default (a): keep it.* The original owner receives the refund of a morph the controller paid for. It needs no new
  state and only arises when a controller starts a morph and then cancels it before the parasite ends.
- Option (b): refund the player who paid. This needs a recorded payer on every morph in progress, a new field in the
  checksum (one more schema step), outside this batch.

**Proposed check in the editor's unit tester:** neural a Zergling, morph it into a Baneling as the controller, cancel
the morph, and read both players' minerals.

## Answer


Default (a) — keep today's rule (original owner receives the refund) (2026-12-14).
