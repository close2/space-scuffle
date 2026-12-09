# Q0197: When an unburrow has no `Stats` section, when does the unit come up?

- **Asked:** 2026-12-08 (plan [`2026-12-08-zerg-burrow`](../../plans/2026-12-08-zerg-burrow.md) §13)
- **Blocking:** no. Each option is a data change plus one rule.
- **Default until answered:** (a). The unit stays burrowed (hidden, unarmed, in the burrowed collision class) until its unburrow animation ends, as the Lurker analogue does today. That is 9 ticks for the Zergling, 18 for the Baneling, 22 for the Ultralisk and 11 for the Lurker.

## Question

StarCraft II 5.0.14 describes a morph in sections, each driving one subsystem (Q0069). The unburrow morphs of the Zergling, Baneling, Ultralisk and Lurker have no `Stats` section, which is the one that swaps the unit type. They have only an `Actor` section (the animation: 0.5, 1, 1.25 and 0.625 s). The Zergling's morph also has an `Abils` section with delay 0. The sources are `voidmulti` AbilData:267–273, `liberty` :2578–2597, `voidmulti` :218–260 and `voidmulti` :181–187.

Read by Q0069's rule, a missing `Stats` section swaps the type at once. The unit is visible and solid as soon as it starts to unburrow, and acts when the animation ends (or at once, for the Zergling). Our Lurker analogue instead stays burrowed until the animation ends.

- **(a) Keep the Lurker's precedent for all four (default).** Everything switches when the animation ends.
- **(b) Swap the stance when the unburrow starts, and let the unit act when the animation ends.** The Lurker analogue changes too: it becomes visible and loses its spines 11 ticks sooner. No shipped world is predicted to move.
- **(c) As (b), but the Zergling acts at once**, honouring its `Abils` delay of 0.

**Recommendation:** (b), which follows Q0069's rule. Choose (c) if the Zergling's `Abils` section should count too.

## Answer

(a) Keep the Lurker's precedent for all four (stay burrowed/hidden until the unburrow animation ends) — agreed. In StarCraft II, an unburrowing Zergling, Baneling, or Ultralisk remains hidden/cloaked without detection until the unburrow animation completes; swapping stance/visibility at animation start would break unburrow stealth (e.g. Baneling mines).


## Resolution (orchestrator, 2026-12-09)

Acted on: plan `2026-12-08-zerg-burrow` builds the Lurker precedent for all four unburrows. The owner's reason (unburrow stealth, for example Baneling mines) is recorded in the plan when it is built.
