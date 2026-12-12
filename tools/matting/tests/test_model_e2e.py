"""The opt-in model test: the real models through the whole tool on the fixture clip (plan D-13, WP-T2).

Responsibility
    Runs the real alpha sources, from their vendored code and hash-checked weights, through
    ``matting matte`` to ``asset_baker plates verify``, on the first eight frames of the committed
    fixture clip, and proves that:

    - ``matanyone2_haze``, seeded by the fixture's keyframe mask, gives a plate set the baker accepts
      and that stays within a measured mean |Δα| of the committed fixture plates (which the same
      source made over all 96 frames, so its memory differs);
    - BiRefNet's frame-0 seeder marks the same subject as the keyframe's alpha (IoU);
    - ``birefnet_haze`` stays selectable and its plate set is accepted too.

    The eight frames are a lossless cut of the fixture clip, whose canonical decode the test asserts
    equal to the fixture's first eight decoded frames, so the comparison is pixel for pixel.

How it fits
    Opt-in by ``MATTING_MODEL_TESTS=1`` on the bake machine (the verifier's checklist):
    ``MATTING_MODEL_TESTS=1 tools/matting/run pytest tools/matting/tests/test_model_e2e.py``, which
    installs the model group. Without the variable the tests skip locally, and fail under
    ``CI=true``, as GPU opt-outs do; CI's light job deselects them by their marker (``-m "not
    model"``), because CI never installs torch (D-13).

Invariants
    - Real clip, real models, real weights, real baker. The bounds were measured on this machine
      (evidence §10) and are never widened to let a run pass (S-P4's spirit).
"""

from __future__ import annotations

import os
import subprocess
from pathlib import Path

import cv2
import numpy as np
import pytest

from conftest import FIXTURE_SEED, FIXTURE_SET
from matting.backdrop import fit_backdrop
from matting.cli import main
from matting.decode import decode_clip, file_sha256
from matting.model_input import DEFAULT_FFMPEG, decode_model_input
from matting.models import BIREFNET, MATANYONE2
from matting.pipeline import load_seed_mask
from matting.plates import PLATE_RECORD_FILE
from matting.sources import SourceInput
from matting.sources.birefnet_haze import BiRefNetParams, first_frame_mask

pytestmark = [pytest.mark.model, pytest.mark.baker]

OPT_IN_ENV = "MATTING_MODEL_TESTS"
"""The variable that opts in."""

FRAMES = 8
"""Frames of the fixture clip the models run on (D-13)."""

FFMPEG = "/usr/bin/ffmpeg"
"""The FFmpeg the baker's canonical decode uses, here for the lossless cut."""

THREADS = min(20, os.cpu_count() or 1)
"""CPU threads, as the trial ran."""

MATANYONE2_MEAN_DELTA_MAX = 0.001
"""Mean |Δα| (alpha in [0, 1]) between the eight-frame run and the fixture's frames 0–7: measured
0.00022 on 2026-12-11 on the canonical input (evidence §10), 0.00025 with the model-input decode
(Amendment 5, evidence §11); bound at about 4×."""

BIREFNET_SEED_IOU_MIN = 0.95
"""IoU of BiRefNet's frame-0 seed with the keyframe mask: measured 0.980 on 2026-12-11, 0.979 with the model-input decode."""

BIREFNET_MEAN_DELTA_MAX = 0.006
"""Mean |Δα| between ``birefnet_haze`` on eight frames and the fixture's MatAnyone 2 plates:
measured 0.00177 on 2026-12-11, 0.00173 with the model-input decode; bound at about 3.4× (another
model, so a looser bound)."""


@pytest.fixture(autouse=True)
def opted_in() -> None:
    """Skip unless opted in; under CI an unset opt-in fails loudly instead."""
    if os.environ.get(OPT_IN_ENV) == "1":
        return
    if os.environ.get("CI") == "true":
        pytest.fail(f"the model test runs only with {OPT_IN_ENV}=1; CI must deselect it with -m 'not model'")
    pytest.skip(f"opt-in: set {OPT_IN_ENV}=1 (bake machine, model group and weights)")


@pytest.fixture(scope="module")
def cut_clip(tmp_path_factory: pytest.TempPathFactory, fixture_clip: Path, asset_baker: Path) -> Path:
    """The fixture clip's first eight frames, cut losslessly, with the same canonical decode."""
    directory = tmp_path_factory.mktemp("cut")
    clip = directory / "aether_automaton_idle.mp4"
    command = [
        FFMPEG, "-nostdin", "-y", "-loglevel", "error", "-i", str(fixture_clip), "-frames:v", str(FRAMES),
        "-c:v", "libx264", "-qp", "0", "-preset", "ultrafast", "-pix_fmt", "yuv420p",
        "-color_range", "tv", "-colorspace", "smpte170m", "-color_primaries", "bt709",
        "-color_trc", "iec61966-2-1", "-an", str(clip),
    ]
    subprocess.run(command, check=True)
    cut = decode_clip(clip, directory / "work-cut", asset_baker).frames
    whole = decode_clip(fixture_clip, directory / "work-whole", asset_baker).frames
    assert cut.shape == (FRAMES, 720, 1280, 3)
    assert np.array_equal(cut, whole[:FRAMES]), "the lossless cut must decode to the fixture's frames"
    cut_model = decode_model_input(clip, DEFAULT_FFMPEG, FRAMES, 1280, 720).frames
    whole_model = decode_model_input(fixture_clip, DEFAULT_FFMPEG, 96, 1280, 720).frames
    assert np.array_equal(cut_model, whole_model[:FRAMES]), "and to the fixture's model-input frames"
    return clip


