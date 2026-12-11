"""The model-free part of the alpha: haze, the combination with the subject alpha, and the choke.

Responsibility
    Given the canonical frames, the fitted backdrop and an alpha source's subject alpha,
    ``compose_alpha`` produces the final alpha plates (8-bit, one plane per frame):

    1. **Haze** (``haze_raw``): per pixel, the minimum alpha that explains the colour ``C`` as the
       known backdrop ``B`` plus *some* foreground colour in [0, 1]³ in linear light, gated by a soft
       ramp of the OKLab distance above the noise floor. Smoke, sparks and glow become soft alpha.
    2. **Connectivity** (``filter_haze``): only haze components that touch the subject (dilated by
       ``reach_px``) or the haze kept in the previous frame survive, so drifting smoke is tracked and
       backdrop noise far from anything is dropped. The clips loop, so the forward pass runs
       ``passes`` times round the loop.
    3. **Combination** (``combine_frame``): near the subject's outline the subject alpha is
       authoritative (haze fades in from ``edge_lo`` to ``edge_hi`` pixels outside it); weak haze is
       dropped; ``α = max(subject, haze)``; on a coloured backdrop only, backdrop-coloured pixels the
       source called solid are opened (``holes``).
    4. **Choke** (``choke``): a fractional erosion by ``choke_px`` pixels, then quantisation to bytes.

How it fits
    Ported from the pilot's ``pipeline.py`` (steps 4 and 5 without the colour, which the baker
    computes: owner decision O-3). ``pipeline`` calls ``compose_alpha`` between the alpha source and
    the plate writer; every alpha source's output passes through it (D-3).

Invariants
    - Alpha is float32 in [0, 1] until ``quantise``; plates are ``round(255·α)``.
    - Values below ``min_alpha`` become exactly 0, before and after the choke.
    - ``AlphaParams.resolve`` fixes every automatic choice from the backdrop's chroma, and the
      resolved values are what ``plates.ron`` records.
"""

from __future__ import annotations

from dataclasses import dataclass

import cv2
import numpy as np
from scipy import ndimage

from matting.backdrop import Backdrop
from matting.colour import oklab_distance, smoothstep, srgb8_to_linear
from matting.errors import ParameterError

CHROMATIC_BACKDROP_CHROMA = 0.05
"""OKLab chroma above which a backdrop counts as coloured (a key colour), not neutral grey."""

HOLES_CHOICES = ("auto", "on", "off")
"""Accepted values of ``AlphaParams.holes``."""


@dataclass(frozen=True)
class HazeParams:
    """Parameters of the haze pass, with the pilot's values as defaults.

    Attributes:
        enabled: whether haze is added at all.
        margin: OKLab distance above the noise floor where the gate starts opening.
        ramp: OKLab distance over which the gate opens fully.
        reach_px: haze components must touch the subject dilated by this many pixels.
        passes: forward passes round the loop for the connectivity tracking.
        component_threshold: haze above this value forms the components that are tracked.
        track_px: the previous frame's kept haze is dilated by this many pixels as a seed.
        gate_blur_sigma: Gaussian sigma of the OKLab distance before the gate, in pixels.
        output_blur_sigma: Gaussian sigma of the gated haze, in pixels.
        min_haze: haze below this is dropped before the combination.
        edge: pixels outside the subject outline over which haze fades in, ``(lo, hi)``; ``None``
            chooses ``(2, 6)`` on a coloured backdrop (spill-lit rims) and ``(0, 0)`` on grey (the
            minimum alpha restores dark ink outlines the model softens).
    """

    enabled: bool = True
    margin: float = 0.012
    ramp: float = 0.05
    reach_px: int = 40
    passes: int = 2
    component_threshold: float = 0.04
    track_px: int = 4
    gate_blur_sigma: float = 1.0
    output_blur_sigma: float = 0.7
    min_haze: float = 0.03
    edge: tuple[float, float] | None = None


