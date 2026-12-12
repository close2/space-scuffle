"""The plate writer: alpha planes and their ``plates.ron`` record, content-addressed (plan D-2).

Responsibility
    ``write_plate_set`` writes one plate set: ``alpha/000000.png`` … (8-bit grey PNG, the clip's
    full frame size, one per source frame) and ``plates.ron``, the strict RON record the baker
    parses (``crates/asset_baker/src/plates/record.rs``). It computes ``plates_sha256`` over the
    concatenated planes, the hash of every file, and names the directory by the plate-set id (the
    first 16 hex digits of ``plates_sha256``). ``tree_sha256`` and ``lock_sha256`` fix the tool's
    own source and lock file in the record; ``host_record`` describes the machine.

How it fits
    ``pipeline`` writes the set into a staging directory, has the baker verify it, and only then
    moves it into the plates root (``assets/plates/`` under O-4 (a), or a scratch store). The
    record's field order and types mirror the baker's ``PlateRecord``; the round-trip test
    (``tests/test_round_trip.py``) has the baker parse what this module writes.

Invariants
    - Identifiers satisfy the baker's rule (``[A-Za-z0-9_.-]``, model ids also ``/``, no ``..``)
      and hashes are 64 lowercase hex digits; anything else raises ``RecordError`` here, before
      the baker would refuse it.
    - A plate set's directory is never overwritten. A second run that wrote the same alpha and the
      same record reuses it; a different record for the same alpha raises ``PlateSetError``.
    - Writing is atomic per set: files go into a temporary sibling that is renamed into place.
"""

from __future__ import annotations

import hashlib
import os
import platform
import shutil
import tempfile
from collections.abc import Mapping
from dataclasses import dataclass, field
from pathlib import Path

import cv2
import numpy as np

from matting.backdrop import ToolBackdrop
from matting.errors import PlateSetError, RecordError
from matting.sources import ModelRecord

PLATE_RECORD_FORMAT_VERSION = 1
"""The ``plates.ron`` format the baker reads (``PLATE_RECORD_FORMAT_VERSION``)."""

PLATE_RECORD_FILE = "plates.ron"
"""File name of the record inside a plate-set directory."""

PLATE_SET_ID_DIGITS = 16
"""Hex digits of ``plates_sha256`` that name a plate set's directory."""

LOCK_FILE = "uv.lock"
"""The dependency lock file whose hash goes into ``tool.lock_sha256``."""


@dataclass(frozen=True)
class PlateSource:
    """The clip a plate set was matted from (``PlateSource`` in the baker).

    Attributes:
        clip_file: file name of the clip, no directory.
        clip_sha256: SHA-256 of the clip file.
        decoded_sha256: SHA-256 of the canonical decode's raw stream; ``None`` for another decoder.
        decoder: the decoder the tool matted, as text.
        frames: number of source frames.
        width: frame width in pixels.
        height: frame height in pixels.
        model_input_sha256: SHA-256 of the raw stream of the decode the alpha source's models
            read (``model_input``), when it is not the canonical one; ``None`` otherwise.
        model_input_decoder: that decode, as text; ``None`` with it.
    """

    clip_file: str
    clip_sha256: str
    decoded_sha256: str | None
    decoder: str
    frames: int
    width: int
    height: int
    model_input_sha256: str | None = None
    model_input_decoder: str | None = None


@dataclass(frozen=True)
class PlateTool:
    """The tool that wrote a plate set (``PlateTool`` in the baker).

    Attributes:
        id: tool identifier.
        version: tool version.
        tree_sha256: hash of the tool's source tree at run time (``tree_sha256``).
        lock_sha256: hash of the dependency lock file, if any.
    """

    id: str
    version: str
    tree_sha256: str
    lock_sha256: str | None


@dataclass(frozen=True)
class AlphaSourceRecord:
    """The alpha source of a plate set (``AlphaSourceRecord`` in the baker).

    Attributes:
        id: source identifier.
        models: every model the source ran.
        seed_mask_sha256: SHA-256 of the seed mask file the source started from, if any.
    """

    id: str
    models: tuple[ModelRecord, ...]
    seed_mask_sha256: str | None