def matte(tmp_path: Path, repo: Path, clip: Path, baker: Path, source: str, seed: Path | None) -> Path:
    arguments = [
        "matte", "--clip", str(clip), "--source", source,
        "--plates-root", str(tmp_path / "plates"), "--work", str(tmp_path / "work"),
        "--assets", str(repo / "assets"), "--asset-baker", str(baker), "--threads", str(THREADS),
    ]
    arguments += ["--seed-mask", str(seed)] if seed else []
    assert main(arguments) == 0
    (plate_set,) = (tmp_path / "plates" / clip.stem).iterdir()
    return plate_set


def read_planes(plate_set: Path) -> np.ndarray:
    files = sorted((plate_set / "alpha").iterdir())
    return np.stack([cv2.imread(str(path), cv2.IMREAD_UNCHANGED) for path in files])


def mean_delta(planes: np.ndarray, fixture_alpha: np.ndarray) -> float:
    difference = np.abs(planes.astype(np.int16) - fixture_alpha[:FRAMES].astype(np.int16))
    return float(difference.mean()) / 255.0


def test_matanyone2_on_eight_frames_is_accepted_and_matches_the_fixture(
    tmp_path: Path, repo: Path, cut_clip: Path, asset_baker: Path, fixture_alpha: np.ndarray,
    capsys: pytest.CaptureFixture[str],
) -> None:
    plate_set = matte(tmp_path, repo, cut_clip, asset_baker, "matanyone2_haze", FIXTURE_SEED)
    assert "Every check passes." in capsys.readouterr().out
    record = (plate_set / PLATE_RECORD_FILE).read_text("utf-8")
    assert f'seed_mask_sha256: Some("{file_sha256(FIXTURE_SEED)}")' in record
    assert f'weights_sha256: "{MATANYONE2.weights_sha256}"' in record
    assert BIREFNET.id not in record, "a keyframe seed runs no BiRefNet"
    assert '"source.seed": "keyframe"' in record and '"source.passes": "2"' in record
    assert '"torch": "2.15.0+cpu"' in record
    delta = mean_delta(read_planes(plate_set), fixture_alpha)
    print(f"matanyone2_haze, 8 frames vs fixture {FIXTURE_SET}: mean |Δα| {delta:.5f}")
    assert delta <= MATANYONE2_MEAN_DELTA_MAX


def test_birefnet_seeds_the_fixture_like_its_keyframe(
    tmp_path: Path, fixture_clip: Path, asset_baker: Path
) -> None:
    frames = decode_clip(fixture_clip, tmp_path / "work", asset_baker).frames
    count, height, width, _ = frames.shape
    model_frames = decode_model_input(fixture_clip, DEFAULT_FFMPEG, count, width, height).frames
    source_input = SourceInput(frames, model_frames, fit_backdrop(frames), {}, None, THREADS)
    seeded = first_frame_mask(source_input, BiRefNetParams())
    keyframe = load_seed_mask(FIXTURE_SEED, 1280, 720) > 0.5
    iou = float((seeded & keyframe).sum() / (seeded | keyframe).sum())
    print(f"BiRefNet frame-0 seed vs keyframe mask: IoU {iou:.4f}")
    assert iou >= BIREFNET_SEED_IOU_MIN


def test_birefnet_haze_stays_selectable_and_is_accepted(
    tmp_path: Path, repo: Path, cut_clip: Path, asset_baker: Path, fixture_alpha: np.ndarray,
    capsys: pytest.CaptureFixture[str],
) -> None:
    plate_set = matte(tmp_path, repo, cut_clip, asset_baker, "birefnet_haze", None)
    assert "Every check passes." in capsys.readouterr().out
    record = (plate_set / PLATE_RECORD_FILE).read_text("utf-8")
    assert f'weights_sha256: "{BIREFNET.weights_sha256}"' in record and "seed_mask_sha256: None" in record
    delta = mean_delta(read_planes(plate_set), fixture_alpha)
    print(f"birefnet_haze, 8 frames vs fixture {FIXTURE_SET}: mean |Δα| {delta:.5f}")
    assert delta <= BIREFNET_MEAN_DELTA_MAX