@dataclass(frozen=True)
class AlphaParams:
    """Parameters of the whole alpha composition, as the command line gives them.

    Attributes:
        haze: the haze pass.
        choke_px: erosion of the final alpha in pixels; ``None`` chooses 1.0 on a coloured
            backdrop and 0.5 on grey, as the pilot did.
        holes: ``"on"``, ``"off"`` or ``"auto"`` (on only for a coloured backdrop: on grey, grey
            metal would be punched out).
        subject_threshold: subject alpha above this counts as the solid subject.
        min_alpha: alpha below this becomes 0.
    """

    haze: HazeParams = HazeParams()
    choke_px: float | None = None
    holes: str = "auto"
    subject_threshold: float = 0.5
    min_alpha: float = 0.01

    def resolve(self, backdrop: Backdrop) -> ResolvedAlpha:
        """Fix every automatic choice from the backdrop's chroma and check every range.

        Raises:
            ParameterError: naming the first bad value.
        """
        chromatic = backdrop.chroma() > CHROMATIC_BACKDROP_CHROMA
        if self.holes not in HOLES_CHOICES:
            raise ParameterError(f"holes '{self.holes}' must be one of {HOLES_CHOICES}")
        haze = self.haze
        edge = haze.edge if haze.edge is not None else ((2.0, 6.0) if chromatic else (0.0, 0.0))
        resolved = ResolvedAlpha(
            haze=haze,
            edge_lo=float(edge[0]),
            edge_hi=float(edge[1]),
            choke_px=self.choke_px if self.choke_px is not None else (1.0 if chromatic else 0.5),
            holes=self.holes == "on" or (self.holes == "auto" and chromatic),
            subject_threshold=self.subject_threshold,
            min_alpha=self.min_alpha,
            gate_start=backdrop.noise_floor + haze.margin,
            gate_end=backdrop.noise_floor + haze.margin + haze.ramp,
        )
        resolved.validate()
        return resolved


@dataclass(frozen=True)
class ResolvedAlpha:
    """The alpha parameters with every automatic choice fixed for one clip.

    Attributes:
        haze: the haze pass.
        edge_lo: haze fade-in start outside the outline, pixels.
        edge_hi: haze fade-in end outside the outline, pixels.
        choke_px: erosion in pixels.
        holes: whether backdrop-coloured solid pixels are opened.
        subject_threshold: subject alpha above this is the solid subject.
        min_alpha: alpha below this becomes 0.
        gate_start: OKLab distance where the haze gate starts (noise floor + margin).
        gate_end: OKLab distance where the haze gate is fully open.
    """

    haze: HazeParams
    edge_lo: float
    edge_hi: float
    choke_px: float
    holes: bool
    subject_threshold: float
    min_alpha: float
    gate_start: float
    gate_end: float

    def validate(self) -> None:
        """Refuse values outside their ranges.

        Raises:
            ParameterError: naming the first bad value.
        """
        haze = self.haze
        checks = [
            (0.0 <= self.choke_px <= 8.0, f"choke_px {self.choke_px} must be in [0, 8]"),
            (0.0 <= self.edge_lo <= self.edge_hi, "haze edge must satisfy 0 ≤ lo ≤ hi"),
            (0.0 < self.subject_threshold < 1.0, "subject_threshold must be in (0, 1)"),
            (0.0 <= self.min_alpha < 1.0, "min_alpha must be in [0, 1)"),
            (haze.margin >= 0.0 and haze.ramp > 0.0, "haze margin must be ≥ 0, ramp > 0"),
            (haze.reach_px >= 0 and haze.track_px >= 0, "haze reach and track must be ≥ 0"),
            (haze.passes >= 1, "haze passes must be ≥ 1"),
            (0.0 < haze.component_threshold < 1.0, "haze component threshold must be in (0, 1)"),
            (0.0 <= haze.min_haze < 1.0, "min_haze must be in [0, 1)"),
            (haze.gate_blur_sigma > 0 and haze.output_blur_sigma > 0, "blur sigmas must be > 0"),
        ]
        for ok, message in checks:
            if not ok:
                raise ParameterError(message)

    def as_params(self) -> dict[str, str]:
        """The parameters as ``plates.ron`` records them, name → text."""
        haze = self.haze
        return {
            "haze": str(haze.enabled).lower(),
            "haze.margin": repr(haze.margin),
            "haze.ramp": repr(haze.ramp),
            "haze.reach_px": str(haze.reach_px),
            "haze.passes": str(haze.passes),
            "haze.component_threshold": repr(haze.component_threshold),
            "haze.track_px": str(haze.track_px),
            "haze.gate_blur_sigma": repr(haze.gate_blur_sigma),
            "haze.output_blur_sigma": repr(haze.output_blur_sigma),
            "haze.min_haze": repr(haze.min_haze),
            "haze.edge_lo": repr(self.edge_lo),
            "haze.edge_hi": repr(self.edge_hi),
            "choke_px": repr(self.choke_px),
            "holes": str(self.holes).lower(),
            "subject_threshold": repr(self.subject_threshold),
            "min_alpha": repr(self.min_alpha),
        }