@dataclass(frozen=True)
class HostRecord:
    """The host, for the record only (``HostRecord`` in the baker).

    Attributes:
        cpu: CPU model.
        threads: threads the tool used.
        libraries: library name → version.
    """

    cpu: str
    threads: int
    libraries: Mapping[str, str] = field(default_factory=dict)


@dataclass(frozen=True)
class RecordParts:
    """Everything of ``plates.ron`` except the hashes the writer computes.

    Attributes:
        source: the clip.
        tool: the tool.
        alpha_source: the alpha source.
        params: every parameter of the run, name → text.
        backdrop: the tool's backdrop measure.
        host: the host.
    """

    source: PlateSource
    tool: PlateTool
    alpha_source: AlphaSourceRecord
    params: Mapping[str, str]
    backdrop: ToolBackdrop
    host: HostRecord


def check_id(field_name: str, value: str, slash_allowed: bool = False) -> None:
    """Refuse an identifier the baker would refuse.

    Raises:
        RecordError: naming the field and the value.
    """

    def allowed(char: str) -> bool:
        return (char.isascii() and char.isalnum()) or char in "_.-" or (slash_allowed and char == "/")

    if not value or not all(allowed(char) for char in value) or ".." in value:
        raise RecordError(f"{field_name} '{value}' is not a plain identifier")


def check_hash(field_name: str, value: str) -> None:
    """Refuse anything but 64 lowercase hex digits.

    Raises:
        RecordError: naming the field and the value.
    """
    if len(value) != 64 or any(char not in "0123456789abcdef" for char in value):
        raise RecordError(f"{field_name} '{value}' is not a lowercase SHA-256")


def ron_string(value: str) -> str:
    """A RON string literal: quotes and backslashes escaped.

    Raises:
        RecordError: for a control character, which the record never needs.
    """
    if any(ord(char) < 0x20 or ord(char) == 0x7F for char in value):
        raise RecordError(f"{value!r} holds a control character")
    return '"' + value.replace("\\", "\\\\").replace('"', '\\"') + '"'


def _option(value: str | None) -> str:
    return "None" if value is None else f"Some({ron_string(value)})"


def _map(entries: Mapping[str, str], indent: str) -> str:
    if not entries:
        return "{}"
    lines = "".join(
        f"{indent}    {ron_string(key)}: {ron_string(entries[key])},\n" for key in sorted(entries)
    )
    return "{\n" + lines + indent + "}"


def plate_file(index: int) -> str:
    """The relative path of frame ``index``'s plate."""
    return f"alpha/{index:06d}.png"


def plates_sha256(planes: np.ndarray) -> str:
    """SHA-256 over the planes concatenated in frame order, row-major, one byte per pixel."""
    digest = hashlib.sha256()
    for plane in planes:
        digest.update(np.ascontiguousarray(plane, dtype=np.uint8).tobytes())
    return digest.hexdigest()


def check_parts(parts: RecordParts) -> None:
    """Check every identifier and hash of the record's parts as the baker will.

    Raises:
        RecordError: naming the first bad field.
    """
    check_id("tool.id", parts.tool.id)
    check_id("alpha_source.id", parts.alpha_source.id)
    for model in parts.alpha_source.models:
        check_id("alpha_source.models.id", model.id, slash_allowed=True)
        check_hash("weights_sha256", model.weights_sha256)
    for name, value in (
        ("source.clip_sha256", parts.source.clip_sha256),
        ("source.decoded_sha256", parts.source.decoded_sha256),
        ("source.model_input_sha256", parts.source.model_input_sha256),
        ("tool.tree_sha256", parts.tool.tree_sha256),
        ("tool.lock_sha256", parts.tool.lock_sha256),
        ("alpha_source.seed_mask_sha256", parts.alpha_source.seed_mask_sha256),
    ):
        if value is not None:
            check_hash(name, value)
    if "/" in parts.source.clip_file or not parts.source.clip_file:
        raise RecordError(f"source.clip_file '{parts.source.clip_file}' must be a bare file name")


