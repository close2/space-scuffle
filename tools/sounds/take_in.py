"""Takes sound clips from the media repository into the game.

Usage: python3 tools/sounds/take_in.py [--media CHECKOUT] CLIP_OR_FOLDER...

    python3 tools/sounds/take_in.py trial/claw_rake_01.wav trial/gauss_tracer_02.wav
    python3 tools/sounds/take_in.py battle interface units/pulse_bot

Names are relative to `audio/` of the media repository. What is taken is what its `origin/main` holds (fetch it first),
not what lies in the checkout, which is only read. Each clip is checked against docs/media/missing-audio.md, whose
tables say which names there are, their folder and their length. If one clip breaks a rule or has no origin with a
licence the game accepts, nothing is written. The others become Ogg Vorbis under assets/audio/, the same bytes on every
run with the same ffmpeg, and assets/audio/origins.json keeps where each came from: its entry of the media repository's
manifest, the commit and the hashes. The entry of a clip that was deleted from assets/audio/ is dropped.

A clip of `trial/` goes where its name belongs and keeps its number, `select_<slug>_01` to `units/<slug>/select_01`.

Then name the clips in assets/catalog/sounds.ron; asset_baker's sound_origin_tests.rs checks that all three agree.
Needs git, ffmpeg with libvorbis and Python 3.9 or later; standard library only.
"""

import argparse
import hashlib
import io
import json
import math
import os
import re
import subprocess
import sys
import tempfile
import wave
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
PAGE = ROOT / "docs/media/missing-audio.md"
AUDIO = ROOT / "assets/audio"
ORIGINS = "origins.json"
REVISION = "origin/main"

RATE = 48_000
STEREO = ("match_start", "match_victory", "match_defeat", "match_draw")
PEAK_DB = -3.0
# The sound has begun when a sample within its first 5 ms is within 40 dB of its peak.
BEGINS_WITHIN = 0.005
BEGUN_DB = 40.0
# How far a loop may be from the length the page asks for, as a part of it.
LOOP_TOLERANCE = 0.2

# Licences the game accepts, and the tool that must have made the clip where the licence is a generator's terms.
# A new generator is added here by somebody who has read its terms.
LICENCES = (
    (re.compile(r"CC0\b"), None),
    (re.compile(r"own work\b", re.IGNORECASE), None),
    (re.compile(r"Google Terms of Service\b"), "Google Flow"),
)
FIELDS = ("tool", "prompt", "made", "source", "licence", "edits")


class Refused(Exception):
    """Why a clip is not taken."""


def wanted_sounds(page):
    """The sounds `page` asks for: {name: (folder, shortest, longest, loop)}, in seconds.

    A unit's own sounds are listed as `<slug>/select` and `<slug>/order`.
    """
    sounds, folder, voices = {}, None, {}
    for line in page.splitlines():
        if line.startswith("## "):
            folder = None
        if found := re.search(r"folder `audio/([^`]+?)/`", line):
            folder = found[1]
        if found := re.match(r"- `(\w+)_01`, `\1_02`: ([\d.]+) to ([\d.]+) s", line):
            voices[found[1]] = (float(found[2]), float(found[3]))
        cells = [cell.strip() for cell in line.strip().strip("|").split("|")]
        if folder is None or not (name := re.fullmatch(r"`(\w+)`", cells[0])):
            continue
        if folder == "units/<slug>":
            for voice, (low, high) in voices.items():
                sounds[f"{name[1]}/{voice}"] = (f"units/{name[1]}", low, high, False)
        elif found := re.fullmatch(r"([\d.]+)–([\d.]+) s", cells[2]):
            sounds[name[1]] = (folder, float(found[1]), float(found[2]), False)
        elif found := re.fullmatch(r"loop, ([\d.]+) s", cells[2]):
            length = float(found[1])
            sounds[name[1]] = (folder, length * (1 - LOOP_TOLERANCE), length * (1 + LOOP_TOLERANCE), True)
        else:
            raise ValueError(f"the page gives {name[1]} the length {cells[2]!r}")
    return sounds


