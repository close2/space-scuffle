"""Model input: FFmpeg's spline-scaled RGB decode, on the canonical decode's pixel grid.

Responsibility
    ``decode_model_input`` decodes a clip as the trial fed its models (plan Amendment 5, the owner's
    S-P3 remedy, option A): FFmpeg's ``scale`` filter with BT.601 limited-range input, full-range
    output, spline scaling and full chroma interpolation, to 16-bit RGB (``rgb48le``), at the clip's
    own size. ``check_grid`` shows that this decode and the canonical one cover the same pixel grid:
    the same frame count and size, every frame's luma correlated above ``MIN_LUMA_CORRELATION``
    with the canonical frame of the same index, and nearly every frame correlated best with its own
    index, not with the canonical frame before or after it.

How it fits
    Only the alpha source sees these frames (``SourceInput.model_frames``): MatAnyone 2, BiRefNet
    and the seeding run on them. The backdrop fit, the haze, the colour and every P-check stay on
    the canonical ``asset_baker decode-frames`` output (``decode``), the one decode of record (D-3).
    The S-P3 diagnostic showed why: the trial's script fed the canonical 8-bit frames reproduces
    the hole in ``siege_workshop_idle``'s wall, the spline decode rounded to 8 bits does not, so
    the canonical conversion, not the bit depth, moved the model's alpha. ``pipeline`` records the
    decode's parameters (``model_input.*``) and ``model_input_sha256``, the SHA-256 of the raw
    ``rgb48le`` stream, beside ``decoded_sha256`` in ``plates.ron``.

Invariants
    - The FFmpeg command is the trial's, byte for byte, apart from the executable's path; the
      frames are the stream's own 16-bit values, never rescaled or rounded here.
    - The models' frames are the decode's; the grid check only reads them.
    - A decode whose byte count is not a whole number of frames, or whose frame count or size
      differs from the canonical decode's, raises ``DecodeError``; so does a failed grid check.
"""

from __future__ import annotations

import hashlib
import os
import re
import subprocess
from dataclasses import dataclass
from pathlib import Path

import numpy as np

from matting.errors import DecodeError

FFMPEG_ENV = "MATTING_FFMPEG"
"""Environment variable naming the FFmpeg executable."""

DEFAULT_FFMPEG = Path("/usr/bin/ffmpeg")
"""The system FFmpeg, the one the baker runs (``clip_review::DEFAULT_FFMPEG_PATH``)."""

SCALE_FILTER = (
    "scale=in_color_matrix=bt601:in_range=tv:out_range=pc:flags=spline+accurate_rnd+full_chroma_int"
)
"""The trial's filter: BT.601 limited-range YUV to full-range RGB, spline scaling, exact rounding
and full chroma interpolation."""

PIX_FMT = "rgb48le"
"""16-bit little-endian RGB, three channels per pixel."""

SAMPLE_MAX = 65535
"""The largest 16-bit sample: the models read ``value / SAMPLE_MAX`` as float32."""

MIN_LUMA_CORRELATION = 0.999
"""The smallest per-frame Pearson correlation of the two decodes' luma. Measured: the lowest frame
of each clip 0.99984 (the fixture) to 0.99996 (``flesh_forge_idle``), over the fixture,
``siege_workshop_idle``, ``flesh_forge_idle`` and ``welder_drone_idle`` (evidence §11). A frame
and the other decode's next frame reach up to 0.99991 on these slow idles, so the bound catches
another clip, crop, scale or mirror, not an index shift; ``MIN_ALIGNED_SHARE`` catches that."""

MIN_ALIGNED_SHARE = 0.9
"""The smallest share of frames whose own canonical frame correlates at least as well as either
neighbour. Measured 1.0 on the fixture, ``siege_workshop_idle`` and ``welder_drone_idle``; a decode
shifted by one frame scores near 0. Ties count as aligned, so a still segment cannot fail it."""

LUMA_WEIGHTS = (0.299, 0.587, 0.114)
"""BT.601 luma weights, applied to each decode's own RGB."""

_VERSION = re.compile(r"^ffmpeg version (\S+)")


@dataclass(frozen=True)
class ModelInput:
    """The model-input decode of a clip.

    Attributes:
        frames: ``(n, h, w, 3)`` uint16 RGB, full range, 0 … ``SAMPLE_MAX``.
        sha256: SHA-256 of the raw ``rgb48le`` stream, lowercase hex.
        ffmpeg_version: what ``ffmpeg -version`` names itself (for example ``n9.1``).
    """

    frames: np.ndarray
    sha256: str
    ffmpeg_version: str

    @property
    def decoder(self) -> str:
        """The decoder as ``plates.ron``'s ``model_input_decoder`` names it."""
        return f"ffmpeg {self.ffmpeg_version} -vf {SCALE_FILTER} -pix_fmt {PIX_FMT}"

    def params(self) -> dict[str, str]:
        """The decode's parameters for ``plates.ron``'s ``params``, under ``model_input.``."""
        return {
            "model_input.decoder": "ffmpeg",
            "model_input.ffmpeg_version": self.ffmpeg_version,
            "model_input.filter": SCALE_FILTER,
            "model_input.pix_fmt": PIX_FMT,
            "model_input.scale": f"1/{SAMPLE_MAX}",
            "model_input.min_luma_correlation": str(MIN_LUMA_CORRELATION),
        }


def resolve_ffmpeg(explicit: Path | None) -> Path:
    """The FFmpeg executable: ``explicit``, else ``$MATTING_FFMPEG``, else ``DEFAULT_FFMPEG``.

    Raises:
        DecodeError: when that file is not an executable.
    """
    from_env = os.environ.get(FFMPEG_ENV)
    path = explicit or (Path(from_env) if from_env else DEFAULT_FFMPEG)
    if not (path.is_file() and os.access(path, os.X_OK)):
        raise DecodeError(f"FFmpeg '{path}' is not an executable (pass --ffmpeg or set {FFMPEG_ENV})")
    return path


