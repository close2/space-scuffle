"""Tests of the model pins: vendored code and weights are checked before use (stop rule S-P2).

Responsibility
    Asserts, without torch, that the committed vendored trees hash to their pins and carry their
    licences, that an edited copy is refused, that weights are refused for a wrong size or hash
    (and an import or a failed download writes nothing), that a missing file names the command that
    fetches it, and that ``MATTING_HOME`` is required.

How it fits
    Runs in CI's light job and through ``tools/matting/run pytest``. The weights cases use a pin
    whose "weights" are a small temporary file, so they need no download.

Invariants
    - The pins of ``matting.models`` are the ones the records carry; a test that changed them
      would hide a re-pin, so they are read, never rewritten.
"""

from __future__ import annotations

import dataclasses
import hashlib
import shutil
import sys
from pathlib import Path

import pytest

from matting.errors import ModelError
from matting.models import (
    BIREFNET,
    MATANYONE2,
    PINS,
    VENDOR_DIR,
    ModelPin,
    check_vendored,
    check_weights_file,
    fetch_weights,
    import_weights,
    load_vendored,
    matting_home,
    verified_weights,
    weights_path,
)


def small_pin(tmp_path: Path, content: bytes = b"weights of a test pin") -> tuple[ModelPin, Path]:
    source = tmp_path / "source.bin"
    source.write_bytes(content)
    pin = dataclasses.replace(
        MATANYONE2,
        id="test/pin",
        weights_file="w.bin",
        weights_sha256=hashlib.sha256(content).hexdigest(),
        weights_bytes=len(content),
        weights_url=source.as_uri(),
    )
    return pin, source


def test_the_vendored_trees_match_their_pins_and_carry_their_licences() -> None:
    for pin in (MATANYONE2, BIREFNET):
        directory = check_vendored(pin)
        assert (directory / "SOURCE.txt").is_file()
        assert pin.revision in (directory / "SOURCE.txt").read_text("utf-8")
    assert (VENDOR_DIR / "matanyone2" / "LICENSE.txt").read_text("utf-8").startswith("# S-Lab License 1.0")
    assert "non-commercial" in (VENDOR_DIR / "matanyone2" / "LICENSE.txt").read_text("utf-8")
    assert (VENDOR_DIR / "birefnet" / "LICENSE").read_text("utf-8").startswith("MIT License")
    assert "non-commercial" in MATANYONE2.licence
    assert BIREFNET.licence == "MIT"


def test_the_pins_are_the_reviewed_hashes() -> None:
    assert MATANYONE2.revision == "0079197acd6d16a741f71558809c06c586c579e0"
    assert MATANYONE2.weights_sha256 == "5e9821e4087231427376b437c85bb6e072b41e582314f06fd524f75bc4af5914"
    assert BIREFNET.revision == "eccde0a8cbdce7ac5fecfeb06340fe7b949e85d9"
    assert BIREFNET.weights_sha256 == "a9875de5b1e6c8eb5fdaa8c727a82927ce442cdc87ba3abee6a77e6fa46c25bb"
    assert set(PINS) == {MATANYONE2.id, BIREFNET.id}
    record = MATANYONE2.record()
    assert (record.id, record.revision, record.weights_sha256) == (
        MATANYONE2.id, MATANYONE2.revision, MATANYONE2.weights_sha256
    )


def test_an_edited_vendored_copy_is_refused(tmp_path: Path) -> None:
    vendor = tmp_path / "vendor"
    shutil.copytree(VENDOR_DIR / "birefnet", vendor / "birefnet")
    assert check_vendored(BIREFNET, vendor) == vendor / "birefnet"
    code = vendor / "birefnet" / "birefnet_matting" / "BiRefNet_config.py"
    code.write_text(code.read_text("utf-8") + "\n", "utf-8")
    with pytest.raises(ModelError, match="was edited"):
        check_vendored(BIREFNET, vendor)
    with pytest.raises(ModelError, match="is missing"):
        check_vendored(MATANYONE2, vendor)


def test_load_vendored_appends_its_root_once(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> None:
    vendor = tmp_path / "vendor"
    shutil.copytree(VENDOR_DIR / "birefnet", vendor / "birefnet")
    monkeypatch.setattr(sys, "path", list(sys.path))
    first = load_vendored(BIREFNET, vendor)
    load_vendored(BIREFNET, vendor)
    assert sys.path.count(str(first)) == 1
    assert sys.path[-1] == str(first)


def test_weights_are_refused_for_a_wrong_size_or_hash(tmp_path: Path) -> None:
    pin, source = small_pin(tmp_path)
    check_weights_file(pin, source)
    with pytest.raises(ModelError, match="bytes, the pin is"):
        check_weights_file(dataclasses.replace(pin, weights_bytes=pin.weights_bytes + 1), source)
    with pytest.raises(ModelError, match="stop rule S-P2"):
        check_weights_file(dataclasses.replace(pin, weights_sha256="0" * 64), source)
    with pytest.raises(ModelError, match="are missing"):
        check_weights_file(pin, tmp_path / "absent.bin")


def test_import_checks_before_it_writes(tmp_path: Path) -> None:
    pin, source = small_pin(tmp_path)
    home = tmp_path / "home"
    target = import_weights(pin, source, home)
    assert target == weights_path(pin, home) and target.read_bytes() == source.read_bytes()
    assert target.parent == home / "weights" / "test__pin" / pin.revision
    assert verified_weights(pin, home) == target

    other = tmp_path / "other"
    wrong = dataclasses.replace(pin, id="test/wrong", weights_sha256="1" * 64)
    with pytest.raises(ModelError):
        import_weights(wrong, source, other)
    assert not other.exists()


def test_a_fetch_installs_only_a_matching_download(tmp_path: Path) -> None:
    pin, _ = small_pin(tmp_path)
    home = tmp_path / "home"
    assert fetch_weights(pin, home).read_bytes() == b"weights of a test pin"

    wrong = dataclasses.replace(pin, id="test/wrong", weights_sha256="2" * 64)
    with pytest.raises(ModelError, match="stop rule S-P2"):
        fetch_weights(wrong, home)
    folder = weights_path(wrong, home).parent
    assert list(folder.iterdir()) == [], "neither the weights nor the .part file may remain"

    absent = dataclasses.replace(pin, id="test/absent", weights_url=(tmp_path / "nothing").as_uri())
    with pytest.raises(ModelError, match="failed"):
        fetch_weights(absent, home)
    assert list(weights_path(absent, home).parent.iterdir()) == []


def test_missing_weights_name_the_command_that_fetches_them(tmp_path: Path) -> None:
    pin, _ = small_pin(tmp_path)
    with pytest.raises(ModelError, match="tools/matting/run weights --fetch"):
        verified_weights(pin, tmp_path / "empty")


def test_matting_home_is_required_and_absolute(monkeypatch: pytest.MonkeyPatch, tmp_path: Path) -> None:
    monkeypatch.delenv("MATTING_HOME", raising=False)
    with pytest.raises(ModelError, match="unset"):
        matting_home()
    monkeypatch.setenv("MATTING_HOME", "relative/home")
    with pytest.raises(ModelError, match="relative"):
        matting_home()
    monkeypatch.setenv("MATTING_HOME", str(tmp_path))
    assert matting_home() == tmp_path
