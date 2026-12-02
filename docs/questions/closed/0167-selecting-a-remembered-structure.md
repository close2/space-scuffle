# Q0167: Can a remembered enemy building in the fog be selected or attacked?

- **Asked:** 2026-12-02 (plan `2026-12-02-fog-of-war-presentation`, D-6, §8)
- **Blocking:** no
- **Default until answered:** (a).

## Background

You asked that buildings already discovered stay visible in the fog, frozen as they were last seen. That memory exists in the simulation, and the fog plan makes it look right: opaque, dimmed, the building stage frozen, the ground around it darkened.

StarCraft II shows such a building as a "dimmed version of the unit left behind", with no health shown. A secondary source says it cannot be selected while in the fog. We could not confirm that against the game itself.

## Options

- **(a) Neither selectable nor targetable (default, today's behaviour).** It is an image, and a click on it is a click on the ground.
- **(b) Selectable, read-only.** A card and portrait of its last-seen state, no health bars, no orders.
- **(c) Selectable and attackable.** Units walk to it and attack whatever is really there. This needs a new simulation order rule and its own plan.

**Recommendation: (a)**, unless you remember StarCraft II behaving otherwise.

## Answer

(a) Neither selectable nor targetable — agreed. This matches StarCraft II: a remembered enemy building in the fog is a dimmed visual snapshot only, not clickable/selectable or target-lockable (clicking or attack-moving targets the ground underneath).

## Resolution

Carried out as the default. Remembered structures are never picked, selected, inspected or targeted (fog plan WP1
and WP2, tests "never picked"). Fog plan WP4's review also checks that a click or attack-move on a remembered image
reaches the ground underneath. Closed 2026-12-02 by the orchestrator.
