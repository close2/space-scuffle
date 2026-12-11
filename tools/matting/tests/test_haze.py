"""Tests of the haze pass, the combination and the choke (``matting.haze``).

Responsibility
    The minimum alpha is exact for mixes with a saturated foreground and zero on the backdrop;
    the fast diamond dilation equals SciPy's; connectivity keeps haze that touches the subject or
    drifts from kept haze and drops haze far from anything; the combination lets the subject
    alpha rule inside the outline; the fractional choke erodes by the stated amount; the
    automatic choices follow the backdrop's chroma; and bad parameters are refused.

How it fits
    These are the model-free steps every alpha source's output passes through (D-3, D-13).

Invariants
    - Synthetic frames on a flat backdrop with a known noise floor.
"""

from __future__ import annotations

import numpy as np
import pytest
from scipy import ndimage

from matting.backdrop import Backdrop
from matting.colour import SRGB8_TO_LINEAR, linear_to_srgb8
from matting.errors import ParameterError
from matting.haze import (
    AlphaParams,
    HazeParams,
    choke,
    combine_frame,
    compose_alpha,
    dilate_diamond,
    filter_haze,
    haze_raw,
    quantise,
)

H, W = 120, 160


def flat_backdrop(frames: int, linear: tuple[float, float, float], noise: float = 0.004) -> Backdrop:
    coeffs = np.zeros((frames, 6, 3), np.float32)
    coeffs[:, 0] = linear
    return Backdrop(coeffs=coeffs, width=W, height=H, noise_floor=noise)


GREY = (float(SRGB8_TO_LINEAR[128]),) * 3
MAGENTA = (1.0, 0.0, float(SRGB8_TO_LINEAR[170]))


def test_the_minimum_alpha_is_exact_for_a_saturated_mix_and_zero_on_backdrop() -> None:
    backdrop = flat_backdrop(1, GREY)
    params = AlphaParams().resolve(backdrop)
    b = np.array(GREY, np.float32)
    frame = np.broadcast_to(b, (H, W, 3)).copy()
    red = np.array([1.0, 0.0, 0.0], np.float32)
    true_alpha = 0.4
    frame[30:90, 40:120] = true_alpha * red + (1 - true_alpha) * b
    raw = haze_raw(frame, backdrop.surface(0), params).astype(np.float32)
    assert abs(raw[60, 80] - true_alpha) < 2e-3
    assert raw[5, 5] == 0.0


def test_the_diamond_dilation_equals_scipy() -> None:
    rng = np.random.default_rng(11)
    for radius in (0, 1, 5, 40):
        mask = rng.random((H, W)) < 0.002
        mask[0, 3] = mask[H - 1, W - 1] = True
        ours = dilate_diamond(mask, radius)
        theirs = ndimage.binary_dilation(mask, iterations=radius) if radius else mask
        assert np.array_equal(ours, theirs), radius


def resolved(**haze):
    return AlphaParams(haze=HazeParams(**haze)).resolve(flat_backdrop(1, GREY))


def test_connectivity_keeps_haze_touching_the_subject_and_drops_far_haze() -> None:
    params = resolved(reach_px=4)
    subject = np.zeros((1, H, W), np.float32)
    subject[0, 40:80, 20:40] = 1.0
    raw = np.zeros((1, H, W), np.float16)
    raw[0, 40:60, 42:70] = 0.3   # 2 px from the subject: within reach
    raw[0, 5:15, 140:155] = 0.3  # far from everything
    kept = filter_haze(raw, subject, params)
    assert kept[0, 50, 60] == np.float16(0.3)
    assert kept[0, 10, 150] == 0.0


def test_connectivity_tracks_drifting_haze_round_the_loop() -> None:
    params = resolved(reach_px=4, track_px=4, passes=2)
    frames = 4
    subject = np.zeros((frames, H, W), np.float32)
    subject[0, 40:80, 20:40] = 1.0  # the subject is visible only in frame 0
    raw = np.zeros((frames, H, W), np.float16)
    for index in range(frames):  # a puff drifting right by 10 px per frame
        left = 42 + 10 * index
        raw[index, 50:60, left : left + 14] = 0.2
    kept = filter_haze(raw, subject, params)
    for index in range(frames):
        assert kept[index].max() == np.float16(0.2), index


