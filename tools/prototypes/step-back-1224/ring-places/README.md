# Ring places: how units find a place round a target that others surround (step back, 2026-12-23)

A step back on one part of ground movement (`docs/guides/prototyping.md`, "Step back"): the firing ring of ranged
units (`crates/sim_core/src/movement/cleanroom/openings.rs`) and the places of melee units (`engagement.rs`). It
asks why units that walk round a full ring weave, why a gap stays after deaths, and whether another way of giving
out places is better.

**It is not authoritative, and it is not a script prototype.** The question is about the interplay of places with
the shipped steering, weapons and contact, which a script model does not have (the first step back and
`../free-places` both say their script rows show faults "more mildly"). So the variants are a **throwaway patch on
the Rust simulation**, `experiment.patch`, switched by the environment variable `RP`. The patch breaks the charter
on purpose (a static, `eprintln!`, an environment variable in `sim_core`) and must never be merged; the branch
`ring-places` leaves `crates/` untouched. It applies to `free-places` 02e9c1500.

## Files

| File | Contents |
|---|---|
| `experiment.patch` | The variants, and `DUTY`/`SEEK` lines on stderr (each unit's ring duty and melee place per tick) |
| `tool/` | The headless recorder of the motion-look scenes (20 runs a scene, per-tick CSV); a crate of its own |
| `run.sh` | `run.sh <variant> [scene...]`: 20 runs a scene, 8 processes |
| `analysis/metrics.py` | The measures of the table, one definition for every variant |
| `analysis/duty.py`, `melee.py`, `wigcls.py` | Cause: each visible wiggle against changes of the unit's place and what it touches |
| `analysis/cause.py`, `lay.py` | One unit tick by tick in polar coordinates; the ring at one tick |

The scene files (`*.scenario.ron`, `*.board.ron`, maps) are those of the motion-look-2 task and stay in
`~/scratch/motion-look-2/scenes`; the data of this task is in `~/scratch/ring-places`.

```
git apply tools/prototypes/step-back-1224/ring-places/experiment.patch          # in a scratch worktree only
cd tools/prototypes/step-back-1224/ring-places/tool && CARGO_TARGET_DIR=... cargo build --release
RP=KL motion_sim <assets> <scenes dir> <out dir> 20 ring_short 2> duty.log
python3 analysis/metrics.py <out dir of P> <out dir of KL>
```

## Variants (`RP`; letters combine)

| `RP` | What it does |
|---|---|
| (unset) `P` | The present code: every tick the openings of the ring are shared out afresh, the shortest way first |
| `D` | A unit that goes round sees the whole ring as one body: it walks the circle outside it, never in between |
| `K` | A unit keeps the place it was given (its bearing, moved by less than one place when the opening moves); a unit without a place that stands right before a free one takes it |
| `KL` | `K` with fixed places: a whole number to the turn, at fixed bearings from the target, as melee places are |
| `Q` | A unit keeps its turn in the line of its side; the places are dealt from the attackers as they stand |
| `M` | The present dealing; a unit takes back the place it had if that place was dealt to another not clearly nearer |
| `2` | A unit with a place does not stop before it is on it (does not hold: the weapon's wind-up stops it) |

## Result (20 runs a scene, median [worst run]; `wig` = side wiggles over 2 px a run, `fire` = units firing at the end)

| Scene: measure | P | D | K | KL | Q | M |
|---|---|---|---|---|---|---|
| ring_short: wig | 38.5 [49] | 38 [54] | 17.5 [36] | 23 [34] | 22 [40] | 39.5 [55] |
| ring_short: fire of 16 / ring full at tick | 16 [16] / 272 [295] | 16 / 272 [363] | 14 [16] / 312 [527] | 15 [16] / 278 [495] | 14 / 415 [618] | 16 / 264 [307] |
| ring_long: wig | 49.5 [64] | 54.5 [67] | 31 [42] | 36.5 [49] | 38 [51] | 50 [64] |
| ring_long: fire of 32 / ring full at tick | 32 [32] / 338 [370] | 32 / 356 [521] | 28 [29] / 365 [660] | 30 [31] / 332 [434] | 29 / 586 [664] | 30 [31] / 324 [455] |
| ring_deaths: all fire again, ticks after the last death | 117 | 120 | 128 | 120 | 98.5 | 115 |
| ring_move: wig / fire | 53 / 18.5 | 53.5 / 18.5 | 39 / 17 | 35 / 16 | 96 / 13 | 60.5 / 18 |
| a walker's place changes, a run (ring_short) | 190 | - | 24 | 0.6 | - | - |

melee_open, melee_corridor, stop, cross and small25 are identical file for file in every variant (none of them has
a firing ring). Tick cost: no difference (3 runs of ring_long, 2,100 ticks: P 4.1 s, KL 3.8 s, with logging).

**Verdict: keep.** The cause is that places are not kept (`~/scratch/ring-places/RESULT.md` has it with its
numbers), and keeping them cuts the weave by a quarter to a half, but every variant that keeps them leaves one or
two firing places empty and fills the ring later in its worst runs. Walking the circle outside the ring (`D`)
changes nothing by itself. Not measured: a waiting row spread round the ring (for the refill), kept places for
melee units, walls, mixed unit sizes, attack-move; no tunable was ablated. Each variant is a quick experiment against tuned code.