def ffmpeg_command(ffmpeg: Path, clip: Path) -> list[str]:
    """The trial's decode of ``clip`` to raw ``rgb48le`` on standard output."""
    return [str(ffmpeg), "-nostdin", "-v", "error", "-i", str(clip), "-an", "-sn"] + [
        "-vf", SCALE_FILTER, "-f", "rawvideo", "-pix_fmt", PIX_FMT, "-",
    ]


def ffmpeg_version(ffmpeg: Path) -> str:
    """The version FFmpeg names itself.

    Raises:
        DecodeError: when FFmpeg fails or prints no version line.
    """
    run = subprocess.run([str(ffmpeg), "-version"], capture_output=True, text=True, check=False)
    found = _VERSION.match(run.stdout)
    if run.returncode != 0 or found is None:
        raise DecodeError(f"'{ffmpeg} -version' failed or printed no version:\n{run.stderr}")
    return found.group(1)


def decode_model_input(clip: Path, ffmpeg: Path, frames: int, width: int, height: int) -> ModelInput:
    """Decode ``clip`` for the models, expecting the canonical decode's ``frames``×``width``×``height``.

    Raises:
        DecodeError: when FFmpeg fails, or the stream is not exactly that many frames of that size.
    """
    run = subprocess.run(ffmpeg_command(ffmpeg, clip), capture_output=True, check=False)
    if run.returncode != 0:
        raise DecodeError(f"FFmpeg could not decode '{clip}':\n{run.stderr.decode(errors='replace')}")
    raw = run.stdout
    frame_bytes = width * height * 3 * 2
    if len(raw) % frame_bytes != 0 or len(raw) // frame_bytes != frames:
        raise DecodeError(
            f"the model-input decode of '{clip}' holds {len(raw)} bytes, not {frames} frames of "
            f"{width}x{height} {PIX_FMT} ({frames * frame_bytes} bytes): its grid is not the "
            "canonical decode's"
        )
    pixels = np.frombuffer(raw, dtype="<u2").reshape(frames, height, width, 3)
    return ModelInput(
        frames=pixels.astype(np.uint16),
        sha256=hashlib.sha256(raw).hexdigest(),
        ffmpeg_version=ffmpeg_version(ffmpeg),
    )


def _luma(frame: np.ndarray, scale: float) -> np.ndarray:
    """A frame's BT.601 luma in [0, 1], float64, zero-mean, flattened."""
    weights = np.asarray(LUMA_WEIGHTS, np.float64)
    luma = (frame.astype(np.float64) @ weights).ravel() / scale
    return luma - luma.mean()


def _correlation(a: np.ndarray, b: np.ndarray) -> float:
    """Pearson correlation of two zero-mean vectors; 0 when either is constant."""
    norm = float(np.sqrt(np.dot(a, a) * np.dot(b, b)))
    return float(np.dot(a, b)) / norm if norm > 0 else 0.0


@dataclass(frozen=True)
class GridAgreement:
    """How the two decodes agree.

    Attributes:
        correlations: per frame, the luma correlation with the canonical frame of the same index.
        aligned: per frame, whether that correlation is at least the frame's correlation with the
            canonical frames before and after it.
    """

    correlations: tuple[float, ...]
    aligned: tuple[bool, ...]

    @property
    def minimum(self) -> float:
        """The smallest per-frame correlation."""
        return min(self.correlations)

    @property
    def aligned_share(self) -> float:
        """The share of aligned frames."""
        return sum(self.aligned) / len(self.aligned)


def measure_grid(model_frames: np.ndarray, canonical: np.ndarray) -> GridAgreement:
    """The luma correlations of the model-input frames with the canonical frames.

    Raises:
        DecodeError: when the two have another frame count or size.
    """
    if model_frames.shape != canonical.shape:
        raise DecodeError(
            f"the model-input decode is {model_frames.shape}, the canonical decode {canonical.shape}"
        )
    model = [_luma(frame, SAMPLE_MAX) for frame in model_frames]
    reference = [_luma(frame, 255) for frame in canonical]
    count = len(model)
    own = tuple(_correlation(model[i], reference[i]) for i in range(count))
    aligned = tuple(
        all(own[i] >= _correlation(model[i], reference[j]) for j in (i - 1, i + 1) if 0 <= j < count)
        for i in range(count)
    )
    return GridAgreement(own, aligned)


def check_grid(model_frames: np.ndarray, canonical: np.ndarray) -> GridAgreement:
    """Check that the model-input decode lies on the canonical decode's grid.

    Raises:
        DecodeError: for another frame count or size, a frame below ``MIN_LUMA_CORRELATION``, or
            fewer than ``MIN_ALIGNED_SHARE`` of the frames aligned with their own index.
    """
    agreement = measure_grid(model_frames, canonical)
    worst = int(np.argmin(agreement.correlations))
    if agreement.minimum < MIN_LUMA_CORRELATION:
        raise DecodeError(
            f"frame {worst} of the model-input decode correlates {agreement.minimum:.6f} with the "
            f"canonical frame, below {MIN_LUMA_CORRELATION}: the decodes are not on one grid"
        )
    if agreement.aligned_share < MIN_ALIGNED_SHARE:
        raise DecodeError(
            f"only {agreement.aligned_share:.3f} of the model-input frames correlate best with the "
            f"canonical frame of their own index (at least {MIN_ALIGNED_SHARE}): the frame indices "
            "are shifted"
        )
    return agreement
