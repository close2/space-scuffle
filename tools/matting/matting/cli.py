"""The command line of the matting tool (``tools/matting/run …`` or ``python -m matting …``).

Responsibility
    Parses the commands and turns them into calls:

    - ``matte``: one clip into a verified plate set (``pipeline.matte_clip``);
    - ``verify``: ``asset_baker plates verify`` on an existing plate set, printed;
    - ``sources``: the registered alpha sources;
    - ``hashes``: the tool's id, version, ``tree_sha256`` and ``lock_sha256``, the values an
      ``accepted_tools`` entry of ``media_style.ron`` names (P-8, WP-H);
    - ``weights``: the pinned models' weights under ``MATTING_HOME``: their state, ``--fetch`` to
      download the missing ones, ``--import ID=FILE`` to copy a local file (``models``).

How it fits
    ``__main__`` calls ``main``. Every ``MattingError`` becomes one ``matting: error:`` message on
    standard error and exit status 1; a usage error is status 2 (argparse).

Invariants
    - Defaults that depend on the environment are explicit: the work directory is ``--work`` or
      ``$MATTING_WORK`` (the wrapper sets it under ``MATTING_HOME``), the bundle is ``--assets`` or
      the repository's ``assets/``, the baker ``--asset-baker`` or ``$MATTING_ASSET_BAKER``, the
      FFmpeg of the model-input decode ``--ffmpeg``, ``$MATTING_FFMPEG`` or ``/usr/bin/ffmpeg``.
"""

from __future__ import annotations

import argparse
import os
import sys
from collections.abc import Mapping, Sequence
from pathlib import Path

from matting import TOOL_ID, __version__
from matting.backdrop import BackdropParams
from matting.baker import repo_root, resolve_baker, run_baker, tool_dir
from matting.model_input import resolve_ffmpeg
from matting.errors import MattingError, ParameterError
from matting.haze import HOLES_CHOICES, AlphaParams, HazeParams
from matting.models import (
    PINS,
    check_weights_file,
    fetch_weights,
    import_weights,
    matting_home,
    weights_path,
)
from matting.pipeline import MatteRequest, matte_clip
from matting.plates import lock_sha256, tree_sha256
from matting.sources import REGISTRY, SourceFactory

WORK_ENV = "MATTING_WORK"
"""Environment variable naming the default work directory."""


def _parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(
        prog="matting", description="Alpha plates for grey-backdrop clips (tools/matting/README.md)."
    )
    commands = parser.add_subparsers(dest="command", required=True)

    matte = commands.add_parser("matte", help="matte one clip into a verified plate set")
    matte.add_argument("--clip", type=Path, required=True, help="the committed clip (.mp4)")
    matte.add_argument("--source", required=True, help="alpha source id (see `sources`)")
    matte.add_argument("--plates-root", type=Path, required=True, help="where accepted sets go")
    matte.add_argument("--work", type=Path, help=f"scratch directory (default ${WORK_ENV})")
    matte.add_argument("--source-param", action="append", default=[], metavar="NAME=VALUE")
    matte.add_argument(
        "--seed-mask", type=Path, help="first-frame mask: a grey PNG of the clip's size or a keyframe RGBA PNG"
    )
    matte.add_argument("--threads", type=int, default=os.cpu_count() or 1)
    matte.add_argument("--border-px", type=int, default=BackdropParams.border_px)
    matte.add_argument("--median-frames", type=int, default=BackdropParams.median_frames)
    matte.add_argument("--choke", type=float, help="choke in px (default 0.5 on grey, 1.0 on a key)")
    matte.add_argument("--holes", choices=HOLES_CHOICES, default="auto")
    matte.add_argument("--no-haze", action="store_true")
    matte.add_argument("--haze-margin", type=float, default=HazeParams.margin)
    matte.add_argument("--haze-ramp", type=float, default=HazeParams.ramp)
    matte.add_argument("--haze-reach", type=int, default=HazeParams.reach_px)
    matte.add_argument("--haze-edge", type=float, nargs=2, metavar=("LO", "HI"))
    matte.add_argument(
        "--ffmpeg",
        type=Path,
        help="FFmpeg of the model-input decode (default: $MATTING_FFMPEG, else /usr/bin/ffmpeg)",
    )
    _common(matte)

    verify = commands.add_parser("verify", help="run asset_baker plates verify on a plate set")
    verify.add_argument("--clip", type=Path, required=True)
    verify.add_argument("--plates", type=Path, required=True, help="the plate-set directory")
    verify.add_argument("--report-only", action="store_true")
    verify.add_argument("--strict", action="store_true")
    _common(verify)

    commands.add_parser("sources", help="list the registered alpha sources")
    commands.add_parser("hashes", help="print the tool's id, version, tree and lock hashes")

    weights = commands.add_parser("weights", help="the pinned models' weights: state, fetch, import")
    weights.add_argument("--fetch", action="store_true", help="download every missing weights file")
    weights.add_argument("--import", dest="imports", action="append", default=[], metavar="ID=FILE",
                         help="copy a local weights file after checking its hash")
    return parser


