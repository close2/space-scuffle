# Q0290: Is milestone 1, a skirmish against the computer, done?

- **Asked:** 2026-12-25
- **Blocking:** no
- **Default until answered:** milestone 1 stays open; multiplayer waits on its own branches and does not go to `main`

## Question

Please play one full match and say whether this is the skirmish you wanted:

`cargo run --release -p client -- --play`

`docs/milestone.md` calls the milestone done when you can start the client, pick a faction and a map, and play against a
computer opponent that builds, trains and attacks, to a victory or defeat screen. In the last test in the real client
(four matches at normal, two maps, no crash) all of that worked, except that no match was lost to the enemy: one was won
by fighting, two were given up with the new Surrender button, one was left after 13 seconds. The full CI run of the
version tested (28c26238a) is green.

1. **Is it done?** If yes, the multiplayer branches land on `main` next (host and join by address, Q0282).
   If not, what is missing? A sentence is enough.
2. **Is the level right?** The scripted beginner wins 83 % at normal and 62 % at tough.
3. **Does it disturb you that an army leaves its base ramp nearly in single file?** On Showcase Canyon 22 units go down
   a ramp that has room for five side by side one after the other, and the last arrives almost 4 seconds late. A trial
   on a local branch (`ramp-file`) makes them use the whole ramp and walk about three abreast behind it; the column gets
   a quarter shorter, not a compact block. It adds one movement rule and was not tested on every map. Default: leave it
   out. Picture, today left, trial right: `~/scratch/ramp-file/paths.png` on the development server.

## Answer

1. **Yes**, milestone 1 is done — multiplayer branches (Q0282) may land on `main` next.
2. **Yes**, the difficulty level is right.
3. **Use the `ramp-file` rule** so armies use the full ramp instead of leaving nearly in single file (2026-12-25).

## Resolution

1. `docs/milestone.md` calls milestone 1 done, and the multiplayer branches are on `main` (last of them 2d81b0b1f, merged
   2026-12-25).
2. Nothing to change: the opponents' levels stay as they are.
3. The branch `ramp-file` lands separately.

Closed 2026-12-25.