def haze_raw(
    frame_linear: np.ndarray, backdrop_linear: np.ndarray, params: ResolvedAlpha
) -> np.ndarray:
    """The gated minimum alpha of one frame, ``(h, w)`` float16.

    For each channel, the alpha that puts ``F = (C − (1−α)·B)/α`` exactly on the [0, 1] boundary
    is ``(C − B)/(1 − B)`` above the backdrop and ``(B − C)/B`` below it; the pixel's minimum alpha
    is the largest over the channels. It is gated by ``smoothstep(gate_start, gate_end, d)`` of the
    blurred OKLab distance ``d`` and blurred once more.
    """
    haze = params.haze
    distance = oklab_distance(frame_linear, backdrop_linear)
    above = np.where(
        frame_linear > backdrop_linear,
        (frame_linear - backdrop_linear) / np.maximum(1.0 - backdrop_linear, 1e-4),
        0.0,
    )
    below = np.where(
        frame_linear < backdrop_linear,
        (backdrop_linear - frame_linear) / np.maximum(backdrop_linear, 1e-4),
        0.0,
    )
    minimum = np.clip(np.max(np.maximum(above, below), axis=-1), 0.0, 1.0).astype(np.float32)
    blurred = cv2.GaussianBlur(distance, (0, 0), haze.gate_blur_sigma)
    gate = smoothstep(params.gate_start, params.gate_end, blurred)
    return cv2.GaussianBlur(minimum * gate, (0, 0), haze.output_blur_sigma).astype(np.float16)


_CROSS = np.array([[0, 1, 0], [1, 1, 1], [0, 1, 0]], np.uint8)


def dilate_diamond(mask: np.ndarray, radius: int) -> np.ndarray:
    """Dilate a boolean mask by the L1 ball of ``radius`` pixels (``radius`` steps of a 3×3 cross),
    with nothing beyond the frame: the same set as ``scipy.ndimage.binary_dilation(mask,
    iterations=radius)``."""
    if radius <= 0:
        return mask.copy()
    # PERFORMANCE RATIONALE:
    # Why: SciPy's binary_dilation repeats a Python-level pass per iteration; at a reach of 40 on
    #   1280×720 it cost about 0.2 s, and the tracking dilates twice per frame per pass round the loop.
    # What: OpenCV's dilate with the same 3×3 cross and the same count gives the identical set
    #   (tests/test_haze.py compares them) in a fraction of the time.
    # Trade-off: a second dependency's semantics (border = nothing) must match SciPy's; the test
    #   pins it.
    return cv2.dilate(mask.astype(np.uint8), _CROSS, iterations=radius).astype(bool)


def filter_haze(raw: np.ndarray, subject: np.ndarray, params: ResolvedAlpha) -> np.ndarray:
    """Keep only the haze components connected to the subject or to last frame's kept haze.

    Args:
        raw: ``haze_raw`` of every frame, ``(n, h, w)`` float16.
        subject: the subject alpha, ``(n, h, w)`` float32.
        params: the resolved parameters (``reach_px``, ``passes``, ``component_threshold``,
            ``track_px``, ``subject_threshold``).

    Returns:
        The kept haze, ``(n, h, w)`` float16, zero outside kept components. The last pass's
        result is returned; earlier passes only warm the tracking round the loop.
    """
    haze = params.haze
    count, height, width = raw.shape
    kept_all = np.zeros_like(raw)
    previous = np.zeros((height, width), bool)
    for _ in range(haze.passes):
        for index in range(count):
            frame = raw[index].astype(np.float32)
            solid = subject[index] > params.subject_threshold
            seed = dilate_diamond(solid, haze.reach_px) if solid.any() else np.zeros_like(solid)
            seed |= dilate_diamond(previous, haze.track_px)
            labels, found = ndimage.label(frame > haze.component_threshold)
            keep = np.zeros((height, width), bool)
            if found:
                touching = np.unique(labels[seed & (labels > 0)])
                keep = np.isin(labels, touching[touching > 0])
            kept_all[index] = np.where(keep, frame, 0.0).astype(np.float16)
            previous = keep
    return kept_all