def place(path, sounds):
    """Where the clip `path` (relative to `audio/`) goes under assets/audio/, and what the page asks of it."""
    folder, _, file = path.rpartition("/")
    parts = re.fullmatch(r"([a-z0-9_]+?)(_loop)?_(\d\d)\.wav", file)
    if not parts:
        raise Refused("is not called <name>_<two digits>.wav")
    name, loop, number = parts[1], parts[2] or "", parts[3]
    voice = re.fullmatch(r"(select|order)_(\w+)", name) if folder == "trial" else None
    if voice:
        name = f"{voice[2]}/{voice[1]}"
    elif folder.startswith("units/"):
        name = f"{folder[len('units/'):]}/{name}"
    if name not in sounds:
        raise Refused("has a name docs/media/missing-audio.md does not ask for")
    home, _, _, looped = wanted = sounds[name]
    if folder not in ("trial", home):
        raise Refused(f"belongs in {home}/")
    if looped != bool(loop):
        raise Refused("must be called a loop, <name>_loop_<two digits>.wav" if looped else "is no loop")
    return f"{home}/{name.rpartition('/')[2]}{loop}_{number}.ogg", wanted


def decibels(level):
    """`level`, a part of the full scale, in dBFS."""
    return 20 * math.log10(max(level, 1e-7))


def check_sound(data, name, wanted):
    """Refuses the WAV file `data` unless it keeps the page's rules for the sound `name`."""
    _, shortest, longest, _ = wanted
    try:
        with wave.open(io.BytesIO(data)) as clip:
            channels, width, rate, frames = clip.getparams()[:4]
            samples = clip.readframes(frames)
    except (wave.Error, EOFError) as error:
        raise Refused(f"is no plain WAV file: {error}") from error
    if (rate, width) != (RATE, 3):
        raise Refused(f"has {rate} Hz and {8 * width} bits, not 48000 Hz and 24 bits")
    if channels != (2 if name in STEREO else 1):
        raise Refused(f"has {channels} channels")
    if not frames or len(samples) != frames * channels * width:
        raise Refused("is cut off")
    levels = [
        abs(int.from_bytes(samples[at : at + 3], "little", signed=True)) / 2**23 for at in range(0, len(samples), 3)
    ]
    peak = decibels(max(levels))
    if peak > PEAK_DB:
        raise Refused(f"has its peak at {peak:.1f} dBFS, above {PEAK_DB}")
    if peak < -80:
        raise Refused("is silent")
    if decibels(max(levels[: int(BEGINS_WITHIN * RATE) * channels])) < peak - BEGUN_DB:
        raise Refused("does not start within 5 ms")
    if not shortest <= frames / RATE <= longest:
        raise Refused(f"is {frames / RATE:.2f} s long, not {shortest:g} to {longest:g} s")


def check_origin(entry):
    """Refuses the manifest entry `entry` unless it tells where the clip is from and the game may use it."""
    if entry is None:
        raise Refused("has no entry in audio/manifest.json")
    for field in FIELDS:
        if not isinstance(entry.get(field), str):
            raise Refused(f"has no {field!r} in audio/manifest.json")
    if not entry["tool"].strip() or not (entry["source"].strip() or entry["prompt"].strip()):
        raise Refused("does not say in audio/manifest.json where it is from")
    for part in (entry, *entry.get("layers", [])):
        licence, tool = part.get("licence", ""), part.get("tool", "")
        if not any(terms.match(licence) and (maker is None or tool.startswith(maker)) for terms, maker in LICENCES):
            raise Refused(f"has a licence the game does not accept: {licence!r}")


def git(media, *arguments):
    """What git prints for `arguments` in the checkout `media`, as bytes."""
    return subprocess.run(["git", "-C", media, *arguments], check=True, stdout=subprocess.PIPE).stdout


