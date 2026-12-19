# Q0244: How is B-154 (TA*'s visit cap discards shorter channels) held until a believed-world mesh exists?

- **Asked:** 2026-12-17
- **Blocking:** no
- **Default until answered:** (a), keep the cap of 4 and B-154 open as a named residual; no further cap attempt before
  Q0242 is answered

## Question

TA* keeps only the first 4 arrivals at each (triangle, entry edge) state. Lifting that cap to 255 shortens 257 of
7,680 layout routes (up to 28.93 %) and 39 of 1,000 golden routes (up to 3.51 %). It costs 24 times the search work.

A third attempt is plan `docs/plans/2026-12-17-b154-visit-cap-cost.md`, measured on `main` `79dce325` and withdrawn
before any build. It found:
- the cost is spent enumerating many nearly equal channels before the first route is found, so a tighter bound or an
  early stop barely helps (× 19 to × 21);
- every search the cap cuts is uncertified, so a retry triggered by the cut costs a full wider search (× 3 at 16);
- on the razed-structures throughput row, measured with the battle held fixed, TA* has room to grow by × 1.43. Cap 8
  already costs +2.9 % against the +2 % bar.

Attempt 2 (plan `2026-12-14-partial-knowledge-navigation`, withdrawn) showed that exact dominance cannot prune under
partial knowledge on today's mesh. Q0242's believed-world mesh would remove that obstacle.

The choices:
- **(a)** Keep the cap and B-154 as a named residual, to be taken up with the believed-world mesh if Q0242 is answered
  "plan it". (Recommended.)
- **(b)** Accept a higher throughput cost for shorter routes now. Retry at 16 recovers 228 of the 257 routes at about
  +14 % on the razed row. It still lengthens 11 routes against today's, one of them by 43 %, so it would also need the
  "no route longer than today's" bar relaxed.
- **(c)** Adopt the shadow measurement (plan §3.5) as the instrument for a search's cost on rows whose battle a changed
  route moves. It is independent of (a) and (b).

## Answer

(a) and (c) Keep the visit cap of 4 and B-154 open as a named residual until a believed-world mesh is planned, and adopt the shadow measurement instrument (plan §3.5) (2026-12-18).


## Resolution

(a) is carried out as the default already recorded in plan
[`2026-12-17-b154-visit-cap-cost`](../../plans/2026-12-17-b154-visit-cap-cost.md) §6: the visit cap stays 4 and B-154
stays open in `DESIGN.md` §4 as a named residual until a believed-world mesh is planned (Q0242 (b) means none is planned
now). (c) is adopted: the shadow measurement instrument of that plan's §3.5 (`B154_SHADOW`) is the instrument for a
search's cost on rows whose battle a changed route moves. It is not built here; the plan's decisions (§6) name it as
the next build item, `b154-shadow-instrument`. Closed 2026-12-19 (branch `q-close-1219`).
