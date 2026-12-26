# Q0291: Which look should the bubbles have?

- **Asked:** 2026-12-25
- **Blocking:** no
- **Default until answered:** the videos stay the look a match starts with; work on the still pictures goes on with the solid look first

## Question

You asked to try bubbles with still pictures and to keep the video idea. Both are in the game now. In a match: Menu,
Bubbles. Or start with `cargo run --release -p client -- --play --bubble-look solid`.

- **Video:** as before.
- **Still, clear:** the picture in clear glass.
- **Still, tinted:** half-transparent, filled with the owner's colour. Shows the sides fastest; red Coven pictures are
  weak on red.
- **Still, solid (recommended):** a dark token in a thick ring of the owner's colour. The pictures of all four factions
  stand out on every ground tried.
- **3D models (experiment):** your eight models stand on the ground on a disc of the owner's colour, walk, strike and
  cast shadows; every other unit and all buildings show the solid look (`--bubble-look models`).

1. Which one do you like best after playing a match with it?
2. Should a match start with it?

The cues for shooting (stronger than now), moving, casting, carrying, siege and burrow are being built; those for
buildings follow. A client with still pictures only would need about 36 MiB of video memory for them, against about
2,300 MiB for the videos; nothing is removed until you say so.

Pictures on the development server: `~/scratch/still-bubbles/round-3.png` (all four looks) and `round-3-strip.png` (a
fight).

## Answer

Not yet sure which style is preferred: leave all four bubble looks as selectable options. Any default at match start is fine (2026-12-25).

## Resolution

All five looks stay in the match menu and behind `--bubble-look`; no look's code or media is removed. A match, alone or
over the network, now starts in the solid look: in the ninth playtest it read better than the videos in 7 of 7 pairs of
pictures. The choice holds from match to match until the game is closed; it is not stored, because the client stores no
settings yet. Done in the commit that moved this file here.
