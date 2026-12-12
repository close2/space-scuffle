"""Tests of the plate writer and the record text (``matting.plates``).

Responsibility
    The writer names the directory by the plate-set id, writes 8-bit grey PNGs whose bytes and
    decoded planes hash as recorded, never overwrites a different set, reuses an identical one,
    and refuses what the baker would refuse (identifiers, hashes, control characters, planes of
    the wrong shape). The tree hash covers source and ignores byte code.

How it fits
    The round-trip test (``test_round_trip.py``) then has the baker parse a written record.

Invariants
    - Temporary directories only.
"""

from __future__ import annotations

import hashlib
from pathlib import Path

import cv2
import numpy as np
import pytest

from matting.backdrop import ToolBackdrop
from matting.errors import PlateSetError, RecordError
from matting.plates import (
    PLATE_RECORD_FILE,
    AlphaSourceRecord,
    HostRecord,
    PlateSource,
    PlateTool,
    RecordParts,
    install_plate_set,
    plates_sha256,
    record_text,
    ron_string,
    tree_sha256,
    write_plate_set,
)
from matting.sources import ModelRecord

A = "a" * 64


def parts(frames: int = 2, width: int = 4, height: int = 3, **changes) -> RecordParts:
    fields = dict(
        source=PlateSource("clip.mp4", A, A, "test decoder", frames, width, height),
        tool=PlateTool("space-scuffle-matting", "1.0.0", A, A),
        alpha_source=AlphaSourceRecord("stub_source", (ModelRecord("org/model", "r1", A, "MIT"),), None),
        params={"choke_px": "0.5", "haze": "true"},
        backdrop=ToolBackdrop((130, 130, 130), 5, 3),
        host=HostRecord("cpu", 1, {"numpy": "2.5.4"}),
    )
    fields.update(changes)
    return RecordParts(**fields)


def planes(frames: int = 2) -> np.ndarray:
    return np.arange(frames * 12, dtype=np.uint8).reshape(frames, 3, 4) * 9


def test_a_written_set_is_named_by_its_id_and_hashes_as_recorded(tmp_path: Path) -> None:
    data = planes()
    directory = write_plate_set(tmp_path, "clip", data, parts())
    digest = plates_sha256(data)
    assert directory == tmp_path / "clip" / digest[:16]
    text = (directory / PLATE_RECORD_FILE).read_text("utf-8")
    assert f'plates_sha256: "{digest}"' in text
    for index in range(2):
        name = f"alpha/{index:06d}.png"
        file_bytes = (directory / name).read_bytes()
        assert f'"{name}": "{hashlib.sha256(file_bytes).hexdigest()}"' in text
        plane = cv2.imread(str(directory / name), cv2.IMREAD_UNCHANGED)
        assert plane.dtype == np.uint8 and plane.ndim == 2
        assert np.array_equal(plane, data[index])
    assert sorted(p.name for p in (tmp_path / "clip").iterdir()) == [digest[:16]], "no leftovers"


def test_the_record_text_has_the_bakers_shape() -> None:
    text = record_text(parts(), "b" * 64, {"alpha/000000.png": A})
    assert text.startswith("(\n    format_version: 1,\n    source: (\n")
    assert "decoded_sha256: Some(" in text and "seed_mask_sha256: None" in text
    assert "srgb8: (130, 130, 130)" in text
    assert text.index("choke_px") < text.index('"haze"'), "maps are sorted"


def test_an_identical_rerun_reuses_the_set_and_a_different_record_is_refused(tmp_path: Path) -> None:
    first = write_plate_set(tmp_path, "clip", planes(), parts())
    again = write_plate_set(tmp_path, "clip", planes(), parts())
    assert again == first
    with pytest.raises(PlateSetError):
        write_plate_set(tmp_path, "clip", planes(), parts(params={"choke_px": "1.0"}))
    assert (first / PLATE_RECORD_FILE).read_text("utf-8").count('"0.5"') == 1


def test_install_copies_a_verified_set_and_never_overwrites(tmp_path: Path) -> None:
    staged = write_plate_set(tmp_path / "staging", "clip", planes(), parts())
    installed = install_plate_set(staged, tmp_path / "root", "clip")
    assert installed == tmp_path / "root" / "clip" / staged.name
    assert (installed / PLATE_RECORD_FILE).read_bytes() == (staged / PLATE_RECORD_FILE).read_bytes()
    assert install_plate_set(staged, tmp_path / "root", "clip") == installed
    (installed / PLATE_RECORD_FILE).write_text("changed", "utf-8")
    with pytest.raises(PlateSetError):
        install_plate_set(staged, tmp_path / "root", "clip")


def test_what_the_baker_would_refuse_is_refused_here(tmp_path: Path) -> None:
    bad_parts = [
        parts(tool=PlateTool("tool id", "1", A, None)),
        parts(tool=PlateTool("tool/x", "1", A, None)),
        parts(alpha_source=AlphaSourceRecord("../x", (), None)),
        parts(alpha_source=AlphaSourceRecord("s", (ModelRecord("org/../m", "r", A, "MIT"),), None)),
        parts(tool=PlateTool("t", "1", "ABC", None)),
        parts(source=PlateSource("dir/clip.mp4", A, None, "d", 2, 4, 3)),
    ]
    for bad in bad_parts:
        with pytest.raises(RecordError):
            write_plate_set(tmp_path, "clip", planes(), bad)
    with pytest.raises(RecordError):
        write_plate_set(tmp_path, "clip/x", planes(), parts())
    with pytest.raises(PlateSetError):
        write_plate_set(tmp_path, "clip", planes(3), parts())
    with pytest.raises(PlateSetError):
        write_plate_set(tmp_path, "clip", planes().astype(np.uint16), parts())


def test_strings_are_escaped_and_control_characters_refused() -> None:
    assert ron_string('a "b" \\ c') == '"a \\"b\\" \\\\ c"'
    with pytest.raises(RecordError):
        ron_string("line\nbreak")


def test_the_tree_hash_follows_source_and_ignores_byte_code(tmp_path: Path) -> None:
    (tmp_path / "pkg").mkdir()
    (tmp_path / "pkg" / "a.py").write_text("x = 1\n", "utf-8")
    before = tree_sha256(tmp_path)
    (tmp_path / "pkg" / "__pycache__").mkdir()
    (tmp_path / "pkg" / "__pycache__" / "a.cpython-312.pyc").write_bytes(b"\0")
    (tmp_path / ".hidden").write_text("ignored", "utf-8")
    assert tree_sha256(tmp_path) == before
    (tmp_path / "pkg" / "a.py").write_text("x = 2\n", "utf-8")
    assert tree_sha256(tmp_path) != before
