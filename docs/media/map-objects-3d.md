# Map objects as 3D models: the request list

The owner's idea of 2026-12-28: the objects on the map become real 3D objects. This page is the list for the agent
that models them with the kit of `close2/space-scuffle-3d-models`. It starts when the owner says so, after the units and
buildings are done.

**Nothing is decided yet.** The 2D sprites stay in the game and stay selectable; no sprite file is replaced or deleted.

There are 21 objects: 3 that matter for play and 18 decorations. Section 5 says what needs no model.

## 1. Rules for every model

- **Reference:** the sprite named in the tables is how the object looks today. Keep its shape, colours and character. Paths
  are in this repository; `<deco>` is `assets/textures/doodads/orbital_foundry/sprites`.
- **Delivery:** `map_objects/<slug>/<slug>.glb` in the models repository, with its source script and a picture. Variants are
  `<slug>_a.glb`, `<slug>_b.glb` and so on.
- **Scale:** one metre in the file is one world unit, which is one map cell. Build the object at the size in the table, so
  that the game need not scale it. The game varies decorations by 85 to 115 %.
- **Axes:** as the units: `+Y` up in the `.glb`, ground at height 0, the origin in the middle of the foot.
- **Seen from:** the match camera looks down at 58 degrees, so the top and upper sides matter most. Decorations are turned
  to any direction: every side must look finished. The underside is never seen; leave it out.
- **No ground:** no base plate, no patch of soil, no shadow. Let the foot end about 0.05 below 0, so that no gap shows on
  uneven ground.
- **Materials:** one colour atlas per object, or plain colours; glowing parts in a material of their own with emission. As
  with the units, normal maps, metalness and clear coat are dropped.
- **Still objects:** no skeleton and no clips, except where section 2 asks for a moving part. Swaying of plants is the
  game's job.
- **Triangles:** the numbers are proposals for the finished file. Decorations stand on a map in dozens, so
  a clear silhouette is worth more than detail.

## 2. Objects that matter for play (first)

Players look at these all the time and click on them. They must be recognised at once and must not be mistaken for a
decoration.

| Slug | What it is | Sprite today | Size (world units) | Triangles | On Sunken Quarry / Twin Terraces |
|---|---|---|---|---|---|
| `mineral_field` | Low, wide cluster of faceted crystals, deep sapphire blue with pale ice-blue tips, growing out of chunks of dark basalt | `assets/textures/map_entities/mineral_field_c1.png` to `mineral_field_c4.png` | 2.0 wide (X), 1.0 deep (Z), about 1.0 high | 1,500 | 64 / 16 |
| `gas_geyser` | Raised ring of cracked dark volcanic rock with glowing gold-amber cracks, a thick gold-amber column of gas rising from the crater | `assets/textures/map_entities/gas_geyser_c3.png` | within 2.5 x 2.5, ring about 0.7 high, about 2.0 with the gas | 2,500 | 16 / 4 |
| `watchtower` | Ancient tapering obelisk of pale grey-white stone with dull bronze bands on a square stepped plinth, a clear white crystal in a bronze cradle on top | `assets/textures/map_entities/observation_tower_c1.png` | plinth about 1.0 wide, 2.4 high | 3,000 | 2 / 2 |

- **`mineral_field`:** four variants (`_a` to `_d`, one per picture), because eight stand side by side at every base. It fills its two
  cells lengthwise and must not reach beyond them: workers stand right beside it. It is not turned freely, at most by
  180 degrees. A mined-out field disappears. Optional: a half-mined form of each variant (`_a_low` and so on); today's game
  shows no such step.
- **`gas_geyser`:** natural rock, no machinery. The gas is solid, rounded puffs, not mist, and a separate node named `plume`, so that the game can move it or leave it out. A gas
  building is later built on top of it and covers it. An empty geyser has no look of its own today; optional: `gas_geyser_empty` without the gas and the glow.
- **`watchtower`:** the crystal is a separate node named `crystal` with its origin on the turning axis; the game may turn it.
  Whoever holds the tower colours it: today's picture is tinted as a whole. The stone and the crystal are therefore a
  separate material named `owner`, light grey in the file; the bronze keeps its colour.

## 3. Large decorations (second)

Few on a map, but as tall as the largest units, so they catch the eye. They block nothing.

