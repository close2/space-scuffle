"""Tests of the backdrop fit (``matting.backdrop``).

Responsibility
    The robust quadratic fit recovers a known surface despite sparks in the border band, the
    temporal median ignores a one-frame flash, the noise floor measures the noise, and the
    record's figures follow from the fit. Bad parameters and a clip with no flat border fail.

How it fits
    Mirrors the baker's own unit test U-P2 for the tool's side of P-3.

Invariants
    - Synthetic frames only: a quadratic in linear light, encoded to sRGB bytes.
"""

from __future__ import annotations

import numpy as np
import pytest

from matting.backdrop import BackdropParams, fit_backdrop, normalised_grid, poly_basis, temporal_median
from matting.colour import linear_to_srgb8
from matting.errors import ParameterError

WIDTH, HEIGHT = 320, 180
KNOWN = np.array(
    [[0.215, 0.216, 0.214], [0.010, 0.008, 0.009], [-0.012, -0.011, -0.010],
     [0.004, 0.004, 0.004], [-0.006, -0.005, -0.006], [0.003, 0.003, 0.002]],
    np.float32,
)


def frames_of(surface_coeffs: np.ndarray, count: int, rng: np.random.Generator) -> np.ndarray:
    x, y = normalised_grid(WIDTH, HEIGHT)
    surface = poly_basis(x, y).astype(np.float32) @ surface_coeffs
    frames = np.stack([linear_to_srgb8(surface) for _ in range(count)])
    # Sparks: 5 % of the border pixels of every frame set to bright orange.
    sparks = rng.random((count, HEIGHT, WIDTH)) < 0.05
    frames[sparks] = (250, 160, 40)
    return frames


def test_the_fit_recovers_a_known_quadratic_with_sparks_in_the_band() -> None:
    frames = frames_of(KNOWN, 9, np.random.default_rng(7))
    backdrop = fit_backdrop(frames, BackdropParams(border_px=20, sample_step=1))
    x, y = normalised_grid(WIDTH, HEIGHT)
    truth = poly_basis(x, y).astype(np.float32) @ KNOWN
    error = np.abs(backdrop.surface(4) - truth).max()
    # Within 8-bit quantisation of the encoded frames: half an sRGB step near 0.21 is ~0.0009.
    assert error < 1e-3, error


def test_the_temporal_median_ignores_a_one_frame_flash() -> None:
    coeffs = np.repeat(KNOWN[None], 9, axis=0)
    coeffs[4, 0] += 0.3
    smoothed = temporal_median(coeffs, 9)
    assert np.allclose(smoothed[4], KNOWN)


def test_the_record_reports_centre_range_and_noise() -> None:
    rng = np.random.default_rng(3)
    x, y = normalised_grid(WIDTH, HEIGHT)
    flat = np.zeros((6, 3), np.float32)
    flat[0] = 0.2158  # sRGB 128
    surface = poly_basis(x, y).astype(np.float32) @ flat
    frames = np.stack([linear_to_srgb8(surface) for _ in range(12)]).astype(np.int16)
    frames += rng.integers(-1, 2, frames.shape, dtype=np.int16)
    backdrop = fit_backdrop(frames.astype(np.uint8))
    record = backdrop.record()
    assert record.srgb8 == (128, 128, 128)
    assert record.spatial_range_lin_milli <= 1
    # Independent ±1 steps per channel at grey sit up to about 0.008 apart in OKLab.
    assert 2 <= record.noise_oklab_milli <= 12
    assert backdrop.chroma() < 0.01


def test_bad_parameters_and_bad_frames_are_refused() -> None:
    frames = np.full((3, HEIGHT, WIDTH, 3), 128, np.uint8)
    with pytest.raises(ParameterError):
        fit_backdrop(frames, BackdropParams(median_frames=4))
    with pytest.raises(ParameterError):
        fit_backdrop(frames, BackdropParams(border_px=HEIGHT))
    with pytest.raises(ParameterError):
        fit_backdrop(frames[..., :2].copy())
    with pytest.raises(ParameterError):
        fit_backdrop(frames[:0])
