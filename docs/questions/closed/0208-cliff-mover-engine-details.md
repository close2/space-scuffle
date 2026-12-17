# Q0208: Five details of cliff walking and cliff jumping that no data field states (U-29 to U-33)

- **Asked:** 2026-12-10 (plan [`2026-12-10-cliff-walkers-and-jumpers`](../../plans/2026-12-10-cliff-walkers-and-jumpers.md) §13; B-213)
- **Blocking:** no. Each default is one rule with its own test.
- **Default until answered:** the defaults below, as the build will make them.

## Question

The plan lets the Colossus analogue walk over cliffs and the Reaper analogue jump them, as StarCraft II 5.0.14's
`Scaler` and `Jumper` movers do. The data give the jump's ranges, speed and pauses (`ReaperJump`), but not these:

- **U-29.** How many cliff levels can the Colossus analogue step at once? *Default: one; a two-level cliff blocks it
  (a secondary source says so).* Option (b): two, like the jump.
- **U-30.** What happens to an order you give while a Reaper is in the air? *Default: it is accepted and takes effect
  when the Reaper lands; the jump is never cancelled.* Option (b): the jump is cancelled and the Reaper drops where it
  is.
- **U-31.** Can a jumping Reaper shoot? *Default: no, from take-off to landing.* Option (b): yes.
- **U-32.** Does a jumping Reaper collide with units? *Default: no, from take-off to landing; it may land on a unit,
  and the two are pushed apart next tick.* Option (b): yes, it is blocked like a walking unit.
- **U-33.** Can these units cross a ramp's side or a diagonal cliff corner? *Default: diagonal cliff corners yes,
  where every cliff the corner faces is crossable; ramp sides no (bug B-352, fixed later).* Option (b): neither,
  until a later plan.

**Recommendation:** the defaults. Proposed check in the editor's unit tester: a Colossus at a two-level cliff; a
Reaper ordered to Stop mid-jump; a Reaper jumping beside an enemy; a Reaper jumping onto a Marine standing at the
cliff top; a Colossus ordered across a ramp's side.

## Answer


Defaults — U-29 (a), U-30 (a), U-31 (a), U-32 (a), U-33 (a) — agreed (2026-12-16).
