# Q0178: Should a Zergling egg make two Zerglings at half a supply each, with the Baneling a morph of one?

- **Asked:** 2026-12-04 (morphs plan `2026-12-02-morphs-larva-warpin-power` WP4; its Q-A)
- **Blocking:** no
- **Default until answered:** (a). One Zergling analogue per egg at 50 minerals and 1 supply; the Baneling analogue
  (`volatile_tick`) stays trained whole at its nest at its morphed total (owner answer Q0135 (a)), and the "pair"
  part of bug B-86 stays open. WP4 builds the other Swarm morphs (Ravager, Lurker, Brood Lord, Lair, Hive, Greater
  Spire) and leaves the Baneling as it is.

## Background

The morph model is built (plan WP1) and the Swarm's morphs are being added as data (WP4): a Roach analogue turns into
a Ravager analogue in a cocoon, a Hydralisk analogue into a Lurker analogue, a Corruptor analogue into a Brood Lord
analogue, each paying only the difference in price and supply.

In StarCraft II 5.0.14 the Baneling is a morph too: one Zergling turns into a Baneling for 25 minerals and 25 gas
(`MorphToBaneling`, 20 Normal seconds). But a Zergling costs half a supply: one larva makes **two** Zerglings for 50
minerals and 1 supply (`LarvaTrain` Train2, `Food` −0.5 each). Our supply is counted in whole units everywhere (the
ledger, the cap, every row), so half a supply does not exist, and a Baneling morph from one Zergling cannot charge
the game's supply (Zergling 0.5, Baneling 0.5).

Today `volatile_tick` (the Baneling analogue) is trained whole at the Baneling Nest analogue for 50/25 and 1 supply,
the morphed unit's total (Q0135 (a)).

## Question

How should the Zergling pair and the Baneling work?

- **(a) Keep whole supply (default).** One Zergling per egg for 50 minerals and 1 supply; the Baneling stays trained
  whole at its nest. Nothing changes for the Baneling; the pair part of B-86 stays open as a known difference.
- **(b) Half-unit supply across the ledger.** Supply becomes counted in halves everywhere; an egg makes two Zerglings
  at 25 minerals and 0.5 supply each, and the Baneling becomes a 25/25 morph of one Zergling, as in the game. This
  changes the checksum format (a schema step and re-recorded goldens) and touches every supply rule.
- **(c) Two Zerglings at 1 supply each.** An egg makes two Zerglings for 50 minerals and 2 supply. A recorded supply
  deviation; the Baneling could then be a 25/25 morph keeping 1 supply.

Recommendation: (a) for now; (b) is the faithful choice and could follow as its own plan once larva exist (WP7).

## Answer


## Resolution (draft, for the orchestrator)

- **Now (a):** morphs plan WP7 (branch `morphs-wp7`) built the default: one Zergling analogue per egg at 50 minerals
  and 1 supply; the Baneling analogue trained whole at its nest.
- **(b) planned:** [`2026-12-05-half-unit-supply`](../plans/2026-12-05-half-unit-supply.md) (branch
  `half-supply-plan`, from `morphs-wp7` `11a46576`). Supply becomes an exact count of half units
  (`sim_types::Supply`; authored `0.5`, shown "12.5 / 200"); an egg makes two Zergling analogues at 25 minerals and
  0.5 supply each (`MorphSpec::count`, 5.0.14 `LarvaTrain` Train2); the Baneling analogue becomes a 25/25, 0-supply
  morph of one Zergling analogue through a cocoon (5.0.14 `MorphToBaneling`, 20 Normal s), superseding Q0135 (a) for
  the Baneling. Built on the morphs line and merged with WP7, so `main` sees one schema step (77 → 78, larva and
  half supply together) and one re-record of the goldens and pins. WP1 type and ledger (latent, four-build proof),
  WP2 the pair, WP3 the Baneling, WP4 records (B-86 fixed).
- To complete when WP4 lands: the commits, then move this file to `closed/`.
