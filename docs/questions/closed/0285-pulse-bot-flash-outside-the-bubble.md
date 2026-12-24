# Q0285: Should the Pulse Bot be drawn smaller, so that its muzzle flash shows inside its bubble?

- **Asked:** 2026-12-23
- **Blocking:** no
- **Default until answered:** (a), the Pulse Bot keeps its size and most of its flash is not seen.

## Question

The new attack clip of `pulse_bot` holds the rifle level, and the clip shows one clear cyan flash. But the picture of this unit
is a square cut from the middle of the clip, which leaves the muzzle at the edge of the glass: in the game only a cyan
glow at the muzzle is seen, and the flying shot. `rhino_beetle` keeps the whole width of its clip, so its green flash shows.

- **(a)** Leave it. The robot fills its bubble as before.
- **(b)** Keep the whole width of the clip, as for `rhino_beetle`. The whole flash shows, but the robot is drawn at about 56 %
  of today's size in all its states. This is one line in `media_style.ron` and a new bake, no new clip.
- **(c)** A new attack clip whose flash stays within a third of the robot's height of the muzzle, with the robot further left.

Recommendation: (a) now; (c) with the next clips that are made, if the flash is missed in play.

## Answer

(a) Leave it as-is for now; revisit (c) in a later media batch only if the flash is missed in play — agreed (2026-12-24).


## Resolution

(a) was the default already followed, so nothing changes: the Pulse Bot keeps its size. The answer was recorded in
0ac90d210.
