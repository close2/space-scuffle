# Q0176: With several units selected, should one Morph command morph one of them or all of them?

- **Asked:** 2026-12-04 (morphs plan `2026-12-02-morphs-larva-warpin-power` WP1; its Q-D)
- **Blocking:** no
- **Default until answered:** (a). One command morphs one unit, as StarCraft II does; the player repeats the command
  for more. This is what WP1 builds and tests.

## Background

A morph turns a unit into another type in place: a Roach analogue into a Ravager analogue, a Hydralisk analogue
into a Lurker analogue, a Corruptor analogue into a Brood Lord analogue. The morph model is built (WP1); no shipped
row uses it yet.

In StarCraft II 5.0.14 every morph ability carries `Flags BestUnit 1` (`voidmulti` AbilData:1699, `void` :220,
:250, `liberty` :2529). So a Morph command given to a selection of ten Roaches morphs **one** of them. Players morph
several by pressing the key once per unit ("rapid fire"). Siege Mode, by contrast, has no `BestUnit` and sieges every
selected tank. The plan's WP0 records this as finding V4 (Amendment 1).

## Question

With several units selected that can all morph, what should one Morph command do?

- **(a) One unit (default, as StarCraft II).** The first selected unit that is free to morph morphs. The others are
  left exactly as they were. Pressing the command again morphs the next.
- **(b) Every selected unit.** Each one that can pay morphs, in id order, until money or supply runs out. This would be
  a recorded deviation that allows more.

Recommendation: (a). It matches the game and the economy of the morph (each press is a separate payment). (b) is easy
to add later as an option.

## Answer

(a) One unit — agreed. One Morph command morphs a single selected unit (the first free unit), matching StarCraft II 5.0.14 (`Flags BestUnit 1`) and avoiding accidentally spending resources across an entire selection on one press.

## Resolution

Answered (a) by the owner on 2026-12-04 (`e79df2a0`). This was built as the default in morphs plan WP1
(`UnitOrder::Morph` reaches the first free source of the selection). The client sends one order per press (WP3).
Closed 2026-12-04 by the orchestrator.
