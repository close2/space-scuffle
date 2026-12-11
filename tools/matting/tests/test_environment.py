"""Tests of the contained environment (owner rule O-5, Amendment 3 §A3.9).

Responsibility
    Asserts that ``tools/matting/run`` keeps everything under ``MATTING_HOME``: every path variable
    it sets points below it, it refuses a relative root and a missing ``uv``, it installs nothing
    elsewhere, and this very test process runs from an interpreter and environment below it. Also
    asserts that every locked package carries hashes and that the version matches.

How it fits
    Runs in CI's light job and through ``tools/matting/run pytest``.

Invariants
    - The wrapper is run as a subprocess with a temporary ``MATTING_HOME``; ``--print-env`` writes
      nothing, so these tests create no environment.
"""

from __future__ import annotations

import os
import subprocess
import sys
import tomllib
from pathlib import Path

import matting
from matting.baker import tool_dir

WRAPPER = tool_dir() / "run"

PATH_VARIABLES = (
    "MATTING_WORK",
    "UV_PROJECT_ENVIRONMENT",
    "UV_CACHE_DIR",
    "UV_PYTHON_INSTALL_DIR",
    "UV_PYTHON_BIN_DIR",
    "UV_TOOL_DIR",
    "UV_TOOL_BIN_DIR",
    "HF_HOME",
    "TORCH_HOME",
    "XDG_CACHE_HOME",
    "PYTHONPYCACHEPREFIX",
)
"""Every variable that names a place the environment writes to."""


def print_env(home: str, uv: str | None = None) -> subprocess.CompletedProcess:
    environment = {key: value for key, value in os.environ.items() if key != "MATTING_WORK"}
    environment["MATTING_HOME"] = home
    if uv is not None:
        environment["MATTING_UV"] = uv
    return subprocess.run(
        [str(WRAPPER), "--print-env"], env=environment, capture_output=True, text=True, check=False
    )


def parse(stdout: str) -> dict[str, str]:
    return dict(line.split("=", 1) for line in stdout.splitlines())


def test_every_path_the_wrapper_sets_lies_under_matting_home(tmp_path: Path) -> None:
    home = tmp_path / "env"
    result = print_env(str(home), uv=sys.executable)
    assert result.returncode == 0, result.stderr
    values = parse(result.stdout)
    assert values["MATTING_HOME"] == str(home)
    for name in PATH_VARIABLES:
        assert Path(values[name]).is_relative_to(home), f"{name}={values[name]}"
    assert values["UV_PYTHON_PREFERENCE"] == "only-managed"
    assert values["UV_NO_CONFIG"] == "1"
    assert values["PIP_NO_INPUT"] == "1"
    assert values["PYTHONNOUSERSITE"] == "1"
    assert values["PYTHONPATH"] == str(tool_dir())
    assert not home.exists(), "--print-env must not create the environment"


def test_the_default_home_is_under_scratch(tmp_path: Path) -> None:
    environment = {key: value for key, value in os.environ.items() if key not in ("MATTING_HOME", "MATTING_WORK")}
    environment.update(HOME=str(tmp_path), MATTING_UV=sys.executable)
    result = subprocess.run(
        [str(WRAPPER), "--print-env"], env=environment, capture_output=True, text=True, check=False
    )
    assert result.returncode == 0, result.stderr
    assert parse(result.stdout)["MATTING_HOME"] == str(tmp_path / "scratch" / "matting-env")


def test_a_relative_home_is_refused(tmp_path: Path) -> None:
    result = print_env("relative/env", uv=sys.executable)
    assert result.returncode == 2
    assert "absolute" in result.stderr


def test_a_missing_uv_fails_loudly_and_installs_nothing(tmp_path: Path) -> None:
    home = tmp_path / "env"
    result = print_env(str(home), uv=str(tmp_path / "no-uv"))
    assert result.returncode == 3
    assert "uv is required" in result.stderr and "never installs uv" in result.stderr
    assert not home.exists()


