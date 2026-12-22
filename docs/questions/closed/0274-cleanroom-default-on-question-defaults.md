# Q0274: Make the clean-room pipeline the default while its open questions stand on their defaults?

- **Asked:** 2026-12-21 (planning agent `plan-cleanroom-c8`, plan `docs/plans/2026-12-20-cleanroom-movement.md` Amendment 24)
- **Blocking:** no
- **Default until answered:** (a)

## Question

The clean-room pipeline (`Cleanroom`, plan `2026-12-20-cleanroom-movement`) is built for every unit and every order.
Its last work package, WP-C8, makes it the game's default movement in place of `Horizon`. WP-C8 has five rounds and
its criteria are pre-registered in Amendment 24. Eight owner questions of the plan are still open. Each one has a
default, and the pipeline is built on that default:

- Q0261: the cost bar;
- Q0263: a noise-floor reading;
- Q0264: two small WP-C6 misses, one of them an adversarial worst-unit cap of 4 that measures 5;
- Q0265 and Q0266: two contact rules between enemies that stand still;
- Q0267: air contact;
- Q0269: a 0.3 % fill-time miss;
- Q0272: a yield that remembers the friend it yields to.

Q0264 (a) and Q0269 (a) are the only reasons two pre-registered bar rows count as passed. Q0261 (a) is the cost bar
the switch must meet.

Options:

- **(a) Recommended:** switch at WP-C8 on these defaults. An answer that differs later becomes its own amendment,
  and the battles it moves are restated with traces under Q0190 (a).
- **(b)** Switch only after Q0261 and Q0264 are answered: they decide the switch's cost bar and one of its bar
  rows. Other answers follow as in (a).
- **(c)** Switch only after all eight are answered.

## Answer

(a) (owner, 2026-12-21).

Done 2026-12-21: `assets/catalog/movement_rules.ron` selects `Cleanroom` (branch `cleanroom-switch`).
