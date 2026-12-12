"""Tests of the model-input decode (``matting.model_input``, plan Amendment 5).

The fixture clip is decoded both ways, canonically through the baker and by FFmpeg's spline scaler
to rgb48, and the tests show that the two lie on one pixel grid: the same frame count and size,
every frame's luma correlated above ``MIN_LUMA_CORRELATION``, and every frame aligned with its own
index. A shifted, mirrored or truncated decode is refused. No model runs here.
"""

from __future__ import annotations

import hashlib
from pathlib import Path

import numpy as np
import pytest

from matting.decode import decode_clip
from matting.errors import DecodeError
from matting.model_input import (
    DEFAULT_FFMPEG,
    MIN_ALIGNED_SHARE,
    MIN_LUMA_CORRELATION,
    PIX_FMT,
    SCALE_FILTER,
    ModelInput,
    check_grid,
    decode_model_input,
    ffmpeg_command,
    measure_grid,
    resolve_ffmpeg,
)


@pytest.fixture(scope="module")
def decodes(tmp_path_factory: pytest.TempPathFactory, fixture_clip: Path, asset_baker: Path) -> tuple[np.ndarray, ModelInput]:
    """The fixture's canonical frames and its model-input decode."""
    canonical = decode_clip(fixture_clip, tmp_path_factory.mktemp("decode"), asset_baker).frames
    count, height, width, _ = canonical.shape
    return canonical, decode_model_input(fixture_clip, DEFAULT_FFMPEG, count, width, height)


def test_the_fixture_decodes_on_the_canonical_grid(decodes: tuple[np.ndarray, ModelInput]) -> None:
    canonical, model_input = decodes
    assert model_input.frames.shape == canonical.shape == (96, 720, 1280, 3)
    assert model_input.frames.dtype == np.uint16
    agreement = check_grid(model_input.frames, canonical)
    print(f"fixture: luma correlation min {agreement.minimum:.6f}, aligned {agreement.aligned_share:.3f}")
    assert agreement.minimum >= MIN_LUMA_CORRELATION
    assert agreement.aligned_share == 1.0
    # The two decodes agree to within a few 8-bit steps; the spline decode carries 16 bits.
    difference = np.abs(model_input.frames.astype(np.float64) / 257.0 - canonical.astype(np.float64))
    assert float(difference.mean()) < 1.5
    assert len(np.unique(model_input.frames[0] % 257)) > 1


def test_the_record_names_the_decode_and_hashes_its_stream(
    decodes: tuple[np.ndarray, ModelInput], fixture_clip: Path
) -> None:
    _, model_input = decodes
    raw = model_input.frames.astype("<u2").tobytes()
    assert model_input.sha256 == hashlib.sha256(raw).hexdigest()
    params = model_input.params()
    assert params["model_input.filter"] == SCALE_FILTER
    assert params["model_input.pix_fmt"] == PIX_FMT
    assert params["model_input.ffmpeg_version"] == model_input.ffmpeg_version
    assert SCALE_FILTER in model_input.decoder
    command = ffmpeg_command(DEFAULT_FFMPEG, fixture_clip)
    assert command[command.index("-vf") + 1] == SCALE_FILTER


def test_a_shifted_decode_is_refused(decodes: tuple[np.ndarray, ModelInput]) -> None:
    canonical, model_input = decodes
    shifted = np.roll(model_input.frames, 1, axis=0)
    agreement = measure_grid(shifted, canonical)
    assert agreement.aligned_share < MIN_ALIGNED_SHARE
    with pytest.raises(DecodeError, match="shifted|correlates"):
        check_grid(shifted, canonical)


def test_a_mirrored_decode_fails_the_correlation_bound(decodes: tuple[np.ndarray, ModelInput]) -> None:
    canonical, model_input = decodes
    mirrored = model_input.frames[:4, :, ::-1]
    with pytest.raises(DecodeError, match="correlates"):
        check_grid(mirrored, canonical[:4])


def test_another_frame_count_or_size_is_refused(
    decodes: tuple[np.ndarray, ModelInput], fixture_clip: Path
) -> None:
    canonical, model_input = decodes
    with pytest.raises(DecodeError, match="canonical decode"):
        check_grid(model_input.frames[:95], canonical)
    with pytest.raises(DecodeError, match="not 95 frames"):
        decode_model_input(fixture_clip, DEFAULT_FFMPEG, 95, 1280, 720)
    with pytest.raises(DecodeError, match="grid"):
        decode_model_input(fixture_clip, DEFAULT_FFMPEG, 96, 640, 360)


def test_ffmpeg_is_resolved_explicitly(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> None:
    monkeypatch.delenv("MATTING_FFMPEG", raising=False)
    assert resolve_ffmpeg(None) == DEFAULT_FFMPEG
    monkeypatch.setenv("MATTING_FFMPEG", str(tmp_path / "missing"))
    with pytest.raises(DecodeError, match="not an executable"):
        resolve_ffmpeg(None)
    assert resolve_ffmpeg(DEFAULT_FFMPEG) == DEFAULT_FFMPEG