def _common(parser: argparse.ArgumentParser) -> None:
    parser.add_argument("--assets", type=Path, help="asset bundle (default: the repository's)")
    parser.add_argument("--asset-baker", type=Path, help="asset_baker executable")


def parse_assignments(items: Sequence[str]) -> dict[str, str]:
    """``NAME=VALUE`` items to a dict.

    Raises:
        ParameterError: for an item without ``=``, an empty name, or a repeated name.
    """
    result: dict[str, str] = {}
    for item in items:
        name, separator, value = item.partition("=")
        if not separator or not name:
            raise ParameterError(f"'{item}' is not NAME=VALUE")
        if name in result:
            raise ParameterError(f"'{name}' is given twice")
        result[name] = value
    return result


def _work_dir(given: Path | None) -> Path:
    if given is not None:
        return given
    from_env = os.environ.get(WORK_ENV)
    if not from_env:
        raise ParameterError(f"no work directory: pass --work or set {WORK_ENV} (tools/matting/run does)")
    return Path(from_env)


def _matte(args: argparse.Namespace, sources: Mapping[str, SourceFactory]) -> int:
    haze = HazeParams(
        enabled=not args.no_haze,
        margin=args.haze_margin,
        ramp=args.haze_ramp,
        reach_px=args.haze_reach,
        edge=tuple(args.haze_edge) if args.haze_edge else None,
    )
    request = MatteRequest(
        clip=args.clip,
        source_id=args.source,
        plates_root=args.plates_root,
        work_dir=_work_dir(args.work),
        baker=resolve_baker(args.asset_baker),
        assets=args.assets or repo_root() / "assets",
        tool_dir=tool_dir(),
        source_params=parse_assignments(args.source_param),
        backdrop=BackdropParams(border_px=args.border_px, median_frames=args.median_frames),
        alpha=AlphaParams(haze=haze, choke_px=args.choke, holes=args.holes),
        seed_mask=args.seed_mask,
        threads=args.threads,
        ffmpeg=resolve_ffmpeg(args.ffmpeg),
    )
    result = matte_clip(request, sources)
    print(result.verify_report, end="")
    print(f"plate set: {result.plate_set}")
    print(f"preview: {result.preview}")
    return 0


def _verify(args: argparse.Namespace) -> int:
    arguments = ["--assets", str(args.assets or repo_root() / "assets"), "plates", "verify"]
    arguments += ["--clip", str(args.clip), "--plates", str(args.plates)]
    arguments += ["--report-only"] if args.report_only else []
    arguments += ["--strict"] if args.strict else []
    print(run_baker(resolve_baker(args.asset_baker), arguments).stdout, end="")
    return 0


def _weights(args: argparse.Namespace) -> int:
    home = matting_home()
    for model_id, source in parse_assignments(args.imports).items():
        pin = PINS.get(model_id)
        if pin is None:
            raise ParameterError(f"no pinned model '{model_id}' (pinned: {', '.join(sorted(PINS))})")
        print(f"imported {model_id}: {import_weights(pin, Path(source), home)}")
    for pin in PINS.values():
        path = weights_path(pin, home)
        if args.fetch and not path.is_file():
            print(f"fetching {pin.id} from {pin.weights_url}", flush=True)
            fetch_weights(pin, home)
        if path.is_file():
            check_weights_file(pin, path)
            state = "verified"
        else:
            state = "missing (tools/matting/run weights --fetch)"
        print(f"{pin.id} @ {pin.revision[:12]}: {path}: {state}")
    return 0


def main(argv: Sequence[str], sources: Mapping[str, SourceFactory] | None = None) -> int:
    """Run one command and return the exit status.

    Args:
        argv: the arguments after the program name.
        sources: the alpha-source registry; ``sources.REGISTRY`` when ``None`` (tests inject).
    """
    args = _parser().parse_args(list(argv))
    registry = REGISTRY if sources is None else sources
    try:
        if args.command == "matte":
            return _matte(args, registry)
        if args.command == "verify":
            return _verify(args)
        if args.command == "weights":
            return _weights(args)
        if args.command == "sources":
            print("\n".join(sorted(registry)) if registry else "(no alpha source registered)")
            return 0
        directory = tool_dir()
        print(f"tool.id: {TOOL_ID}\ntool.version: {__version__}")
        print(f"tool.tree_sha256: {tree_sha256(directory)}\ntool.lock_sha256: {lock_sha256(directory)}")
        return 0
    except MattingError as error:
        print(f"matting: error: {error}", file=sys.stderr)
        return 1
