# Q0157: Generate Veo clips (Idle, Walk, Attack) for the Thermal Tripod, framed for a raised bubble?

- **Asked:** 2026-11-28 (plan `2026-11-28-raised-bubble-mist-pillar`, WP6)
- **Number:** filed and closed on branch `feat/raised-bubble-mist-pillar` as Q0153, which `main` had already given to
  `0153-unified-crowd-horizon-branch.md`. Renumbered to Q0157 when the raised-body logic landed (plan
  `2026-11-30-unit-matte-v2-and-glass-landing` §11, WP-R); the text below is otherwise as filed.
- **Blocking:** no
- **Default until answered:** (b). The raised bubble and mist pillar are built and tested on a test fixture: an
  archetype that has media, with the Tripod's `raised_body` block added. The Thermal Tripod (`tripod_annihilator`)
  keeps today's status: it has no media, so the battle client cannot show it. No other unit's clip is used for it
  in production (charter §1.2). No money is spent.

## Background

The Thermal Tripod is the Colossus analogue. You decided on 2026-11-28 to draw its bubble raised on a mist pillar
instead of legs. It has **no Veo clip at all**: `assets/videos/` holds none for it. You previewed the look in the
lab with `napalm_wheeler` as a stand-in. Production may not do that: a stand-in clip would pass one unit off as
another (§1.2).

Its catalog prompts (`units.ron`, `veo_prompts`) describe a "towering slender tripod walker" with legs. In a raised
bubble the lens shows only the upper body, and the pillar now stands for the legs, so the prompts should ask for:
- the upper body and its twin thermal emitters, framed in the bubble's centre;
- no legs or ground in frame;
- a studio background, as the other clips have.

## Options

- **(a) Generate now.** Revise the three prompts as above. Generate Idle, Walk and Attack with
  `veo-3.1-fast-generate-001` at 40 cents per clip under `assets/media/veo_budget.ron`: $1.20 for one take of
  each, and at most $3.60 with up to three takes per clip. Then audit and install them through the usual Veo
  pipeline with provenance. The WP reads the ledger and states the budget left before it starts.
- **(b) Wait (default).** Ship the pillar with the Tripod's media still missing, and generate later.
- **(c) Generate with today's prompts unchanged.** The clips would show legs inside the raised bubble.

Recommendation: (a). It costs little and is the only way to see the raised Tripod in a real battle.

## Answer

Don't create new videos. (Owner, chat, 2026-11-28; copied by the planning agent.)

## Resolution

Closed as **no generation** (not one of the listed options; it keeps the default (b)'s outcome permanently). Plan
`2026-11-28-raised-bubble-mist-pillar` was amended on branch `feat/raised-bubble-mist-pillar` in the commit that
closes this question: WP6 generates no media; the Thermal Tripod's media stays unavailable, as today; the raised
bubble and pillar are verified on a test fixture; production uses no stand-in clip (charter §1.2). The companion
glass plan `2026-11-28-natural-soap-film-glass` likewise generates no video and only re-bakes existing clips.

On `main` (plan `2026-11-30-unit-matte-v2-and-glass-landing` §7 (a), WP-R), only the raised-body logic landed: the
catalog block and its validation, the client lift, picking, strike planes and ripple state. No shipped archetype
carries `raised_body` until the mist pillar lands with a production user (§7 (d)); the owner-tuned block lives in
the test fixture `crates/client/tests/data/raised_body_fixture.ron` meanwhile.
