"""The frame: one clip from decode to a verified plate set (plan D-3, Amendment 3 §A3.9 WP-T1).

Responsibility
    ``matte_clip`` runs the steps in order and owns their hand-offs:

    1. ``decode.decode_clip``: the canonical frames through ``asset_baker decode-frames``;
    2. ``model_input.decode_model_input``: the frames the source's models read, FFmpeg's spline
       decode to rgb48 on the canonical grid, checked by ``model_input.check_grid`` (Amendment 5);
    3. ``backdrop.fit_backdrop``: the backdrop and noise floor, on the canonical frames;
    4. the alpha source (``sources``): the subject alpha, checked by ``sources.check_output``;
    5. ``haze.compose_alpha``: haze, connectivity, combination and choke, to 8-bit plates;
    6. ``plates.write_plate_set``: the plate set and its record, into a staging directory;
    7. ``preview.write_preview_sheet``: the review sheet, beside the staging directory;
    8. ``verify_plate_set``: ``asset_baker plates verify`` judges the staged set (P-1 to P-7, P-9);
    9. ``plates.install_plate_set``: only a set the baker accepted is copied into the plates root.

How it fits
    ``cli`` builds a ``MatteRequest`` from the command line and calls ``matte_clip``; tests call it
    with a stub source. Python writes alpha only (owner decision O-3); the colour is the baker's.

Invariants
    - A plate set the baker refuses never reaches the plates root; it stays in the work directory
      for inspection until the next run of the same clip clears the staging directory, and
      ``VerifyError`` carries the baker's figures (stop rule S-P5: no fallback).
    - Every parameter that shaped the alpha (frame and source) is in ``plates.ron``'s ``params``.
"""

from __future__ import annotations

import importlib.metadata
import platform
import shutil
from collections.abc import Mapping
from dataclasses import dataclass, field
from pathlib import Path

import cv2
import numpy as np

from matting import TOOL_ID, __version__
from matting.backdrop import BackdropParams, ToolBackdrop, fit_backdrop
from matting.baker import run_baker
from matting.decode import DecodedClip, decode_clip, file_sha256
from matting.errors import BakerError, ParameterError, VerifyError
from matting.haze import AlphaParams, compose_alpha
from matting.model_input import DEFAULT_FFMPEG, ModelInput, check_grid, decode_model_input
from matting.plates import (
    AlphaSourceRecord,
    HostRecord,
    PlateSource,
    PlateTool,
    RecordParts,
    check_id,
    cpu_model,
    install_plate_set,
    lock_sha256,
    tree_sha256,
    write_plate_set,
)
from matting.preview import write_preview_sheet
from matting.sources import SourceFactory, SourceInput, SourceOutput, check_output, create

FRAME_LIBRARIES = ("numpy", "scipy", "opencv-python-headless")
"""Distributions whose versions every record lists under ``host.libraries``."""


@dataclass(frozen=True)
class MatteRequest:
    """One matting run.

    Attributes:
        clip: the committed clip.
        source_id: the alpha source's registry id.
        plates_root: where accepted plate sets go, as ``<root>/<clip-stem>/<plate-set-id>/``.
        work_dir: scratch space: the decode, the staging directory and the previews.
        baker: the ``asset_baker`` executable.
        assets: the asset bundle whose ``media_style.ron`` holds the P-check limits.
        tool_dir: the tool's directory, hashed into ``tool.tree_sha256``.
        source_params: the source's own parameters, name → text.
        backdrop: backdrop fit parameters.
        alpha: haze, combination and choke parameters.
        seed_mask: a first-frame mask, if the hand-in has one: a grey PNG of the clip's size, or a
            keyframe RGBA PNG whose alpha is resized to it (``load_seed_mask``).
        threads: CPU threads for the source and OpenCV.
        ffmpeg: the FFmpeg executable of the model-input decode.
    """

    clip: Path
    source_id: str
    plates_root: Path
    work_dir: Path
    baker: Path
    assets: Path
    tool_dir: Path
    source_params: Mapping[str, str] = field(default_factory=dict)
    backdrop: BackdropParams = BackdropParams()
    alpha: AlphaParams = AlphaParams()
    seed_mask: Path | None = None
    threads: int = 1
    ffmpeg: Path = DEFAULT_FFMPEG


@dataclass(frozen=True)
class MatteResult:
    """The outcome of an accepted run.

    Attributes:
        plate_set: the installed plate-set directory.
        plate_set_id: its id.
        preview: the review sheet.
        verify_report: what ``plates verify`` printed.
    """

    plate_set: Path
    plate_set_id: str
    preview: Path
    verify_report: str


def verify_plate_set(baker: Path, assets: Path, clip: Path, plate_set: Path) -> str:
    """Have the baker judge a plate set (P-1 to P-7 against ``media_style.ron``'s limits).

    Returns:
        The baker's report, every figure included.

    Raises:
        VerifyError: when the baker refuses the set; the message holds its report.
    """
    arguments = ["--assets", str(assets), "plates", "verify", "--clip", str(clip), "--plates", str(plate_set)]
    try:
        return run_baker(baker, arguments).stdout
    except BakerError as error:
        raise VerifyError(f"asset_baker refused the plate set '{plate_set}':\n{error}") from error


SEED_ASPECT_TOLERANCE = 0.005
"""Relative difference of aspect ratio up to which a keyframe's alpha is resized to the clip."""


