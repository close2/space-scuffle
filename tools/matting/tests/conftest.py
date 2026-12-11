"""Shared fixtures of the matting tool's tests.

Responsibility
    Locates the repository, the committed plates fixture (a real clip and its real MatAnyone 2
    plate set, ``crates/asset_baker/tests/fixtures/plates/``) and the ``asset_baker`` binary the
    round-trip tests run, and provides ``ReplaySource``, the test double of an alpha source.

How it fits
    The suite runs without torch, in CI's light job and through ``tools/matting/run pytest``
    (plan D-13). The binary is ``$MATTING_ASSET_BAKER`` when set (CI builds it first); otherwise
    the session builds it once with ``cargo build --locked -p asset_baker --bin asset_baker``.
    Nothing is skipped: a missing binary or cargo fails the tests that need them.

Invariants
    - ``ReplaySource`` returns recorded real alpha, never a drawn shape: the stub exercises the
      frame on real data (charter §1.2).
"""

from __future__ import annotations

import json
import os
import subprocess
from pathlib import Path

import cv2
import numpy as np
import pytest

from matting.baker import BAKER_ENV, repo_root
from matting.sources import ModelRecord, SourceInput, SourceOutput

FIXTURE_SET = "1895980a9adadc8a"
"""The committed plate set of the fixture clip (MatAnyone 2 "C2" alpha from the pilot)."""


@pytest.fixture(scope="session")
def repo() -> Path:
    """The repository root."""
    return repo_root()


@pytest.fixture(scope="session")
def fixture_dir(repo: Path) -> Path:
    """The committed plates fixture directory."""
    return repo / "crates" / "asset_baker" / "tests" / "fixtures" / "plates"


@pytest.fixture(scope="session")
def fixture_clip(fixture_dir: Path) -> Path:
    """The committed fixture clip (96 frames of 1280×720 on grey)."""
    return fixture_dir / "aether_automaton_idle.mp4"


@pytest.fixture(scope="session")
def fixture_alpha(fixture_dir: Path) -> np.ndarray:
    """The committed fixture plate set's alpha, ``(96, 720, 1280)`` uint8."""
    alpha_dir = fixture_dir / FIXTURE_SET / "alpha"
    planes = [cv2.imread(str(path), cv2.IMREAD_UNCHANGED) for path in sorted(alpha_dir.iterdir())]
    return np.stack(planes)


@pytest.fixture(scope="session")
def asset_baker(repo: Path) -> Path:
    """The ``asset_baker`` executable: ``$MATTING_ASSET_BAKER``, else built once by cargo."""
    given = os.environ.get(BAKER_ENV)
    if given:
        return Path(given)
    build = subprocess.run(
        ["cargo", "build", "--locked", "-p", "asset_baker", "--bin", "asset_baker",
         "--message-format=json-render-diagnostics"],
        cwd=repo, capture_output=True, text=True, check=False,
    )
    assert build.returncode == 0, f"cargo build of asset_baker failed:\n{build.stderr}"
    for line in build.stdout.splitlines():
        message = json.loads(line)
        if message.get("reason") == "compiler-artifact" and message.get("executable"):
            if message["target"]["name"] == "asset_baker":
                return Path(message["executable"])
    raise AssertionError("cargo build printed no asset_baker executable")


REPLAY_MODEL = ModelRecord(
    id="test/replay",
    revision="committed-fixture",
    weights_sha256="0" * 64,
    licence="test double (replays a committed plate set)",
)
"""The model record the test double reports."""


class ReplaySource:
    """A test double of an alpha source: it returns recorded alpha as the subject alpha.

    Attributes:
        id: the source id it is registered under.
        planes: the alpha it replays, ``(n, h, w)`` uint8.
    """

    def __init__(self, planes: np.ndarray, source_id: str = "replay_stub") -> None:
        self.id = source_id
        self.planes = planes
        self.seen: SourceInput | None = None

    def run(self, source_input: SourceInput) -> SourceOutput:
        """Record the input and return the planes as float32 alpha."""
        self.seen = source_input
        return SourceOutput(
            subject=self.planes.astype(np.float32) / 255.0,
            models=(REPLAY_MODEL,),
            params={"replayed": FIXTURE_SET},
        )
