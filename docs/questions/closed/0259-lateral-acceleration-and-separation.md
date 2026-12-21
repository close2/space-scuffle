# Q0259: How should unset `LateralAcceleration` and the `SeparationRadius` field be read?

- **Asked:** 2026-12-19
- **Blocking:** no. Plan `docs/plans/2026-12-19-lateral-acceleration-and-separation.md` is start-gated on the Horizon trials and
  the `sim_motion` crate move anyway.
- **Default until answered:** item 1 (a), item 2 (a).

## Question

Plan `2026-12-19-lateral-acceleration-and-separation` models StarCraft II 5.0.14's `LateralAcceleration` (B-92) as a
limit on how fast a moving unit's velocity may change sideways. It also gives `separation_radius` (B-49) 5.0.14's
`SeparationRadius` values. The data copies name both fields but do not say how the engine applies them. The plan
uses the plain reading of the field names (§3 of the plan) and has two points the data cannot settle:

1. **Unset `LateralAcceleration`.** 13 of our 48 analogues leave it unset: the Immortal, plus every air unit except
   the Medivac, Carrier, Warp Prism, Viper and the two Overlords. Read literally, unset is 0, which would mean the
   unit can never curve while moving. Options:
   - (a) **default:** unset means unbounded, as Q0067 read an unset `Deceleration`;
   - (b) unset means 46.0625, the most common value; it would bind for the fast air units (Phoenix, Mutalisk,
     Liberator, Interceptor analogues);
   - (c) wait for a value measured in the editor or a unit tester.
2. **`SeparationRadius` as spacing.** Options:
   - (a) **default:** correct the values to 5.0.14 and trial one rule under `Horizon`. A walker keeps from a moving
     ally at the larger of the two collision radii summed and the two separation radii summed; contact always stays
     at collision radii. The rule is kept only if it meets the plan's pre-registered bars, otherwise it is reverted
     and the values stay;
   - (b) correct the values and keep them unread (B-49 stays open for which radius spaces units);
   - (c) no change.

## Answer

Item 1 (a) and item 2 (a), agreed (2026-12-21): unset `LateralAcceleration` means unbounded; correct `SeparationRadius` to 5.0.14 and trial one spacing rule under `Horizon`.

## Resolution

2026-12-21. Item 1 (a) and item 2 (a), as answered, recorded as D-9 and D-10 of plan
[`2026-12-19-lateral-acceleration-and-separation`](../../plans/2026-12-19-lateral-acceleration-and-separation.md)
with the next steps as work-package rows in its §7 (nothing is built by this round):

- **Item 1 (a):** an unset `LateralAcceleration` means unbounded (`None`). The catalog field already exists on the
  clean-room line as an optional RON field (branch `cleanroom-int`, not yet on `main`); WP0 reconciles it with the
  plan's D-1 when the first of the two lands.
- **Item 2 (a):** `SeparationRadius` is corrected to 5.0.14 (WP3 step 1, inert, independent of the Horizon trials)
  and one spacing rule is trialled (WP3 step 2, arm `D-B49`, kept only if it meets §10's bars). Open for the
  orchestrator: the clean-room plan §12.1–§12.2 stops the Horizon trials and would measure under `Cleanroom`; WP0
  settles the pipeline.
