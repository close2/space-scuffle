# Veo: Swarm media Tier A (2026-12-03), stopped at the seeds: Veo does not draw the key backdrop

Evidence for WP1 of plan [`2026-12-03-swarm-media`](../../plans/2026-12-03-swarm-media.md) (owner answer
[Q0173](../../questions/closed/0173-swarm-media-for-creep-play.md) (a)), run on 2026-12-03 (UTC) from branch
`swarm-media` (cut from `swarm-media-plan` `3066083a`, WP0 data on top), with the method of the
[carrier](2026-11-26-batch-carrier.md) and [broodlings](2026-11-28-batch-broodlings.md) batches.

**Result: the batch stopped after three seed Idles, and no clip was accepted.** These were the first Veo clips
requested on the rose-magenta key backdrop (`#FF00AA`, matte plan §3.3 and §12; `media_style.ron` `style` since
2026-11-30). All three seeds, of two different subjects (a structure and a ground unit) and two different seeds, drew
a **dark dusky mauve studio backdrop** with a vertical gradient, a vignette and a floor (a soft shadow or a glossy
reflection under the subject), not a flat `#FF00AA`. Their border colours lie **0.19 to 0.32 OKLab** from the house
key, against matte v2's declared tolerance of **0.08** (R-1), so every one of them would be refused at bake, whatever
the subject looks like. The designs themselves read well. Because the defect comes from the shared `style` sentence
(the same for every identity, every faction and every state) and not from this plan's texts, more seeds would spend
the row caps on clips that cannot be baked. The batch stopped under the plan's stop rule 1 and charter §1.2 (the
tool falls below the required quality), and the question goes to the orchestrator (matte plan risk K-1). Nothing was
installed, baked, pinned or added to `assets/media/required_set.ron`; the Swarm rows stay locked
(`CardLock::NoMedia`), which is truthful. The GPU capture of plan §11 was not taken: there is no keyed atlas to draw.

## Scope

Tier A without the tumor (WP-T's row is not on `main`): `ancient_tree_dome` (Idle, Constructing), `nectar_worker`
(Idle, Walk, Attack, Cast), `amber_pollen_dome` (Idle, Walk). At most $4.00 (10 generations, 4 seed Idles) per row.

## Authored texts (before any spend)

WP0's data, exactly the texts of plan §5.3 and §5.4: `veo_prompts` of the 29 rows in `units.ron` and
`structures.ron`, the per-identity action texts, negative terms, letterbox and loop overrides in `media_style.ron`.
`validate-prompts` on all 29 rows: **"Prompts valid for 68 clip(s) to generate."** Every composed length equals the
plan's figure (checked by script against `format!("{prompt} {action} {style}")`). The golden list of unit prompts
changes in exactly the 34 lines of the 12 units. The dry run of all 29 rows is in `~/scratch/swarm-media/dry-run.txt`.

## Preflight and budget

- `git fetch origin`; no local or remote branch holds ledger lines `main` lacks (1,599 lines on `origin/main`
  `5a4bb334` and on this tree, identical); `origin/veo-media-requests` (`fe58874c`) holds no hand-in for a Tier A row.
- `veo-preflight --credentials-dir <main checkout>`: Vertex AI Express, `veo-3.1-fast-generate-001`, HTTP 404, "Model
  visible: no", the known result (Q0042).
- `generate-veo --dry-run` before the first run: **$128.45 spent of $230.00, $101.55 remaining.** Start rule:
  23000 − 12845 − 800 (holds for Q0144 and the tumor) = 9355 ≥ 400 cents.

## Spending

Three runs of the release binary, one Idle each, `--max-generations 1`, `--credentials-dir <main checkout>`; logs
`~/scratch/swarm-media/veo-logs/{ancient_tree_dome-01,ancient_tree_dome-02,nectar_worker-01}.log`; run ids
`20261203T200445Z-1117759`, `20261203T200634Z-1142230`, `20261203T200754Z-1162614`. **3 generations, 3 × $0.40 =
$1.20.** The tool after the last run: **$129.65 spent of $230.00, $100.35 remaining.** Every result came back inline,
4 s, 1280 × 720, 96 frames, with an audio track; no filtered result, quota refusal or failure. No key-like string in
the logs or the new ledger lines.

## Per clip

Review: `asset_baker review` (16:9 and framed sheets) and `loop-check --no-pin`. Backdrop colours were sampled on
frame 0 at the corners and the top and bottom centre; distances are OKLab Euclidean to `#FF00AA`. The full reason of
every rejection is in its `rejected_in_review` ledger line.

| Identity | Attempt | Operation | Clip SHA-256 | Seed | Backdrop (frame 0) | Key distance | Loop-check (raw / repaired) | Verdict |
|---|---|---|---|---|---|---|---|---|
| `ancient_tree_dome` | A1 | `260a592b` | `0aa079ba` | 1 | `#803646` top to `#c48291` bottom, gradient | 0.20 to 0.29 | growth +8.72 % / PASS | rejected: H-3, H-4 (R-1), H-5 |
| | A2 | `5fd003ef` | `0e3d10ae` | 2 | `#803648` corners, `#944659` bottom, glossy floor reflection | 0.24 to 0.29 | growth +9.58 % / PASS | rejected: H-3, H-4 (R-1), H-5 |
| `nectar_worker` | A1 | `f61099fa` | `76695676` | 1 | `#732b3f` top to `#ab5269` bottom, vignette, floor shadow | 0.20 to 0.32 | growth −1.54 % / repair refused (uneven zoom) | rejected: H-3, H-4 (R-1), H-5 |

Sheets under [`review/`](review/): `ancient_tree_dome_idle_260a592b.png` (frames every 12th, made with `ffmpeg` from
the untouched clip, because `review` sheets only clips awaiting review), `ancient_tree_dome_idle_5fd003ef{,_framed,
_repaired,_seam}.png`, `nectar_worker_idle_f61099fa{,_framed,_repaired,_seam}.png`. Full-size sheets are in
`~/scratch/swarm-media/review/`.

What the designs show: the tree dome is a dark bark stump under a cap of brown chitin plates with amber resin
nodules and a dark round opening at the front (both seeds also add small cyan pods, from the style's "glowing
cyan/amber energy cores"); the ant is a glossy dark-green ant with an amber sac and amber antenna tips. Both are
original and match their texts (H-8). Every clip has sound (H-7).

## Why the batch stopped, and what would continue it

- The key colour the style asks for is not what Veo draws: it renders "a solid flat rose-magenta chroma-key
  background (#FF00AA), evenly lit" as a dim, desaturated studio sweep with a floor, the look the dark backdrop used to
  get. Matte v2 measures the clip's own border, but R-1 refuses a border more than 0.08 from the declared key, and R-2
  a border that is not uniform (the gradients and floors here would also fail it).
- This affects every future Veo clip of every faction, not only the Swarm rows, so the fix is not this plan's to
  make: it is a change of the shared `style` sentence (every prompt hash moves) or of the matte plan's key handling,
  both under the matte plan (its risk K-1 and stop rule S-3). Tuning a threshold or adding a `per_clip` key is
  forbidden (S-2, S-3).
- The texts and overrides of WP0 stay, so a continuation starts from them. Row spend so far: `ancient_tree_dome`
  2 generations ($0.80), `nectar_worker` 1 ($0.40), `amber_pollen_dome` 0. Each row keeps the rest of its $4.00 cap.
