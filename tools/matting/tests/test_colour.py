"""Tests of the colour conversions (``matting.colour``).

Responsibility
    The sRGB transfer round trip, the byte table against the formula, OKLab's known values, and
    the step that ``smoothstep`` becomes with equal edges.

How it fits
    ``backdrop``, ``haze`` and ``preview`` rely on these functions.

Invariants
    - Pure functions on small arrays; no files.
"""

from __future__ import annotations

import numpy as np
import pytest

from matting.colour import (
    SRGB8_TO_LINEAR,
    linear_to_oklab,
    linear_to_srgb,
    linear_to_srgb8,
    oklab_to_linear,
    smoothstep,
    srgb8_to_linear,
    srgb_to_linear,
)


def test_the_byte_table_equals_the_formula_and_round_trips() -> None:
    values = np.arange(256, dtype=np.uint8)
    assert np.array_equal(srgb8_to_linear(values), srgb_to_linear(values / 255.0))
    assert np.array_equal(linear_to_srgb8(SRGB8_TO_LINEAR), values)


def test_the_transfer_clamps_and_is_monotonic() -> None:
    assert linear_to_srgb(np.array([-1.0, 2.0])).tolist() == pytest.approx([0.0, 1.0], abs=1e-6)
    assert np.all(np.diff(SRGB8_TO_LINEAR) > 0)


def test_oklab_of_white_and_grey() -> None:
    white = linear_to_oklab(np.array([1.0, 1.0, 1.0], np.float32))
    assert abs(white[0] - 1.0) < 1e-3 and abs(white[1]) < 1e-3 and abs(white[2]) < 1e-3
    grey = linear_to_oklab(srgb8_to_linear(np.array([128, 128, 128], np.uint8)))
    assert abs(grey[1]) < 1e-3 and abs(grey[2]) < 1e-3
    colours = np.random.default_rng(1).random((64, 3), dtype=np.float32)
    assert np.allclose(oklab_to_linear(linear_to_oklab(colours)), colours, atol=1e-4)


def test_smoothstep_with_equal_edges_is_a_step() -> None:
    assert smoothstep(0.0, 0.0, np.array([0.0, 1e-3, 5.0])).tolist() == [0.0, 1.0, 1.0]
    assert smoothstep(0.0, 1.0, np.array([0.5]))[0] == np.float32(0.5)
