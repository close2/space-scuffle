"""Alpha sources: the plugin interface and the registry (plan D-3, "alpha sources are plugins").

Responsibility
    An alpha source turns a clip's frames into the **subject alpha**: which pixel belongs to
    the solid subject, as float32 in [0, 1] per frame. It may use any model and any heuristic. This
    module defines what a source receives (``SourceInput``), what it returns (``SourceOutput``,
    with the models it ran and their hashes and licences), the ``AlphaSource`` protocol, the
    registry ``REGISTRY`` (source id → factory) and the check every output passes
    (``check_output``).

How it fits
    ``pipeline`` looks a source up by its id (``create``), runs it, checks its output, and passes
    the subject alpha through the same haze, choke and plate writer whatever the source (D-3).
    The source id, its models and its parameters go into ``plates.ron``; the baker treats them as
    opaque data and checks them against ``accepted_tools`` in strict mode only (P-8).

    ``REGISTRY`` holds ``matanyone2_haze`` (the production source, owner 2026-12-09) and
    ``birefnet_haze`` (its first-frame seeder, selectable on its own), each in its own module
    beside this one, with its licence in ``tools/matting/README.md``. The factories import their
    module only when called, so listing or choosing a source needs no torch. The tests inject a
    test double through ``pipeline.matte_clip``'s ``sources`` argument.

Invariants
    - A source id is ``[A-Za-z0-9_.-]`` and never empty, as the baker requires.
    - A source never writes plates or colour; it returns alpha and its record only.
    - ``check_output`` refuses any output that is not ``(frames, height, width)`` float32 of finite
      values in [0, 1]; nothing downstream sees an unchecked subject alpha.
"""

from __future__ import annotations

from collections.abc import Callable, Mapping
from dataclasses import dataclass, field
from typing import Protocol

import numpy as np

from matting.backdrop import Backdrop
from matting.errors import SourceError


@dataclass(frozen=True)
class ModelRecord:
    """One model a source ran, as ``plates.ron`` records it (``ModelRecord`` in the baker).

    Attributes:
        id: model identifier, ``[A-Za-z0-9_.-/]`` (for example a Hugging Face repository).
        revision: the commit or release the code and weights came from.
        weights_sha256: SHA-256 of the weights file, checked before loading (stop rule S-P2).
        licence: the licence of the weights and code, as text.
    """

    id: str
    revision: str
    weights_sha256: str
    licence: str


@dataclass(frozen=True)
class SourceInput:
    """What a source receives.

    Attributes:
        frames: the canonical decode, ``(n, h, w, 3)`` uint8 sRGB (``asset_baker decode-frames``),
            the frames the backdrop, the haze and the colour work on.
        model_frames: the model-input decode on the same grid, ``(n, h, w, 3)`` uint16 RGB
            (``model_input``): what a source feeds its models, as ``value / 65535`` (Amendment 5).
        backdrop: the fitted backdrop of the canonical frames.
        params: the source's own parameters from the command line, name → text.
        seed_mask: a first-frame mask in [0, 1], ``(h, w)`` float32, when the hand-in has one (a
            keyframe's real alpha); ``None`` otherwise.
        threads: CPU threads the source may use.
    """

    frames: np.ndarray
    model_frames: np.ndarray
    backdrop: Backdrop
    params: Mapping[str, str]
    seed_mask: np.ndarray | None
    threads: int


@dataclass(frozen=True)
class SourceOutput:
    """What a source returns.

    Attributes:
        subject: the subject alpha, ``(n, h, w)`` float32 in [0, 1].
        models: every model the source ran.
        params: every parameter the source ran with, resolved defaults included, name → text.
        libraries: library name → version the source used beyond the frame's (for example torch),
            for the record only.
    """

    subject: np.ndarray
    models: tuple[ModelRecord, ...]
    params: Mapping[str, str]
    libraries: Mapping[str, str] = field(default_factory=dict)


class AlphaSource(Protocol):
    """The interface of an alpha source plugin."""

    @property
    def id(self) -> str:
        """The source identifier recorded as ``alpha_source.id``."""
        ...

    def run(self, source_input: SourceInput) -> SourceOutput:
        """Compute the subject alpha of every frame.

        Raises:
            MattingError: a subclass naming what failed (missing weights, a hash mismatch, ...).
        """
        ...


SourceFactory = Callable[[], AlphaSource]
"""A callable that builds a source; the registry holds factories so that a source's heavy imports
(torch) happen only when it is chosen."""

def _matanyone2_haze() -> AlphaSource:
    from matting.sources.matanyone2_haze import MatAnyone2Haze

    return MatAnyone2Haze()


def _birefnet_haze() -> AlphaSource:
    from matting.sources.birefnet_haze import BiRefNetHaze

    return BiRefNetHaze()


REGISTRY: dict[str, SourceFactory] = {
    "matanyone2_haze": _matanyone2_haze,
    "birefnet_haze": _birefnet_haze,
}
"""Source id → factory."""


def create(source_id: str, sources: Mapping[str, SourceFactory] | None = None) -> AlphaSource:
    """Build the source registered under ``source_id``.

    Args:
        source_id: the id to look up.
        sources: the registry to read; ``REGISTRY`` when ``None`` (tests pass their own).

    Raises:
        SourceError: when no source has that id, listing the ids that exist.
    """
    registry = REGISTRY if sources is None else sources
    factory = registry.get(source_id)
    if factory is None:
        known = ", ".join(sorted(registry)) or "none registered"
        raise SourceError(f"no alpha source '{source_id}' (registered: {known})")
    source = factory()
    if source.id != source_id:
        raise SourceError(f"the source registered as '{source_id}' calls itself '{source.id}'")
    return source


def check_output(output: SourceOutput, frames: int, height: int, width: int) -> np.ndarray:
    """Check a source's subject alpha and return it.

    Raises:
        SourceError: for a wrong shape or type, a non-finite value, a value outside [0, 1], or a
            source that names no model.
    """
    subject = output.subject
    if not isinstance(subject, np.ndarray):
        raise SourceError(f"the subject alpha is a {type(subject).__name__}, not an array")
    if subject.shape != (frames, height, width):
        raise SourceError(
            f"the subject alpha is {subject.shape}, the clip is {(frames, height, width)}"
        )
    if subject.dtype != np.float32:
        raise SourceError(f"the subject alpha is {subject.dtype}, not float32")
    if not np.isfinite(subject).all():
        raise SourceError("the subject alpha holds NaN or infinite values")
    low, high = float(subject.min()), float(subject.max())
    if low < 0.0 or high > 1.0:
        raise SourceError(f"the subject alpha spans [{low}, {high}], not [0, 1]")
    if not output.models:
        raise SourceError("the source names no model; its record would not say what made the alpha")
    return subject
