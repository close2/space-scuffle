"""Colour conversions of the matting tool: sRGB transfer, linear light and OKLab.

Responsibility
    The few colour functions the frame needs: sRGB bytes or values to linear light and back, and
    linear sRGB to OKLab (Björn Ottosson's matrices) and back, as the pilot's ``pipeline.py`` used
    them. Arrays carry colour on their last axis.

How it fits
    ``backdrop`` fits in linear light and measures noise in OKLab; ``haze`` gates by OKLab distance;
    ``preview`` composites in linear light. The baker has its own checked-in tables
    (``canonical_decode/colour.rs``); nothing here is bit-exact with them, nor needs to be: the
    tool's result is fixed by the hashes of what it wrote (D-1).

Invariants
    - Linear values are float32 in [0, 1] wherever an input was in range; ``linear_to_srgb`` clamps.
    - ``SRGB8_TO_LINEAR`` is the exact transfer of the 256 byte values, so a lookup equals the formula.
"""

from __future__ import annotations

import numpy as np


def srgb_to_linear(values: np.ndarray) -> np.ndarray:
    """sRGB-encoded values in [0, 1] to linear light (IEC 61966-2-1), as float32."""
    values = np.asarray(values, dtype=np.float32)
    return np.where(
        values <= 0.04045, values / 12.92, ((values + 0.055) / 1.055) ** 2.4
    ).astype(np.float32)


def linear_to_srgb(values: np.ndarray) -> np.ndarray:
    """Linear light to sRGB-encoded values in [0, 1], clamping the input to [0, 1] first."""
    values = np.clip(np.asarray(values, dtype=np.float32), 0.0, 1.0)
    return np.where(
        values <= 0.0031308, values * 12.92, 1.055 * np.power(values, 1 / 2.4) - 0.055
    ).astype(np.float32)


SRGB8_TO_LINEAR: np.ndarray = srgb_to_linear(np.arange(256, dtype=np.float32) / 255.0)
"""Linear light of each sRGB byte value, indexed by the byte (256 float32 entries)."""


def srgb8_to_linear(pixels: np.ndarray) -> np.ndarray:
    """sRGB bytes (uint8, any shape) to linear light through ``SRGB8_TO_LINEAR``."""
    if pixels.dtype != np.uint8:
        raise TypeError(f"srgb8_to_linear takes uint8 pixels, not {pixels.dtype}")
    return SRGB8_TO_LINEAR[pixels]


def linear_to_srgb8(values: np.ndarray) -> np.ndarray:
    """Linear light to sRGB bytes, rounded to nearest."""
    return np.round(linear_to_srgb(values) * 255.0).astype(np.uint8)


_LMS_FROM_LINEAR = np.array(
    [
        [0.4122214708, 0.5363325363, 0.0514459929],
        [0.2119034982, 0.6806995451, 0.1073969566],
        [0.0883024619, 0.2817188376, 0.6299787005],
    ],
    np.float32,
)
_LAB_FROM_LMS = np.array(
    [
        [0.2104542553, 0.7936177850, -0.0040720468],
        [1.9779984951, -2.4285922050, 0.4505937099],
        [0.0259040371, 0.7827717662, -0.8086757660],
    ],
    np.float32,
)
_LMS_FROM_LAB = np.linalg.inv(_LAB_FROM_LMS).astype(np.float32)
_LINEAR_FROM_LMS = np.linalg.inv(_LMS_FROM_LINEAR).astype(np.float32)


def linear_to_oklab(linear: np.ndarray) -> np.ndarray:
    """Linear sRGB (last axis RGB) to OKLab (last axis L, a, b), float32."""
    lms = np.cbrt(np.maximum(np.asarray(linear, np.float32) @ _LMS_FROM_LINEAR.T, 0.0))
    return (lms @ _LAB_FROM_LMS.T).astype(np.float32)


def oklab_to_linear(lab: np.ndarray) -> np.ndarray:
    """OKLab (last axis L, a, b) to linear sRGB, float32; not clamped."""
    lms = (np.asarray(lab, np.float32) @ _LMS_FROM_LAB.T) ** 3
    return (lms @ _LINEAR_FROM_LMS.T).astype(np.float32)


def oklab_distance(linear_a: np.ndarray, linear_b: np.ndarray) -> np.ndarray:
    """Euclidean OKLab distance between two linear-light images (broadcast), float32."""
    return np.linalg.norm(linear_to_oklab(linear_a) - linear_to_oklab(linear_b), axis=-1).astype(
        np.float32
    )


def smoothstep(edge0: float, edge1: float, x: np.ndarray) -> np.ndarray:
    """Hermite step from 0 at ``edge0`` to 1 at ``edge1``; with equal edges a step at ``edge0``
    (0 at and below it, 1 above), as the pilot's ``max(edge1 - edge0, 1e-6)`` guard gives."""
    t = np.clip((np.asarray(x, np.float32) - edge0) / max(edge1 - edge0, 1e-6), 0.0, 1.0)
    return (t * t * (3.0 - 2.0 * t)).astype(np.float32)
