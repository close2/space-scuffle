"""The models the alpha sources run: their pins, vendored code and weights (plan D-3, stop rule S-P2).

Responsibility
    Holds one ``ModelPin`` per model, with everything that fixes what runs: the upstream id and
    revision, the licence, the SHA-256 of the vendored code under ``matting/vendor/`` and of the
    weights file, and where the weights are fetched from. It checks both hashes **before** anything
    is imported or loaded, fetches or imports weights into ``MATTING_HOME`` (never into git), and
    puts a verified vendored tree on the module path.

How it fits
    ``sources.matanyone2_haze`` and ``sources.birefnet_haze`` call ``load_vendored`` and
    ``verified_weights`` before they import torch code or read a weights file; ``cli``'s
    ``weights`` command reports, fetches and imports weights. Each pin's ``record`` is the
    ``ModelRecord`` a plate set's ``alpha_source.models`` carries, which WP-H's ``accepted_tools``
    lists (P-8).

Invariants
    - A vendored tree is imported only when its tree hash equals its pin, and a weights file is
      returned only when its SHA-256 equals its pin. A mismatch raises ``ModelError``; nothing is
      re-pinned to what was found (S-P2).
    - Weights live under ``$MATTING_HOME/weights/<model>/<revision>/``; a download or an import
      writes a ``.part`` file and renames it only after its hash matched.
    - No model code is downloaded: the vendored copy is the code, and ``trust_remote_code`` is
      never used.
"""

from __future__ import annotations

import importlib.metadata
import os
import shutil
import sys
import urllib.request
from dataclasses import dataclass
from pathlib import Path

from matting.decode import file_sha256
from matting.errors import ModelError
from matting.plates import tree_sha256
from matting.sources import ModelRecord

HOME_ENV = "MATTING_HOME"
"""Environment variable naming the contained environment's root (``tools/matting/run`` sets it)."""

VENDOR_DIR = Path(__file__).resolve().parent / "vendor"
"""The vendored model code, one directory per model, each a module-path root."""

DOWNLOAD_BLOCK = 1 << 20
"""Bytes read per step of a download."""


@dataclass(frozen=True)
class ModelPin:
    """Everything that fixes one model.

    Attributes:
        id: the upstream identifier (a repository name), recorded as ``models[].id``.
        revision: the upstream commit the code and the weights come from.
        licence: the licence of code and weights, as recorded.
        vendor_dir: the directory under ``matting/vendor/`` that holds the code.
        code_sha256: the tree hash (``plates.tree_sha256``) of that directory.
        weights_file: the weights file's name.
        weights_sha256: its SHA-256.
        weights_bytes: its size in bytes.
        weights_url: where ``weights --fetch`` downloads it, at ``revision``.
    """

    id: str
    revision: str
    licence: str
    vendor_dir: str
    code_sha256: str
    weights_file: str
    weights_sha256: str
    weights_bytes: int
    weights_url: str

    def record(self) -> ModelRecord:
        """The model as a plate set's record names it."""
        return ModelRecord(
            id=self.id, revision=self.revision, weights_sha256=self.weights_sha256, licence=self.licence
        )


MATANYONE2 = ModelPin(
    id="pq-yang/MatAnyone2",
    revision="0079197acd6d16a741f71558809c06c586c579e0",
    licence="S-Lab License 1.0 (non-commercial use only)",
    vendor_dir="matanyone2",
    code_sha256="6f38c8381312f5fcbd55a5b498da3428a0f889b532ddb3c9b9b8163129085cd4",
    weights_file="matanyone2.pth",
    weights_sha256="5e9821e4087231427376b437c85bb6e072b41e582314f06fd524f75bc4af5914",
    weights_bytes=141_429_115,
    weights_url="https://github.com/pq-yang/MatAnyone2/releases/download/v1.0.0/matanyone2.pth",
)
"""MatAnyone 2, the production subject-alpha model (owner, 2026-12-09)."""

BIREFNET = ModelPin(
    id="ZhengPeng7/BiRefNet-matting",
    revision="eccde0a8cbdce7ac5fecfeb06340fe7b949e85d9",
    licence="MIT",
    vendor_dir="birefnet",
    code_sha256="91f678f11705650a5d2e7bdfcf6c9dae0b3f5afe8096537d8eb34835e601d2dd",
    weights_file="model.safetensors",
    weights_sha256="a9875de5b1e6c8eb5fdaa8c727a82927ce442cdc87ba3abee6a77e6fa46c25bb",
    weights_bytes=884_878_856,
    weights_url=(
        "https://huggingface.co/ZhengPeng7/BiRefNet-matting/resolve/"
        "eccde0a8cbdce7ac5fecfeb06340fe7b949e85d9/model.safetensors"
    ),
)
"""BiRefNet-matting: the first-frame seeder of MatAnyone 2, and the source ``birefnet_haze``."""

PINS: dict[str, ModelPin] = {pin.id: pin for pin in (MATANYONE2, BIREFNET)}
"""Every pinned model by id."""


def matting_home() -> Path:
    """The contained environment's root, ``$MATTING_HOME``.

    Raises:
        ModelError: when the variable is unset or relative (run through ``tools/matting/run``).
    """
    value = os.environ.get(HOME_ENV)
    if not value or not Path(value).is_absolute():
        raise ModelError(
            f"{HOME_ENV} is {'unset' if not value else f'relative ({value!r})'}; run the tool "
            "through tools/matting/run, which keeps the weights under it"
        )
    return Path(value)


