# Q0182: Should a player be able to start a match as Swarm or Enclave in the client?

- **Asked:** 2026-12-05 (plan `2026-12-02-morphs-larva-warpin-power` Q-C, first needed by WP8; WP8 merged at d64205f9
  under the default)
- **Blocking:** no
- **Default until answered:** (a). Swarm and Enclave mechanics (larva, eggs, inject, unit and structure morphs, power
  fields, warp-in) run in the simulation and show on the headless card and focus panel, but no match in the client
  starts as either faction.

## Question

Morphs WP1–WP8 are on `main`. The simulation runs every Swarm and Enclave mechanic of the plan, and the client has
the cards, focus lines, warp-in targeting and power-field rings for them (WP8). Neither faction is selectable as a
player's start, because about 30 Swarm and 25 Enclave identities ship no media, so the skirmish harness cannot hold
them and no live screen test covers these cards. Swarm media is on hold (Q0174 (b)) until your own videos and
preparation pipeline arrive.

Options:

- **(a) Keep both unplayable (default).** No further work now. The client screens stay covered by headless tests only.
- **(b) Make them playable once media exists.** Needs media for about 30 Swarm and 25 Enclave identities (flagged as
  a need, not a request; no spending is planned), then a package that adds the start loadouts to the client's match
  setup and live screen tests of the WP8 cards.

**Recommendation:** (a) now, and (b) together with the Swarm media work your pipeline will feed (Q0174, Q0175 (a)),
so that playable Swarm, walkable burrowed tumors and the live card tests land as one integration.

## Answer

(a) Keep both unplayable now, then (b) make playable once media exists — agreed. Keep both factions non-selectable in match setup while media is absent (respecting charter §1.2), and integrate playable Swarm start loadouts, walkable burrowed tumors (Q0175 (a)), and live WP8 card tests together once the owner's Swarm media pipeline (Q0174) provides the media.

**Owner clarification (placeholder/fake media policy, 2026-12-05):** Temporary/placeholder ("fake") video is acceptable as an interim step when real video is planned (e.g. to unblock playable Swarm/Enclave testing or integration while waiting for the real pipeline), though fake video is **not** acceptable as a final solution.

- Closed 2026-12-05 by the orchestrator: (a) holds now; (b) is scheduled with the Swarm media integration (Q0174, Q0175 (a)). Recorded in the morphs plan's WP9 As built.