def load_seed_mask(path: Path, width: int, height: int) -> np.ndarray:
    """A seed mask as float32 in [0, 1], ``(height, width)``.

    The file is either a grey PNG (8- or 16-bit) of the clip's size, used as it is, or a keyframe
    with a real alpha channel (an RGBA PNG, as Nano Banana 3 writes them, often larger than the
    clip). A keyframe's alpha is resized to the clip's size with area averaging on its own 8- or
    16-bit values, as the pilot made its masks (``mask_from_keyframe.py``); its aspect ratio must be
    the clip's. The file's SHA-256 is the record's ``seed_mask_sha256``.

    Raises:
        ParameterError: for a missing or unreadable file, an RGB image without alpha, another
            bit depth, a grey mask of another size, or a keyframe of another aspect ratio.
    """
    image = cv2.imread(str(path), cv2.IMREAD_UNCHANGED)
    if image is None or image.dtype not in (np.uint8, np.uint16):
        raise ParameterError(f"seed mask '{path}' is not an 8- or 16-bit PNG")
    scale = float(np.iinfo(image.dtype).max)
    if image.ndim == 2:
        if image.shape != (height, width):
            raise ParameterError(f"seed mask '{path}' is {image.shape[::-1]}, the clip is {(width, height)}")
        return (image.astype(np.float32) / scale).astype(np.float32)
    if image.ndim != 3 or image.shape[2] != 4:
        raise ParameterError(f"seed mask '{path}' is neither grey nor RGBA: it carries no alpha")
    alpha = image[:, :, 3]
    found_height, found_width = alpha.shape
    if (found_width, found_height) != (width, height):
        aspect, clip_aspect = found_width / found_height, width / height
        if abs(aspect - clip_aspect) > SEED_ASPECT_TOLERANCE * clip_aspect:
            raise ParameterError(
                f"keyframe '{path}' is {found_width}×{found_height}, aspect {aspect:.4f}; the clip is "
                f"{width}×{height}, aspect {clip_aspect:.4f}"
            )
        alpha = cv2.resize(alpha, (width, height), interpolation=cv2.INTER_AREA)
    return (alpha.astype(np.float32) / scale).astype(np.float32)


def library_versions(extra: Mapping[str, str]) -> dict[str, str]:
    """Python and the frame's library versions, plus a source's own."""
    versions = {"python": platform.python_version()}
    for name in FRAME_LIBRARIES:
        versions[name] = importlib.metadata.version(name)
    versions.update(extra)
    return versions


def _record_parts(
    request: MatteRequest,
    decoded: DecodedClip,
    model_input: ModelInput,
    params: dict[str, str],
    output: SourceOutput,
    backdrop_record: ToolBackdrop,
) -> RecordParts:
    """The record of a run, without the hashes the writer computes."""
    report = decoded.report
    return RecordParts(
        source=PlateSource(
            clip_file=request.clip.name,
            clip_sha256=decoded.clip_sha256,
            decoded_sha256=report.decoded_sha256,
            decoder=f"asset_baker decode-frames / {report.decoder}",
            frames=report.frames,
            width=report.width,
            height=report.height,
            model_input_sha256=model_input.sha256,
            model_input_decoder=model_input.decoder,
        ),
        tool=PlateTool(
            id=TOOL_ID,
            version=__version__,
            tree_sha256=tree_sha256(request.tool_dir),
            lock_sha256=lock_sha256(request.tool_dir),
        ),
        alpha_source=AlphaSourceRecord(
            id=request.source_id,
            models=tuple(output.models),
            seed_mask_sha256=file_sha256(request.seed_mask) if request.seed_mask else None,
        ),
        params=params,
        backdrop=backdrop_record,
        host=HostRecord(
            cpu=cpu_model(), threads=request.threads, libraries=library_versions(output.libraries)
        ),
    )


def matte_clip(request: MatteRequest, sources: Mapping[str, SourceFactory] | None = None) -> MatteResult:
    """Matte one clip into a verified plate set.

    Args:
        request: the run.
        sources: the source registry; ``sources.REGISTRY`` when ``None``.

    Raises:
        MattingError: a subclass for every failure; ``VerifyError`` when the baker refuses the
            set, which then stays in the work directory.
    """
    if request.threads < 1:
        raise ParameterError(f"threads {request.threads} must be ≥ 1")
    stem = request.clip.stem
    check_id("clip stem", stem)
    source = create(request.source_id, sources)
    cv2.setNumThreads(request.threads)
    decoded = decode_clip(request.clip, request.work_dir / stem, request.baker)
    frames = decoded.frames
    count, height, width, _ = frames.shape
    model_input = decode_model_input(request.clip, request.ffmpeg, count, width, height)
    check_grid(model_input.frames, frames)
    backdrop = fit_backdrop(frames, request.backdrop)
    seed = load_seed_mask(request.seed_mask, width, height) if request.seed_mask else None
    output = source.run(
        SourceInput(
            frames, model_input.frames, backdrop, dict(request.source_params), seed, request.threads
        )
    )
    subject = check_output(output, count, height, width)
    resolved = request.alpha.resolve(backdrop)
    alpha = compose_alpha(frames, backdrop, subject, resolved)
    params = {**request.backdrop.as_params(), **resolved.as_params(), **model_input.params()}
    params.update({f"source.{name}": value for name, value in output.params.items()})
    parts = _record_parts(request, decoded, model_input, params, output, backdrop.record())
    staging = request.work_dir / stem / "staging"
    if staging.exists():
        shutil.rmtree(staging)
    staged = write_plate_set(staging, stem, alpha.planes, parts)
    preview = write_preview_sheet(
        request.work_dir / stem / "preview" / f"{stem}_{staged.name}_sheet.png",
        f"{stem}  {request.source_id}  {staged.name}",
        frames,
        alpha.planes,
        alpha.haze_only,
        backdrop,
    )
    report = verify_plate_set(request.baker, request.assets, request.clip, staged)
    installed = install_plate_set(staged, request.plates_root, stem)
    return MatteResult(plate_set=installed, plate_set_id=staged.name, preview=preview, verify_report=report)
