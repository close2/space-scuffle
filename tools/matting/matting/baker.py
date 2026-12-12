"""The tool's only link to the Rust side: running the ``asset_baker`` binary.

Responsibility
    Locates the repository (this tool lives at ``tools/matting/`` inside it) and the
    ``asset_baker`` binary, and runs its subcommands with their output captured: ``decode-frames``
    (the decoder of record, D-3) and ``plates verify`` (the round trip, D-13).

How it fits
    ``decode`` and ``pipeline`` call ``run_baker``. The dependency points one way only: the tool
    calls the baker binary, and no Rust crate depends on the tool (D-1).

Invariants
    - The binary is named explicitly, by ``--asset-baker`` or the ``MATTING_ASSET_BAKER``
      variable. There is no search for a build that might be stale; a missing binary is an error
      that says how to build one.
    - A nonzero exit status raises ``BakerError`` with the command and everything it printed.
"""

from __future__ import annotations

import os
import subprocess
from dataclasses import dataclass
from pathlib import Path

from matting.errors import BakerError

BAKER_ENV = "MATTING_ASSET_BAKER"
"""Environment variable naming the ``asset_baker`` executable."""

BUILD_HINT = (
    "build it with `cargo build --locked -p asset_baker --bin asset_baker` and pass its path "
    f"with --asset-baker or {BAKER_ENV}"
)
"""How to obtain the binary, repeated in every error about it."""


def tool_dir() -> Path:
    """The directory ``tools/matting/`` this package lives in."""
    return Path(__file__).resolve().parent.parent


def repo_root() -> Path:
    """The repository root, two levels above ``tools/matting/``.

    Raises:
        BakerError: when that directory holds no ``assets/`` bundle (the tool was copied out).
    """
    root = tool_dir().parent.parent
    if not (root / "assets" / "catalog").is_dir():
        raise BakerError(f"'{root}' is not the Space Scuffle repository (no assets/catalog)")
    return root


def resolve_baker(explicit: Path | None) -> Path:
    """The ``asset_baker`` executable: ``explicit`` if given, else ``$MATTING_ASSET_BAKER``.

    Raises:
        BakerError: when neither names an executable file.
    """
    chosen = explicit if explicit is not None else os.environ.get(BAKER_ENV)
    if not chosen:
        raise BakerError(f"no asset_baker binary given; {BUILD_HINT}")
    path = Path(chosen)
    if not path.is_file() or not os.access(path, os.X_OK):
        raise BakerError(f"'{path}' is not an executable asset_baker; {BUILD_HINT}")
    return path


@dataclass(frozen=True)
class BakerRun:
    """The captured result of one successful baker command.

    Attributes:
        command: the argument vector that ran.
        stdout: everything printed on standard output.
        stderr: everything printed on standard error.
    """

    command: tuple[str, ...]
    stdout: str
    stderr: str


def run_baker(baker: Path, arguments: list[str]) -> BakerRun:
    """Run ``baker`` with ``arguments`` and capture its output.

    Raises:
        BakerError: when it cannot start or exits nonzero; the message holds its output.
    """
    command = (str(baker), *arguments)
    try:
        finished = subprocess.run(command, capture_output=True, text=True, check=False)
    except OSError as error:
        raise BakerError(f"cannot run {' '.join(command)}: {error}") from error
    if finished.returncode != 0:
        raise BakerError(
            f"{' '.join(command)} exited with status {finished.returncode}\n"
            f"--- stdout ---\n{finished.stdout}--- stderr ---\n{finished.stderr}"
        )
    return BakerRun(command=command, stdout=finished.stdout, stderr=finished.stderr)
