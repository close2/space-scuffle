"""The alpha source ``birefnet_haze`` and the first-frame seeder of ``matanyone2_haze`` (plan D-3, §A3.9).

Responsibility
    Runs BiRefNet-matting (the vendored code of ``ZhengPeng7/BiRefNet-matting`` at ``eccde0a8``,
    pinned in ``models.BIREFNET``) on the model-input frames (FFmpeg's spline decode to rgb48 on
    the canonical grid, ``SourceInput.model_frames``, Amendment 5), as the pilot's pipeline did
    (``matting_v3/pipeline.py``, steps 3 and 4 of the grey pilot):

    1. **Crop.** The model runs on five frames spread over the clip, each letterboxed to a square
       of the frame's width; the subject's box over those, widened by a margin, gives one square
       crop for the whole clip (``crop_box``).
    2. **Model.** Each frame's crop, padded with the backdrop colour where it leaves the frame, is
       resized to ``res``² and matted; the alpha is resized back and pasted into the frame.
    3. **Feather.** The alpha fades to 0 over ``feather_px`` towards crop edges inside the frame,
       so an effect that reaches past the crop does not end in a hard line (the haze takes over).
    4. **Smoothing.** A 3-tap temporal filter, gated by motion (``temporal_smooth``).

    ``first_frame_mask`` is the seeder: the crop of step 1 and the model on frame 0, before the
    feather and the smoothing, above 0.5, as the MatAnyone 2 trial made its masks
    (``scripts/make_mask.py``).

How it fits
    ``sources.REGISTRY`` builds ``BiRefNetHaze`` for ``--source birefnet_haze``;
    ``matanyone2_haze`` calls ``first_frame_mask`` when the hand-in has no keyframe alpha. The
    crop, paste, feather and smoothing helpers are NumPy only and tested without torch; the model
    is loaded only by ``BiRefNetModel``.

Invariants
    - The vendored code and the weights are checked against their pins before either is used
      (``models.load_vendored``, ``models.verified_weights``); the code is never fetched.
    - The source takes no seed mask: it would be recorded but not used, so one is refused.
    - Output is ``(frames, height, width)`` float32 in [0, 1].
"""

from __future__ import annotations

import sys
import time
from collections.abc import Mapping
from dataclasses import dataclass

import cv2
import numpy as np

from matting.colour import linear_to_srgb
from matting.errors import ParameterError, SourceError
from matting.model_input import SAMPLE_MAX
from matting.models import BIREFNET, import_torch, library_versions, load_vendored, verified_weights
from matting.sources import SourceInput, SourceOutput

SOURCE_ID = "birefnet_haze"
"""The registry id of this source."""

IMAGENET_MEAN = (0.485, 0.456, 0.406)
"""The per-channel mean BiRefNet's input is normalised with (sRGB in [0, 1])."""

IMAGENET_STD = (0.229, 0.224, 0.225)
"""The per-channel standard deviation BiRefNet's input is normalised with."""

LIBRARIES = ("torch", "torchvision", "transformers", "timm", "kornia", "einops", "safetensors")
"""Distributions this source runs, listed in the record's ``host.libraries``."""


@dataclass(frozen=True)
class BiRefNetParams:
    """The parameters of BiRefNet's subject alpha, the pilot's values as defaults.

    Attributes:
        res: the model's square input size in pixels.
        crop_margin: the margin added on each side of the subject's box, as a share of its side.
        crop_pad_px: pixels added to the crop's side after the margin.
        crop_min_px: the crop's smallest side in pixels.
        bbox_frames: frames, spread evenly over the clip, the crop is measured on.
        bbox_alpha: the alpha above which a pixel counts towards the subject's box.
        feather_px: pixels over which the alpha fades towards crop edges inside the frame.
        smooth_gate: the temporal smoothing applies where both neighbours differ by less than this.
        seed_threshold: the frame-0 alpha above which the seeder marks the subject.
    """

    res: int = 768
    crop_margin: float = 0.14
    crop_pad_px: int = 48
    crop_min_px: int = 512
    bbox_frames: int = 5
    bbox_alpha: float = 0.1
    feather_px: int = 32
    smooth_gate: float = 0.2
    seed_threshold: float = 0.5

    @classmethod
    def from_params(cls, params: Mapping[str, str]) -> BiRefNetParams:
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
        result.validate()
        return result

    def validate(self) -> None:
        """Raises ``ParameterError`` for a value outside its range."""
        if self.res < 64 or self.crop_min_px < 64 or self.bbox_frames < 1 or self.feather_px < 1:
            raise ParameterError(f"{SOURCE_ID}: res, crop_min_px, bbox_frames or feather_px is too small: {self}")
        for name in ("crop_margin", "bbox_alpha", "smooth_gate", "seed_threshold"):
            value = getattr(self, name)
            if not 0.0 <= value < 1.0:
                raise ParameterError(f"{SOURCE_ID}: {name} {value} is outside [0, 1)")

    def as_params(self) -> dict[str, str]:
        """Every parameter as text, for the record."""
        return {name: str(value) for name, value in self.__dict__.items()}