def find_clips(names, listed):
    """The clips of `listed` that `names` (clips or folders) mean, sorted. The trial's mix is no clip."""
    clips = set()
    for name in names:
        name = name.strip("/")
        found = {clip for clip in listed if clip == name or clip.startswith(f"{name}/")}
        if not found:
            raise SystemExit(f"audio/{name} is not on {REVISION} of the media repository")
        clips |= found if name in found else found - {"trial/mix.wav"}
    return sorted(clips)


def encode(data, target):
    """Writes the WAV file `data` as Ogg Vorbis to `target`."""
    command = ["ffmpeg", "-v", "error", "-i", "pipe:0", "-map_metadata", "-1", "-c:a", "libvorbis", "-q:a", "5"]
    # Without these the stream gets a random number and every run other bytes.
    command += ["-fflags", "+bitexact", "-flags:a", "+bitexact", "-y", str(target)]
    subprocess.run(command, input=data, check=True)


def take_in(media, names):
    """Takes the clips `names` of the checkout `media` in; returns the files written, relative to assets/audio/."""
    listed = git(media, "ls-tree", "-r", "--name-only", "-z", REVISION, "audio/").decode().split("\0")
    listed = [name[len("audio/") :] for name in listed if name.endswith(".wav")]
    manifest = {entry["file"]: entry for entry in json.loads(git(media, "show", f"{REVISION}:audio/manifest.json"))}
    sounds = wanted_sounds(PAGE.read_text(encoding="utf-8"))
    taken, refused = {}, []
    for clip in find_clips(names, listed):
        source = f"audio/{clip}"
        try:
            target, wanted = place(clip, sounds)
            if target in taken:
                raise Refused(f"would become {target}, as another clip of this run does")
            entry = manifest.get(source)
            check_origin(entry)
            data = git(media, "show", f"{REVISION}:{source}")
            check_sound(data, re.sub(r"_\d\d\.ogg$", "", target.rpartition("/")[2]), wanted)
        except Refused as reason:
            refused.append(f"{source} {reason}")
            continue
        commit = git(media, "log", "-1", "--format=%H", REVISION, "--", source).decode().strip()
        taken[target] = (data, {"commit": commit, "wav_sha256": hashlib.sha256(data).hexdigest(), **entry})
    if refused:
        raise SystemExit("\n".join(["Nothing is taken in:", *refused]))

    record = AUDIO / ORIGINS
    origins = json.loads(record.read_text(encoding="utf-8"))["clips"] if record.exists() else {}
    with tempfile.TemporaryDirectory() as scratch:
        made = Path(scratch) / "clip.ogg"
        for target, (data, origin) in taken.items():
            encode(data, made)
            ogg = made.read_bytes()
            (AUDIO / target).parent.mkdir(parents=True, exist_ok=True)
            (AUDIO / target).write_bytes(ogg)
            origins[target] = {"ogg_sha256": hashlib.sha256(ogg).hexdigest(), **origin}
    kept = {name: origin for name, origin in sorted(origins.items()) if (AUDIO / name).exists()}
    url = "https://github.com/close2/space-scuffle-media-pipeline"
    content = {"written_by": "tools/sounds/take_in.py", "repository": url, "clips": kept}
    record.write_text(json.dumps(content, indent=1, ensure_ascii=False) + "\n", encoding="utf-8")
    return list(taken)


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    media = os.environ.get("SPACE_SCUFFLE_MEDIA")
    parser.add_argument("--media", default=media, help="its checkout (default: $SPACE_SCUFFLE_MEDIA)")
    parser.add_argument("clips", nargs="+", metavar="CLIP_OR_FOLDER")
    arguments = parser.parse_args()
    if not arguments.media:
        parser.error("--media or $SPACE_SCUFFLE_MEDIA must name a checkout of the media repository")
    catalog = (ROOT / "assets/catalog/sounds.ron").read_text(encoding="utf-8")
    for name in take_in(arguments.media, arguments.clips):
        named = f'"{name}"' in catalog
        print(f"{name}: {(AUDIO / name).stat().st_size} bytes{'' if named else '; not in sounds.ron yet'}")


if __name__ == "__main__":
    sys.exit(main())
