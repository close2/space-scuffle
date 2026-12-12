"""The backdrop fit: a robust quadratic surface per frame in linear light, smoothed in time.

Responsibility
    ``fit_backdrop`` measures the flat grey backdrop the clip was shot on: per frame, a quadratic
    surface ``B(x, y)`` in linear light fitted to the frame's border band by iterated least squares
    with outlier rejection (sparks and effects that reach the border), then a temporal median of
    each coefficient. It also measures the noise floor, the OKLab distance of border pixels to the
    surface that codec noise alone explains. ``Backdrop.record`` gives the tool's own measure that
    the baker's fit must agree with (P-3, ``backdrop`` in ``plates.ron``).

How it fits
    Ported from the pilot's ``pipeline.py`` steps 2 (``fit_backdrop``, ``backdrop_surface`` and the
    noise floor of ``main``). ``haze`` and ``preview`` read ``Backdrop.surface``; alpha sources
    receive the fit; ``plates`` records ``Backdrop.record``.

Invariants
    - Coordinates are normalised to [-1, 1] across the frame, so coefficient 0 is the backdrop at
      the frame centre, in linear light per channel.
    - The fit reads only the border band (``border_px`` wide), sampled every ``sample_step`` pixels.
    - Surfaces are clamped to [0, 1].
"""

from __future__ import annotations

from dataclasses import dataclass

import numpy as np

from matting.colour import linear_to_oklab, linear_to_srgb, srgb8_to_linear
from matting.errors import ParameterError

MAD_TO_SIGMA = 1.4826
"""Scale from a median absolute deviation to the standard deviation of a normal distribution."""


@dataclass(frozen=True)
class BackdropParams:
    """Parameters of the backdrop fit, with the pilot's values as defaults.

    Attributes:
        border_px: width of the border band the fit reads, in pixels.
        sample_step: the band is sampled on a grid of this pitch, in pixels.
        iterations: least-squares rounds, each dropping the outliers of the previous one.
        inlier_sigmas: a sample is an inlier within this many robust sigmas of the residual.
        inlier_floor_lin: the inlier distance never drops below this, in linear light.
        median_frames: temporal median window over the per-frame coefficients, in frames (odd).
        noise_sigmas: the noise floor is the median plus this many robust sigmas (OKLab).
        noise_sample_frames: how many frames, evenly spaced, the noise floor reads.
    """

    border_px: int = 40
    sample_step: int = 3
    iterations: int = 3
    inlier_sigmas: float = 4.0
    inlier_floor_lin: float = 0.004
    median_frames: int = 9
    noise_sigmas: float = 5.0
    noise_sample_frames: int = 12

    def validate(self, width: int, height: int) -> None:
        """Refuse values outside their ranges for a frame of ``width`` × ``height`` pixels.

        Raises:
            ParameterError: naming the first bad value.
        """
        if not 1 <= self.border_px <= min(width, height) // 2:
            raise ParameterError(
                f"border_px {self.border_px} must be in 1..{min(width, height) // 2}"
            )
        if self.sample_step < 1 or self.iterations < 1 or self.noise_sample_frames < 1:
            raise ParameterError("sample_step, iterations and noise_sample_frames must be ≥ 1")
        if self.median_frames < 1 or self.median_frames % 2 == 0:
            raise ParameterError(f"median_frames {self.median_frames} must be odd and ≥ 1")
        if self.inlier_sigmas <= 0 or self.inlier_floor_lin < 0 or self.noise_sigmas <= 0:
            raise ParameterError("inlier_sigmas and noise_sigmas must be > 0, the floor ≥ 0")

    def as_params(self) -> dict[str, str]:
        """The parameters as ``plates.ron`` records them, name → text."""
        return {
            "backdrop.border_px": str(self.border_px),
            "backdrop.sample_step": str(self.sample_step),
            "backdrop.iterations": str(self.iterations),
            "backdrop.inlier_sigmas": repr(self.inlier_sigmas),
            "backdrop.inlier_floor_lin": repr(self.inlier_floor_lin),
            "backdrop.median_frames": str(self.median_frames),
            "backdrop.noise_sigmas": repr(self.noise_sigmas),
            "backdrop.noise_sample_frames": str(self.noise_sample_frames),
        }


def poly_basis(x: np.ndarray, y: np.ndarray) -> np.ndarray:
    """The six-term quadratic basis ``1, x, y, xy, x², y²`` on the last axis."""
    return np.stack([np.ones_like(x), x, y, x * y, x * x, y * y], -1)


def normalised_grid(width: int, height: int) -> tuple[np.ndarray, np.ndarray]:
    """Pixel coordinates mapped to [-1, 1): ``x = 2(col / width − 0.5)``, likewise ``y``."""
    yy, xx = np.mgrid[0:height, 0:width]
    return (xx / width - 0.5) * 2.0, (yy / height - 0.5) * 2.0


def border_mask(width: int, height: int, border_px: int) -> np.ndarray:
    """True on the band of ``border_px`` pixels along every edge of the frame."""
    mask = np.zeros((height, width), bool)
    mask[:border_px] = True
    mask[-border_px:] = True
    mask[:, :border_px] = True
    mask[:, -border_px:] = True
    return mask


@dataclass(frozen=True)
class ToolBackdrop:
    """The tool's backdrop measure as ``plates.ron`` records it (``ToolBackdrop`` in the baker).

    Attributes:
        srgb8: the backdrop at the frame centre, mean over the clip, as sRGB bytes.
        spatial_range_lin_milli: the mid frame's surface range in linear light, thousandths.
        noise_oklab_milli: the noise floor, thousandths of an OKLab distance.
    """

    srgb8: tuple[int, int, int]
    spatial_range_lin_milli: int
    noise_oklab_milli: int


