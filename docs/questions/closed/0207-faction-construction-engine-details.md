# Q0207: Five engine details of the Probe's and the Drone's construction that no data field states (U-24 to U-28)

- **Asked:** 2026-12-10 (plan [`2026-12-10-faction-construction`](../../plans/2026-12-10-faction-construction.md) §13; B-62)
- **Blocking:** no. Each default is one rule with its own test.
- **Default until answered:** the defaults below, as the build will make them.

## Question

The plan gives each faction's worker the construction model of its 5.0.14 build ability. The Probe analogue lays
a warp-in and is free (`PeonMaintained 0`). The Drone analogue becomes the building: it is hidden inside while the
building grows and removed when it completes (`PeonHide`, `PeonKillFinish`), and a cancel gives it back. The data
name these flags but not the following details:

- **U-24.** A Drone that starts a building frees its supply, and a cancel returns it. If the player is at the supply
  cap when cancelling, does the Drone still come back, putting supply one above the cap (the "extractor trick")?
  *Default: yes, as fan sources describe the trick.* Option (b): the cancel is refused while at the cap.
- **U-25.** While hidden inside the building, does the Drone keep regenerating life like any Zerg unit? *Default:
  yes; its upkeep runs as usual, and nothing can damage it.* Option (b): its vitals freeze until it comes out.
- **U-26.** If the unfinished building is destroyed, the Drone inside dies with it. Does that death count as a kill
  for the attacker, and does it show a death effect? *Default: no credit and no separate death effect (it is hidden);
  the building's own death shows.* Option (b): it counts as a kill.
- **U-27.** Is a Probe free the moment the warp-in is placed, with no delay? *Default: yes (`PeonMaintained 0`); its
  next queued order starts on the next tick.*
- **U-28.** Should the Probe's warp-in or the Drone's morph get its own look (a warp beam, a morph cocoon)?
  *Default: no new media; the building shows its existing constructing clip, whoever raises it.* A new look would
  need real generated media (charter §1.2).

**Proposed check in the editor's unit tester:** build an Extractor with a Drone at the supply cap and cancel it;
damage a Drone, have it start a building, wait, cancel and read its life; kill an unfinished Zerg building with a
Drone inside and read the attacker's kill count; place two Probe warp-ins with Shift.

## Answer


Defaults — U-24 (a), U-25 (a), U-26 (a), U-27 (a), U-28 (a) — agreed (2026-12-16).
