# 3D effects: how they are stored and how units ask for them

The owner's question of 2026-12-28: units should request 3D effects for their models, their projectiles and their damage.
For two readers: the owner (section 1), and the agent that models with the kit of `close2/space-scuffle-3d-models`
(sections 3 and 5). **Exists** means it is in the game today; **proposed** means nobody has built it.

## 1. Does it make sense?

- **Yes: a unit asks for its effects by name.** It already does so today, and it should stay that way. The effect itself is
  stored once and shared: `spore_bolt`, for example, serves six units and two buildings.
- **Yes: the model must say where its weapon is.** This gains most. Shots start at the edge of the bubble today; the gun
  tips of the three shooters that have a 3D model lie 1.0 to 2.5 bubble radii from the middle, to the side and higher up.
- **Partly: 3D projectiles.** They are in the air for only 0.03 to 0.36 seconds (full range, top
  speed). Rockets, a grenade and spines are worth a small model; balls of acid, spores and plasma would look as they do now.
- **No: 3D fire, smoke, sparks, beams and shock rings.** They stay as they are. Solid pieces are worth it: wreckage, spines.
- **No: an effect must not decide damage.** Its size, place and time come from the match, never from the model file.

## 2. Where each thing is stored

| Thing | File | Made by | Example | State |
|---|---|---|---|---|
| Which effect a unit uses | `assets/catalog/units.ron`, `structures.ron`: `effects` | game | `travel: Some("grenade_lob")` | exists |
| What an effect looks like | `assets/catalog/effects.ron` | game | `grenade_lob` | exists |
| Where a weapon's tip is | the unit's own `.glb`, as a bone | modelling agent | `fx_muzzle.L` | proposed |
| When a strike falls | `assets/catalog/unit_models.ron`: `attack` | game | `strike: 0.38` | exists |
| The shape of a solid piece | `effects/<slug>/<slug>.glb` in the models repository | modelling agent | `effects/grenade/grenade.glb` | proposed |
| The same, reduced for the game | `assets/models/effects/` | game's tool | `grenade.unitmodel` | proposed |

- `units.ron` and `structures.ron` need no change, which matters: they belong to the rules that two players' games compare before a
  network match, `effects.ron` and `unit_models.ron` do not. So a new look never keeps two players apart.
- The trails, bolts and flashes painted in Blender (`UNIT['fx']`) are only in the videos, not in the `.glb`. They show the
  game's side what is meant; they are not delivered.

## 3. Rules for the modelling agent (proposed)
### 3.1 Marks on a unit: bones, not empty nodes

The kit exports only the mesh and its skeleton, so an empty object would be lost. A bone without any mesh on it is exported
(`root` is one in the units of today), and it moves with its parent in every clip.
- In `unit.py`: `bone('fx_muzzle.L', tip, tip + direction * 0.1, 'barrel.L', s)`. The bone's **head** is the point, and it
  **points** where the shot leaves. Its parent is the part that carries it: barrel, hand, jaw, tail.
- Bind no mesh to it, do not scale it, and add no clip for it.
- A unit without marks still works: its shots start at the bubble's edge as today.
- Deliver the unit's `<slug>.glb` again (`unit.sh <slug> glb`); new pictures and videos are not needed.

| Bone | Meaning | Which units |
|---|---|---|
| `fx_muzzle` | Where a shot leaves: gun tip, mouth, stinger, casting hand | the 33 units whose weapon names a `travel` effect; units that cast |
| `fx_muzzle.L`, `fx_muzzle.R`, `fx_muzzle.0.L` ... | Several tips. The game takes them in turn, in the order of their names | twin guns, batteries |
| `fx_trail_a.L`, `fx_trail_b.L` | Inner and outer end of a blade or claw that draws a trail | melee units, later (section 6, step 7) |

- **No mark for hits.** A hit shows on the side that faces the attacker, which one fixed point cannot say.
- **No mark for engine glow.** A glowing material of the unit's own model does that already.

### 3.2 Models of solid pieces

