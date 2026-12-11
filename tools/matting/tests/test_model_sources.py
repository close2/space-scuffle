"""Tests of the model sources' torch-free parts: registry, loop schedule, masks, crops, seeds.

Responsibility
    Asserts, without torch, what ``matanyone2_haze`` and ``birefnet_haze`` do around their models:
    the registry builds both without importing torch; the C2 step schedule keeps exactly one step
    per frame, all in the last pass; the first-frame mask is the trial's threshold and closing;
    BiRefNet's crop, paste, feather and smoothing behave as the pilot's; parameters are parsed and
    refused by name; a keyframe's alpha becomes the seed mask; and the inputs a source cannot use
    are refused before any model loads.

How it fits
    Runs in CI's light job (no model group) and through ``tools/matting/run pytest``. The real
    models run in ``test_model_e2e.py`` (opt-in, bake machine).

Invariants
    - No test here imports torch, so the suite passes where only the frame is installed.
"""

from __future__ import annotations

import sys
from pathlib import Path

import cv2
import numpy as np
import pytest

from conftest import FIXTURE_SEED
from matting.backdrop import BackdropParams, fit_backdrop
from matting.errors import ParameterError, SourceError
from matting.pipeline import load_seed_mask
from matting.sources import REGISTRY, SourceInput, create
from matting.sources.birefnet_haze import (
    BiRefNetHaze,
    BiRefNetParams,
    Crop,
    bbox_frame_indices,
    crop_box,
    extract_square,
    feather_crop,
    paste_square,
    temporal_smooth,
)
from matting.sources.matanyone2_haze import MatAnyone2Haze, MatAnyone2Params, close_mask, step_schedule


def plain_input(seed: np.ndarray | None, params: dict[str, str] | None = None) -> SourceInput:
    frames = np.full((3, 72, 128, 3), 130, np.uint8)
    model_frames = frames.astype(np.uint16) * 257
    backdrop = fit_backdrop(frames, BackdropParams(border_px=8))
    return SourceInput(frames, model_frames, backdrop, params or {}, seed, 1)


def test_the_registry_builds_both_sources_without_torch() -> None:
    assert sorted(REGISTRY) == ["birefnet_haze", "matanyone2_haze"]
    loaded_before = "torch" in sys.modules
    assert isinstance(create("matanyone2_haze"), MatAnyone2Haze)
    assert isinstance(create("birefnet_haze"), BiRefNetHaze)
    assert ("torch" in sys.modules) == loaded_before, "choosing a source must not import torch"


@pytest.mark.parametrize(("frames", "warmup", "passes"), [(96, 10, 2), (8, 10, 2), (5, 0, 1), (4, 3, 3)])
def test_the_schedule_keeps_one_step_per_frame_in_the_last_pass(frames: int, warmup: int, passes: int) -> None:
    steps = step_schedule(frames, warmup, passes)
    assert len(steps) == warmup + 1 + (frames - 1) + frames * (passes - 1)
    assert steps[0].first and steps[0].frame == 0 and sum(step.first for step in steps) == 1
    assert [step.warm for step in steps] == [index <= warmup for index in range(len(steps))]
    assert all(step.frame == 0 for step in steps[: warmup + 1])
    kept = [step.frame for step in steps if step.keep]
    assert kept == list(range(frames))
    first_kept = next(index for index, step in enumerate(steps) if step.keep)
    assert all(step.keep for step in steps[first_kept:])


def test_the_c2_schedule_predicts_frame_0_with_memory_of_the_last_frame() -> None:
    steps = step_schedule(96, 10, 2)
    assert len(steps) == 202, "the trial's 202 steps per clip"
    first_kept = next(index for index, step in enumerate(steps) if step.keep)
    assert steps[first_kept - 1].frame == 95 and steps[first_kept].frame == 0
    assert not steps[first_kept].warm


def test_the_first_frame_mask_is_thresholded_and_closed() -> None:
    seed = np.zeros((60, 80), np.float32)
    seed[10:50, 10:70] = 0.9
    seed[28:32, 38:42] = 0.0
    seed[0:5, 0:5] = 0.5
    mask = close_mask(seed, 0.5, 10)
    assert mask.dtype == np.float32 and set(np.unique(mask)) == {0.0, 255.0}
    assert (mask[28:32, 38:42] == 255.0).all(), "a 4 px hole closes under a 10 px ellipse"
    assert (mask[0:5, 0:5] == 0.0).all(), "0.5 is not above the threshold"
    assert (mask[25, 15:65] == 255.0).all() and (mask[55:, :] == 0.0).all()
    assert np.array_equal(close_mask(seed, 0.5, 0), (seed > 0.5).astype(np.float32) * 255.0)


def test_the_first_frame_mask_of_the_fixture_seed_keeps_its_area() -> None:
    seed = load_seed_mask(FIXTURE_SEED, 1280, 720)
    mask = close_mask(seed, 0.5, 10)
    area, closed = int((seed > 0.5).sum()), int((mask > 0).sum())
    assert area == 89749, "the pilot's keyframe mask"
    assert area <= closed <= area * 1.05


