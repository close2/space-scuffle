# Q0203: Should the Thor analogue's High Impact stance and the Observer analogue's Surveillance stance get their own clips?

- **Asked:** 2026-12-09 (plan [`2026-12-09-permanent-cloak-and-thor-modes`](../../plans/2026-12-09-permanent-cloak-and-thor-modes.md) §10)
- **Blocking:** no.
- **Default until answered:** (a). Both stances show the units' own clips under the generic mode-switch looks
  (interim, Q0182). There is no spend.

## Question

The plan gives two units a second stance, as StarCraft II 5.0.14 does:

- **The Thor analogue (`colossus_mech`, "Titan AA-Walker")** switches between Explosive Payload (its default
  anti-air) and High Impact Payload. In the game the switch is a 2.5-second
  transformation with its own animation (the morph's `Actor` section).
- **The Observer analogue (`stealth_eye_orb`)** gains Surveillance Mode: it stops, and sees and detects further. In
  the game the stance is its own unit type with its own model state, drawn higher (`Height 5`).

The client already falls back to a unit's own clips when a stance has none, with the generic switch and stance looks
drawn over them. That is how the Viking and Liberator analogues' stances ship today (Q0196 (a)). Nothing in the
simulation depends on this answer.

Options:

- **(a) Keep the interim presentation (default).** No spend. Wait for your media pipeline (Q0174 (b)), as Q0196 (a)
  decided for the Viking and Liberator stances.
- **(b) Generate stance clips now** (idle, walk and attack for the Thor's stance; idle for the Observer's; one
  transition clip each). About 8 clips. The Thor's glowing launchers will likely meet the matte refusal Q0196
  describes, so expect a spend of a few dollars with uncertain results.
- **(c) Generate only the Observer's stance clip.** It has no glow and one clip shows the stance.

**Recommendation:** (a). The stances are readable from the card and the weapon looks, and the matte issue of Q0196
applies to the Thor.

## Answer

(a) Keep the interim presentation (no spend) — agreed. Wait for the owner's media pipeline (Q0174 (b)), matching Q0196 (a).


## Resolution (orchestrator, 2026-12-09)

Acted on: plan `2026-12-09-permanent-cloak-and-thor-modes` keeps the units' own clips under the generic mode looks for the Thor's High Impact and the Observer's Surveillance stances; no media spend.