- **Delivery:** `effects/<slug>/<slug>.glb`, with its source script and a picture; variants `<slug>_a.glb`, `<slug>_b.glb`.
- **Axes:** as the units: `+X` ahead, `+Y` up in the `.glb`. A projectile flies towards `+X`.
- **Origin:** a projectile: its middle. Wreckage: its middle. A spine that comes out of the ground: the middle of its foot.
- **Scale:** a projectile has its true size, one metre is one map cell. Wreckage and ground spines have a longest side of
  exactly 1 metre; the game scales them to the unit or to the area that is hit.
- **Materials:** plain colours, no atlas and no textures; glowing parts in a material of their own with emission. Normal
  maps, metalness and clear coat are dropped. No transparency.
- **No skeleton, no clips; no flame, smoke, trail or shadow.** The game adds these and flies, spins and throws the piece.
- **Seen how large:** at the opening zoom on a 1080p screen (calculated), a cell is about 59 pixels, a rocket 27, a grenade 12.
  Shape and one strong colour count, not detail.

## 4. Data format

No second system: one new block and one new field in `effects.ron`, one optional field in `unit_models.ron`.
```ron
// A unit (units.ron; exists, unchanged): the Shock Golem.
effects: (weapons: [(weapon: Primary, travel: Some("grenade_lob"), impact: Some("rocket_hit"))]),

// Its model (unit_models.ron). `muzzles` is proposed, and needed only when a unit's weapons use different
// tips: without it, every weapon uses all `fx_muzzle` bones.
"shock_golem": (media: "models/shock_golem", scale: 0.85, travel: 0.9, attack: (from: 0.21, strike: 0.38, to: 0.8),
    exposure_stops: 0.0, muzzles: [(weapon: Primary, bones: ["fx_muzzle.L", "fx_muzzle.R"])]),

// A projectile (effects.ron). `in_3d`, `Mesh` and `spin_deg` are proposed. The flat effect stays and names its
// 3D twin, which keeps the smoke and replaces only the flying dot.
"grenade_lob": (class: Minor, event: Shot, in_3d: Some("grenade_lob_3d"), layers: [ /* unchanged */ ]),
"grenade_lob_3d": (class: Minor, event: Shot, layers: [
    // ... the smoke ribbon of grenade_lob ...
    (block: Mesh(model: "models/effects/grenade", ride: true, spin_deg: 540.0),
        size: (scale: 1.0), duration: 0.6, lasts: Some(FlightTime), priority: Critical),
]),

// An effect at the target (effects.ron). `throw` is proposed: speed, upward speed, gravity, in cells and seconds.
"wreck_metal_3d": (class: Major, event: Death, layers: [
    (block: Mesh(model: "models/effects/wreck_metal_a", throw: Some((1.5, 3.0, 9.0)), spin_deg: 400.0),
        placement: Disc(count: 3, radius: (bind: UnitRadius, scale: 0.5)),
        size: (bind: UnitRadius, scale: 0.35), duration: 0.9),
]),
```

- `size` multiplies the metres of the file. `bind` takes the value from the match: the unit's radius, the radius of a
  splash, the flight time. This exists for all layers today.
- A projectile is drawn along the straight or once bent line that the match announces at launch. It does not turn after a
  target that moves away. Only the missile of a spell (`fungal_missile`) is followed from tick to tick.
- **Selectable:** the match menu gets "Effects: flat / 3D", flat at first. Nothing is replaced or deleted.

## 5. First list
Order 1 is the trial; the owner looks at it in the game before the rest is made. Sizes, triangles and variants are proposals.

