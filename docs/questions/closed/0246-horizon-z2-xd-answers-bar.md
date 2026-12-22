# Q0246: Is one lost answer in one family of the XD sweep a stop for Horizon trial Z″?

- **Asked:** 2026-12-17
- **Blocking:** no
- **Default until answered:** the reading stands as a stop: rule D-H23 is reverted, B-359 is deferred for good
  (stop rule S-H138), and B-310 and B-318 stay deferred with it.

## Question

Trial Z″ (Horizon plan `docs/plans/2026-11-28-unified-crowd-horizon.md` §53, evidence §10.69, work package WP99)
built rule D-H23 for B-359 (narrow-gap clearance) and ran it once on the pre-registered sweep of seeds 7,000,001 to
7,010,000 (XD) against the unchanged pipeline (HB). Every bar passed except one, and only under one of two wordings:

- the plan's bar Z″5 reads "XD with no family worse"; by the row tables (`rows.py`, `yrows.py`) no family is worse;
- the stricter wording Z″3, used by the run's reading notes, also asks that no family answers fewer requests. In
  family `gap`, 9,328 answers became 9,327: seeds 7,004,763 and 7,006,986 lost an answer and 7,003,908 gained one.
  `corridor` and `deep-queue` answered more. The −1 lies within HB's own seed-to-seed spread.

The reader took the strict wording and stopped the trial; nothing was tuned. The other bars passed: C-0 lowest row
55.3 (bar 54), the release bench at 42 ticks per second or more in every scenario (floor 25). The byte-for-byte
reproduction check (S-H139) failed only because the reports print their own input paths in a header line; with that
line excluded the 44 files are identical (evidence §10.69 says so).

Options:

- **(a) Stop (the default).** Keep the revert; B-359 stays deferred for good.
- **(b) Not a stop.** Read Z″5 as written: an orchestrator note restores D-H23 from WP99's build (`hz-wp99` before
  the revert commits `622bd57e`, `cb613d3f`) and B-359 closes as fixed. A one-answer change within HB's spread would
  then count as "not worse".

Recommendation: (a), because the trial's own reading notes pre-registered the strict count, and re-reading a bar
after seeing the result is what owner rule Q0162 forbids.

## Answer


(b) Not a stop. The owner accepts rule D-H23 (2026-12-21): the XD `gap` family's one lost answer (9,328 → 9,327) is within the baseline's spread, and `corridor` and `deep-queue` answer more. Z″5 ("no family worse") is read as written. An orchestrator note restores D-H23 from `hz-wp99` (before the revert commits `622bd57e` and `cb613d3f`) and B-359 closes as fixed; B-310 and B-318 are no longer deferred behind it. Recorded as an owner-sanctioned reading of Z″3 for this case.

## Resolution

Moot (2026-12-22): the owner's answer (b) restored rule `D-H23` to the `Horizon` movement code, and that code was deleted
(WP-C10 of plan [`2026-12-20-cleanroom-movement`](../../plans/2026-12-20-cleanroom-movement.md)) before the rule was
restored. B-359, B-310 and B-318 are closed as gone with it; exact fits pass under the present movement (B-439). Branch
`horizon-removal`.