def weights_path(pin: ModelPin, home: Path) -> Path:
    """Where a model's weights live: ``<home>/weights/<id with / as __>/<revision>/<file>``."""
    return home / "weights" / pin.id.replace("/", "__") / pin.revision / pin.weights_file


def check_vendored(pin: ModelPin, vendor: Path = VENDOR_DIR) -> Path:
    """Check a model's vendored code against its pin and return its directory.

    Raises:
        ModelError: when the directory is missing or its tree hash differs from the pin.
    """
    directory = vendor / pin.vendor_dir
    if not directory.is_dir():
        raise ModelError(f"the vendored code of {pin.id} is missing: '{directory}'")
    found = tree_sha256(directory)
    if found != pin.code_sha256:
        raise ModelError(
            f"the vendored code of {pin.id} in '{directory}' hashes {found}, its pin is "
            f"{pin.code_sha256}; the copy was edited (stop rule S-P2: restore it, never re-pin)"
        )
    return directory


def load_vendored(pin: ModelPin, vendor: Path = VENDOR_DIR) -> Path:
    """Check a model's vendored code and put its directory on the module path.

    The vendored packages keep their upstream absolute imports (``matanyone2.model…``), so their
    directory must be a module-path root; it is added once, at the end of ``sys.path``, so that
    it can never shadow an installed library.

    Raises:
        ModelError: as ``check_vendored``.
    """
    directory = str(check_vendored(pin, vendor))
    if directory not in sys.path:
        sys.path.append(directory)
    return Path(directory)


def check_weights_file(pin: ModelPin, path: Path) -> None:
    """Check that ``path`` holds exactly the pinned weights.

    Raises:
        ModelError: when the file is missing, or its size or SHA-256 differs from the pin.
    """
    if not path.is_file():
        raise ModelError(f"the weights of {pin.id} are missing: '{path}'")
    size = path.stat().st_size
    if size != pin.weights_bytes:
        raise ModelError(
            f"the weights '{path}' of {pin.id} are {size} bytes, the pin is {pin.weights_bytes}"
        )
    found = file_sha256(path)
    if found != pin.weights_sha256:
        raise ModelError(
            f"the weights '{path}' of {pin.id} hash {found}, the pin is {pin.weights_sha256} "
            "(stop rule S-P2: a different file, never loaded and never re-pinned)"
        )


def verified_weights(pin: ModelPin, home: Path | None = None) -> Path:
    """The path of a model's weights, after their hash matched the pin.

    Args:
        pin: the model.
        home: the environment root; ``matting_home()`` when ``None``.

    Raises:
        ModelError: when the weights are missing (the message names the command that fetches
            them) or differ from the pin.
    """
    path = weights_path(pin, home or matting_home())
    if not path.is_file():
        raise ModelError(
            f"the weights of {pin.id} are not in '{path}'; fetch them with "
            "`tools/matting/run weights --fetch` (or `--import <file>` for a local copy)"
        )
    check_weights_file(pin, path)
    return path


def _install(pin: ModelPin, part: Path, target: Path) -> Path:
    """Check a finished ``.part`` file and rename it to the target, or delete it."""
    try:
        check_weights_file(pin, part)
    except ModelError:
        part.unlink(missing_ok=True)
        raise
    part.replace(target)
    return target


def import_weights(pin: ModelPin, source: Path, home: Path | None = None) -> Path:
    """Copy a local weights file into the environment after checking it.

    Raises:
        ModelError: when ``source`` is not the pinned file; nothing is written then.
    """
    check_weights_file(pin, source)
    target = weights_path(pin, home or matting_home())
    target.parent.mkdir(parents=True, exist_ok=True)
    part = target.with_name(target.name + ".part")
    shutil.copyfile(source, part)
    return _install(pin, part, target)


def fetch_weights(pin: ModelPin, home: Path | None = None) -> Path:
    """Download a model's weights from its pinned URL into the environment.

    The download streams into a ``.part`` file; it becomes the weights only when its size and
    SHA-256 equal the pin.

    Raises:
        ModelError: when the download fails or the file differs from the pin.
    """
    target = weights_path(pin, home or matting_home())
    target.parent.mkdir(parents=True, exist_ok=True)
    part = target.with_name(target.name + ".part")
    try:
        with urllib.request.urlopen(pin.weights_url, timeout=60) as response, part.open("wb") as out:
            for block in iter(lambda: response.read(DOWNLOAD_BLOCK), b""):
                out.write(block)
    except OSError as error:
        part.unlink(missing_ok=True)
        raise ModelError(f"downloading the weights of {pin.id} from {pin.weights_url} failed: {error}") from error
    return _install(pin, part, target)


def import_torch(threads: int):
    """Import torch, set its CPU thread count, and return the module.

    Args:
        threads: intra-op threads torch may use (``--threads``).

    Raises:
        ModelError: when torch is not installed, which means the model group is missing (run
            through ``tools/matting/run``, which installs it for ``matte``).
    """
    try:
        import torch
    except ImportError as error:
        raise ModelError(
            "torch is not installed: the model group is missing; run the command through "
            "tools/matting/run (it adds `--group model` for matte) or `tools/matting/run --sync-model`"
        ) from error
    torch.set_num_threads(threads)
    return torch


def library_versions(names: tuple[str, ...]) -> dict[str, str]:
    """Installed versions of the named distributions, for a record's ``host.libraries``."""
    return {name: importlib.metadata.version(name) for name in names}