@dataclass(frozen=True)
class Crop:
    """A square crop in frame pixels; it may extend past the frame.

    Attributes:
        x0: left edge.
        y0: top edge.
        side: side length.
    """

    x0: int
    y0: int
    side: int


def crop_box(alphas: np.ndarray, params: BiRefNetParams) -> Crop:
    """The square crop around every pixel above ``bbox_alpha`` in any of ``alphas``.

    Args:
        alphas: ``(k, h, w)`` model alpha of the frames the box is measured on.
        params: the margins and the smallest side.

    Returns:
        The crop centred on the subject's box; a square of the frame's width at the top left when
        no pixel qualifies, as in the pilot.
    """
    width = alphas.shape[2]
    ys, xs = np.nonzero(np.max(alphas, axis=0) > params.bbox_alpha)
    if len(xs) == 0:
        return Crop(0, 0, width)
    x0, x1, y0, y1 = int(xs.min()), int(xs.max()), int(ys.min()), int(ys.max())
    side = int(max(x1 - x0, y1 - y0) * (1 + 2 * params.crop_margin) + params.crop_pad_px)
    side = max(side, params.crop_min_px)
    centre_x, centre_y = (x0 + x1) // 2, (y0 + y1) // 2
    return Crop(centre_x - side // 2, centre_y - side // 2, side)


def extract_square(frame: np.ndarray, fill: np.ndarray, crop: Crop) -> np.ndarray:
    """The crop of ``frame`` (float32 sRGB), ``fill`` wherever the crop leaves the frame."""
    height, width = frame.shape[:2]
    out = np.empty((crop.side, crop.side, 3), np.float32)
    out[:] = fill
    sx0, sy0 = max(crop.x0, 0), max(crop.y0, 0)
    sx1, sy1 = min(crop.x0 + crop.side, width), min(crop.y0 + crop.side, height)
    out[sy0 - crop.y0 : sy1 - crop.y0, sx0 - crop.x0 : sx1 - crop.x0] = frame[sy0:sy1, sx0:sx1]
    return out


def paste_square(alpha: np.ndarray, crop: Crop, width: int, height: int) -> np.ndarray:
    """A crop's alpha placed into a ``(height, width)`` frame of zeros."""
    out = np.zeros((height, width), np.float32)
    sx0, sy0 = max(crop.x0, 0), max(crop.y0, 0)
    sx1, sy1 = min(crop.x0 + crop.side, width), min(crop.y0 + crop.side, height)
    out[sy0:sy1, sx0:sx1] = alpha[sy0 - crop.y0 : sy1 - crop.y0, sx0 - crop.x0 : sx1 - crop.x0]
    return out


def feather_crop(alpha: np.ndarray, crop: Crop, feather_px: int) -> np.ndarray:
    """Fade ``(n, h, w)`` alpha to 0 towards the crop edges that lie inside the frame."""
    _, height, width = alpha.shape
    xx, yy = np.arange(width)[None, :], np.arange(height)[:, None]
    distance = np.full((height, width), np.inf, np.float32)
    if crop.x0 > 0:
        distance = np.minimum(distance, xx - crop.x0)
    if crop.x0 + crop.side < width:
        distance = np.minimum(distance, crop.x0 + crop.side - 1 - xx)
    if crop.y0 > 0:
        distance = np.minimum(distance, yy - crop.y0)
    if crop.y0 + crop.side < height:
        distance = np.minimum(distance, crop.y0 + crop.side - 1 - yy)
    return (alpha * np.clip(distance / feather_px, 0.0, 1.0)[None]).astype(np.float32)


def temporal_smooth(alpha: np.ndarray, gate: float) -> np.ndarray:
    """The 3-tap filter (¼, ½, ¼) over time where both neighbours differ by less than ``gate``.

    The first and last frames are kept: the pilot's filter does not wrap round the loop.
    """
    out = alpha.copy()
    for index in range(1, len(alpha) - 1):
        previous, current, following = alpha[index - 1], alpha[index], alpha[index + 1]
        steady = (np.abs(previous - current) < gate) & (np.abs(following - current) < gate)
        out[index] = np.where(steady, 0.25 * previous + 0.5 * current + 0.25 * following, current)
    return out


def bbox_frame_indices(frames: int, count: int) -> list[int]:
    """The frames the crop is measured on: ``count`` spread evenly, first and last included."""
    return sorted({int(i) for i in np.linspace(0, frames - 1, count).astype(int)})


def backdrop_fill(source_input: SourceInput) -> np.ndarray:
    """The backdrop's mean centre colour as float32 sRGB, the crop's padding."""
    return linear_to_srgb(source_input.backdrop.mean_centre_linear()).astype(np.float32)


class BiRefNetModel:
    """BiRefNet-matting on the CPU, from the vendored code and the verified weights.

    Attributes:
        res: the square input size.
    """

    def __init__(self, res: int, threads: int) -> None:
        torch = import_torch(threads)
        weights = verified_weights(BIREFNET)
        load_vendored(BIREFNET)
        from birefnet_matting.BiRefNet_config import BiRefNetConfig
        from birefnet_matting.birefnet import BiRefNet
        from safetensors.torch import load_file

        model = BiRefNet(config=BiRefNetConfig(bb_pretrained=False))
        model.load_state_dict(load_file(str(weights)), strict=True)
        self._torch = torch
        self._model = model.eval().float()
        self._mean = torch.tensor(IMAGENET_MEAN)[:, None, None]
        self._std = torch.tensor(IMAGENET_STD)[:, None, None]
        self.res = res

    def __call__(self, image: np.ndarray) -> np.ndarray:
        """The alpha of one ``(h, w, 3)`` float32 sRGB image, ``(h, w)`` float32 in [0, 1]."""
        torch = self._torch
        height, width = image.shape[:2]
        interpolation = cv2.INTER_AREA if height > self.res else cv2.INTER_CUBIC
        resized = cv2.resize(image, (self.res, self.res), interpolation=interpolation)
        tensor = (torch.from_numpy(resized).permute(2, 0, 1) - self._mean) / self._std
        with torch.inference_mode():
            prediction = self._model(tensor[None].float())[-1].sigmoid()[0, 0].numpy()
        back = cv2.resize(prediction, (width, height), interpolation=cv2.INTER_CUBIC)
        return np.clip(back, 0.0, 1.0).astype(np.float32)


def measure_crop(model: BiRefNetModel, frames: np.ndarray, fill: np.ndarray, params: BiRefNetParams) -> Crop:
    """The clip's crop: the model on ``bbox_frames`` frames letterboxed to squares of their width."""
    count, height, width, _ = frames.shape
    letterbox = Crop(0, (height - width) // 2, width)
    alphas = [
        paste_square(model(extract_square(as_float(frames[index]), fill, letterbox)), letterbox, width, height)
        for index in bbox_frame_indices(count, params.bbox_frames)
    ]
    return crop_box(np.stack(alphas), params)


def as_float(frame: np.ndarray) -> np.ndarray:
    """A uint16 model-input frame as float32 in [0, 1] (``value / 65535``, as the pilot read it)."""
    return frame.astype(np.float32) / float(SAMPLE_MAX)


def first_frame_mask(source_input: SourceInput, params: BiRefNetParams) -> np.ndarray:
    """The seeder: BiRefNet's frame-0 alpha (before feather and smoothing) above ``seed_threshold``.

    Returns:
        ``(h, w)`` bool.
    """
    frames = source_input.model_frames
    _, height, width, _ = frames.shape
    model = BiRefNetModel(params.res, source_input.threads)
    fill = backdrop_fill(source_input)
    crop = measure_crop(model, frames, fill, params)
    alpha = paste_square(model(extract_square(as_float(frames[0]), fill, crop)), crop, width, height)
    return alpha > params.seed_threshold


class BiRefNetHaze:
    """The alpha source ``birefnet_haze``: BiRefNet's per-frame alpha, feathered and smoothed."""

    id = SOURCE_ID

    def run(self, source_input: SourceInput) -> SourceOutput:
        """Compute the subject alpha of every frame.

        Raises:
            SourceError: when a seed mask is given (this source cannot use one).
            ParameterError: for a bad ``--source-param``.
            ModelError: when the vendored code, the weights or torch are missing or differ.
        """
        if source_input.seed_mask is not None:
            raise SourceError(f"{SOURCE_ID} takes no seed mask; use matanyone2_haze for a keyframe's alpha")
        params = BiRefNetParams.from_params(source_input.params)
        frames = source_input.model_frames
        count, height, width, _ = frames.shape
        model = BiRefNetModel(params.res, source_input.threads)
        fill = backdrop_fill(source_input)
        crop = measure_crop(model, frames, fill, params)
        alpha = np.zeros((count, height, width), np.float32)
        started = time.monotonic()
        for index in range(count):
            alpha[index] = paste_square(model(extract_square(as_float(frames[index]), fill, crop)), crop, width, height)
            if index % 12 == 0:
                rate = (time.monotonic() - started) / (index + 1)
                print(f"{SOURCE_ID}: frame {index}/{count}, {rate:.2f} s/frame", file=sys.stderr, flush=True)
        alpha = temporal_smooth(feather_crop(alpha, crop, params.feather_px), params.smooth_gate)
        recorded = params.as_params()
        recorded["crop"] = f"{crop.x0},{crop.y0},{crop.side}"
        return SourceOutput(
            subject=np.clip(alpha, 0.0, 1.0).astype(np.float32),
            models=(BIREFNET.record(),),
            params=recorded,
            libraries=library_versions(LIBRARIES),
        )
