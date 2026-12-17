# Q0205: Six engine details of the Nydus hold that no data field states (U-15 to U-20)

- **Asked:** 2026-12-09 (plan [`2026-12-09-nydus-network`](../../plans/2026-12-09-nydus-network.md) §13; B-309)
- **Blocking:** no. Each default is one rule with its own test.
- **Default until answered:** the defaults below, as the build will make them.

## Question

The Nydus plan gives every Nydus Network and Nydus Worm analogue of a player one shared hold, as 5.0.14 does (flag
`PlayerHold`). The game data give the hold's size, the load and unload periods and the unload delay, but not these
details:

- **U-15.** When a Network or Worm dies with units inside and other exits remain, the units move to another exit.
  Does a Worm that is still emerging keep the hold alive if it is the only exit left? *Default: yes; completed exits
  are chosen first, and the units can leave once the Worm has emerged.* Option (b): only completed exits count, so
  the units die if only an emerging Worm is left.
- **U-16.** Can two exits unload the same hold at the same time? *Default: yes, each at its own pace (one unit every
  0.5 s per exit), taking units in the order they entered.* Option (b): only one exit unloads at a time.
- **U-17.** Does loading a unit through any exit stop another exit's Unload All? *Default: no; loading and
  unloading run side by side.* (For a Medivac a load does end its unload, as Q0195 settled.)
- **U-18.** Units leaving an exit that has a rally point: do they move to it as units produced by a structure do
  (move, or harvest if it is on minerals), or attack-move? *Default: as produced units do.* The fan wiki says
  attack-move.
- **U-19.** An Unload All leaves behind units that enter while it runs (the wiki says so). If the player presses
  Unload All again while it runs, are the newcomers included? *Default: yes.*
- **U-20.** After summoning a Worm, a Network cannot summon again for 20 s (`Cooldown TimeUse 20`). Is that cooldown
  per Network or shared by all of the player's Networks? *Default: per Network* (the game's default cooldown
  location is the unit; a player with two Networks summons two Worms at once, as the wiki says).

**Proposed check in the editor's unit tester:** load units through a Network, summon a Worm, kill the Network while
the Worm emerges; unload from two exits at once; load during an unload; set a rally on an exit; summon from two
Networks at once.

## Answer


U-15 (b) — only completed exits keep the hold alive (if only an emerging Worm remains, units die); U-16 (a), U-17 (a), U-18 (a), U-19 (a), U-20 (a) — agreed (2026-12-16).
