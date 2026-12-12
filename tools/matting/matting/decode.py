"""Input: the clip's canonical decode, read through ``asset_baker decode-frames``.

Responsibility
    ``decode_clip`` asks the baker for the canonical 8-bit sRGB frames of a committed clip (the
    one decoder of record, D-3), reads them back into one array, and returns them with the
    clip's SHA-256 and the decode's ``decoded_sha256`` and decoder text for ``plates.ron``.

How it fits
    The tool mattes exactly the pixels the baker will unmix, so P-2 can compare the record's
    ``decoded_sha256`` with the bake's own decode. ``pipeline`` calls this first. The backdrop, the
    haze, the colour and every check use these frames; only the alpha source's models read the
    pilot's FFmpeg spline decode to rgb48, on the same grid (``model_input``, Amendment 5: S-P3
    showed the canonical 8-bit conversion opening a hole in a wall behind smoke).

Invariants
    - The frame PNGs live in a temporary directory under the work directory and are removed once
      read; only the array leaves this module.
    - The frame count and size equal what the baker announced, every frame is 8-bit RGB, and the
      files are exactly ``000000.png`` to the last frame; anything else raises ``DecodeError``.
"""

from __future__ import annotations

import hashlib
import re
import tempfile
from dataclasses import dataclass
from pathlib import Path

import cv2
import numpy as np

from matting.baker import run_baker
from matting.errors import DecodeError

_WROTE = re.compile(r"^Wrote (\d+) frames of (\d+)x(\d+) to ", re.MULTILINE)
_DECODED = re.compile(r"^decoded_sha256: ([0-9a-f]{64})$", re.MULTILINE)
_DECODER = re.compile(r"^decoder: (.+)$", re.MULTILINE)


@dataclass(frozen=True)
class DecodeReport:
    """What ``decode-frames`` printed.

    Attributes:
        frames: number of frames written.
        width: frame width in pixels.
        height: frame height in pixels.
        decoded_sha256: SHA-256 of the canonical decode's raw stream.
        decoder: the decoder's description, as the baker records it.
    """

    frames: int
    width: int
    height: int
    decoded_sha256: str
    decoder: str


def parse_decode_report(stdout: str) -> DecodeReport:
    """Parse ``decode-frames``' standard output.

    Raises:
        DecodeError: when a line is missing or malformed.
    """
    wrote, decoded, decoder = _WROTE.search(stdout), _DECODED.search(stdout), _DECODER.search(stdout)
    if wrote is None or decoded is None or decoder is None:
        raise DecodeError(f"decode-frames printed an unexpected report:\n{stdout}")
    return DecodeReport(
        frames=int(wrote.group(1)),
        width=int(wrote.group(2)),
        height=int(wrote.group(3)),
        decoded_sha256=decoded.group(1),
        decoder=decoder.group(1).strip(),
    )


@dataclass(frozen=True)
class DecodedClip:
    """A clip's canonical decode and its identity.

    Attributes:
        clip: the clip file.
        clip_sha256: SHA-256 of the clip file.
        report: what ``decode-frames`` printed.
        frames: the frames, ``(n, h, w, 3)`` uint8 sRGB (R, G, B order).
    """

    clip: Path
    clip_sha256: str
    report: DecodeReport
    frames: np.ndarray


def file_sha256(path: Path) -> str:
    """SHA-256 of a file's bytes, lowercase hex."""
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for block in iter(lambda: handle.read(1 << 20), b""):
            digest.update(block)
    return digest.hexdigest()


def read_frames(directory: Path, report: DecodeReport) -> np.ndarray:
    """Read ``000000.png`` … in ``directory`` as one ``(n, h, w, 3)`` RGB array.

    Raises:
        DecodeError: for a missing, extra, unreadable or wrongly sized frame.
    """
    names = sorted(path.name for path in directory.iterdir())
    expected = [f"{index:06d}.png" for index in range(report.frames)]
    if names != expected:
        raise DecodeError(
            f"'{directory}' holds {len(names)} files, not exactly {expected[0]}..{expected[-1]}"
            if expected
            else f"'{directory}': the clip has no frames"
        )
    frames = np.empty((report.frames, report.height, report.width, 3), np.uint8)
    for index, name in enumerate(expected):
        picture = cv2.imread(str(directory / name), cv2.IMREAD_UNCHANGED)
        if picture is None or picture.dtype != np.uint8 or picture.ndim != 3:
            raise DecodeError(f"'{directory / name}' is not an 8-bit colour PNG")
        if picture.shape != (report.height, report.width, 3):
            raise DecodeError(
                f"'{directory / name}' is {picture.shape}, the decode announced "
                f"{(report.height, report.width, 3)}"
            )
        frames[index] = cv2.cvtColor(picture, cv2.COLOR_BGR2RGB)
    return frames


def decode_clip(clip: Path, work_dir: Path, baker: Path) -> DecodedClip:
    """Decode ``clip`` canonically through the baker and read the frames back.

    Args:
        clip: the committed clip.
        work_dir: a scratch directory; a temporary child holds the PNGs while they are read.
        baker: the ``asset_baker`` executable.

    Raises:
        BakerError: when the baker fails.
        DecodeError: when its report or frames do not match.
    """
    if not clip.is_file():
        raise DecodeError(f"'{clip}' is not a file")
    work_dir.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="decode-", dir=work_dir) as temporary:
        out = Path(temporary) / "frames"
        run = run_baker(baker, ["decode-frames", "--clip", str(clip), "--out", str(out)])
        report = parse_decode_report(run.stdout)
        frames = read_frames(out, report)
    return DecodedClip(clip=clip, clip_sha256=file_sha256(clip), report=report, frames=frames)
