# Raised bubble, mist pillar and natural soap-film glass: the owner-tuned WebGL2 lab (2026-11-28)

The standalone lab in which the owner tuned two looks on 2026-11-28. Plans
[`2026-11-28-raised-bubble-mist-pillar`](../../plans/2026-11-28-raised-bubble-mist-pillar.md) (the raised bubble on a
mist pillar, for the Thermal Tripod) and
[`2026-11-28-natural-soap-film-glass`](../../plans/2026-11-28-natural-soap-film-glass.md) (the soap-film glass and
baked clip mattes) are built from it. It is evidence and a reference, not production code; nothing in the game
loads it.

| File | What it is |
|---|---|
| `raised_bubble_glass_lab.html` | The lab: a full-screen WebGL2 ray marcher with sliders for every tuned value, two glass models ("natural soap film" and the `feat/bubble-optics-and-burrow` glass) and a stand-in clip selector |
| `proto.frag.glsl` | The lab's fragment shader as a separate file (`naturalGlass()`, `env()`, `filmRGB()`, `filmThickness()`, `filmReflect()`, `schlick()`, `mist()`, the `NATURAL` ground shadow) |
| `proto.wgsl` | The pillar part ported to WGSL and validated with naga (mist, ripple, lean, cliff glide, lance) |
| `owner_tuned_values.json` | The owner's final values: pillar (hover 3.0, radii 1.0/0.85, spread 1.45, flow 1.8, density 1.2, noise 3.7, lean 0.35, ripple 7.5) and glass (film 380 nm, variation 0.5, reflection 1.65, team cue 1.0, lens warp 0.1; key 0.14 is lab only) |
| `frame_*.png`, `shot4.png` | Frames of the clips the lab keyed, and a screenshot of the tuned state |

**To open it:** serve the repository root with any static web server, for example `python3 -m http.server` run
there, and open `docs/evidence/raised-bubble-glass-lab/raised_bubble_glass_lab.html`. The lab loads clips from
`assets/videos/` by a relative path. A clip chosen in the lab is a preview control only. The game never shows one
unit's clip for another (charter §1.2), and the Thermal Tripod has no clip (Q0153).

**Known lab limitation, fixed by the glass plan:** the lab removes the clip backdrop with a per-pixel chroma key, so
dark parts of a unit that resemble the backdrop turn partly transparent. The game bakes a real alpha matte in
`asset_baker` instead (glass plan D-1 to D-7).