def record_text(parts: RecordParts, planes_hash: str, files: Mapping[str, str]) -> str:
    """The ``plates.ron`` text, fields in the baker's order."""
    source, tool, alpha, host, backdrop = (
        parts.source,
        parts.tool,
        parts.alpha_source,
        parts.host,
        parts.backdrop,
    )
    models = ", ".join(
        f"(id: {ron_string(m.id)}, revision: {ron_string(m.revision)}, "
        f"weights_sha256: {ron_string(m.weights_sha256)}, licence: {ron_string(m.licence)})"
        for m in alpha.models
    )
    srgb = ", ".join(str(int(value)) for value in backdrop.srgb8)
    return f"""(
    format_version: {PLATE_RECORD_FORMAT_VERSION},
    source: (
        clip_file: {ron_string(source.clip_file)},
        clip_sha256: {ron_string(source.clip_sha256)},
        decoded_sha256: {_option(source.decoded_sha256)},
        decoder: {ron_string(source.decoder)},
        frames: {source.frames},
        width: {source.width},
        height: {source.height},
        model_input_sha256: {_option(source.model_input_sha256)},
        model_input_decoder: {_option(source.model_input_decoder)},
    ),
    tool: (
        id: {ron_string(tool.id)},
        version: {ron_string(tool.version)},
        tree_sha256: {ron_string(tool.tree_sha256)},
        lock_sha256: {_option(tool.lock_sha256)},
    ),
    alpha_source: (
        id: {ron_string(alpha.id)},
        models: [{models}],
        seed_mask_sha256: {_option(alpha.seed_mask_sha256)},
    ),
    params: {_map(parts.params, "    ")},
    backdrop: (
        srgb8: ({srgb}),
        spatial_range_lin_milli: {backdrop.spatial_range_lin_milli},
        noise_oklab_milli: {backdrop.noise_oklab_milli},
    ),
    host: (
        cpu: {ron_string(host.cpu)},
        threads: {host.threads},
        libraries: {_map(host.libraries, "        ")},
    ),
    plates_sha256: {ron_string(planes_hash)},
    files_sha256: {_map(files, "    ")},
)
"""


def _write_png(path: Path, plane: np.ndarray) -> None:
    """Write one 8-bit grey PNG.

    Raises:
        PlateSetError: when OpenCV reports a failure.
    """
    if not cv2.imwrite(str(path), plane, [cv2.IMWRITE_PNG_COMPRESSION, 9]):
        raise PlateSetError(f"cannot write '{path}'")


def _same_set(existing: Path, staged: Path) -> bool:
    """Whether two plate-set directories hold the same record and the same files."""
    names = [PLATE_RECORD_FILE] + sorted(p.name for p in (staged / "alpha").iterdir())
    for name in names:
        relative = name if name == PLATE_RECORD_FILE else f"alpha/{name}"
        old, new = existing / relative, staged / relative
        if not old.is_file() or old.read_bytes() != new.read_bytes():
            return False
    return sorted(p.name for p in (existing / "alpha").iterdir()) == names[1:]


