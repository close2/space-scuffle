# Q0158: Turn on the matte's edge refinement although four strict synthetic tests still fail?

- **Asked:** 2026-11-30
- **Blocking:** no
- **Default until answered:** (c) — the full refinement stays on branch `matte-wp-m2b`, unmerged; nothing about
  unit media changes on `main`. If WP-M4 (the re-bake from your new `#FF00AA` videos) is ready before you answer,
  the **fallback** (b) lands for that re-bake.

## Question

Matte v2 (the new background removal for your single-colour videos) left a one-pixel rose-magenta rim around every
unit edge. Plan `2026-11-30-unit-matte-v2-and-glass-landing`, Amendments 2 and 3, added an **edge refinement**: each
edge pixel takes its true colour from a nearby solid pixel of the unit (a "donor"), its transparency is fitted
exactly, and magenta spill is clamped to the donor's colour. It is built on branch `matte-wp-m2b` (head `ac518b9e`).

On the synthetic test videos the rim is gone over ground, black and a checkerboard, there is no halo, red and violet
parts keep their colour, and every composite test passes (evidence `docs/evidence/2026-11-30-unit-matte-v2.md`,
"WP-M2b continued under Amendment 3"). Sheets, sent in chat and kept in `~/scratch/matte-sheets-q0158/`:
`1-before-v2.png` (the rim), `2-full-refinement-a3.png`, `3-full-refinement-a3-edge-fixture.png`.

Four strict tests the plan asserts still fail, so the plan's stop rule S-13 hands the choice to you:

| Test | What fails | Size |
|---|---|---|
| T-7 (no flicker) | an edge pixel whose colour stays the same but whose donors move with the unit changes transparency (e.g. α 200 → 255) | 45 of 3.4 million pixels |
| T-11 (rim colour) | grey/magenta mixes at the inner hole's edge, 2+ px deep, act as their own donors | 7,248 px, worst 0.175 OKLab, on one synthetic video; 350 px, worst 0.052, on the other |
| U-7 | a single bright-red pixel on a grey edge keeps a little more magenta than allowed | 0.0158 vs 0.01 |
| U-8 | exact transparency recovery for some very faint or dark mixes is off by 1–2 levels | a few test pixels |

None of these is visible on the sheets. No constant was tuned to hide them (the plan forbids it).

## Options

- **(a) Turn the full refinement on.** The four tests become reported measurements instead of hard checks until
  your real videos exist; on the WP-M4 sheet of your real clips you judge the edges, and any real defect becomes a
  bug. Best-looking edges (rim gone, transparency right).
- **(b) The fallback.** Transparency refinement off; keep everything else (magenta clamp, colour-bleed rule,
  seam fix). Every test then passes, the magenta is gone, but a faint one-pixel light outline at the magenta's
  brightness stays (about twice the edge error of (a) on compressed video).
- **(c) Wait (default).** Leave it on its branch until your new videos arrive, then decide on the real sheet.

Recommendation: (a). The failures are edge cases of synthetic test images, and your real clips are the true test.

## Answer

Owner, in chat, 2026-11-30: "q0158 turn on" — option (a).

## Resolution

The full edge refinement (WP-M2b under Amendments 2 and 3, branch `matte-wp-m2b`) is turned on. T-7, T-11, U-7 (b) and U-8's failing clauses become reported measurements (printed with their values), not hard checks, until the owner's `#FF00AA` videos exist; on the WP-M4 sheet of the real clips the owner judges the edges, and any real defect becomes a bug. Recorded as matte plan Amendment 5. The merge commit of `matte-wp-m2b` is listed in the plan's As built.