def test_the_crop_box_widens_the_subject_and_keeps_a_minimum() -> None:
    params = BiRefNetParams()
    alphas = np.zeros((2, 720, 1280), np.float32)
    alphas[0, 300:400, 600:700] = 1.0
    alphas[1, 350:450, 650:750] = 0.5
    crop = crop_box(alphas, params)
    assert crop.side == 512, "a 150 px subject gets the 512 px minimum"
    assert (crop.x0 + crop.side // 2, crop.y0 + crop.side // 2) == (674, 374)
    alphas[0, 100:700, 100:1200] = 1.0
    wide = crop_box(alphas, params)
    assert wide.side == int(1099 * 1.28 + 48)
    assert crop_box(np.zeros((1, 720, 1280), np.float32), params) == Crop(0, 0, 1280)


def test_extract_and_paste_handle_crops_past_the_frame() -> None:
    frame = np.random.default_rng(3).random((72, 128, 3), dtype=np.float32)
    fill = np.array([0.5, 0.5, 0.5], np.float32)
    crop = Crop(-10, 40, 50)
    square = extract_square(frame, fill, crop)
    assert square.shape == (50, 50, 3)
    assert (square[:, :10] == fill).all() and (square[32:, :] == fill).all()
    assert np.array_equal(square[:32, 10:], frame[40:72, 0:40])
    pasted = paste_square(square[:, :, 0], crop, 128, 72)
    assert np.array_equal(pasted[40:72, 0:40], frame[40:72, 0:40, 0])
    assert (pasted[:40] == 0).all() and (pasted[:, 40:] == 0).all()


def test_feather_fades_only_towards_crop_edges_inside_the_frame() -> None:
    alpha = np.ones((1, 100, 200), np.float32)
    inside = feather_crop(alpha, Crop(50, -20, 120), 32)[0]
    assert inside[50, 50] == 0.0 and inside[50, 169] == 0.0
    assert inside[50, 110] == 1.0 and abs(inside[50, 66] - 16 / 32) < 1e-6
    assert (inside[0, 82:138] == 1.0).all(), "the top crop edge lies outside the frame"
    whole = feather_crop(alpha, Crop(0, -50, 200), 32)[0]
    assert (whole == 1.0).all()


def test_temporal_smoothing_is_gated_by_motion_and_keeps_the_ends() -> None:
    alpha = np.zeros((4, 1, 3), np.float32)
    alpha[:, 0, 0] = [0.0, 0.1, 0.0, 0.1]
    alpha[:, 0, 1] = [0.0, 0.9, 0.0, 0.9]
    smooth = temporal_smooth(alpha, 0.2)
    assert abs(smooth[1, 0, 0] - 0.05) < 1e-6 and abs(smooth[2, 0, 0] - 0.05) < 1e-6
    assert smooth[1, 0, 1] == 0.9, "a jump beyond the gate is motion, not flicker"
    assert np.array_equal(smooth[[0, 3]], alpha[[0, 3]])
    assert bbox_frame_indices(96, 5) == [0, 23, 47, 71, 95] and bbox_frame_indices(3, 5) == [0, 1, 2]


def test_parameters_are_parsed_by_name_and_refused_when_wrong() -> None:
    assert MatAnyone2Params.from_params({"passes": "3"}).passes == 3
    assert MatAnyone2Params().as_params()["precision"] == "fp32"
    assert BiRefNetParams.from_params({"res": "1024"}).res == 1024
    for params, cls in (
        ({"passes": "0"}, MatAnyone2Params),
        ({"passes": "two"}, MatAnyone2Params),
        ({"bf16": "1"}, MatAnyone2Params),
        ({"res": "32"}, BiRefNetParams),
        ({"seed_threshold": "1.5"}, BiRefNetParams),
    ):
        with pytest.raises(ParameterError):
            cls.from_params(params)


def test_inputs_a_source_cannot_use_are_refused_before_a_model_loads() -> None:
    with pytest.raises(SourceError, match="takes no seed mask"):
        BiRefNetHaze().run(plain_input(np.ones((72, 128), np.float32)))
    with pytest.raises(SourceError, match="is empty"):
        MatAnyone2Haze().run(plain_input(np.zeros((72, 128), np.float32)))
    with pytest.raises(ParameterError):
        MatAnyone2Haze().run(plain_input(np.ones((72, 128), np.float32), {"loops": "2"}))


def write_png(path: Path, image: np.ndarray) -> Path:
    assert cv2.imwrite(str(path), image)
    return path


def test_a_keyframe_alpha_becomes_the_seed_mask(tmp_path: Path) -> None:
    alpha = np.zeros((306, 544), np.uint8)
    alpha[100:200, 200:300] = 255
    keyframe = np.dstack([np.full((306, 544, 3), 90, np.uint8), alpha])
    seed = load_seed_mask(write_png(tmp_path / "key.png", keyframe), 128, 72)
    expected = cv2.resize(alpha, (128, 72), interpolation=cv2.INTER_AREA).astype(np.float32) / 255.0
    assert seed.shape == (72, 128) and seed.dtype == np.float32
    assert np.array_equal(seed, expected)

    same_size = np.dstack([np.zeros((72, 128, 3), np.uint16), np.full((72, 128), 65535, np.uint16)])
    assert (load_seed_mask(write_png(tmp_path / "key16.png", same_size), 128, 72) == 1.0).all()


def test_seed_masks_of_the_wrong_kind_are_refused(tmp_path: Path) -> None:
    square = np.dstack([np.zeros((100, 100, 3), np.uint8), np.full((100, 100), 255, np.uint8)])
    with pytest.raises(ParameterError, match="aspect"):
        load_seed_mask(write_png(tmp_path / "square.png", square), 128, 72)
    with pytest.raises(ParameterError, match="carries no alpha"):
        load_seed_mask(write_png(tmp_path / "rgb.png", np.zeros((72, 128, 3), np.uint8)), 128, 72)
    with pytest.raises(ParameterError, match="the clip is"):
        load_seed_mask(write_png(tmp_path / "grey.png", np.zeros((36, 64), np.uint8)), 128, 72)
    with pytest.raises(ParameterError, match="8- or 16-bit"):
        load_seed_mask(tmp_path / "absent.png", 128, 72)
