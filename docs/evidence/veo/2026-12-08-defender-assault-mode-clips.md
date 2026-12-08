# Veo: mode clips of the Defender Liberator analogue and the landed Viking analogue (2026-12-08)

Evidence for the mode media of plan
[`2026-12-08-liberator-defender-viking-landing`](../../plans/2026-12-08-liberator-defender-viking-landing.md) §10
and §13, approved by the owner in [Q0191](../../questions/closed/0191-liberator-viking-mode-media.md) (b) with
**relaxed review**: a clip that passes the basic pipeline checks is accepted even if it is mediocre. Task budget
$8.00 including retries. Run on 2026-12-08 (UTC) from `origin/main` at `d618564b`, branch `liberator-media`.

**Result: stopped on the matte. No mode atlas could be baked, and nothing is installed under `assets/`.** All 9
slices were generated: 16 paid clips and 2 paid start pictures, **$6.62; the ledger went from $130.38 to $137.00**
of the $230.00 cap. By eye, the last clip of every slice meets the relaxed bar: correct unit and pose, camera
locked, no sunburst or stripes, key backdrop. But the matte (algorithm version 4, `media_style.ron` `matte`)
refuses 8 of the 9, mostly under **R-4 `KeyInUnit`**. These two units glow cyan and blue in places where the key
shows through or sits right beside the glow: the Liberator analogue's open ring nacelles and the Viking analogue's
engine flames. Only the Viking walk passes. The failures sit in the shared chain pictures (the Liberator's start
picture, the Viking's mode picture), so another retry of a single slice cannot pass. Spending stopped with $1.38
of the task budget unused. The owner question this raises is at the end.

## Names fixed for the build

| Unit (catalog slug) | Mode (`mode_name`) | Atlas | Slices (`required_mode_slices`) |
|---|---|---|---|
| Viking analogue `vector_interceptor` | `assault_mode` (mobile, armed) | `vector_interceptor-assault_mode` | Idle, Walk, Attack, Enter (land), Leave (lift) |
| Liberator analogue `sky_bastion` | `defender_mode` (immobile, armed) | `sky_bastion-defender_mode` | Idle, Attack, Enter, Leave |

The `media_style.ron` `modes` entries used for every request are in
[`modes/2026-12-08-defender-assault-modes.ron`](modes/2026-12-08-defender-assault-modes.ron). They go into the
`modes` map after `burrow_scorpion`. Both modes have a `reframe` (scale 700), as the sieged tank does: the landed
feet and the lowered cannon reach below the default frame.

## Why nothing could be committed to `assets/`

`ModeStyle::check` refuses a `modes` entry whose mode the catalog does not have. `test_flipbook_textures_512_invariants`
refuses a mode atlas in `assets/textures` that names no catalog mode. The two modes arrive with the plan's WP2 and
WP4. So every request and bake ran against a **scratch asset root**, `~/scratch/liberator-media/assets`. It is the
shipped bundle (symlinked) with a copied `catalog/` holding the entries above, plus a stand-in `modes` row on each
unit. Each stand-in is the sieged tank's row renamed, with `is_immobile: false` for `assault_mode`. That gives
`required_mode_slices` the slices the plan names (both modes armed through a ground weapon override). The stand-in
rows were never committed: they are not the plan's rows, and they only decide which slices exist.

## Method

- **Start pictures on the key.** Every mode clip is keyed with the house key `#FF00AA` (`MatteSpec::treatment`;
  only a `per_clip` entry, which needs the owner's word, makes one opaque). The shipped Idle pictures of both units
  are on the old slate backdrop, and Veo keeps its start picture's backdrop. So each unit got one image-model start
  picture on style generation g2 (`generate-pin`, `--location global`, seed 1, $0.11 each). Both passed `key-check`
  (R-1 0.048 and 0.036, limit 0.08; R-2 0.013 and 0.012, limit 0.035) and show the right unit. They were installed
  with `install-pin` into the **scratch** keyframes directory `~/scratch/liberator-media/keyframes`, **not** as the
  units' own pins: the default atlases and their clips are unchanged. Originals:
  [`pins/vector_interceptor_idle.original.png`](pins/vector_interceptor_idle.original.png),
  [`pins/sky_bastion_idle.original.png`](pins/sky_bastion_idle.original.png). The ledger's `pin_installed` lines
  for the two slugs name the scratch keyframe path. The pictures are new art, so the mode atlases would not join
  the shipped default atlases without a jump. Joining them would need the defaults regenerated on the key as well.
- **The chain**, as for the sieged tank: reframed start picture → Enter → its frame at 3.95 s becomes the mode's
  picture → Idle, Walk and Attack start on it (pinned at both ends) → Leave starts on it and ends on the reframed
  start picture. Prompts are `look` + slice text + g2 house style, checked by `mode-veo --dry-run` (deny list,
  1200 characters).
- **Review**: a 12-frame contact sheet (3 fps) of every download, then a **scratch bake** with `bake-mode-videos`
  to `~/scratch/liberator-media/textures_try`. Since the bake stops at its first refusal, a free diagnostic baked
  each slice alone. It used a throwaway copy of the scratch style marking the other slices `Opaque`, so only the
  slice under test was keyed. Nothing from it is kept.

## Request log and verdicts

Logs: `~/scratch/liberator-media/logs/`. Downloads: `~/scratch/liberator-media/clips/<slug>/<mode>/<slice>/`.
Every verdict is a `mode_clip_rejected` line with its reason. No key-like string is in any log or new ledger line.

| # | Atlas | Slice | Download | Ledger line | Verdict | Reason |
|---|---|---|---|---|---|---|
| 1 | `vector_interceptor-assault_mode` | enter | `5fe28b89` ([sheet](review/vector_interceptor-assault_mode_enter_5fe28b89.jpg)) | 1637 | superseded | A good landing (legs unfold, gatling swings down, ends standing), but the scratch bake refused the chain under R-3 `UnitAtEdge`: the feet sit within the 14 px edge margin in the mode's picture. Both modes got a `reframe`. |
| 2 | `sky_bastion-defender_mode` | enter | `1fd14c7c` ([sheet](review/sky_bastion-defender_mode_enter_1fd14c7c.jpg)) | 1641 | reject | From 2.3 s the rocket pod comes loose and floats below the hull, still apart in the last frame (the mode's picture). |
| 3 | `sky_bastion-defender_mode` | enter | `edf5ae7a` ([sheet](review/sky_bastion-defender_mode_enter_edf5ae7a.jpg)) | 1646 | reject | The rings flip upright and back; no cannon appears; it ends on the start pose. |
| 4–7 | `vector_interceptor-assault_mode` | idle, walk, attack, leave | `c8857e2b`, `7a328355`, `169d57e4`, `87183fce` ([idle](review/vector_interceptor-assault_mode_idle_c8857e2b.jpg), [walk](review/vector_interceptor-assault_mode_walk_7a328355.jpg), [attack](review/vector_interceptor-assault_mode_attack_169d57e4.jpg), [leave](review/vector_interceptor-assault_mode_leave_87183fce.jpg)) | 1650–1662 | superseded | Start on the superseded mode picture of #1. |
| 8 | `vector_interceptor-assault_mode` | enter | `08ffb230` ([sheet](review/vector_interceptor-assault_mode_enter_08ffb230.jpg)) | 1672 | reject (matte) | By eye accepted: from the reframed picture, two jointed legs unfold and plant, the wings fold up and back down, and the gatling swings under the nose. Ends standing. Matte: **R-4** at frame 2, 654 of 52,047 silhouette pixels, largest blob 590 px (limit 64): the cyan engine flames over the key. |
| 9 | `sky_bastion-defender_mode` | enter | `6cf468bb` ([sheet](review/sky_bastion-defender_mode_enter_6cf468bb.jpg)) | 1676 | reject (matte) | By eye accepted: both ring nacelles swing upright, and the nose gatling extends and tilts steeply down. The pod stays on. Matte: **R-4 at frame 0, the start picture itself**, 720 of 39,426 pixels: blue glow over the key inside the open rings. |
| 10 | `vector_interceptor-assault_mode` | idle | `cd23683e` ([sheet](review/vector_interceptor-assault_mode_idle_cd23683e.jpg)) | 1680 | reject (matte) | Still on its legs; only the lights glow. Matte: **R-4** at frame 0 (the mode's picture), 68 of 47,639 pixels (limit share 0.001, so 47), largest blob 27 px: pockets between the legs and the hull. |
| 11 | `vector_interceptor-assault_mode` | walk | `d0daa4aa` ([sheet](review/vector_interceptor-assault_mode_walk_d0daa4aa.jpg)) | 1684 | **passes** | Short steps on the spot, facing kept. The diagnostic bake keys it. It stays unrejected, but it chains from #8's mode picture, so a new Enter supersedes it. |
| 12 | `vector_interceptor-assault_mode` | attack | `fe666ff8` ([sheet](review/vector_interceptor-assault_mode_attack_fe666ff8.jpg)) | 1688 | reject (matte) | The gatling fires a stream of flashes, then settles on the pinned pose. Matte: **R-3** `UnitAtEdge`, frame 1: the tracers leave the right edge. |
| 13 | `vector_interceptor-assault_mode` | leave | `39e1eebf` ([sheet](review/vector_interceptor-assault_mode_leave_39e1eebf.jpg)) | 1692 | reject (matte) | Legs fold up, the gatling retracts and it ends hovering on the start picture. Matte: **R-4** at frame 0 (the mode's picture), 74 of 47,657 pixels. |
| 14 | `sky_bastion-defender_mode` | idle | `ceda7609` ([sheet](review/sky_bastion-defender_mode_idle_ceda7609.jpg)) | 1696 | reject (matte) | Deployed and still. Matte: **R-4** at frame 0, 3,301 of 49,046 pixels, largest blob 1,799 px: the glow inside the upright rings. |
| 15 | `sky_bastion-defender_mode` | attack | `f9699872` ([sheet](review/sky_bastion-defender_mode_attack_f9699872.jpg)) | 1700 | reject (matte) | One shot down the nose cannon, smoke, settles. Matte: **R-2** border p99 0.264 (limit 0.035): the blue beam runs out of the frame at 1.0 s. (It would also meet frame 0's R-4.) |
| 16 | `sky_bastion-defender_mode` | leave | `3055c2ad` ([sheet](review/sky_bastion-defender_mode_leave_3055c2ad.jpg)) | 1704 | reject (matte) | The rings swing down to flight, the cannon shortens, and it ends on the start picture. Matte: **R-4** at frame 0, 3,306 of 49,025 pixels. |

The matte figures are the bake's own messages (`~/scratch/liberator-media/diag/*.log`,
`~/scratch/liberator-media/logs/bake-*-try2.log`). No threshold, `per_clip` entry, picture or clip was changed to
make anything pass.

## Spend

| | Requests | Cost |
|---|---|---|
| Ledger before | | $130.38 |
| Start pictures (`image_request_started`, `gemini-nano-banana-2.1`, $0.11) | 2 | $0.22 |
| Mode clips (`mode_clip_request_started`, `veo-3.1-fast-generate-001`, $0.40, audio on) | 16 | $6.40 |
| **Ledger after** (the tool: "$137.00 spent of $230.00, $93.00 remaining") | | **$137.00 of $230.00** |

The task budget was $8.00. Spending stopped at $6.62: a further Viking chain costs $2.00, and the Liberator's
failure is in its start picture. 85 ledger lines were added (1628–1712), including 14 `mode_clip_rejected` lines.
Rejections are free; one costs nothing to withdraw (`mode-withdraw-rejection`).

## What the build must wire up once a bake passes

1. WP2 and WP4 add the `defender_mode` and `assault_mode` rows to `units.ron`. `assault_mode` must stay mobile
   and both must stay armed, or the slice set above changes.
2. Paste the `modes` entries of
   [`modes/2026-12-08-defender-assault-modes.ron`](modes/2026-12-08-defender-assault-modes.ron) into
   `assets/catalog/media_style.ron`.
3. Commit the chain pictures under `assets/ai_keyframes/`: `<slug>-<mode>_reframed_idle.png` (the bake records
   it) and `<slug>-<mode>.png`. Both are currently in `~/scratch/liberator-media/keyframes/`.
4. `install-mode-clip` each accepted download into `assets/videos/`, then run
   `bake-mode-videos --keyframes-dir assets/ai_keyframes` into `assets/textures/`.
5. Add `"sky_bastion-defender_mode"` and `"vector_interceptor-assault_mode"` to `mode_atlases` in
   `crates/client/tests/data/flipbook_coverage.ron`.
6. `runtime_media_tests::shipped_mode_atlases_are_admitted_with_their_identity` and the media audit then cover
   them. No client code changes: `client::media::register_modes` admits any catalog mode's atlas.

## Proposed owner question (filed by the orchestrator)

**The matte refuses the Liberator and Viking mode clips (R-4 at their glowing parts). How should they ship?**

- **(a) Keep the interim presentation (default).** The two stances keep showing the units' own clips under the
  stance looks, as Q0191's default described. The 8 refused clips and the passing walk stay in scratch, and their
  rejections can be withdrawn if the matte changes. No further spend.
- **(b) Allow these two atlases a `per_clip` `Opaque` entry** (the burrowed scorpion's precedent). They would bake
  unkeyed on the magenta backdrop and so be drawn with a magenta box in battle. Not recommended.
- **(c) A matte refinement for glow over the key** (a plan amendment like Amendment 7), then a free re-bake of
  these clips after withdrawing their rejections. The Viking walk already passes, and the Viking idle and leave
  miss by about 20 pixels.
- **(d) Regenerate with a prompt that drops the glows** (no lit engines, closed nacelles). About $4 for both
  chains, outside this task's $8.

Recommendation: (a) now, and (c) if the owner's own pipeline (Q0174 (b)) does not replace this one. The same
refusal will meet every glowing unit on the key.
