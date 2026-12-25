# group-places: places that fit each body of a mixed group (2026-12-24)

Playtest 6, fault 2: ghouls sent somewhere together with a Vampire Matriarch rested two body widths apart. The
places of a group were points of ONE hex lattice, 2.2 radii of the LARGEST body wide (`orders.rs` `hex_spots`, and
the same in `free_spots`). This prototype compares ways of laying places that fit each body. It ran on the Rust
simulation (base afc0e41d9), not in a script: the question was how real units settle on the places. It is not
authoritative; the landed code is `orders.rs` `lay_by_size`.

## Files

| File | Contents |
|---|---|
| `variants.patch` | The switch `GP` (environment, a static: not for landing) on afc0e41d9: `base`, `big`, `small`, `near`, `late` |
| `tool/` | The headless scene recorder of `../step-back-1224/tool` with the scenes `gp_*` (20 runs, per-tick CSV) |
| `run.sh` | `run.sh <variant> [scene...]` into `~/scratch/group-places/<variant>/` |
| `rest.py`, `stir.py`, `fight.py` | Spacing and room at rest; what a late body does to those that rest; fighters over time |
| `results/` | `<variant>.txt` (the three measures and `../movement-step-back/metrics.py`), `fight.txt`, `one-size-scenes.txt` |

Scenes (small = radius 0.375, fast; big = radius 0.875, slow, starts behind; all start loose, as units that left
their bays one by one): `gp_plain` 16 small; `gp_matriarch` 16 + 1 big; `gp_many` 44 + 1; `gp_two` 24 + 3;
`gp_three` 12 + 4 of radius 0.625 + 2 big; `gp_wall` 16 + 1 to a point 1.7 from a wall; `gp_hall` 16 + 1 into a
corridor 3 wide; `gp_join` 8 + 1 onto 16 resting friends; `gp_lead` 24 + 3, the big ones near the goal so that they
arrive first; `gp_fight` 44 + 1 rest, then 14 enemies attack-move into them. `*_plain`: the same without big bodies.

## The ways compared

Every way gives each body size its own lattice round the commanded point, 2.2 of ITS radii wide, and differs in who
lies where. A group of one size comes out as before in all of them.

- `big`: the largest size takes the points nearest the goal, each smaller size the nearest points clear of those.
- `small`: the same from the smallest size outwards. (`near`, each body in the order of its distance, came out as
  `small` on these scenes and was dropped.)
- `late` (landed): the sizes in the order of their arrival (mean of straight way over top speed). The first takes
  the nearest lattice points; each later one the free places beside what is laid, found by the search that already
  places a group beside resting friends (`free_places.rs`): nearest first, towards where its bodies come from, none
  in the shadow of a laid body.

## Measured (20 runs, median/worst; `nn` = distance from a small unit to its nearest small neighbour, median unit)

| Scene | Measure | base | big | small | late |
|---|---|---|---|---|---|
| gp_matriarch (plain: nn 0.793, zigzags 6) | nn | 1.92 | 0.789 | 0.790 | 0.790 |
| | resting small units moved by the late body | 0/0 | 2/2 | 0/0 | 0/0 |
| | big body rests at tick | 476 | 514 | 537 | 469 |
| gp_many (plain: nn 0.757, zigzags 14) | nn | 1.92 | 0.789 | 0.757 | 0.757 |
| | moved; big rests | 0/0; 435 | 1/4; 501 | 0/1; 471 | 0/1; 471 |
| gp_two | nn; moved; big rests | 1.92; 0/0; 483 | 0.816; 0/6; 550 | 0.778; 0/23; 607 | 0.784; 0/1; 476 |
| gp_three | nn; moved; big rests | 1.92; 0/0; 472 | 0.782; 4/5; 512 | 0.808; 0/0; 539 | 0.808; 0/0; 444 |
| gp_wall (plain: nn 0.784) | nn; moved; big rests | 1.92; 0/0; 458 | 0.750; 10/11; 529 | 0.789; 0/0; 524 | 0.789; 0/0; 472 |
| gp_hall | nn; moved; big rests | 1.92; 0/0; 557 | 0.750; 4.5/7; 604 | 0.750; 0/0; 547 | 0.750; 0/0; 582 |
| gp_join | nn; moved; big rests | 1.91; 0/0; 432 | 0.829; 0/0; 472 | 0.793; 0/0; 537 | 0.828; 0/0; 472 |
| gp_lead | nn; last unit rests | 1.92; 235 | - | 0.791; 246 | 0.793; 226 |

- All three bring the small units to the spacing of a group of them alone. They differ in the late body: in the
  middle (`big`) it walks through the small units that already rest and leaves 2 to 10 of them displaced; at the rim
  on an arbitrary side (`small`) it walks round the crowd and rests 50 to 130 ticks later (worst run of gp_two: 23
  units moved by up to 4.1); at the rim on its own side (`late`) nobody is moved (worst 1 unit by 0.06) and it rests
  when it does today.
- No two bodies overlap in any variant (least room between two bodies about -1e-5, the contact tolerance).
- Path zigzags of a mixed group rise from 0 to those of the same small units alone (gp_matriarch 6 = gp_plain 6,
  gp_many 14.5 = plain 14): they belong to packing closely, which the loose places avoided.
- One-size scenes `mixed`, `stop`, `rally`, `small25`, `large25`, `crowd100`, `hall_full`: 20 of 20 runs each end
  with the checksum of main, so every measure is the same. The landed code gives the checksums of `late` on all
  `gp_*` scenes.

## The second question: does the whole crowd join a fight? (`results/fight.txt`; measured, not changed)

44 small units and one big rest; 14 enemies (6 melee, 8 with range 6) attack-move into them at tick 800.

| Tick | 900 | 950 | 1000 | 1050 | 1100 | 1150 | 1200 |
|---|---|---|---|---|---|---|---|
| base: alive / fighting | 43 / 4 | 39 / 2 | 36 / 8.5 | 30 / 5 | 24 / 7.5 | 20 / 9 | 13 / 6 |
| late: alive / fighting | 44 / 6 | 40 / 13.5 | 33 / 7 | 26 / 12.5 | 21 / 14 | 13.5 / 8.5 | 6 / 5 |

Packed, half of the living fight at tick 1048 instead of 1120, but until the crowd is half dead only a sixth to a
half of them, and the crowd dies as before with all 14 enemies alive (20 of 20 runs, the same without the big body). So no: the whole
crowd does not join, and close places are not the cure. What was measured on the packed crowd (8 runs): a unit holds
one target from its first until it dies, but gets it late, at the median 115 ticks after the first hit on the crowd
(a tenth of them after 250), when the nearest enemy is 5.8 away, its own sight. The call for help itself works: on
the first hit every unit within 5 of the struck one answers at once. But the struck one is a unit that had already
walked out towards the enemy, 2 from it, so only 8 to 17 of 44 are within 5 of it; those who answer do not call in
their turn. Repaired on 2026-12-25: allies that fight pass
the call on to those that rest beside them (`target_acquisition.rs` `call_for_help`), and the whole crowd then fights.

## Limits

Flat ground, one wall, one corridor; no ramps; no air bodies in the measured groups; groups of at most 47; 20 runs.
The order of arrival is an estimate from the straight way and the top speed on the tick of the order.
