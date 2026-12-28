# Q0296: May armies go on leaving a turning ramp nearly in single file?

- **Asked:** 2026-12-27
- **Blocking:** no
- **Default until answered:** (a), movement stays as it is. The rule you chose in Q0290 (`ramp-file`) does not land.

## Question

In Q0290 you asked for the `ramp-file` rule, so that armies use the whole ramp. It did not hold up: when an army fights
right behind the ramp its rear ranks stay behind instead of joining, and a group in front of a blocked passage takes too
long to give up. Two rounds of work with other methods found none that is better without a new fault.

Measured on Showcase Canyon's base ramp, 22 units, median of 20 runs. A cell is one square of the map grid.

| | length of the file behind the ramp | movement tests that fail |
|---|---|---|
| today | 20.5 cells | none |
| your choice, `ramp-file` | 15.3 cells | 2 |
| each unit aims beside its neighbour at the corner | 18.4 cells | none, but 2 units were left standing in one run on Sunken Quarry |
| units walk round friends instead of following them | 14.4 to 16.1 cells | 4 to 7 (firing lines, head-on groups, blocked passages) |

What today's behaviour costs: the last of 22 units arrives 1.5 to 2 seconds later than it could, and it looks like a thread.

- **(a) Leave it.** Nothing else gets worse.
- **(b) Accept the third row** for its look: the army is wider on the ramp itself, but the thread behind it is only a tenth
  shorter and arrives no earlier. The units left standing would have to be cured first.
- **(c) Keep looking.** The next idea would be a different way of finding routes for a whole group, a large piece of work
  that would come after the network milestone.

Recommendation: (a) for this milestone, then (c) if it still disturbs you.

Pictures on the development server: `~/scratch/ramp-step-back/canyon-before-after.png` (rows 1 to 3) and
`~/scratch/who-is-ahead/canyon-three.png` (row 4).

## Answer

(c) Keep looking (group-level route finding, after the network milestone; `ramp-file` does not land meanwhile) (2026-12-28).

## Resolution

Nothing lands now. Group-level route finding is looked at after the network milestone (`docs/milestone.md`, "Later"), and
the branch `ramp-file` stays unlanded.

Closed 2026-12-28.
