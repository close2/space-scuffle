# Step back of 2026-12-24: which movement rules can go, with everything on main together

A step back as in `docs/guides/prototyping.md` ("Step back"), on `main` 69738285e, after free-places and crossing-groups
landed. The earlier ones compared other algorithms (`../movement-step-back`, `../places-step-back`); this one switches
each present rule off in turn on the Rust simulation and asks which can be deleted. The result with its table is
`~/scratch/step-back-1224/RESULT.md`; the verdict is **keep the algorithm, delete one special case and what hangs on it**.

**The patch is not for landing.** `ablate.patch` reads the environment variable `ABL` inside `sim_core` (a static, `std::env`), which
the charter forbids. It applies to 69738285e and is the only change to `crates/`.

## Files

| File | Contents |
|---|---|
| `ablate.patch` | The switches (below), and three prototypes: `minsum`, `openplace`, `roundfirst` |
| `tool/` | The headless scene recorder (20 runs a scene, per-tick CSV); a crate of its own. New scenes: `line_open`, `line_hall`, `line_move` (a heavy unit behind a firing line), `ramp_pass`, `ramp_pass0`, `ramp_second` (a second group at a ramp the first rests on) |
| `run.sh`, `sweep.sh`, `combo.sh` | `run.sh <switches> [scene...]`; the sweep of every switch; the combinations with `roundfirst` |
| `meas.sh`, `cmp.py`, `same.py` | Every measure of a variant into `M.txt`; what differs from base (or `REF=<variant>`); which scenes end with another checksum |
| `ramp.py`, `fault.py`, `tremble.py` | The ramp scenes; the fault scenes; hull trembling (crossing-groups' `sum.py`) |
| `tests.sh` | 13 movement test files of `sim_core` under each switch |
| `results/` | `<variant>.txt` = its `M.txt`; `_noticed.txt` (checksums), `_tests.txt` (failing tests), `_fault-*.txt` |
| `ring-places/` | The step back on ring places of 23 December, taken over from the branch `ring-places` (8a4d3a7a0); only the paths (`run.sh`, `tool/Cargo.toml`, the README commands) differ, and `analysis/lay.py` got its docstring |

The scripts name `~/scratch/step-back-1224` (data, scene files, binaries) and take the checkout from `REPO` (default
`~/space-scuffle`); the measures reuse
`../movement-step-back/metrics.py` and `../places-step-back/mv.py`, `kite.py`. Tunables are switched by a copy of
`assets/` with another `movement_rules.ron` (`ASSETS=`): `chain1`, `norefuse`, `hullfree`, `quiet1`, `ahead1`.

```
git apply tools/prototypes/step-back-1224/ablate.patch            # in a scratch worktree only
cd tools/prototypes/step-back-1224/tool && CARGO_TARGET_DIR=... cargo build --release
ABL=roundfirst,nohurry motion_sim <assets> <scenes dir> <out dir> 20 small25 twoturn
```

## Switches (`ABL`, comma separated; each switches one rule OFF unless it says prototype)

| Switch | Rule | Where |
|---|---|---|
| `nogive` | idle friends step aside at all | `snapshot.rs` |
| `roundfirst` | **prototype D1**: a friend that gives way is an obstacle steering may walk round, as any idle friend | `steer.rs` `scan_neighbours` |
| `nohurry` | a friend that is touched goes ahead of the mover in its first 8 ticks | `snapshot.rs` |
| `noback`, `nonudge` | the post and the walk back; a pushed neighbour walks back too | `give_way.rs` |
| `noside`, `nostops`, `noarrived` | side memory; not asked by a mover that stops short; not asked by its own arrived group | `give_way.rs` |
| `notaken`, `nofirst`, `nocomes`, `nosqueeze`, `nopast`, `notangent` | the cases of the way back | `give_way.rs` |
| `nocross`, `noyield`, `noqueue`, `nokeepright`, `noarrpush` | crossing groups; standoff yield; queue step; keep right; a pushable friend on the goal ends the order | `steer.rs` |
| `noedge`, `nomost`, `noslide`, `noshadow`, `nobias` | free places: edge places; most of the way; slide; shadow; the preference for the group's side | `orders.rs`, `free_places.rs` |
| `nopatience`, `nopatarr`, `noshut` | patience; "gave up = arrived"; the wait behind friends that shut the way | `tick.rs` |
| `noring`, `noplenty` | ring places; their "plenty of room" case | `intent.rs`, `openings.rs` |
| `minsum` | **prototype (c)**: melee places dealt so that the sum of the straight ways is least (Hungarian method) | `engagement.rs` |
| `openplace` | **prototype (a)**: an edge place within 2 units of a wall is refused, the unit keeps its spot | `orders.rs` |

## What came out (numbers in RESULT.md and `results/`)

- Needed, by scene or test: everything but the four below. Keep right is noticed only by `headon` (no test), the
  standoff yield and the patience rules only by tests (no scene): gaps worth knowing.
- `roundfirst` is the find: a block of resting friends is no longer parted by a group that walks past (small25: moved
  3.32 -> 0 cells, path zigzags 19 -> 2). With it `nohurry` and `norefuse` cost nothing; `nopatarr` is noticed by nothing.
- `roundfirst` fails 7 tests: 5 assert the parting itself; 2 of `stutter_step_tests` report 3 short step-backs, which
  the port has to cure without a new case.
- `minsum` is worse than the present dealing (melee_open zigzags 20 -> 44): the walking field still leads each unit to the
  nearest place, not to its own. A real trial needs a way field per place.
- Ramp: `nobias` halves the units resting on the ramp and stirs the crowd a little; `openplace` clears the ramp and
  stirs the crowd as before free-places. Neither is proposed without the owner.

Limits: flat scenes, one corridor, one ramp; 20 runs; no deaths; each switch is a quick cut into tuned code, so a rule
that looks needed might be replaceable by a better one. No gate, no golden, no client build was run.
