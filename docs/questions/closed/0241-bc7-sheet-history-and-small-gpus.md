# Q0241: Do the compressed unit videos look right? And two follow-ups: old PNGs in the history, and 2 GB graphics cards

- **Asked:** 2026-12-17
- **Blocking:** (a) blocks the switch to compressed videos; (b) and (c) block nothing
- **Default until answered:**
  - (a) the game keeps today's uncompressed videos. Agents build the rest of the work meanwhile.
  - (b) no history rewrite.
  - (c) the player chooses the memory budget; the game does not guess it.

  Plan [`2026-12-16-flipbook-media-memory`](../../plans/2026-12-16-flipbook-media-memory.md), Amendment 2 (§A2.3,
  §A2.5, §A2.6).

## Question

You chose 48 frames per clip and compressed (BC7) files, with your look at a comparison sheet as the acceptance
(Q0237). Q0240, which you had not seen, is closed by that answer.

**(a) The comparison sheet.** It is at `~/scratch/media-memory-wp1/run4/owner-sheet/`; start with `sheet.md`. The
sheet is ready (2026-12-17, branch `media-memory-wp1` `a0d9d61e`, evidence §7: all 153 atlases encoded as BC7, none
kept as RGBA8, `--check --exact` byte-equal). Look first at its rows 8–15, the 8 most-changed frames (99th-percentile
ΔE₀₀ 7.6–8.4, against 4.2–6.3 for the random rows): at 262 and 58 px, do you see any loss against the original? The
old colour bars are shown for information only; under them every atlas would miss two of three, so the decision is
your look. It shows:

- 8 units and buildings drawn at random (2 per faction);
- the **8 most-changed frames** of all 153 videos, one per video.

Each row shows:

- the original and the compressed frame side by side at full size, over a checkerboard and over terrain;
- both at battle size (262, 58 and 19 px), also magnified;
- a map of where they differ.

The 8 most-changed rows also have 2-second animations. Please answer:

- **accept**: the game switches to the compressed files;
- **accept except** named units: those stay uncompressed, at about 4× their memory;
- **reject**: agents come back with options.

**(b) Old PNGs in the game repository's history.** After the PNG originals move to the media repository, a fresh
checkout is 908 MB smaller. A clone is not smaller: the old PNGs stay in the history, 1.0 GB of today's 2.45 GB. A
history rewrite like the one on 2026-12-17 would remove them. Default: **no rewrite**. Alternative: rewrite once the
move has landed.

**(c) 2 GB graphics cards.** The game cannot ask a graphics card how much memory it has. The plan's way of asking
needs driver-specific code and gives different results on different machines.

- The default budget is your 4096 MiB. On a 2 GB card, the largest match then asks for about 2.26 GiB and runs
  slower, though it still runs.
- A player with a 2 GB card chooses the `2gib` setting (`--media-budget 2gib`). The game then leaves out the damaged
  clips in large matches, automatically.

Default: **the player's setting**. Alternative: the game reads the driver's memory figure where it exists and picks
`2gib` by itself (Vulkan and Windows only; not in browsers).

## Answer

- **(a)** Request to agents to get the data first: the owner can find neither `~/scratch/media-memory-wp1/run4/owner-sheet/` nor branch `media-memory-wp1` (`a0d9d61e`, not pushed to `origin`). Please push `media-memory-wp1` (or commit/deliver the `owner-sheet` comparison images, `sheet.md`, and animations to an accessible branch/location) and tell the owner where to find it so they can review it and decide on **(a)**.
- **(b)** Rewrite history once the PNG move to the media repository lands.
- **(c)** Player can choose (`--media-budget`), and autodetect via driver heuristics where available (2026-12-18).


## Partial resolution (2026-12-19)

(b) and (c) are answered; (a) is still open, so this file stays in `open/`.

- **(b)** carried out as: rewrite the game repository's history once the PNG move to the media repository has landed
  (not before; the rewrite needs the ruleset steps of the GitHub ruleset memory and backups under `refs/prereg`). It is a
  later round, queued after the move.
- **(c)** carried out as: the player can choose the budget (`--media-budget`), and the game also picks it by itself from
  driver heuristics where the driver gives a memory figure (Vulkan and Windows; not browsers). The autodetect is an
  addition to the plan's Amendment 2 §A2.6; until it is built the player's setting is the only path.
- **(a)** the owner asked for the sheet to be delivered (branch and `owner-sheet` files); the orchestrator is
  delivering it. The default (uncompressed videos) holds until the owner answers.

## Delivered for (a) (2026-12-19)

The comparison sheet is delivered on the media repository's branch `owner-sheet-q0241` (commit `ff0d5cbb`), folder
`review/q0241-bc7-owner-sheet/`:
<https://github.com/close2/space-scuffle-media-pipeline/tree/owner-sheet-q0241/review/q0241-bc7-owner-sheet>.
Start with its `README.md`, then `sheet.md`. Look first at rows 8–15 (the 8 most-changed frames, with `.mp4` clips), at
262 and 58 px. The code is on the game repository's branch `media-memory-wp1` (`a0d9d61e`, now pushed to `origin`);
its evidence is `docs/evidence/2026-12-16-flipbook-media-memory.md` §7 on that branch. (a) stays open, waiting on the
owner's look; the default stays: the game does not switch to the compressed files.

## Answer (a) (2026-12-19)

**(a) accept.** The owner viewed the comparison sheet and sees no difference: switch the game to the BC7 compressed
atlases for all units (no `accept except` list). (b) and (c) are recorded above.

## Resolution (2026-12-19)

(a) carried out on branch `media-memory-wp1b` (to land with the rest of the compressed-media work): the game switches
to the BC7 compressed atlases for every unit, no identity in `gpu_format.rgba8` (the list stays empty). The 152 unit
and mode atlases ship their `.ktx2` beside the PNG masters; the compressed levels the game uses up close (0–3) are
block for block the ones on the sheet you looked at, except `twin_soul_avatar`, whose clip was replaced on 2026-12-18
after the sheet and was compressed by the same code. The concept atlas (not a unit) stays uncompressed for now.
Details: plan `2026-12-16-flipbook-media-memory`, "As built: WP1b", evidence §8. (b) and (c) are carried out as
recorded above, in later rounds (the history rewrite after the PNG move; the budget autodetect).

(c) is built (2026-12-28): without `--media-budget` the game picks the budget by the memory of the card in use, where the
system tells it (`crates/client/src/card_memory.rs`; the steps are `cards` in `assets/catalog/media_budget.ron`).
