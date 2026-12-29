# The clips of the game's sounds

Ogg Vorbis files, in the folders of [`docs/media/missing-audio.md`](../../docs/media/missing-audio.md) (`battle/`, `interface/` and so on).
[`tools/sounds/take_in.py`](../../tools/sounds/take_in.py) makes them from the WAV files of the media repository and writes `origins.json`,
which tells where each is from; never put or change one by hand. The game plays only what
[`assets/catalog/sounds.ron`](../catalog/sounds.ron) names, and a clip it does not name fails a test. To choose another take, delete the clip,
take the other one in and change its name there. No test tone and no stand-in is ever committed here (charter §1.2).
