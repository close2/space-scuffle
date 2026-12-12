# Q0216: Eight engine details of the mechanic-gaps batch that no data field states (U-37 to U-44)

- **Asked:** 2026-12-12 (plan [`2026-12-12-sc2-mechanic-gaps`](../../plans/2026-12-12-sc2-mechanic-gaps.md) §13;
  B-326, B-333, B-336, B-340, B-341, B-343, B-346, B-97)
- **Blocking:** no. Each default is one rule with its own test.
- **Default until answered:** the defaults below, as the build will make them.

## Question

The mechanic-gaps plan adds Bunker and Sensor Tower Salvage, the Baneling's Explode and death burst, the unburrow
autocast, cancellable and gliding mode switches, Abduct's Viking orders, Neural Parasite builds and morphs, and
foundations without armour, all from the StarCraft II 5.0.14 game data. The data leave these details open:

- **U-37.** Salvage refunds 75 % of the cost. The Sensor Tower costs 100/50, so the gas refund is 37.5. *Default:
  round down (75 minerals, 37 gas).* Option (b): round half up (38 gas).
- **U-38.** Damage ends a Salvage (no refund). Does a hit that armour reduces to the minimum still count? *Default:
  yes, any damage that lands counts.* Option (b): only damage that lowers life or shields.
- **U-39.** The unburrow autocast fires when an enemy comes within 1, 2 or 5 of a burrowed unit. *Default: measured
  edge to edge, checked every tick.* Option (b): centre to centre.
- **U-40.** Burrowing (most units) and the Thor's payload switch can be cancelled with the Cancel button. Does any
  new order that is not queued with Shift also stop them? *Default: yes, as the game's `Interruptible` flag means for
  other abilities; a queued order waits.* Option (b): only the Cancel button stops them.
- **U-41.** A unit under Neural Parasite may morph (for example a Zergling into a Baneling). *Default: the
  controlling player pays the cost; the supply change counts for the unit's original owner, as all supply of a
  controlled unit already does.* Option (b): the controller is charged the supply too.
- **U-42.** Abduct orders a Viking back to the form (air or ground) it was in when grabbed. A Viking caught halfway
  through landing: *Default: it counts as still in the air, so it finishes landing and then takes off again.* The
  game decides by the moment its mover changes during the landing, which our model does not separate.
- **U-43.** A structure under construction has no armour. *Default: its life armour and armour upgrades are 0;
  Protoss shield armour is unchanged.* Option (b): shield armour is 0 too.
- **U-44.** The Observer's Surveillance Mode, the Viking's landing and the Liberator's Defender Mode start without
  waiting for the unit to stop. *Default: it slows down at its normal deceleration during the switch.* Option (b):
  it coasts at full speed until the switch's movement section ends.

**Proposed check in the editor's unit tester:** salvage a Sensor Tower and read the gas; shoot a salvaging Bunker
with a 1-damage attack against its armour; walk a Zergling past a burrowed Zergling with autocast on at exactly 2
range; order a burrowing Roach to move; neural a Zergling and morph it; abduct a landing Viking; shoot a Barracks
under construction after Neosteel Armor; order an Observer at full speed into Surveillance Mode.

## Answer


Use the closest-to-SC2 behaviour for every item — agreed (2026-12-12):

- **U-37:** Option (b) — round half up (38 gas on Sensor Tower Salvage).
- **U-38:** Default — any damage that lands counts and cancels Salvage (SC2 0.5 minimum damage rule).
- **U-39:** Default — edge-to-edge, checked every tick.
- **U-40:** Default — any unqueued order stops them (`Interruptible`); queued orders wait.
- **U-41:** Default — controlling player pays the morph cost; original owner keeps the supply change.
- **U-42:** Default — counts as still in the air (finishes landing, then takes off again).
- **U-43:** Default — life armour and armour upgrades are 0; Protoss shield armour is unchanged.
- **U-44:** Default — slows down at normal deceleration during the switch.
