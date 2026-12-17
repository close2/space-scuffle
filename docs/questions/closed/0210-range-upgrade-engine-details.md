# Q0210: Three engine details of the Lurker's weapon-range check that no data field states (U-34 to U-36)

- **Asked:** 2026-12-10 (plan [`2026-12-10-weapon-and-ability-range-upgrades`](../../plans/2026-12-10-weapon-and-ability-range-upgrades.md) §13; B-354)
- **Blocking:** no. Each default is one rule with its own test.
- **Default until answered:** the defaults below, as the build will make them.

## Question

In StarCraft II 5.0.14 a Lurker's spines run along a line of small searches, and each search strikes only units
that are within the Lurker's weapon range (the search carries the validator `WeaponInRange`, a
`CValidatorUnitInWeaponRange` with every field left at its default). Our Lurker analogue strikes everything the line
reaches today, out to 9.5 from a Lurker whose range is 8; the plan adds the check (bug B-354). The game data do not
say exactly how the check measures:

- **U-34.** How is "within weapon range" measured? *Default: the way an attack's own range is measured, from the
  Lurker's edge to the unit's edge (centre distance at most range plus both radii), with no extra slop.* Option (b):
  from the Lurker's centre to the unit's edge, which reaches about 1 less.
- **U-35.** A line takes about a second to run its searches. Is the range read at each search, or once when the
  line starts? *Default: at each search* (a validator runs when its effect runs). It only matters if the range
  changes mid-line, for example a research completing.
- **U-36.** If the Lurker dies while its spines are still running, do the remaining searches strike anything?
  *Default: no.* Our line already stops when its Lurker dies; this keeps the check consistent with that.

**Proposed check in the editor's unit tester:** a burrowed Lurker attacking a Marine at 6 with a second Marine on the
line at 8.5 and at 9.4 from its centre; the same with Seismic Spines at 10.5 and 11.4; kill the Lurker mid-line.

## Answer


Defaults — U-34 (a), U-35 (a), U-36 (a) — agreed (2026-12-16).
