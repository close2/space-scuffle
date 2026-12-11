"""The production alpha source ``matanyone2_haze``: MatAnyone 2, twice round the loop (plan §A3.9, WP-T2).

Responsibility
    Runs MatAnyone 2 (the vendored code of ``pq-yang/MatAnyone2`` at ``0079197a``, pinned in
    ``models.MATANYONE2``) over the model-input frames (FFmpeg's spline decode to rgb48 on the
    canonical grid, ``SourceInput.model_frames``, read as ``value / 65535`` float32, as the trial
    read them; Amendment 5) and returns its alpha as the subject alpha.
    This is the trial's variant C2 (``~/scratch/video-qa/matanyone2/scripts/ma2_run.py``,
    ``REPORT.md`` §3 and §6), ported unchanged:

    1. **The first-frame mask.** The keyframe's real alpha when the hand-in has one (the pipeline's
       seed mask, recorded as ``seed_mask_sha256``); otherwise BiRefNet's frame-0 alpha
       (``birefnet_haze.first_frame_mask``). Either is thresholded at 0.5, then closed: dilated and
       eroded by an ellipse of ``mask_close_px``, as the repository's ``gen_dilate`` and
       ``gen_erosion`` do with equal bounds.
    2. **Warm-up.** The mask is given on frame 0, and the model predicts frame 0 ``warmup`` more
       times with ``first_frame_pred``.
    3. **Two passes.** The model then runs frames 1 … n−1, and again 0 … n−1 for every further pass.
       Only the last pass is kept, so frame 0 is predicted with memory of frame n−1. The clips loop;
       the second pass removes the trial's first-frame veil (REPORT.md §5).
    4. **Precision.** fp32 at the clip's full size: the trial measured bf16 changing 0.16 % of the
       pixels by more than 0.05, so bf16 is not used.

How it fits
    ``sources.REGISTRY`` builds ``MatAnyone2Haze``. The frame (``pipeline``) adds the haze, the
    choke and the plates, as for every source. ``step_schedule`` and ``close_mask`` are NumPy only
    and tested without torch; the model is loaded only in ``run``.

Invariants
    - The vendored code and the weights are checked against their pins before either is used;
      the weights load with ``torch.load(weights_only=True)`` (tensors only), and the ResNet
      backbone is built without its ImageNet download (``pretrained_resnet=False``), because the
      checkpoint overwrites it (the trial checked the output is bit-identical).
    - An empty first-frame mask is refused: the model would track nothing.
    - Output is ``(frames, height, width)`` float32 in [0, 1].
"""

from __future__ import annotations

import sys
import time
from collections.abc import Mapping
from dataclasses import dataclass

import cv2
import numpy as np

from matting.errors import ParameterError, SourceError
from matting.model_input import SAMPLE_MAX
from matting.models import (
    BIREFNET,
    MATANYONE2,
    import_torch,
    library_versions,
    load_vendored,
    verified_weights,
)
from matting.sources import ModelRecord, SourceInput, SourceOutput
from matting.sources.birefnet_haze import BiRefNetParams, first_frame_mask

SOURCE_ID = "matanyone2_haze"
"""The registry id of this source."""

CONFIG_NAME = "eval_matanyone_config"
"""The vendored repository's inference configuration (``matanyone2/config/``)."""

LIBRARIES = ("torch", "torchvision", "hydra-core", "omegaconf")
"""Distributions this source runs, listed in the record's ``host.libraries``."""

SEED_KEYFRAME = "keyframe"
"""The ``seed`` parameter's value when the hand-in's keyframe alpha seeds the first frame."""

SEED_BIREFNET = "birefnet_frame0"
"""The ``seed`` parameter's value when BiRefNet's frame-0 alpha seeds the first frame."""


@dataclass(frozen=True)
class MatAnyone2Params:
    """The parameters of the C2 loop, the trial's values as defaults.

    Attributes:
        warmup: extra predictions of frame 0 after the mask is given.
        passes: passes round the clip; only the last is kept.
        mask_close_px: the ellipse's size for the first-frame mask's dilation and erosion.
        seed_threshold: the seed alpha above which a pixel is subject.
        progress_every: steps between progress lines on standard error.
    """

    warmup: int = 10
    passes: int = 2
    mask_close_px: int = 10
    seed_threshold: float = 0.5
    progress_every: int = 12

    @classmethod
    def from_params(cls, params: Mapping[str, str]) -> MatAnyone2Params:
        """Read the source's ``--source-param`` values over the defaults.

        Raises:
            ParameterError: for an unknown name or a value of the wrong type or range.
        """
        defaults = cls()
        values: dict[str, int | float] = {}
        for name, text in params.items():
            if not hasattr(defaults, name):
                raise ParameterError(f"{SOURCE_ID} has no parameter '{name}'")
            kind = type(getattr(defaults, name))
            try:
                values[name] = kind(text)
            except ValueError as error:
                raise ParameterError(f"{SOURCE_ID}: '{name}={text}' is not a {kind.__name__}") from error
        result = cls(**values)
        if result.warmup < 0 or result.passes < 1 or result.mask_close_px < 0 or result.progress_every < 1:
            raise ParameterError(f"{SOURCE_ID}: warmup ≥ 0, passes ≥ 1, mask_close_px ≥ 0 required: {result}")
        if not 0.0 <= result.seed_threshold < 1.0:
            raise ParameterError(f"{SOURCE_ID}: seed_threshold {result.seed_threshold} is outside [0, 1)")
        return result

    def as_params(self) -> dict[str, str]:
        """The parameters that shape the alpha, as text, for the record."""
        return {
            "warmup": str(self.warmup),
            "passes": str(self.passes),
            "mask_close_px": str(self.mask_close_px),
            "seed_threshold": str(self.seed_threshold),
            "precision": "fp32",
        }