def combine_frame(
    subject: np.ndarray,
    haze: np.ndarray,
    colours: tuple[np.ndarray, np.ndarray] | None,
    params: ResolvedAlpha,
) -> tuple[np.ndarray, np.ndarray]:
    """Combine one frame's subject alpha and kept haze, then choke.

    Args:
        subject: the subject alpha, ``(h, w)`` float32.
        haze: the kept haze, ``(h, w)`` (any float type).
        colours: the frame and its backdrop surface in linear light, ``(h, w, 3)`` each; needed
            only when ``holes`` is on, ``None`` otherwise.
        params: the resolved parameters.

    Returns:
        ``(alpha, haze_only)``: the choked alpha, float32 in [0, 1], and the part where haze
        exceeds the subject by more than 0.02 (for the preview), float16.
    """
    haze = haze.astype(np.float32)
    solid = subject > params.subject_threshold
    if params.haze.enabled and solid.any():
        outside = ndimage.distance_transform_edt(~solid)
        haze = haze * smoothstep(params.edge_lo, params.edge_hi, outside)
    haze[haze < params.haze.min_haze] = 0.0
    if params.holes:
        if colours is None:
            raise ParameterError("holes needs the frame and its backdrop in linear light")
        distance = oklab_distance(colours[0], colours[1])
        opening = smoothstep(params.gate_start - params.haze.margin * 0.5, params.gate_end, distance)
        subject = subject * opening
    alpha = np.maximum(subject, haze)
    alpha[alpha < params.min_alpha] = 0.0
    alpha = choke(alpha, params.choke_px)
    alpha[alpha < params.min_alpha] = 0.0
    haze_only = np.where(haze > subject + 0.02, haze, 0.0).astype(np.float16)
    return alpha.astype(np.float32), haze_only


_SQUARE = np.ones((3, 3), np.uint8)


def choke(alpha: np.ndarray, pixels: float) -> np.ndarray:
    """Fractional grey erosion: ``⌊pixels⌋`` erosions by a 3×3 square, then a blend of the result
    and one more erosion by the fractional part. Beyond the frame counts as opaque, as in
    OpenCV's default, so a subject touching the border is not eaten from outside."""
    alpha = alpha.astype(np.float32)
    whole = int(pixels)
    fraction = pixels - whole
    for _ in range(whole):
        alpha = cv2.erode(alpha, _SQUARE)
    if fraction:
        alpha = alpha * (1.0 - fraction) + cv2.erode(alpha, _SQUARE) * fraction
    return alpha


def quantise(alpha: np.ndarray) -> np.ndarray:
    """Alpha in [0, 1] to plate bytes, ``round(255·α)``."""
    return np.round(np.clip(alpha, 0.0, 1.0) * 255.0).astype(np.uint8)


@dataclass(frozen=True)
class AlphaPlates:
    """The result of ``compose_alpha``.

    Attributes:
        planes: the plates, ``(n, h, w)`` uint8.
        haze_only: where haze exceeds the subject, ``(n, h, w)`` float16, for the preview only.
    """

    planes: np.ndarray
    haze_only: np.ndarray


def compose_alpha(
    frames: np.ndarray, backdrop: Backdrop, subject: np.ndarray, params: ResolvedAlpha
) -> AlphaPlates:
    """Run haze, connectivity, combination and choke over a whole clip.

    Args:
        frames: the canonical decode, ``(n, h, w, 3)`` uint8 sRGB.
        backdrop: the fitted backdrop of the same frames.
        subject: the alpha source's subject alpha, ``(n, h, w)`` float32 in [0, 1].
        params: the resolved parameters.

    Returns:
        The plates and the haze-only part.
    """
    count, height, width, _ = frames.shape
    if params.haze.enabled:
        raw = np.stack(
            [haze_raw(srgb8_to_linear(frames[i]), backdrop.surface(i), params) for i in range(count)]
        )
        kept = filter_haze(raw, subject, params)
        del raw
    else:
        kept = np.zeros((count, height, width), np.float16)
    planes = np.empty((count, height, width), np.uint8)
    haze_only = np.empty((count, height, width), np.float16)
    for index in range(count):
        colours = (
            (srgb8_to_linear(frames[index]), backdrop.surface(index)) if params.holes else None
        )
        alpha, only = combine_frame(subject[index], kept[index], colours, params)
        planes[index] = quantise(alpha)
        haze_only[index] = only
    return AlphaPlates(planes=planes, haze_only=haze_only)
