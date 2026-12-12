"""Tests of the input step (``matting.decode``) against the real baker.

Responsibility
    The report parser reads ``decode-frames``' output and refuses a malformed one; the frame
    reader refuses a missing or mis-sized frame; and the real canonical decode of the committed
    fixture clip comes back as 96 RGB frames of 1280×720 with its hashes, the PNGs removed.

How it fits
    ``pipeline`` mattes exactly these pixels (D-3), so they must be the baker's own.

Invariants
    - The baker binary is the one ``conftest.asset_baker`` provides; nothing is skipped.
"""

from __future__ import annotations

from pathlib import Path

import cv2
import numpy as np
import pytest

from matting.decode import DecodeReport, decode_clip, file_sha256, parse_decode_report, read_frames
from matting.errors import BakerError, DecodeError

REPORT = (
    "Wrote 2 frames of 4x3 to '/x'.\n"
    f"decoded_sha256: {'c' * 64}\n"
    "decoder: ffmpeg n9.1 / canonical-bt601-bilinear\n"
)


def test_the_report_is_parsed_and_a_malformed_one_refused() -> None:
    report = parse_decode_report(REPORT)
    assert report == DecodeReport(2, 4, 3, "c" * 64, "ffmpeg n9.1 / canonical-bt601-bilinear")
    with pytest.raises(DecodeError):
        parse_decode_report(REPORT.replace("decoded_sha256", "decoded"))


def test_the_reader_refuses_a_missing_or_wrongly_sized_frame(tmp_path: Path) -> None:
    report = parse_decode_report(REPORT)
    cv2.imwrite(str(tmp_path / "000000.png"), np.zeros((3, 4, 3), np.uint8))
    with pytest.raises(DecodeError, match="not exactly"):
        read_frames(tmp_path, report)
    cv2.imwrite(str(tmp_path / "000001.png"), np.zeros((4, 4, 3), np.uint8))
    with pytest.raises(DecodeError, match="announced"):
        read_frames(tmp_path, report)
    cv2.imwrite(str(tmp_path / "000001.png"), np.zeros((3, 4, 3), np.uint8))
    assert read_frames(tmp_path, report).shape == (2, 3, 4, 3)


@pytest.mark.baker
def test_a_failing_baker_raises_with_its_output(tmp_path: Path, asset_baker: Path) -> None:
    not_a_clip = tmp_path / "not_a_clip.mp4"
    not_a_clip.write_text("text", "utf-8")
    with pytest.raises(BakerError, match="exited with status"):
        decode_clip(not_a_clip, tmp_path / "work", asset_baker)
    with pytest.raises(DecodeError, match="not a file"):
        decode_clip(tmp_path / "missing.mp4", tmp_path / "work", asset_baker)


@pytest.mark.baker
def test_the_fixture_clip_decodes_canonically(tmp_path: Path, asset_baker: Path, fixture_clip: Path) -> None:
    decoded = decode_clip(fixture_clip, tmp_path, asset_baker)
    assert decoded.frames.shape == (96, 720, 1280, 3) and decoded.frames.dtype == np.uint8
    assert decoded.clip_sha256 == file_sha256(fixture_clip)
    assert decoded.clip_sha256 == "163d71f5a0c8be5d9aada191064c765c64d4ddf4de89b9ef16af23d9d17a641a"
    assert len(decoded.report.decoded_sha256) == 64
    # Grey backdrop at a corner, the subject in the middle.
    assert np.abs(decoded.frames[0, 5, 5].astype(int) - 130).max() <= 3
    assert list(tmp_path.iterdir()) == [], "the decoded PNGs are removed"
    # The decode is the baker's: a second decode gives the same bytes and hash.
    again = decode_clip(fixture_clip, tmp_path, asset_baker)
    assert again.report == decoded.report
    assert np.array_equal(again.frames, decoded.frames)
