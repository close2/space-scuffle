"""Tests of the review previews (``matting.preview``).

Responsibility
    The preview's unmixing recovers a known foreground from a mix over the backdrop and keeps
    opaque colour exactly; transparent pixels take the nearest visible colour; the sheet shows the
    frame with the most haze; and a sheet is written as a PNG.

How it fits
    Previews are for human review only; the baker's colour is the colour of record (D-5).

Invariants
    - Synthetic frames; the sheet goes to a temporary directory.
"""

from __future__ import annotations

from pathlib import Path

import cv2
import numpy as np

from matting.backdrop import Backdrop
from matting.colour import SRGB8_TO_LINEAR, linear_to_srgb8
from matting.preview import decontaminate, sheet_frames, write_preview_sheet

H, W = 60, 80
GREY = float(SRGB8_TO_LINEAR[128])


def backdrop(frames: int) -> Backdrop:
    coeffs = np.zeros((frames, 6, 3), np.float32)
    coeffs[:, 0] = GREY
    return Backdrop(coeffs=coeffs, width=W, height=H, noise_floor=0.004)


def test_unmixing_recovers_the_foreground_and_keeps_opaque_colour() -> None:
    foreground = np.array([0.6, 0.2, 0.05], np.float32)
    b = np.full(3, GREY, np.float32)
    frame_linear = np.broadcast_to(b, (H, W, 3)).copy()
    frame_linear[10:30, 10:30] = 0.5 * foreground + 0.5 * b
    frame_linear[30:50, 10:30] = foreground
    frame = linear_to_srgb8(frame_linear)
    alpha = np.zeros((H, W), np.uint8)
    alpha[10:30, 10:30] = 128
    alpha[30:50, 10:30] = 255
    rgb = decontaminate(frame, np.broadcast_to(b, (H, W, 3)), alpha)
    expected = linear_to_srgb8(foreground)
    assert np.abs(rgb[20, 20].astype(int) - expected.astype(int)).max() <= 3
    assert np.array_equal(rgb[40, 20], frame[40, 20])
    assert np.array_equal(rgb[40, 60], rgb[40, 29]), "transparent pixels take the nearest colour"


def test_the_sheet_includes_the_frame_with_the_most_haze() -> None:
    haze = np.zeros((20, H, W), np.float16)
    haze[11, :10, :10] = 0.5
    assert sheet_frames(haze) == [0, 6, 11, 12]


def test_a_sheet_is_written(tmp_path: Path) -> None:
    frames = np.full((4, H, W, 3), 128, np.uint8)
    frames[:, 20:40, 30:50] = (200, 120, 40)
    planes = np.zeros((4, H, W), np.uint8)
    planes[:, 20:40, 30:50] = 255
    path = write_preview_sheet(
        tmp_path / "preview" / "sheet.png", "title", frames, planes, np.zeros((4, H, W), np.float16), backdrop(4)
    )
    sheet = cv2.imread(str(path))
    assert sheet is not None and sheet.shape[0] > 260
