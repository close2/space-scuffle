# Q0194: Researches whose units are not in the roster: delete, add the units, or leave listed?

- **Asked:** 2026-12-08 (plan [`2026-11-05-sc2-deviation-fixes`](../../plans/2026-11-05-sc2-deviation-fixes.md) Amendment 31, A31.10; B-68)
- **Blocking:** no. Nothing in Amendment 31 depends on the answer.
- **Default until answered:** (c). The researches stay in the catalog and stay listed in B-68.

## Question

B-68 is about researches that can be bought but change nothing. Amendment 31 builds seven of them. Two more can never act, because the units or abilities they upgrade do not exist in our roster:

- **Drilling Claws** upgrades the Widow Mine, and we have no Widow Mine analogue.
- **Smart Servos** speeds up the Viking, Hellbat and Thor mode switches. Only the Viking part can act (once the Viking can land, under plan `2026-12-08-liberator-defender-viking-landing`). We have no Hellbat, and no Thor modes.

Options:

- **(a) Delete Drilling Claws** until a Widow Mine analogue exists. Keep Smart Servos for its Viking part.
- **(b) Add the missing units** (a Widow Mine analogue, later a Hellbat) under a roster plan, with media.
- **(c) No change (default).** The researches stay listed in B-68.

**Recommendation:** (a). A research that can never act is a placeholder. (b) is recorded as the way back.

## Answer

(a) Delete Drilling Claws until a Widow Mine analogue exists, and keep Smart Servos for its Viking part — agreed. A research that can never act should not sit in the catalog as a placeholder.


## Resolution (orchestrator, 2026-12-09)

Acted on: a short-note build deletes the Drilling Claws research row (and any reference to it) from `assets/catalog/upgrades.ron`, narrows B-68 to Smart Servos' Hellbat and Thor parts, Tunneling Claws and Neural Parasite, and records (b) (a Widow Mine analogue under a roster plan) as the way back. Smart Servos stays for its Viking part, which the Liberator/Viking build (`liberator-build`) wires up.
