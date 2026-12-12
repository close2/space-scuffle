"""The frame end to end without torch: decode → stub source → haze → plates → ``plates verify``.

Responsibility
    Runs ``matting matte`` through the command line on the committed fixture clip with
    ``ReplaySource``, a test double that replays the clip's committed real alpha (plan D-13), and
    proves that:

    - the baker's canonical decode is what was matted (the record carries its ``decoded_sha256``,
      which P-2 compares with the baker's own decode);
    - the record the tool writes parses in the baker, and the plate set passes P-1 to P-7 with the
      shipped limits of ``media_style.ron``;
    - the record names this tool, its tree and lock hashes, the source and every parameter;
    - the haze pass and the choke ran over the source's alpha, and the solid interior is kept;
    - previews go to the work directory, never into the plate set;
    - a matte the baker refuses (a misplaced one, P-6) never reaches the plates root and fails
      with the baker's figures.

How it fits
    The CI job ``matting-tool`` runs this file with the rest of the suite (O-6).

Invariants
    - Real clip, real alpha, real baker; nothing is skipped.
"""

from __future__ import annotations

from pathlib import Path

import cv2
import numpy as np
import pytest
from scipy import ndimage

from conftest import FIXTURE_SET, ReplaySource
from matting import TOOL_ID, __version__
from matting.baker import tool_dir
from matting.cli import main
from matting.plates import PLATE_RECORD_FILE, lock_sha256, plates_sha256, tree_sha256

pytestmark = pytest.mark.baker


def matte(tmp_path: Path, repo: Path, clip: Path, baker: Path, planes: np.ndarray) -> int:
    arguments = [
        "matte", "--clip", str(clip), "--source", "replay_stub",
        "--plates-root", str(tmp_path / "plates"), "--work", str(tmp_path / "work"),
        "--assets", str(repo / "assets"), "--asset-baker", str(baker), "--threads", "4",
    ]
    return main(arguments, sources={"replay_stub": lambda: ReplaySource(planes)})


def read_planes(directory: Path) -> np.ndarray:
    files = sorted((directory / "alpha").iterdir())
    return np.stack([cv2.imread(str(path), cv2.IMREAD_UNCHANGED) for path in files])


def test_the_stub_round_trip_passes_plates_verify(
    tmp_path: Path, repo: Path, fixture_clip: Path, asset_baker: Path, fixture_alpha: np.ndarray,
    capsys: pytest.CaptureFixture[str],
) -> None:
    assert matte(tmp_path, repo, fixture_clip, asset_baker, fixture_alpha) == 0
    printed = capsys.readouterr().out
    assert "Every check passes." in printed
    sets = list((tmp_path / "plates" / "aether_automaton_idle").iterdir())
    assert len(sets) == 1
    plate_set = sets[0]
    assert sorted(p.name for p in plate_set.iterdir()) == ["alpha", PLATE_RECORD_FILE]
    planes = read_planes(plate_set)
    assert plate_set.name == plates_sha256(planes)[:16]

    record = (plate_set / PLATE_RECORD_FILE).read_text("utf-8")
    decoded = printed.split("decoded_sha256 ")[1][:64]
    assert f'decoded_sha256: Some("{decoded}")' in record
    assert "asset_baker decode-frames / " in record
    assert f'id: "{TOOL_ID}"' in record and f'version: "{__version__}"' in record
    assert f'tree_sha256: "{tree_sha256(tool_dir())}"' in record
    assert f'lock_sha256: Some("{lock_sha256(tool_dir())}")' in record
    assert 'id: "replay_stub"' in record and f'"source.replayed": "{FIXTURE_SET}"' in record
    for name in ('"choke_px": "0.5"', '"haze": "true"', '"backdrop.border_px": "40"', '"numpy": "2.5.4"'):
        assert name in record, name

    # The choke ran (the outline moved in) and the solid interior is the source's.
    interior = ndimage.binary_erosion(fixture_alpha == 255, iterations=2)
    assert (planes[interior] == 255).all()
    assert planes.astype(int).sum() < fixture_alpha.astype(int).sum()
    assert not np.array_equal(planes, fixture_alpha)

    previews = list((tmp_path / "work" / "aether_automaton_idle" / "preview").iterdir())
    assert [p.name for p in previews] == [f"aether_automaton_idle_{plate_set.name}_sheet.png"]
    assert cv2.imread(str(previews[0])).shape[1] > 1000

    # The installed set verifies again on its own, through the tool's verify command.
    arguments = ["verify", "--clip", str(fixture_clip), "--plates", str(plate_set),
                 "--assets", str(repo / "assets"), "--asset-baker", str(asset_baker)]
    assert main(arguments) == 0
    assert "Every check passes." in capsys.readouterr().out


def test_a_refused_matte_never_reaches_the_plates_root(
    tmp_path: Path, repo: Path, fixture_clip: Path, asset_baker: Path, fixture_alpha: np.ndarray,
    capsys: pytest.CaptureFixture[str],
) -> None:
    # A matte of the wrong place: the real alpha moved 300 px right. The haze pass rebuilds the
    # real subject (its colour is far from the backdrop and its component touches the moved
    # silhouette's reach), but the moved silhouette keeps plain backdrop as solid: a stray veil.
    misplaced = np.roll(fixture_alpha, 300, axis=2)
    assert matte(tmp_path, repo, fixture_clip, asset_baker, misplaced) == 1
    error = capsys.readouterr().err
    assert "refused the plate set" in error and "P-6 FAILS" in error
    assert not (tmp_path / "plates").exists()
    staged = list((tmp_path / "work" / "aether_automaton_idle" / "staging" / "aether_automaton_idle").iterdir())
    assert len(staged) == 1 and (staged[0] / PLATE_RECORD_FILE).is_file()


def test_the_listing_commands(capsys: pytest.CaptureFixture[str]) -> None:
    assert main(["sources"], sources={}) == 0
    assert "(no alpha source registered)" in capsys.readouterr().out
    assert main(["hashes"]) == 0
    out = capsys.readouterr().out
    assert f"tool.tree_sha256: {tree_sha256(tool_dir())}" in out
    assert main(["matte", "--clip", "x.mp4", "--source", "none", "--plates-root", "p", "--work", "w",
                 "--asset-baker", "/nonexistent"]) == 1
    assert "not an executable asset_baker" in capsys.readouterr().err
