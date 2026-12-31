# Q0297: Do the first twelve sound effects sound right?

- **Asked:** 2026-12-29
- **Blocking:** no
- **Default until answered:** the direction is right, and each sound is made by the way that suits it: Flow for glass, creatures, blades and
  machines; CC0 recordings for rifles; synthesis for the interface and alerts. The media agent goes on with part 1 (the battle)

## Question

The media agent made the trial of `docs/media/missing-audio.md`: twelve sounds, two takes each (media repository, `audio/trial/`, commit
`817315e1`). Take 1 is cut from Google Flow clips, take 2 is built from CC0 recordings and synthesis. No person has listened to them: they were
judged by their spectrum and level only.

1. Is the direction right: glass bubbles, no words, short and dry?
2. Which sounds are wrong, and what is wrong with them?
3. Take 1 or take 2 for a sound, where you prefer one clearly.

To listen, on the development server: `~/scratch/audio/mix.wav` (a small fight, 20 s), `take-1.wav` and `take-2.wav`. In both takes a new sound
comes every 2 s, in this order: rifle, siege gun, plasma bolt, acid spit, claws, rocket hit, bubble breaking, base under attack, click, and the
selection of Aegis Pulse Bot, Razor Mantis and Feral Ghoul.

In the game since 2026-12-29, one take each: take 1 for the siege gun, acid spit, claws, bubble breaking and the three selections; take 2 for the
rifle, plasma bolt, rocket hit, alert and click. A big fight as the game plays it, 20 s: `~/scratch/audio-in/fight.mp4` (sound alone: `fight.wav`). Another choice is a changed file name.

## Answer

The plasma bolt doesn't sound good, just pick something else. Otherwise good enough for now; we will go over the sounds
later. (owner, 2026-12-31)

## Resolution

The plasma bolt is now take 1 (`battle/plasma_bolt_01.ogg`, cut from a Google Flow clip) in place of take 2, taken in
with `tools/sounds/take_in.py` in the commit that closes this question. It has the same length and loudness, so its
gain is unchanged. It was not listened to. The other eleven sounds stay until the owner goes over them again.