def test_the_subject_rules_inside_its_outline_and_weak_haze_is_dropped() -> None:
    params = resolved()
    subject = np.zeros((H, W), np.float32)
    subject[40:80, 40:80] = 0.9
    haze = np.zeros((H, W), np.float32)
    haze[50:70, 50:70] = 1.0     # inside the outline: ignored
    haze[50:70, 90:110] = 0.5    # outside: kept
    haze[10:20, 10:20] = 0.02    # below min_haze: dropped
    alpha, haze_only = combine_frame(subject, haze, None, AlphaParams(choke_px=0.0).resolve(flat_backdrop(1, GREY)))
    assert alpha[60, 60] == pytest.approx(0.9)
    assert alpha[60, 100] == pytest.approx(0.5)
    assert alpha[15, 15] == 0.0
    assert float(haze_only[60, 100]) == pytest.approx(0.5, abs=1e-3)
    assert params.choke_px == 0.5


def test_the_fractional_choke_erodes_by_its_amount_but_not_from_the_frame_edge() -> None:
    alpha = np.zeros((H, W), np.float32)
    alpha[20:60, 20:60] = 1.0
    alpha[:, :10] = 1.0  # touching the left frame edge
    half = choke(alpha, 0.5)
    assert half[40, 20] == pytest.approx(0.5) and half[40, 21] == 1.0
    one = choke(alpha, 1.0)
    assert one[40, 20] == 0.0 and one[40, 21] == 1.0
    assert one[40, 0] == 1.0, "outside the frame counts as opaque"
    assert quantise(half)[40, 20] == 128


def test_the_automatic_choices_follow_the_backdrop_chroma() -> None:
    grey = AlphaParams().resolve(flat_backdrop(1, GREY))
    assert (grey.choke_px, grey.holes, grey.edge_lo, grey.edge_hi) == (0.5, False, 0.0, 0.0)
    key = AlphaParams().resolve(flat_backdrop(1, MAGENTA))
    assert (key.choke_px, key.holes, key.edge_lo, key.edge_hi) == (1.0, True, 2.0, 6.0)
    assert grey.gate_start == pytest.approx(0.004 + 0.012)
    assert grey.as_params()["choke_px"] == "0.5"


def test_holes_open_backdrop_coloured_solid_pixels_on_a_key() -> None:
    backdrop = flat_backdrop(1, MAGENTA)
    params = AlphaParams(choke_px=0.0).resolve(backdrop)
    frame = np.broadcast_to(np.array(MAGENTA, np.float32), (H, W, 3)).copy()
    frame[40:80, 40:60] = (0.05, 0.3, 0.05)  # green body; columns 60..80 show the key through
    subject = np.zeros((H, W), np.float32)
    subject[40:80, 40:80] = 1.0
    alpha, _ = combine_frame(subject, np.zeros((H, W), np.float32), (frame, backdrop.surface(0)), params)
    assert alpha[60, 50] == 1.0
    assert alpha[60, 70] == 0.0


def test_bad_parameters_are_refused() -> None:
    backdrop = flat_backdrop(1, GREY)
    for bad in (
        AlphaParams(holes="sometimes"),
        AlphaParams(choke_px=-1.0),
        AlphaParams(haze=HazeParams(edge=(3.0, 1.0))),
        AlphaParams(haze=HazeParams(passes=0)),
        AlphaParams(haze=HazeParams(ramp=0.0)),
    ):
        with pytest.raises(ParameterError):
            bad.resolve(backdrop)


def test_compose_alpha_makes_plates_with_the_subject_and_its_smoke() -> None:
    frames_count = 3
    backdrop = flat_backdrop(frames_count, GREY)
    params = AlphaParams().resolve(backdrop)
    b = np.array(GREY, np.float32)
    frame = np.broadcast_to(b, (H, W, 3)).copy()
    frame[40:80, 40:60] = (0.3, 0.2, 0.1)                     # the subject
    frame[45:75, 60:90] = 0.3 * np.array([0.0, 0.0, 0.0]) + 0.7 * b  # dark smoke beside it
    frame[5:12, 140:150] = 0.3 * np.array([0.0, 0.0, 0.0]) + 0.7 * b  # the same far away
    frames = np.stack([linear_to_srgb8(frame)] * frames_count)
    subject = np.zeros((frames_count, H, W), np.float32)
    subject[:, 40:80, 40:60] = 1.0
    plates = compose_alpha(frames, backdrop, subject, params)
    assert plates.planes.dtype == np.uint8 and plates.planes.shape == (frames_count, H, W)
    assert plates.planes[1, 60, 50] == 255
    assert 60 <= plates.planes[1, 60, 75] <= 95  # about 0.3
    assert plates.planes[1, 8, 145] == 0
    assert plates.haze_only[1, 60, 75] > 0
