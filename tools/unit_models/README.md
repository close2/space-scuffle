# Unit models: from a rigged model to what the client draws

`reduce.py` turns the rigged `.glb` of a unit into the two files under `assets/models/` the 3D look draws
(`client::unit_models`): `<unit>.unitmodel` (one mesh and its poses) and `<unit>.png` (its colour atlas).

    uv run --script tools/unit_models/reduce.py assets/models 4000 512 <models repository>/*/*.glb

The shipped files come from the owner's repository `close2/space-scuffle-3d-models`; `assets/models/provenance.ron`
names the commit, the arguments and the hashes, and is written anew with them (`asset_baker`'s `unit_model_tests.rs`
checks it).

## What a model must bring

- One mesh with one skin of at most 255 joints; `+X` ahead, `+Y` up, metres, the feet at height 0.
- Clips `Walk` (a loop on the spot) and `Attack` (from the rest pose, a strike, back to the rest pose).
- Every textured material on one shared colour atlas. A material without a texture keeps its base colour; its
  emission becomes light of its own. Normal maps, metalness and clear coat are dropped: a unit is 20 to 45 pixels.

Then a row in `assets/catalog/unit_models.ron`: its size, the metres one loop of the walk covers, and the seconds of
the strike.

## What it does

1. Joins the primitives and writes each material into its vertices (colour, share of the atlas, roughness, emission).
2. Drops the triangles the match camera never sees: the sources are hundreds of closed parts set into each other, and two
   thirds of their triangles lie inside or underneath.
3. Simplifies to about the given number of triangles (meshoptimizer, with normals, texture coordinates and paint
   weighing in, allowed to collapse across seams).
4. Samples the joint matrices of both clips 48 times a second, so that the client evaluates no curve.
5. Scales the atlas down.

## The format, version 1

Little-endian, no padding: `SSUM`; `u32` version, vertices, indices, joints, clips (2); for walk and attack each `u32`
poses and `f32` seconds; then for all vertices `f32x3` position, `f32x3` normal, `f32x2` texture coordinate, `u8x4`
paint (square root of the colour, share of the atlas), `u8x4` finish (roughness, emission / 8, 0, 0), `u8x4` joints,
`u8x4` weights; `u16` indices; then for all poses and joints a 3 by 4 `f32` matrix by rows, from the bind pose to the
pose.
