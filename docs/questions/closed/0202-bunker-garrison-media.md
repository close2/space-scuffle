# Q0202: Generate an attack clip for the Bunker analogue while its passengers fire?

- **Asked:** 2026-12-09 (plan [`2026-12-09-bunker-garrison`](../../plans/2026-12-09-bunker-garrison.md) D-11, §13)
- **Blocking:** no. Generating media costs money, so the plan does not do it without an answer.
- **Default until answered:** (a).

## Question

Once the Bunker plan is built, units inside the Fortress Bunker Dome fire out of it. The dome has real Veo clips for
Idle and Constructing only. The project never fakes media (charter §1.2), so the plan draws only what exists: each
passenger's own tracer or missile starts on the dome's rim and flies to its target.

- **(a) No new media (default).** Fire is shown by the passengers' existing shot effects from the rim.
- **(b) Generate a Veo "Attack" clip** for `fortress_bunker_dome` (its firing slits flashing), through the paid
  `asset_baker` pipeline, played while any passenger is firing. One clip; a small follow-up package.

**Recommendation:** (a) for now; (b) is worth it only if the dome looks inert in captures.

## Answer

(a) No new media — agreed. Keep passengers' shot effects starting at the dome rim until the owner's media pipeline (Q0174 (b)) provides dedicated media.


## Resolution (orchestrator, 2026-12-09)

Acted on: no paid media for the Bunker; plan `2026-12-09-bunker-garrison` §10 and Amendment 1 A1.4 stand.