@dataclass(frozen=True)
class Backdrop:
    """A fitted backdrop.

    Attributes:
        coeffs: smoothed coefficients per frame, shape ``(frames, 6, 3)``, linear light.
        width: frame width in pixels.
        height: frame height in pixels.
        noise_floor: OKLab distance that border noise stays under (median + k robust sigmas).
    """

    coeffs: np.ndarray
    width: int
    height: int
    noise_floor: float

    def surface(self, frame: int) -> np.ndarray:
        """The backdrop of ``frame`` as a ``(height, width, 3)`` linear image in [0, 1]."""
        x, y = normalised_grid(self.width, self.height)
        basis = poly_basis(x, y).astype(np.float32)
        return np.clip(basis @ self.coeffs[frame], 0.0, 1.0).astype(np.float32)

    def mean_centre_linear(self) -> np.ndarray:
        """The backdrop at the frame centre, mean over the clip, linear light (3 values)."""
        return self.coeffs[:, 0, :].mean(axis=0).astype(np.float32)

    def chroma(self) -> float:
        """OKLab chroma of the mean centre colour: about 0 on grey, above 0.05 on a coloured key."""
        lab = linear_to_oklab(self.mean_centre_linear()[None])[0]
        return float(np.hypot(lab[1], lab[2]))

    def record(self) -> ToolBackdrop:
        """The measure ``plates.ron`` records (P-3 compares ``srgb8`` with the baker's fit)."""
        srgb = np.round(linear_to_srgb(self.mean_centre_linear()) * 255.0).astype(int)
        middle = self.surface(len(self.coeffs) // 2).reshape(-1, 3)
        spatial = float(np.ptp(middle, axis=0).max())
        return ToolBackdrop(
            srgb8=(int(srgb[0]), int(srgb[1]), int(srgb[2])),
            spatial_range_lin_milli=round(spatial * 1000.0),
            noise_oklab_milli=round(self.noise_floor * 1000.0),
        )


def _fit_frame(samples: np.ndarray, basis: np.ndarray, params: BackdropParams) -> np.ndarray:
    """Iterated least squares of one frame's border samples; returns ``(6, 3)`` coefficients."""
    keep = np.ones(len(samples), bool)
    solution = np.zeros((6, 3), np.float64)
    for _ in range(params.iterations):
        if keep.sum() < basis.shape[1]:
            raise ParameterError(
                "the backdrop fit kept fewer border samples than coefficients; is the clip on a "
                "flat backdrop?"
            )
        solution, *_ = np.linalg.lstsq(basis[keep], samples[keep], rcond=None)
        residual = np.linalg.norm(samples - basis @ solution, axis=1)
        mad = float(np.median(residual[keep])) + 1e-5
        keep = residual < max(params.inlier_sigmas * MAD_TO_SIGMA * mad, params.inlier_floor_lin)
    return solution


def temporal_median(coeffs: np.ndarray, window: int) -> np.ndarray:
    """Median of each coefficient over a centred window of ``window`` frames, shrunk at the ends."""
    half = window // 2
    count = len(coeffs)
    return np.stack(
        [np.median(coeffs[max(0, i - half) : i + half + 1], axis=0) for i in range(count)]
    ).astype(np.float32)


def fit_backdrop(frames: np.ndarray, params: BackdropParams | None = None) -> Backdrop:
    """Fit the backdrop of a clip.

    Args:
        frames: the canonical decode, ``(frames, height, width, 3)`` sRGB bytes (uint8).
        params: fit parameters; the pilot's defaults when ``None``.

    Returns:
        The smoothed per-frame surfaces and the noise floor.

    Raises:
        ParameterError: for a bad parameter, an empty clip, or a border with no flat backdrop.
    """
    params = params or BackdropParams()
    if frames.ndim != 4 or frames.shape[-1] != 3 or frames.dtype != np.uint8:
        raise ParameterError(f"frames must be (n, h, w, 3) uint8, not {frames.shape} {frames.dtype}")
    count, height, width, _ = frames.shape
    if count == 0:
        raise ParameterError("the clip has no frames")
    params.validate(width, height)
    band = border_mask(width, height, params.border_px)
    yy, xx = np.mgrid[0:height, 0:width]
    sampled = band & (yy % params.sample_step == 0) & (xx % params.sample_step == 0)
    x, y = normalised_grid(width, height)
    basis = poly_basis(x[sampled], y[sampled])
    raw = np.stack(
        [_fit_frame(srgb8_to_linear(frame[sampled]), basis, params) for frame in frames]
    )
    smoothed = temporal_median(raw, params.median_frames)
    noise = _noise_floor(frames, smoothed, band, params)
    return Backdrop(coeffs=smoothed, width=width, height=height, noise_floor=noise)


def _noise_floor(
    frames: np.ndarray, coeffs: np.ndarray, band: np.ndarray, params: BackdropParams
) -> float:
    """Median plus ``noise_sigmas`` robust sigmas of the band's OKLab distance to the surface.

    A robust figure, not a percentile: effects (smoke, sparks) may reach the border.
    """
    count, height, width, _ = frames.shape
    x, y = normalised_grid(width, height)
    basis = poly_basis(x[band], y[band]).astype(np.float32)
    distances = []
    for index in range(0, count, max(1, count // params.noise_sample_frames)):
        surface = np.clip(basis @ coeffs[index], 0.0, 1.0)
        pixels = srgb8_to_linear(frames[index][band])
        distances.append(
            np.linalg.norm(linear_to_oklab(pixels) - linear_to_oklab(surface), axis=-1)
        )
    joined = np.concatenate(distances)
    median = float(np.median(joined))
    return median + params.noise_sigmas * MAD_TO_SIGMA * float(np.median(np.abs(joined - median)))
