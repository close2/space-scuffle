"""Review previews of a plate set: the frame over dark, bright and checker ground and in a bubble.

Responsibility
    ``write_preview_sheet`` draws one PNG sheet per plate set for a human to judge the matte:
    for four frames (always including the one with the most haze), the source, the alpha with the
    haze-only part in orange, the matted frame over a dark ground, a bright ground and a checker,
    and a 160 px bubble at 1:1 and enlarged, as the pilot's ``preview_sheet`` drew them.

    To show a matted frame, this module unmixes colour by the known-background equation
    ``F = (C − (1−α)·B)/α`` in linear light (``decontaminate``). That colour exists only in the
    preview. The colour of record is the baker's (D-5, owner decision O-3), with its ring hue clamp
    and padding; the baker's ``matte-sheet`` shows the baked atlas.

How it fits
    ``pipeline`` calls it after writing a plate set. Sheets go to the work directory's
    ``preview/``, never into a plate set or under ``assets/`` (D-3).

Invariants
    - Nothing here changes a plate or a record.
    - Composites are made in linear light, from straight colour and alpha.
"""

from __future__ import annotations

from pathlib import Path

import cv2
import numpy as np
from scipy import ndimage

from matting.backdrop import Backdrop
from matting.colour import linear_to_srgb8, srgb8_to_linear, srgb_to_linear
from matting.errors import PlateSetError

DARK = (0.006, 0.007, 0.010)
"""A dark ground, linear light."""

BRIGHT = (0.80, 0.80, 0.78)
"""A bright ground, linear light."""

SPACE = (0.004, 0.006, 0.018)
"""The bubble's starfield ground, linear light."""

TILE_HEIGHT = 260
"""Height of every tile of the sheet, in pixels."""

BUBBLE_DIAMETER = 160
"""Diameter of the bubble tile at 1:1, in pixels (the pilot's battle-zoom bubble)."""


def decontaminate(frame: np.ndarray, backdrop_linear: np.ndarray, alpha: np.ndarray) -> np.ndarray:
    """Straight foreground colour for the preview, ``(h, w, 3)`` uint8 sRGB.

    ``F = clamp((C − (1−α)·B)/α)`` where α > 0, the decoded colour where α = 1, and under fully
    transparent pixels the colour of the nearest pixel with α > 0.1, so that resizing does not
    bleed black.
    """
    colour = srgb8_to_linear(frame)
    a = (alpha.astype(np.float32) / 255.0)[..., None]
    unmixed = np.clip(
        (colour - (1.0 - a) * backdrop_linear) / np.maximum(a, 1.0 / 255.0), 0.0, 1.0
    )
    unmixed = np.where(a >= 1.0, colour, unmixed)
    visible = alpha > 25
    if visible.any():
        _, (rows, cols) = ndimage.distance_transform_edt(~visible, return_indices=True)
        unmixed = np.where(visible[..., None], unmixed, unmixed[rows, cols])
    return linear_to_srgb8(unmixed)


def composite(rgb: np.ndarray, alpha: np.ndarray, ground_linear: np.ndarray) -> np.ndarray:
    """Straight sRGB colour and 8-bit alpha over a linear ground (a colour or an image)."""
    colour = srgb8_to_linear(rgb)
    a = (alpha.astype(np.float32) / 255.0)[..., None]
    ground = np.broadcast_to(np.asarray(ground_linear, np.float32), colour.shape)
    return linear_to_srgb8(colour * a + ground * (1.0 - a))


