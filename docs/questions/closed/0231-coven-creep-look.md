# Q0231: How should the Nocturne Coven's creep and creep tumor look?

- **Asked:** 2026-12-16
- **Blocking:** no
- **Default until answered:** (a), dark dead earth with a tomb as the tumor. It is built as soon as its media exist.
  The per-faction creep mechanism ships now (plan
  [`2026-12-16-per-faction-creep`](../../plans/2026-12-16-per-faction-creep.md)). Until then the Coven keeps the
  Swarm's purple veined creep, and its tumor (`grave_cairn`) keeps its interim placeholder atlas (Q0227 (b)).

## Question

You asked for creep to be a faction's own look, because the Swarm's creep does not suit the Coven.

**What the plan ships now (no question needed):**
- Each faction names its creep look in `factions.ron`. A derived faction like the Coven inherits the Swarm's look
  unless it names its own.
- Each cell is drawn in the look of the faction whose source made it, so two factions' creep can lie side by side
  in one battle.
- The look's values are shader parameters of the procedural creep material, so changing a look is a data edit:
  colours, gloss, relief, pattern scale, rim noise and softness, glow pulse and minimap tint.

**What is media and needs your pipeline:**
- The tumor's atlas. Today it is a borrowed Directorate radar dome, labelled "interim placeholder". It needs Veo
  clips: Idle, Constructing, and burrowed Idle.
- A tileable ground texture, if you want the creep surface to have real material detail beyond the procedural
  veins. That means an albedo, normal and roughness set of about 512 px that repeats every few cells. Q0078 covers
  effect textures, not terrain, so a texture also needs your go-ahead for an image model, or another source.

**The options:**

- **(a) Dark dead earth, a tomb as the tumor.** **Default; your lean.**
  - *Colours:* ash-brown to grey-black soil, base about sRGB (0.12, 0.10, 0.09), with grey-green mould in the
    cracks. There is no purple and no glow; at most a very faint cold green-grey "grave light" in the deepest
    cracks.
  - *Texture character:* dry, cracked, packed grave dirt: clods, root threads and small bone and stone fragments.
    It is matte (roughness about 0.9), and the relief comes from cracks rather than veins.
  - *Spread edge:* a crumbling edge, where dead earth breaks into scattered dark clods over the living ground and
    the grass around it greys. It is drier and more broken than the Swarm's wet lumpy rim.
  - *Tumor:* a small weathered tomb or headstone cairn of black stone, with a cracked slab, ivy and a faint
    cold glow seeping from under the slab. Burrowed, it sinks to a low ring of stones flush with the ground. This
    matches the Grave Cairn's lore.
  - *Media:* the tumor's Veo clips (three states). The ground texture is optional. Parameters alone can only recolour
    today's veined pattern into dark, matte, vein-like cracks. A true cracked-soil pattern needs either the texture
    or a second procedural pattern, which is code in a WP-M amendment.
- **(b) Blood-like.**
  - *Colours:* deep arterial red to near-black clotted crimson, base about (0.22, 0.02, 0.03) and veins
    (0.50, 0.04, 0.06), with a dull red glow pulse like a slow heartbeat.
  - *Texture character:* a wet, glossy, congealing film (roughness about 0.35) with dark clots and branching
    capillaries. The current veined pattern fits it well.
  - *Spread edge:* a soaking, seeping edge with thin rivulets and droplets running into the ground, and a darker
    dried ring.
  - *Tumor:* a pulsing blood-filled sarcophagus or a heart-like sac in a stone basin.
  - *Media:* the tumor's Veo clips (three states). No ground texture is needed, so the surface can ship as soon as
    you agree.
- **(c) Other.** Name it. This includes "ship (a) or (b) now as parameters only on the existing procedural pattern,
  and replace it when the media arrive". That gives the Coven its own colours at once, without new media.

## Answer


(a) Dark dead earth + weathered tomb tumor as the target look, plus (c) interim: apply (a)'s dark dead-earth colours and matte parameters on the existing procedural shader immediately until the tileable texture and tumor clips arrive — agreed (2026-12-16).