def test_the_wrapper_never_installs_outside_its_root() -> None:
    text = WRAPPER.read_text("utf-8")
    code = "\n".join(line for line in text.splitlines() if not line.lstrip().startswith("#"))
    for forbidden in ("pip install", "--user", "tool install", ".bashrc", ".profile", ".zshrc", "export PATH"):
        assert forbidden not in code, forbidden
    assert "run --locked --no-config" in code


def test_this_process_runs_inside_matting_home() -> None:
    home = os.environ.get("MATTING_HOME")
    assert home, "run the suite through tools/matting/run pytest (MATTING_HOME is unset)"
    assert Path(sys.prefix).resolve().is_relative_to(Path(home).resolve()), sys.prefix
    assert Path(sys.base_prefix).resolve().is_relative_to(Path(home).resolve()), sys.base_prefix
    assert Path(os.environ["UV_PROJECT_ENVIRONMENT"]).resolve() == Path(sys.prefix).resolve()


def test_every_locked_package_is_pinned_with_hashes() -> None:
    lock = tomllib.loads((tool_dir() / "uv.lock").read_text("utf-8"))
    packages = [p for p in lock["package"] if "registry" in p.get("source", {})]
    assert packages, "the lock names no registry package"
    for package in packages:
        artifacts = package.get("wheels", []) + ([package["sdist"]] if "sdist" in package else [])
        assert artifacts, package["name"]
        for artifact in artifacts:
            assert artifact["hash"].startswith("sha256:"), package["name"]
    names = {p["name"] for p in packages}
    assert {"numpy", "scipy", "opencv-python-headless", "pytest"} <= names


def test_the_version_matches_pyproject() -> None:
    project = tomllib.loads((tool_dir() / "pyproject.toml").read_text("utf-8"))["project"]
    assert project["version"] == matting.__version__


CPU_INDEX = "https://download.pytorch.org/whl/cpu"
"""The PyTorch index of the CPU wheels."""


def test_torch_is_locked_as_the_cpu_wheel_from_the_pytorch_index() -> None:
    # `uv run --no-config` skips discovered configuration files, not the project's own
    # `[tool.uv]` tables: the lock must therefore carry the index for torch and torchvision.
    lock = tomllib.loads((tool_dir() / "uv.lock").read_text("utf-8"))
    by_name = {package["name"]: package for package in lock["package"]}
    for name in ("torch", "torchvision"):
        package = by_name[name]
        assert package["source"] == {"registry": CPU_INDEX}, package["source"]
        assert package["version"].endswith("+cpu"), package["version"]
        for wheel in package["wheels"]:
            assert wheel["url"].startswith("https://download-r2.pytorch.org/") or wheel["url"].startswith(
                "https://download.pytorch.org/"
            ), wheel["url"]


def test_the_model_group_is_never_installed_by_default() -> None:
    project = tomllib.loads((tool_dir() / "pyproject.toml").read_text("utf-8"))
    model = project["dependency-groups"]["model"]
    assert "torch==2.15.0+cpu" in model and "torchvision==0.29.2+cpu" in model
    assert all(not dependency.startswith("torch") for dependency in project["project"]["dependencies"])
    assert "model" not in project.get("tool", {}).get("uv", {}).get("default-groups", ["dev"])
    assert project["tool"]["uv"]["index"] == [{"name": "pytorch-cpu", "url": CPU_INDEX, "explicit": True}]


def test_only_matte_and_the_opt_in_model_tests_install_the_model_group() -> None:
    code = WRAPPER.read_text("utf-8")
    assert 'MODEL_GROUP=(--group model)' in code
    assert code.count('"${MODEL_GROUP[@]}"') == 3, "matte, --sync-model and pytest with MATTING_MODEL_TESTS=1"
    assert '    matte)\n        exec "${UV_RUN[@]}" "${MODEL_GROUP[@]}" python -m matting "$@"' in code
    assert 'if [[ "${MATTING_MODEL_TESTS:-}" == "1" ]]; then\n            UV_RUN+=("${MODEL_GROUP[@]}")' in code
