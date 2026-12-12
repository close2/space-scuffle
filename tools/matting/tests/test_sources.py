"""Tests of the alpha-source registry and its output check (``matting.sources``).

Responsibility
    An unknown id names what is registered; a factory whose source calls itself differently is
    refused; ``check_output`` refuses a wrong shape, type, range, a NaN and a source without a model.

How it fits
    ``pipeline`` relies on both before any alpha reaches the haze pass.

Invariants
    - Small arrays; the registry under test is a local dict, never ``REGISTRY``.
"""

from __future__ import annotations

import numpy as np
import pytest

from conftest import REPLAY_MODEL, ReplaySource
from matting.errors import SourceError
from matting.sources import SourceOutput, check_output, create


def test_unknown_and_misnamed_sources_are_refused() -> None:
    with pytest.raises(SourceError, match="none registered"):
        create("missing", {})
    registry = {"a": lambda: ReplaySource(np.zeros((1, 2, 2), np.uint8), "a")}
    with pytest.raises(SourceError, match=r"registered: a\)"):
        create("b", registry)
    assert create("a", registry).id == "a"
    with pytest.raises(SourceError, match="calls itself"):
        create("c", {"c": lambda: ReplaySource(np.zeros((1, 2, 2), np.uint8), "d")})


def output(subject, models=(REPLAY_MODEL,)) -> SourceOutput:
    return SourceOutput(subject=subject, models=models, params={})


def test_the_output_check_refuses_every_malformed_alpha() -> None:
    good = np.zeros((2, 3, 4), np.float32)
    assert check_output(output(good), 2, 3, 4) is good
    nan = good.copy()
    nan[0, 0, 0] = np.nan
    for bad in (
        output(good[:1]),
        output(good.astype(np.float64)),
        output(good + 1.5),
        output(nan),
        output(good.tolist()),
        output(good, models=()),
    ):
        with pytest.raises(SourceError):
            check_output(bad, 2, 3, 4)
