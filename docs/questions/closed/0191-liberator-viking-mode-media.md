# Q0191: Generate Veo clips for the landed Viking analogue and the Liberator analogue's Defender Mode?

- **Asked:** 2026-12-07 (plan [`2026-12-08-liberator-defender-viking-landing`](../../plans/2026-12-08-liberator-defender-viking-landing.md) §13)
- **Blocking:** no. Nothing else in the plan depends on the answer.
- **Default until answered:** (a). Both stances show the unit's existing clips with the stance looks (the client's
  fallback for a mode without media), recorded as an interim presentation under Q0182.

## Question

After this plan is built, the Viking analogue can land and walk, and the Liberator analogue can hover in Defender
Mode. Neither stance has its own clips: a landed Viking analogue would be drawn with its flying fighter's clips at
ground height, and a defending Liberator with its flying clips.

Real mode media would be 9 clips (landed Viking: idle, walk, attack, land, lift; Defender Liberator: idle, attack,
enter, leave), about $3.60 at the list price of `veo-3.1-fast-generate-001` ($0.40 a clip) before retries. The ledger
stands at $130.38 of your $230 cap. No Swarm units are involved.

Options:

- **(a) No spend now (default).** Keep the interim presentation; generate the clips with the next media batch.
- **(b) Generate all 9 clips now** in their own small batch, reviewed as the siege and burrow clips were.
- **(c) Generate only the landed Viking's 5 clips.** A walking air fighter on the ground is the more visible
  mismatch.

**Recommendation:** (b). The cost is small, a walking air fighter would show in every skirmish that lands Vikings,
and the media pipeline for modes already exists.

## Answer

(b) Generate all 9 clips now — agreed, with relaxed review: the owner will likely regenerate them later, so do not spend excessive retries/budget trying to perfect them and accept imperfect/mediocre clips as long as they pass basic pipeline/keying.

## Resolution (orchestrator, 2026-12-08)

Acted on: a media agent (branch `liberator-media`) generates the 9 clips with relaxed review. It accepts a clip that passes the pipeline's basic checks and makes few retries. The task's budget is at most $8. The clips, atlases and media entries are prepared under the mode names of plan `2026-12-08-liberator-defender-viking-landing`, and are wired in when that plan's build lands. The stances' interim fallback presentation is replaced at that point.