def checker(height: int, width: int, square: int = 16) -> np.ndarray:
    """A grey checker ground in linear light, ``(h, w, 3)``."""
    yy, xx = np.mgrid[0:height, 0:width]
    light = ((yy // square + xx // square) % 2).astype(bool)
    value = srgb_to_linear(np.where(light, 0.75, 0.45))
    return np.repeat(value[..., None], 3, -1)


def resize_premultiplied(rgb: np.ndarray, alpha: np.ndarray, size: tuple[int, int]) -> tuple:
    """Area-resize straight colour and alpha to ``size`` = (w, h) in premultiplied linear light."""
    colour = srgb8_to_linear(rgb)
    a = (alpha.astype(np.float32) / 255.0)[..., None]
    packed = cv2.resize(np.dstack([colour * a, a]), size, interpolation=cv2.INTER_AREA)
    a2 = packed[..., 3:4]
    straight = np.where(a2 > 1e-4, packed[..., :3] / np.maximum(a2, 1e-4), 0.0)
    return linear_to_srgb8(straight), np.round(np.clip(a2[..., 0], 0.0, 1.0) * 255).astype(np.uint8)


def bubble(rgb: np.ndarray, alpha: np.ndarray, fill: float = 0.86) -> np.ndarray:
    """The subject in a ``BUBBLE_DIAMETER`` px disc over a starfield, as at battle zoom."""
    diameter = BUBBLE_DIAMETER
    height, width = alpha.shape
    scale = diameter * fill / max(height, width)
    size = (max(1, round(width * scale)), max(1, round(height * scale)))
    small_rgb, small_alpha = resize_premultiplied(rgb, alpha, size)
    yy, xx = np.mgrid[0:diameter, 0:diameter]
    radius = np.hypot(yy - diameter / 2 + 0.5, xx - diameter / 2 + 0.5) / (diameter / 2)
    ground = np.asarray(SPACE, np.float32) * (1.3 - 0.5 * radius[..., None] ** 2)
    stars = np.random.default_rng(3)
    for _ in range(14):
        ground[stars.integers(0, diameter), stars.integers(0, diameter)] = 0.5
    canvas_rgb = np.zeros((diameter, diameter, 3), np.uint8)
    canvas_alpha = np.zeros((diameter, diameter), np.uint8)
    top, left = (diameter - size[1]) // 2, (diameter - size[0]) // 2
    canvas_rgb[top : top + size[1], left : left + size[0]] = small_rgb
    canvas_alpha[top : top + size[1], left : left + size[0]] = small_alpha
    out = composite(canvas_rgb, canvas_alpha, ground)
    out[(radius > 0.97) & (radius <= 1.0)] = (90, 160, 230)
    out[radius > 1.0] = (24, 24, 28)
    return out


def _label(image: np.ndarray, text: str) -> np.ndarray:
    image = image.copy()
    for colour, thickness in (((0, 0, 0), 3), ((255, 255, 255), 1)):
        cv2.putText(image, text, (6, 18), cv2.FONT_HERSHEY_SIMPLEX, 0.5, colour, thickness, cv2.LINE_AA)
    return image


def _fit(image: np.ndarray) -> np.ndarray:
    height, width = image.shape[:2]
    size = (max(1, round(width * TILE_HEIGHT / height)), TILE_HEIGHT)
    return cv2.resize(image, size, interpolation=cv2.INTER_AREA)


def subject_box(planes: np.ndarray, margin: int = 16) -> tuple[int, int, int, int]:
    """The box ``(x0, y0, x1, y1)`` around every pixel any frame keeps (α > 5), with a margin."""
    _, height, width = planes.shape
    rows, cols = np.nonzero(planes.max(axis=0) > 5)
    if len(cols) == 0:
        return 0, 0, width, height
    return (
        max(int(cols.min()) - margin, 0),
        max(int(rows.min()) - margin, 0),
        min(int(cols.max()) + margin, width),
        min(int(rows.max()) + margin, height),
    )


def sheet_frames(haze_only: np.ndarray) -> list[int]:
    """Three evenly spaced frames plus the frame with the most haze, sorted, without repeats."""
    count = len(haze_only)
    chosen = [int(i) for i in np.linspace(0, count - 1, 4).astype(int)[:3]]
    area = (haze_only > 0.03).reshape(count, -1).sum(axis=1)
    return sorted(set(chosen + [int(np.argmax(area))]))


def _row(frame, plane, haze, surface) -> np.ndarray:
    """One frame's tiles side by side."""
    rgb = decontaminate(frame, surface, plane)
    shown = np.repeat(plane[..., None], 3, -1) // 2
    orange = np.round(np.clip(haze.astype(np.float32), 0, 1) * 255).astype(np.uint8)
    shown = np.maximum(shown, np.dstack([orange, orange // 2, np.zeros_like(orange)]))
    height, width = plane.shape
    disc = bubble(rgb, plane)
    framed = np.full((TILE_HEIGHT, BUBBLE_DIAMETER + 10, 3), 24, np.uint8)
    top = (TILE_HEIGHT - BUBBLE_DIAMETER) // 2
    framed[top : top + BUBBLE_DIAMETER, 5 : 5 + BUBBLE_DIAMETER] = disc
    zoom = cv2.resize(disc[30:130, 30:130], (TILE_HEIGHT, TILE_HEIGHT), interpolation=cv2.INTER_NEAREST)
    return np.hstack(
        [
            _label(_fit(frame), "source"),
            _label(_fit(shown), "alpha (orange = haze)"),
            _label(_fit(composite(rgb, plane, DARK)), "dark"),
            _label(_fit(composite(rgb, plane, BRIGHT)), "bright"),
            _label(_fit(composite(rgb, plane, checker(height, width))), "checker"),
            _label(framed, "bubble 1:1"),
            _label(zoom, "bubble x2.6"),
        ]
    )


def write_preview_sheet(
    path: Path,
    title: str,
    frames: np.ndarray,
    planes: np.ndarray,
    haze_only: np.ndarray,
    backdrop: Backdrop,
) -> Path:
    """Draw the review sheet of one plate set to ``path`` (PNG) and return it.

    Args:
        path: the sheet's file; its directory is created.
        title: the heading line (clip, source, plate-set id).
        frames: the canonical decode, ``(n, h, w, 3)`` uint8 sRGB.
        planes: the plates, ``(n, h, w)`` uint8.
        haze_only: the haze-only part, ``(n, h, w)``.
        backdrop: the fitted backdrop.

    Raises:
        PlateSetError: when the sheet cannot be written.
    """
    x0, y0, x1, y1 = subject_box(planes)
    rows = []
    for index in sheet_frames(haze_only):
        surface = backdrop.surface(index)[y0:y1, x0:x1]
        rows.append(
            _row(frames[index, y0:y1, x0:x1], planes[index, y0:y1, x0:x1], haze_only[index, y0:y1, x0:x1], surface)
        )
    width = max(row.shape[1] for row in rows)
    rows = [np.pad(r, ((0, 0), (0, width - r.shape[1]), (0, 0)), constant_values=24) for r in rows]
    head = np.full((28, width, 3), 24, np.uint8)
    cv2.putText(head, title, (8, 20), cv2.FONT_HERSHEY_SIMPLEX, 0.6, (255, 255, 255), 1, cv2.LINE_AA)
    path.parent.mkdir(parents=True, exist_ok=True)
    sheet = cv2.cvtColor(np.vstack([head, *rows]), cv2.COLOR_RGB2BGR)
    if not cv2.imwrite(str(path), sheet):
        raise PlateSetError(f"cannot write the preview sheet '{path}'")
    return path
