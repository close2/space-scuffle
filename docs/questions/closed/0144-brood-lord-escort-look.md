# Q0144: How should the Brood Lord analogue's two escorts look when they are drawn?

- **Asked:** 2026-11-27 (plan `2026-11-27-missile-throws-and-escorts` D-8, bug B-235)
- **Blocking:** no
- **Default until answered:** (a). The escorts are drawn with the Broodling analogue's (`brood_mite`) installed
  flipbook; no new clip is generated and nothing is spent.

## Question

In StarCraft II a Brood Lord carries two Broodlings that hover behind it, at about 150° to either side of its facing
(`BroodLordHangar`, `ExternalAngle ±149.99`, `liberty` AbilData:3808–3824). They are thrown at the target as its attack.
Space Scuffle models them as a count, so today nothing is drawn behind the Brood Lord analogue (`spore_matriarch`).
The plan draws them as two small bubbles in those positions, appearing when one is rebuilt and vanishing when it is
thrown.

The game's escort unit, `BroodlingEscort`, is a Broodling in flight (its data inherits from the Broodling's,
`liberty` UnitData:11194–11214). Our Broodling analogue, `brood_mite`, already has real Veo clips (Idle, Walk, Attack).
The choice is what to show in the escort bubbles:

- (a) The `brood_mite`'s own Idle clip, at its own size (default). Free and honest about what the escort is, but it is
  a ground creature's clip shown in the air.
- (b) A new Veo clip of the creature in flight, generated through `asset_baker` under the usual review rules: about 4
  generations, at most $4.00 of the media budget (the ledger had $123.25 of $230 spent after the broodlings batch).
- (c) Do not draw the escorts; keep B-235 open as a recorded presentation difference.

Recommendation: (a) now; (b) later if the look in (a) reads wrong in a capture.

## Answer

- **Option (b): Generate a new Veo clip of the escort creature in flight** through `asset_baker` under the usual review rules (about 4 generations, at most `$4.00` of the media budget; stay within that 4-generation cap and take the best available result rather than overspending).

**Changed by the owner (2026-12-21), replacing the (b) answer above:** the escorts cannot be attacked (here they are only a count on the Brood Lord, no entity), so they are only shown. Do not draw separate escort bubbles and do not generate a separate escort clip. Instead, regenerate the Brood Lord analogue's (`spore_matriarch`) own clips (Idle, Walk, Attack) with its two escorts in them, hovering behind it at about ±150° from its facing; the Attack clip shows one being thrown and a new one forming. An escort missing for up to 9 ticks after a throw is not shown, an accepted minor difference. B-235 closes as handled by the video once the clips are installed. The clips join the next media batch (the current milestone defers new media work); their budget is set when that batch is planned.

**The owner's choice (2026-12-23), from the takes in the media repository's `compare/2026-12-22-brood`:** the version with the
two broods hanging in front, on cords below the wings, instead of hovering behind. Accepted with it: the wing tip touches
the top edge, and the thrown brood leaves through the right edge.

## Resolution

`spore_matriarch` ships its new Idle, Walk and Attack (media repository `ad53bb80`, 48 pictures per state) in the commit
that moves this file to `closed/`. No separate escort bubbles are drawn. B-235 is fixed.
