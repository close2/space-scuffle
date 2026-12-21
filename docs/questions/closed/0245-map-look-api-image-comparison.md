# Q0245: Map-look images: pair route, and where the 25 alpha sources live

- **Asked:** 2026-12-17
- **Blocking:** no
- **Default until answered:** nothing more is spent. The 33 accepted API images stay in the media repository only (branch `map-look`,
  commit `be75e57e`, not pushed); only the 8 small opaque textures are installed under `assets/source_art/terrain/`. WP3 to WP7 of
  [`2026-12-16-map-look`](../../plans/2026-12-16-map-look.md) proceed on those images.

## Question

**What happened.** The API comparison of plan §D-13 came out **"same on all three"**: the Gemini API's Nano Banana 3
(`gemini-nano-banana-3`, Vertex AI `global`, 2K, `background: TRANSPARENT`) returns a real alpha channel, the same 2K size
class and the same g3 painterly look as Flow's keyframes. The comparison reused the neutral-images plan's WP-G0 verdict for the same
model and settings (no extra payment) and was re-measured on `spire_tree` against two Flow Sylvan Swarm structure keyframes
([`docs/evidence/2026-12-16-map-look.md`](../../evidence/2026-12-16-map-look.md) §4.2). The batch then ran on the API, as D-13
says for that outcome: **33 images, every look accepted at attempt 1, 33 × 11 ¢ = $3.63** (15 free quota refusals), of the $19.36
cap. The ledger stands at $142.06 of $230.00. No difference-matte pair was made.

**Sheets (on the development VM):** comparison `~/scratch/map-look-build/review/wp2_cmp_spire_tree.png`; textures tiled 3×3
`wp2_textures.png`; decals `wp2_decals.png`; sprites `wp2_tall.png`, `wp2_small1.png`, `wp2_small2.png` (same folder). You may
reject any look; that removes it from the catalog without code changes.

**What is still open:**

1. **Where do the 25 alpha sources live?** D-13 copies each accepted source into `assets/source_art/doodads/orbital_foundry/`.
   They are 169 MB (2048² RGBA PNG, up to 8 MB each), and `main` has just shed `assets/videos` for size.
   (a) **Media repository only (recommended, the default):** the doodad bake reads them from the media repository at a pinned
   commit (`--media-source`), as the neutral-images plan does for its stills. `main` stays small; the cost is that a bake needs a
   checkout of the media repository.
   (b) Copy them into `main` as D-13 says: bakes need no checkout, `main` grows by 169 MB (it could be shrunk by downscaling to
   1024², which changes the "byte-identical source" rule).
2. **Do you want the difference-matte pair route for anything?** It is not needed: every alpha image has a real matte. It stays off
   unless you ask (it would cost 11 ¢ more per image it is used on).
3. **Do you want a PNG re-roll of the 8 opaque textures?** The API returned them as near-lossless JPEG (quality about 100) because
   an opaque request names no output type. They are installed as `.jpg`. A PNG re-roll would cost 8 × 11 ¢ = 88 ¢. Default: no.
4. **Push leave:** the media repository's `map-look` branch is committed but not pushed (agents never push there). Say when it may be.

## Answer


1. Media repository only; the game repository holds only the assets the game actually uses (the baked or installed ones). The source images stay in the media repository and can be added to the game repository later if they are needed. Agreed (2026-12-21).
2. No difference-matte pair route.
3. No PNG re-roll of the 8 opaque textures.
4. Yes: the media repository's `map-look` branch may be pushed.

## Resolution

Closed 2026-12-21, all four answers carried out:

1. **Sources stay in the media repository.** The 25 alpha sources are not copied into the game repository, which holds only the baked
   or installed assets it uses. Recorded in the decisions of [`2026-12-16-map-look`](../../plans/2026-12-16-map-look.md) §12;
   the catalog's `origin` pins (commit `be75e57eb61ca89be26bf9ed15e11beb5323211c`) are unchanged and now resolve on the remote.
2. **No difference-matte pair route** (plan §12, decisions of 2026-12-21).
3. **No PNG re-roll of the 8 opaque textures**; they stay the installed `.jpg` files (plan §12).
4. **Pushed.** The media repository's `map-look` branch was pushed on 2026-12-21 (`git push` of branch `map-look` only; `main`
   there untouched): <https://github.com/close2/space-scuffle-media-pipeline/tree/map-look>, head `be75e57e`
   (verified with `git ls-remote`). The plan's "unpushed" notes (§13 item 10, §14 item 3, §17 item 6, As built) now say pushed.

