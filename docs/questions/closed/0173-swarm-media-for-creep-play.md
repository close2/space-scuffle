# Q0173: Creep is built, but no Swarm unit or structure has media, so no match can show it. Should Swarm media be made?

- **Asked:** 2026-12-03 (creep plan `2026-12-02-creep` WP8; bug register B-63a)
- **Blocking:** no
- **Default until answered:** (b). No media is generated and no money is spent. Creep stays fully built and tested,
  but no shipped scenario uses a Swarm start.

## Background

Creep now works end to end:
- it grows from the Swarm town halls and Overlords and recedes when they die;
- Swarm structures must stand on it, and other structures may not;
- Swarm units move faster on it, and Swarm structures off it take damage;
- each player remembers the creep it has seen;
- it is drawn on the terrain and minimap and dimmed under fog. GPU captures are in
  `~/scratch/creep/wp8/final/contact_sheet.png`.

None of the 17 Swarm rows in the catalog has a flipbook. The client refuses to show a unit without real media
(charter §1.2), so no shipped match can field a Swarm side, and so no player ever sees creep. The tests show the
creep material by giving a creep source to a town hall that does have media.

This is not a video batch request. It asks whether you want one, and when.

## Options

- **(a) Generate Swarm media now.** At minimum, a town-hall analogue, a worker and the Overlord analogue, so a Swarm
  start can be played and creep seen. Per clip, this follows the usual `asset_baker` review rules (Q0144's example: about
  4 generations, at most $4.00 per creature). You set the list and the cap.
- **(b) Not now (default).** Creep stays latent in shipped play until Swarm media exists. Nothing else waits on it,
  except the Creep Tumor package (WP-T), which needs its own media.

**Recommendation:** (b) until you have a media round planned. If you choose (a), name the rows and the cap.

## Answer

(a) Generate Swarm media now — agreed for the Zerg-equivalent faction (Swarm). Generate media for the Swarm faction roster (starting with the creep-play set — town hall, worker, Overlord, and Creep Tumor analogues — and covering the Swarm faction rows) under the usual `asset_baker` review rules (~4 generations, at most $4.00 per creature/row).

## Resolution

Overtaken by Q0174 (b) (2026-12-04: no Swarm Veo spending; the owner's pipeline makes the clips) and settled by
Q0223 (b) (2026-12-14). The aim of (a), a playable Swarm start in which creep is seen, is carried out on **interim
placeholder** media by plan [`2026-12-15-swarm-playable`](../../plans/2026-12-15-swarm-playable.md):
- D-1 to D-7: real verified atlases of donor identities, marked interim in provenance, audited `InterimPlaceholder`
  and labelled in the client;
- the `standard_swarm` loadout and the `swarm_skirmish.ron` scenario;
- the creep capture in its WP6.

The Swarm's own media come from the owner's pipeline (grey matting plan WP-H4d), which replaces each placeholder.
What is still owed is listed in `assets/media/interim_placeholders.ron` and tracked by B-378. No money was spent.
Closed 2026-12-15 by the planning agent of branch `plan-swarm`.
