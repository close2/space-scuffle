# Q0220: Five engine details of a caster turning to face its target that no data field states (U-58 to U-62)

- **Asked:** 2026-12-14 (plan [`2026-12-14-cast-facing`](../../plans/2026-12-14-cast-facing.md) §13; B-367)
- **Blocking:** no. Each default is one rule with its own test.
- **Default until answered:** the defaults below, chosen as the closest reading of StarCraft II 5.0.14 (your Q0216
  answer). The build will make them.
- **State (2026-12-14):** every default is built on branch `facing-build` (plan As built, rounds A and B): U-58 by
  WP3 (every catalog spell and Shadow Stride take `Arc 0`; Amendment 1 extends the gate to teleports), U-59 to U-62
  by WP2. An answer of option (b) or (c) for U-58 changes only `facing_arc_deg` in `units.ron`; the others change
  one rule each.

## Question

In StarCraft II a spellcaster turns to face its target before most spells start. The game data give each targeted
ability an `Arc`, the cone in front of the caster that the target must be in. The Liberator's Defender Mode has
`Arc 0`, so the Liberator turns until it faces its circle exactly. The Stalker's Blink has `Arc 360`, so the Stalker
never turns. Today our casters never turn for a spell. The plan adds the turn, at each unit's own turning speed: at
most 4 game ticks (about a fifth of a second) for a High Templar, Infestor, Viper or Queen facing the wrong way. The
data leave these details open:

- **U-58.** Most spells (Psionic Storm, Fungal Growth, Neural Parasite, Abduct, Blinding Cloud, Graviton Beam,
  Inject Larva, Microbial Shroud, the Dark Templar's Shadow Stride) set no `Arc` at all, so they use an engine
  default that the data do not contain. A third of all targeted abilities set `Arc 360` by hand, and the Dark
  Templar's `360` was written and then commented out. *Default: the engine default is `Arc 0`: the caster turns to
  face its target exactly, then casts.* Option (b): the default is `360`, and only Defender Mode turns. Option (c):
  another width, if you measure one.
- **U-59.** Abilities also carry `ArcSlop` (11.25° by default), which the editor describes as how far a moving target
  may drift out of the arc before the ability is cancelled. *Default: the cast starts when the target is inside the
  arc itself, as a weapon's first shot does; `ArcSlop` is not used, because none of our spells has a wind-up stage in
  which it could cancel, and it does not end a channel such as Neural Parasite.* Option (b): the cast may start with
  the target up to `ArcSlop` outside the arc. Option (c): a channel ends when its target moves further than that
  outside the arc.
- **U-60.** The editor's documentation says autocast abilities are "occasionally" cast without turning, with no
  further detail. *Default: autocasts turn and face like ordered casts.* Option (b): autocasts never turn.
- **U-61.** Some spells may be cast while the caster still slides to a stop (the Phoenix's Graviton Beam, the Viper's
  Abduct). *Default: the caster turns towards its target while it slides, and casts on the first tick it faces.*
  Option (b): it keeps facing the way it slides and turns only once stopped.
- **U-62.** *Default: the direction to the target is measured from the caster's centre to the target's centre (or
  the target point), and a point right under the caster needs no turn.*

**Proposed check in the editor's unit tester:** a High Templar facing east ordered to storm a point due west,
logging its facing and the storm's start each game loop; the same with Fungal Growth from an Infestor and Abduct from
a Viper; a Medivac with Heal on autocast whose patient stands behind it (its `Arc` is 15); a Phoenix flying past a target and casting
Graviton Beam on it from behind; and a Neural Parasite whose target walks around behind the Infestor.

## Answer

Defaults (closest reading of StarCraft II 5.0.14) — agreed (2026-12-14).
