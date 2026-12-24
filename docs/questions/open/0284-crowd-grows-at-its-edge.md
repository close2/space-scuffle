# Q0284: Where does a group stop when its goal is already full of friends?

- **Asked:** 2026-12-23
- **Blocking:** no
- **Default until answered:** (a), it stops at the free edge

## Question

You send a group to a point, or a rally point fills up, and friends already stand there. Today the group walks into the
crowd: those who stand there step aside, some walk back, and it takes a while until everybody is quiet.

- **(a) Stop at the free edge (default).** Each unit gets a free place as close to the goal as there is one. The crowd
  grows at its edge, and those who already stand there hardly move. In a prototype everybody is at rest 0.4 s after the last
  arrival, against 2.5 s with the finished but not yet landed fixes and about 14 s in the game as it is on main. The price:
  the units you just sent may stand a little away from the point you clicked, on the side they came from.
- **(b) Walk in.** The group pushes on towards the point and the others make room, as today. The new units end up closer to
  the point, but the whole crowd stirs each time.

Measured in the game's own code (2026-12-23, a group of 8 sent into a standing block): at the edge the farthest new unit
stands 4.2 cells from the clicked point, against 1.9 when the group walks in. Films, walking in on the left and the edge on
the right: `~/scratch/motion-look-2/compare/q0284_stop.mp4` and `q0284_rally.mp4`.

Recommendation: (a). It also lets us delete two special rules that only exist because groups walk in.

## Answer

(a) Stop at the free edge — agreed (2026-12-24).