| Slug | What it is | Sprite today | Height | Radius | Triangles | Quarry / Terraces |
|---|---|---|---|---|---|---|
| `fungal_tree` | Alien mushroom tree, broad violet cap, pale stalk | `<deco>/fungal_tree.png` | 2.4 | 1.2 | 1,500 | 6 / 0 |
| `crystal_pillar` | Jagged pale cyan crystal pillars on a rock foot | `<deco>/crystal_pillar.png` | 2.0 | 1.0 | 1,000 | 4 / 0 |
| `spire_tree` | Slender twisted dark tree with glowing teal seed pods | `<deco>/spire_tree.png` | 2.6 | 0.9 | 2,000 | 0 / 0 |
| `ruined_column` | Broken stone and metal column, exposed cables | `<deco>/ruined_column.png` | 2.4 | 0.8 | 1,200 | 0 / 0 |
| `antenna_mast` | Bent mast with a broken dish and hanging cables | `<deco>/antenna_mast.png` | 2.8 | 0.8 | 1,500 | 0 / 0 |
| `ruin_wall` | Fragment of a wall with a broken window frame | `<deco>/ruin_wall.png` | 1.8 | 1.4 | 1,000 | 0 / 0 |

The last four stand only on maps that the setup screen does not offer at present, so they can come last of all.
`crystal_pillar` must stay paler and duller than `mineral_field`: nobody should send a worker to it.

## 4. Small decorations (third)

Many on a map and only a few pixels high. Simple shapes are enough.

| Slug | What it is | Sprite today | Height | Radius | Triangles | Variants | Quarry / Terraces |
|---|---|---|---|---|---|---|---|
| `rock_small` | A few small flat grey stones | `<deco>/rock_small.png` | 0.15 | 0.3 | 80 | 3 | 198 / 64 |
| `boulder_large` | One rounded grey-brown boulder | `<deco>/boulder_large.png` | 0.45 | 0.5 | 200 | 2 | 22 / 10 |
| `boulder_cluster` | Three boulders of different sizes | `<deco>/boulder_cluster.png` | 0.4 | 0.55 | 300 | 2 | 24 / 10 |
| `pipe_segment` | Broken industrial pipe lying on its side | `<deco>/pipe_segment.png` | 0.3 | 0.6 | 300 | 1 | 48 / 2 |
| `crate_wreck` | Crushed cargo crate with its lid open | `<deco>/crate_wreck.png` | 0.45 | 0.45 | 300 | 1 | 26 / 4 |
| `debris_plates` | Pile of bent scrap plates and bolts | `<deco>/debris_plates.png` | 0.3 | 0.5 | 300 | 1 | 12 / 4 |
| `crystal_shards` | Small cluster of glowing cyan shards | `<deco>/crystal_shards.png` | 0.4 | 0.35 | 150 | 1 | 16 / 6 |
| `glow_flowers` | Low bed of flowers with glowing magenta petals | `<deco>/glow_flowers.png` | 0.15 | 0.35 | 250 | 2 | 52 / 46 |
| `shrub_dry` | Low thorny shrub, grey-brown twigs | `<deco>/shrub_dry.png` | 0.35 | 0.5 | 300 | 1 | 26 / 8 |
| `shrub_teal` | Low round shrub, teal leaves, tiny glowing buds | `<deco>/shrub_teal.png` | 0.4 | 0.5 | 400 | 1 | 12 / 8 |
| `grass_tuft_a` | Tuft of tall thin teal blades | `<deco>/grass_tuft_a.png` | 0.45 | 0.4 | 150 | 1 | 8 / 8 |
| `grass_tuft_b` | Tuft of short curly olive grass, pale flowers | `<deco>/grass_tuft_b.png` | 0.3 | 0.4 | 200 | 1 | 12 / 8 |

- Grass, leaves and twigs: solid blades and flat leaves, no transparent textures.
- `crystal_shards` looks much like a mineral field today. Keep it small, low and duller.

## 5. What needs no model

- **Ground, cliffs and ramps:** already 3D.
- **Marks on the ground:** `crack_web`, `crack_line`, `scorch_mark`, `oil_stain`, `moss_patch`, `rubble_scatter`,
  `tread_tracks`. They are flat and lie on the terrain.
- **`base_crest`:** the start marker, a flat sign.
- **Creep, fog and battle effects:** the game computes them.
- **Buildings on a geyser and all other buildings:** they belong to the list of buildings.

## 6. Order

1. `mineral_field`, one variant, as a trial. The owner looks at it in the game before the rest is made.
2. The rest of section 2.
3. `fungal_tree`, `crystal_pillar`, `rock_small`, both boulders, `pipe_segment`, `crate_wreck`, `glow_flowers`.
4. The rest of section 4, then the last four of section 3.

## 7. The game's side (not built yet; not the modelling agent's work)

- `tools/unit_models/reduce.py` expects a skeleton with a `Walk` and an `Attack` clip; still objects need a way of
  their own.
- A choice between sprites and 3D for map objects. Without a model, an object keeps its sprite.
- Fog, the hiding of decorations under buildings, clicks and the frame rate with some 500 objects on a map
  have to be checked with the first models.

Sizes and counts come from `assets/catalog/doodads.ron`, `map_entity_visuals.ron`, `placement_rules.ron` and the
`*.decor.ron` files of 2026-12-28. Triangle numbers and variants are proposals.
