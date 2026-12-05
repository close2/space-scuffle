# Q0135: What should the Baneling analogue cost, now that the other trained morphs carry their whole cost?

- **Asked:** 2026-11-29
- **Blocking:** no
- **Default until answered:** (a) 50 minerals, 25 gas, 1 supply

## Background

Our Brood Lord, Ravager and Lurker analogues are trained directly (no morphing exists yet), so they now carry their
5.0.14 totals (B-239, B-86): the parent unit's cost plus the morph's. The Baneling analogue (`volatile_tick`) still
carries only the morph's increment: 25 minerals, 25 gas, 0 supply. Its 5.0.14 total is 50 minerals and 25 gas
(`liberty` UnitData:9365–9366) for half a supply (`Food -0.5`, :9315), but our supply is a whole number, and our
Zergling analogue (`razor_mantis`) is one Zergling priced as StarCraft II's pair (50 minerals, 1 supply). So the
Baneling's "whole" cost depends on a convention, not on data.

## Options

- **(a) 50 / 25 and 1 supply (default).** StarCraft II's total cost; supply rounded up to a whole unit, as our Zergling's.
- **(b) 75 / 25 and 1 supply.** One of our Zerglings (50 / 1) plus the morph (25 / 25).
- **(c) Keep 25 / 25 and 0 supply** until a morph model exists (WP17), as recorded today.

Recommendation: (a). No measured battle trains a Baneling, so no outcome moves either way.

## Answer

- **Option (a): 50 minerals, 25 gas, and 1 supply.** Matches StarCraft II's total resource cost with supply rounded up to a whole unit (matching Zergling and preventing 0-supply Baneling spam until a morph model lands in WP17).

## Resolution

Built as (a) on branch `baneling-cost` (short note in its commit message): `volatile_tick` in
`assets/catalog/units.ron` now costs 50 minerals and 25 gas (`liberty` UnitData:9365–9366) and 1 supply (`Food` -0.5
at :9315, rounded up as our Zergling's), and trains in 786 ticks: the Zergling's `LarvaTrain` Train2 24 Normal s
(`liberty` AbilData:2485) plus `MorphToBaneling`'s 20 (`voidmulti` AbilData:1720), 44 x 25 / 1.4 = 785.7. Tested by
`b86_the_baneling_carries_its_whole_cost_supply_and_time` (`catalog_reference_values_tests.rs`); B-86 in `DESIGN.md`
lists it among the analogues that carry their totals. No measured world trains a Baneling, so no outcome moves.

Superseded for the Baneling by [Q0178](../open/0178-zergling-pair-and-half-supply.md) (b): the Baneling analogue is a 25/25, 0-supply morph of one Zergling analogue (plan [`2026-12-05-half-unit-supply`](../../plans/2026-12-05-half-unit-supply.md) WP3).