@dataclass(frozen=True)
class Step:
    """One model step of the loop.

    Attributes:
        frame: the frame it predicts.
        first: the very first step, which also gives the mask.
        warm: a warm-up step (``first_frame_pred``), the first step included.
        keep: its prediction is the output of ``frame`` (the last pass).
    """

    frame: int
    first: bool
    warm: bool
    keep: bool


def step_schedule(frames: int, warmup: int, passes: int) -> list[Step]:
    """The trial's step order: frame 0 ``warmup + 1`` times, frames 1 … n−1, then 0 … n−1 per extra pass.

    Exactly one step per frame is kept, all in the last pass.
    """
    order = [0] * (warmup + 1) + list(range(1, frames)) + list(range(frames)) * (passes - 1)
    first_kept = warmup + (passes - 1) * frames
    return [
        Step(frame=frame, first=index == 0, warm=index <= warmup, keep=index >= first_kept)
        for index, frame in enumerate(order)
    ]


def close_mask(seed: np.ndarray, threshold: float, close_px: int) -> np.ndarray:
    """The first-frame mask: ``seed > threshold``, dilated then eroded by an ellipse of ``close_px``.

    Returns:
        ``(h, w)`` float32 of 0 and 255, the values the model's mask step receives in the trial.
    """
    mask = (seed > threshold).astype(np.float32)
    if close_px == 0:
        return mask * 255.0
    kernel = cv2.getStructuringElement(cv2.MORPH_ELLIPSE, (close_px, close_px))
    dilated = cv2.dilate(mask, kernel) * 255.0
    return (cv2.erode((dilated == 255.0).astype(np.float32), kernel) * 255.0).astype(np.float32)


def _load_processor(threads: int):
    """MatAnyone 2's inference core on the CPU, from the vendored code and verified weights."""
    torch = import_torch(threads)
    weights = verified_weights(MATANYONE2)
    root = load_vendored(MATANYONE2)
    from hydra import compose, initialize_config_dir
    from matanyone2.inference.inference_core import InferenceCore
    from matanyone2.model.matanyone2 import MatAnyone2
    from omegaconf import open_dict

    config_dir = root / "matanyone2" / "config"
    with initialize_config_dir(version_base="1.3.2", config_dir=str(config_dir), job_name="matting"):
        config = compose(config_name=CONFIG_NAME)
    with open_dict(config):
        config["weights"] = str(weights)
        config.model["pretrained_resnet"] = False
    network = MatAnyone2(config, single_object=True).to("cpu").eval()
    network.load_weights(torch.load(str(weights), map_location="cpu", weights_only=True))
    return torch, InferenceCore(network, cfg=network.cfg, device=torch.device("cpu"))


def _seed(source_input: SourceInput, params: MatAnyone2Params) -> tuple[np.ndarray, str, tuple[ModelRecord, ...]]:
    """The seed alpha, how it was made, and the models that made it."""
    if source_input.seed_mask is not None:
        return source_input.seed_mask, SEED_KEYFRAME, ()
    seeder = BiRefNetParams(seed_threshold=params.seed_threshold)
    mask = first_frame_mask(source_input, seeder).astype(np.float32)
    return mask, SEED_BIREFNET, (BIREFNET.record(),)


class MatAnyone2Haze:
    """The alpha source ``matanyone2_haze``."""

    id = SOURCE_ID

    def run(self, source_input: SourceInput) -> SourceOutput:
        """Compute the subject alpha of every frame with the C2 loop.

        Raises:
            ParameterError: for a bad ``--source-param``.
            SourceError: when the first-frame mask is empty.
            ModelError: when the vendored code, the weights or torch are missing or differ.
        """
        params = MatAnyone2Params.from_params(source_input.params)
        frames = source_input.model_frames
        count, height, width, _ = frames.shape
        seed, seed_kind, seed_models = _seed(source_input, params)
        mask = close_mask(seed, params.seed_threshold, params.mask_close_px)
        if not mask.any():
            raise SourceError(f"{SOURCE_ID}: the first-frame mask ({seed_kind}) is empty")
        torch, processor = _load_processor(source_input.threads)
        mask_tensor = torch.from_numpy(mask)
        out = np.zeros((count, height, width), np.float32)
        schedule = step_schedule(count, params.warmup, params.passes)
        started = time.monotonic()
        with torch.inference_mode():
            for index, step in enumerate(schedule):
                image = torch.from_numpy(frames[step.frame].astype(np.float32) / float(SAMPLE_MAX)).permute(2, 0, 1)
                if step.first:
                    processor.step(image, mask_tensor, objects=[1])
                prediction = processor.step(image, first_frame_pred=True) if step.warm else processor.step(image)
                if step.keep:
                    alpha = processor.output_prob_to_mask(prediction).float().numpy()
                    out[step.frame] = np.clip(alpha, 0.0, 1.0)
                if index % params.progress_every == 0:
                    rate = (time.monotonic() - started) / (index + 1)
                    print(f"{SOURCE_ID}: step {index}/{len(schedule)}, {rate:.2f} s/step", file=sys.stderr, flush=True)
        recorded = params.as_params()
        recorded["seed"] = seed_kind
        recorded["seed_area_px"] = str(int((mask > 0).sum()))
        recorded["steps"] = str(len(schedule))
        libraries = library_versions(LIBRARIES + (("transformers", "timm") if seed_models else ()))
        return SourceOutput(
            subject=out,
            models=(MATANYONE2.record(), *seed_models),
            params=recorded,
            libraries=libraries,
        )