| Order | Slug | What it is | Used by (exists) | Size | Triangles |
|---|---|---|---|---|---|
| 1 | bones only | `fx_muzzle` | `pulse_bot` (rifle), `warp_strider`, `shock_golem` (both barrels): the shooters that have a model in the game | | 0 |
| 1 | `grenade` | Blunt shell with a glowing band | `grenade_lob`: `shock_golem` | 0.2 long | 80 |
| 2 | `wreck_metal`, `wreck_hull`, `wreck_chitin`, `wreck_bone` | Broken pieces: robot plate, pale alien hull, insect shell, bone; variants `_a` to `_c` | deaths. 144 of 150 units and buildings name none and burst like glass, also in the 3D look, where there is no glass | longest side 1 | 60 |
| 3 | `rocket` | Slim rocket with fins | `rocket_trail`: `colossus_mech`, `vector_interceptor`, `sky_bastion`, `cloak_gunship`, `flak_array_dome` | 0.45 long | 150 |
| 4 | `ground_spine` | Curved spine breaking out of the ground, three variants | `spine_line`: `burrow_scorpion`, `grave_burrower`; `impaler_strike`: `thorn_lasher_dome`, `bone_turret` | 1 high | 100 |
| 5 | `needle` | Thin barbed spine | `needle_volley`: `thorn_viper`, `hive_matron`, `blood_spitter`, `vampire_matriarch` | 0.35 long | 40 |

**Needs no model:**

- `acid_spit` (6 units), `spore_bolt` (6 units, 2 buildings), `plasma_bolt` (5 units, 1 building): soft or glowing balls.
- `gauss_tracer`, `cannon_tracer`, `sniper_tracer`, `prism_beam`, `lance_beam`: light, no flying body.
- `flame_line`, `shell_impact`, `flak_burst`, `acid_burst`, `psionic_storm`: fire, smoke, splashes and marks on the ground.
- Shock rings: the game computes them (`Ring`), so that they end exactly at the reach of the damage.
- `impaler_tentacle`, `neural_tentacle`, `abduct_tether`: they stretch between two units; a stiff model cannot.

## 6. What the game must build first (proposed; lines are estimates, tests included)

| Step | What | Lines |
|---|---|---|
| 1 | `tools/unit_models/reduce.py` keeps the names, points and directions of the `fx_` bones (version 2 of the `.unitmodel` format); the client reads them; the eight models are made anew | 250 |
| 2 | Shots and held beams start at the muzzle in the pose of the strike, turned to the line of fire; the flame at the bubble's edge goes where a muzzle exists; a target nearer than the gun tip | 300 |
| 3 | A way for still models through `reduce.py`, which demands a skeleton, `Walk`, `Attack` and an atlas today. Map objects need the same | 250 |
| 4 | The `Mesh` block: schema, drawing many at once, a cap in `budget`, and the cut at the edge of the fog | 700 |
| 5 | `in_3d`, the choice in the match menu, and `grenade_lob_3d` as the trial | 250 |
| 6 | `throw`; the wreckage; a default death for each faction (`defaults` has only one for all) | 250 |
| 7 | Later: trails between `fx_trail_a` and `fx_trail_b`; tethers from the caster's muzzle | 350 |

Steps 1 and 2 show something without a single new model. Steps 4 to 6 need step 3.
**Cost (estimate, not measured):** the cap of 512 small effects, all of them rockets, makes 77,000 triangles; 200 units with
models of 4,000 make 800,000. What a new draw costs in milliseconds has to be measured in step 4.

## 7. Open

- **Turrets:** the match does not tell the client where a turret points, and the models do not turn theirs. For the eight units
  with a turret, the shot leaves on the right side, but the barrel drawn may point elsewhere.
- **Hits on tall models:** hits are placed on the bubble's outline, and the models are 1.4 to 4.1 radii high in their strike.
  Whether that looks right has to be seen in step 2.
- **The Nocturne Coven** throws the Swarm's green acid and spores, because it inherits its effects. Looks of its own are possible
  (`faction_derivations.ron` accepts `effects`), but that file belongs to the rules.
- **`launch`**, a slot for a muzzle flash, exists in the data, but nothing draws it. It is not needed now: the flash is part of
  the `travel` effect and moves to the muzzle with it.

Names and counts come from `units.ron`, `structures.ron`, `faction_derivations.ron` and `effects.ron` of 2026-12-28; gun tips
and heights were measured in the models at commit `26d45f8` of the models repository.
