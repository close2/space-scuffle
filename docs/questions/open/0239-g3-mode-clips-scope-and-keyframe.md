# Q0239: Which units get new "mode" videos (burrowed, sieged, ...), and how is the mode picture made?

- **Asked:** 2026-12-17
- **Blocking:** no
- **Default until answered:** (a) first the sieged tank and the burrowed scorpion, then the other burrowed Swarm and
  Coven units, then the Thor, Viking, Liberator and Observer analogues' modes; no cloaked videos; (b) the picture of
  the unit in its mode is a still made from its Idle picture, and the "go into the mode" video runs from the Idle
  picture to that still; (c) until a mode's new video ships, the unit keeps what it shows today. Agents build the
  intake for this (plan [`2026-12-17-mode-handin-v2`](../../plans/2026-12-17-mode-handin-v2.md)).

## Question

Some units change form in a mode: the Siege Tank analogue (`railgun_crawler`) deploys, the Lurker analogue
(`burrow_scorpion`) and 20 other Swarm and Coven units burrow, and a few Directorate and Enclave units have other
modes. Since you removed `assets/videos/` (2026-12-16), the sieged tank and the burrowed scorpion show their old,
pre-g3 pictures, labelled as placeholders; every other mode shows the unit's normal video. The full list is in
`docs/media/missing-media.md` §2.2 (29 modes).

The plan builds the path for your media pipeline to deliver these videos: each mode needs one picture of the unit in
its mode, a video into the mode, one out of it, and its Idle (and, where the unit can, Walk, Attack or Cast) in the
mode.

- **(a) Which modes, and in what order?**
  - **Default:** rows 1–2 (sieged tank, burrowed scorpion), then the burrowed rows 3–23, then rows 24–27 (Thor High
    Impact, Viking landed, Liberator Defender, Observer Surveillance). The cloaked Ghost and Banshee analogues get no
    videos: the game already draws the cloak on the normal video.
  - Alternatives: only rows 1–2 for now; or a list you choose.
- **(b) How is the picture of the unit in its mode made?**
  - **Default:** your pipeline makes it as a still (Nano Banana, with the Idle picture as ingredient), and Flow makes
    the "into the mode" video from the Idle picture to that still. The matting tool needs a transparent picture to
    start from, which only a still gives.
  - Alternative: take the last frame of the "into the mode" video as the picture (as the old Veo videos did); that
    needs a change to the matting tool and is not planned.
- **(c) Meanwhile:** **default:** no change; the two placeholders stay labelled until their new videos ship.

## Answer

(a), (b), (c) Defaults agreed. Do not put new items into `docs/media/missing-media.md`; agents should create them themselves. `missing-media.md` is a handover file for the owner's local notebook agent only (2026-12-18).