def write_plate_set(root: Path, clip_stem: str, planes: np.ndarray, parts: RecordParts) -> Path:
    """Write a plate set under ``root/<clip_stem>/<plate-set-id>/`` and return its directory.

    Args:
        root: the plates root (a staging directory, ``assets/plates/`` or a scratch store).
        clip_stem: the clip's file stem, ``[A-Za-z0-9_.-]``.
        planes: the plates, ``(n, h, w)`` uint8, ``n``, ``h``, ``w`` as in ``parts.source``.
        parts: the record without its hashes.

    Raises:
        RecordError: for a bad identifier, hash or string in ``parts``.
        PlateSetError: for planes that do not match the source, a failed write, or a different
            record already in the set's directory.
    """
    check_id("clip stem", clip_stem)
    check_parts(parts)
    source = parts.source
    if planes.dtype != np.uint8 or planes.shape != (source.frames, source.height, source.width):
        raise PlateSetError(
            f"planes are {planes.shape} {planes.dtype}, the source is "
            f"{(source.frames, source.height, source.width)} uint8"
        )
    planes_hash = plates_sha256(planes)
    final = root / clip_stem / planes_hash[:PLATE_SET_ID_DIGITS]
    final.parent.mkdir(parents=True, exist_ok=True)
    staged = Path(tempfile.mkdtemp(prefix=f".{final.name}-", dir=final.parent))
    try:
        (staged / "alpha").mkdir()
        files: dict[str, str] = {}
        for index, plane in enumerate(planes):
            name = plate_file(index)
            _write_png(staged / name, plane)
            files[name] = hashlib.sha256((staged / name).read_bytes()).hexdigest()
        (staged / PLATE_RECORD_FILE).write_text(record_text(parts, planes_hash, files), "utf-8")
        if final.exists():
            if not _same_set(final, staged):
                raise PlateSetError(
                    f"'{final}' already holds a plate set of the same alpha with a different "
                    "record or files; remove one of them by hand (plate sets are never overwritten)"
                )
            return final
        os.rename(staged, final)
        return final
    finally:
        if staged.exists():
            shutil.rmtree(staged)


def install_plate_set(staged: Path, root: Path, clip_stem: str) -> Path:
    """Copy a verified plate set from ``staged`` into ``root/<clip_stem>/<id>/`` and return it.

    The copy goes into a temporary sibling first and is renamed into place, so the plates root
    never holds a partial set (``staged`` may lie on another file system).

    Raises:
        PlateSetError: when a different set already holds the directory.
    """
    final = root / clip_stem / staged.name
    if final.exists():
        if not _same_set(final, staged):
            raise PlateSetError(
                f"'{final}' already holds a plate set of the same alpha with a different record "
                "or files; remove one of them by hand (plate sets are never overwritten)"
            )
        return final
    final.parent.mkdir(parents=True, exist_ok=True)
    temporary = Path(tempfile.mkdtemp(prefix=f".{final.name}-", dir=final.parent))
    try:
        shutil.copytree(staged, temporary / "set")
        os.rename(temporary / "set", final)
    finally:
        shutil.rmtree(temporary)
    return final

def _hashed_files(directory: Path) -> list[Path]:
    """Every file of the tool tree that ``tree_sha256`` covers, sorted by relative path.

    Hidden entries and Python byte-code caches are left out: they are not source.
    """
    found = []
    for path in sorted(directory.rglob("*")):
        relative = path.relative_to(directory)
        if any(part.startswith(".") or part == "__pycache__" for part in relative.parts):
            continue
        if path.is_file() and path.suffix != ".pyc":
            found.append(path)
    return found


def tree_sha256(directory: Path) -> str:
    """The hash of the tool's source tree: SHA-256 of ``<relative path> <file sha256>\\n`` lines,
    one per file in sorted order (hidden entries and byte code excluded)."""
    lines = "".join(
        f"{path.relative_to(directory).as_posix()} {hashlib.sha256(path.read_bytes()).hexdigest()}\n"
        for path in _hashed_files(directory)
    )
    return hashlib.sha256(lines.encode("utf-8")).hexdigest()


def lock_sha256(directory: Path) -> str:
    """SHA-256 of the tool's ``uv.lock``.

    Raises:
        RecordError: when the lock file is missing (the tool always runs from its lock).
    """
    lock = directory / LOCK_FILE
    if not lock.is_file():
        raise RecordError(f"'{lock}' is missing; the tool runs only from its lock file")
    return hashlib.sha256(lock.read_bytes()).hexdigest()


def cpu_model() -> str:
    """The CPU model from ``/proc/cpuinfo``, else the platform's description."""
    cpuinfo = Path("/proc/cpuinfo")
    if cpuinfo.is_file():
        for line in cpuinfo.read_text("utf-8", errors="replace").splitlines():
            if line.startswith("model name"):
                return line.split(":", 1)[1].strip()
    return platform.processor() or platform.machine() or "unknown"
