# The matting tool (`tools/matting/`)

This tool turns a committed grey-backdrop clip into a **plate set**: one 8-bit alpha plane per source frame, and a
`plates.ron` record. `asset_baker` verifies the plate set (checks P-1 to P-8) and computes the colour from it. The
tool writes alpha only; the baker owns the colour (owner decision O-3). The design is in
[`docs/plans/2026-12-09-grey-backdrop-ml-matting.md`](../../docs/plans/2026-12-09-grey-backdrop-ml-matting.md): D-1 to
D-3, D-13 and Amendment 3 §A3.9.

This is **WP-T1, the frame**: the decode, the backdrop fit, the haze and choke, the plate writer, the previews, the
plugin registry, the tests and the contained environment. The registry has no alpha source yet. WP-T2 adds the
production source `matanyone2_haze` and its first-frame seeder `birefnet_haze`, with the vendored model code, the
hash-checked weights and the opt-in model test. Until then, `matte` stops with "no alpha source".

## The contained environment (owner rule O-5)

Run everything through `tools/matting/run`. The script keeps the whole environment under one root, `MATTING_HOME`
(default `~/scratch/matting-env/`):

| Variable | Under `MATTING_HOME` | Holds |
|---|---|---|
| `UV_PROJECT_ENVIRONMENT` | `venv/` | the virtual environment |
| `UV_CACHE_DIR` | `uv-cache/` | uv's download and build cache |
| `UV_PYTHON_INSTALL_DIR`, `UV_PYTHON_BIN_DIR` | `python/`, `python-bin/` | the managed CPython 3.12 (`UV_PYTHON_PREFERENCE=only-managed`) |
| `UV_TOOL_DIR`, `UV_TOOL_BIN_DIR` | `uv-tools/`, `uv-tools-bin/` | unused; set so that nothing could land in the user's tool directories |
| `HF_HOME`, `TORCH_HOME` | `huggingface/`, `torch/` | model caches (WP-T2) |
| `XDG_CACHE_HOME`, `PYTHONPYCACHEPREFIX` | `xdg-cache/`, `pycache/` | library caches and byte code, so that nothing is written into the repository |
| `MATTING_WORK` | `work/` | the default work directory: decodes, staging, previews |

The script also sets the following:
- `UV_NO_CONFIG=1`, so no user `uv.toml` is read;
- `PIP_NO_INPUT=1`;
- `PYTHONNOUSERSITE=1`, so no user site-packages are seen;
- `PYTHONPATH` to this directory.

It unsets any active virtual environment. It then runs `uv run --locked --no-config`. Dependencies are installed only
from `uv.lock`, and every wheel in it carries its SHA-256.

The tool installs nothing anywhere else:
- no `pip --user`;
- no `uv tool install`;
- no change to a shell profile or to `PATH`.

`tests/test_environment.py` asserts all of this. In particular, the interpreter and the environment of the test run
itself must lie under `MATTING_HOME`.

`uv` is the system one, `/usr/bin/uv`; this was 0.13.13 when the lock was made. Where a runner installs it elsewhere, as
CI does, `MATTING_UV` names it. If `uv` is missing, the script stops with exit status 3 and asks. It never installs
`uv`.

| Command | What it does |
|---|---|
| `tools/matting/run --sync` | Create or update the environment from the lock (needs network the first time) |
| `tools/matting/run pytest` | The test suite (see below) |
| `tools/matting/run matte --clip <mp4> --source <id> --plates-root <dir>` | Matte one clip |
| `tools/matting/run verify --clip <mp4> --plates <set-dir>` | `asset_baker plates verify`, printed |
| `tools/matting/run sources` | The registered alpha sources |
| `tools/matting/run hashes` | The tool's id, version, `tree_sha256` and `lock_sha256`: the values an `accepted_tools` entry names |
| `tools/matting/run --relock` | Re-resolve `uv.lock` after a change to `pyproject.toml` (needs network) |
| `tools/matting/run --print-env` | Print the variables above; creates nothing |

To remove the environment, delete `MATTING_HOME`. The repository holds nothing of it. Measured on 2026-12-11, the
environment is 0.8 GiB:
- the managed Python, 108 MiB;
- the virtual environment, 346 MiB;
- uv's cache, 348 MiB;
- byte code, 13 MiB.

## The baker binary

The tool calls `asset_baker` and never the reverse (D-1). It uses two subcommands:
- `decode-frames`, which gives the canonical decode, the one decoder of record;
- `plates verify`, which is the judgement.

Give the binary explicitly, with `--asset-baker <path>` or `MATTING_ASSET_BAKER`. There is no search for a build that
might be stale. To build it:

```sh
cargo build --locked -p asset_baker --bin asset_baker
```

If `MATTING_ASSET_BAKER` is unset, the tests build the binary themselves with that command.

## What `matte` does

1. **Decode.** It runs `asset_baker decode-frames`, which gives the clip's canonical 8-bit sRGB frames at full size. The
   record keeps the decode's `decoded_sha256`, which P-2 compares with the bake's own decode.
2. **Backdrop.** For each frame it fits a robust quadratic surface in linear light to the 40 px border band, then takes
   a 9-frame temporal median. The noise floor is the median plus 5 robust sigmas of the band's OKLab distance. The
   record keeps the centre colour, the surface's spatial range and the noise floor; P-3 compares them with the baker's
   fit.
3. **Subject alpha.** The chosen alpha source computes it, and its output is checked for shape, type and range.
4. **Haze.**
   - For each pixel, the tool takes the minimum alpha that explains the pixel as the backdrop plus some colour, gated
     by the OKLab distance above the noise floor.
   - It keeps only the components connected to the subject, or to the previous frame's haze. This runs twice round
     the loop.
   - Near the outline the subject's alpha rules. On grey, haze is not suppressed beyond the outline (edge 0 px), so
     dark ink outlines survive.
5. **Choke.** The alpha is eroded by 0.5 px on grey (1.0 px on a coloured key), then quantised to `round(255·α)`.
6. **Plates.**
   - The tool writes `alpha/000000.png …` and `plates.ron` into the staging directory, under `<work>/<stem>/staging/`.
   - The set's directory is named by the first 16 hex digits of `plates_sha256`.
   - A set's directory is never overwritten. A run that writes the same alpha with the same record reuses it.
7. **Preview.** The sheet goes to `<work>/<stem>/preview/<stem>_<id>_sheet.png`, never into a plate set. Each row
   shows the source, the alpha with the haze in orange, the frame over dark, bright and checker grounds, and a 160 px
   bubble at 1:1 and at ×2.6. The preview unmixes colour for display only.
8. **Verify, then install.** `asset_baker plates verify` judges the staged set against `media_style.ron`'s limits.
   - Only a set the baker accepts is copied to `<plates-root>/<stem>/<id>/`: `assets/plates/` in production (O-4 (a)),
     or a scratch store.
   - A refused set stays in the staging directory until the next run, and the error carries the baker's figures. There
     is no fallback (stop rule S-P5).

Every parameter of steps 2 to 5, and every parameter the source reports, is recorded in `plates.ron`.

## Time and memory

These figures are for the model-free frame on one 96-frame 1280×720 clip, measured on 2026-12-11 on this notebook
(Ryzen AI 9 HX 370, 24 threads, 61 GiB). The run used `--threads 8`, a debug `asset_baker`, and a stub source that
costs nothing:
- **about 28 s per clip** in total:
  - the canonical decode, about 3 s;
  - the haze, choke, plate writing and preview, about 15 s;
  - `plates verify` with the debug baker, about 9 s;
- **a peak of 1.2 GiB** resident in the Python process, which holds the frames, the haze and the planes of the whole
  clip.

The model source of WP-T2 dominates both figures. The MatAnyone 2 trial measured about 6.6 s per frame on 20 threads
(about 10 min per clip, twice that for its two passes) and a peak of 4.6 GB. WP-T2 measures them again through this
tool and states them here.

On the shared server, the memory headroom of
[`docs/guides/gpu-and-disk.md`](../../docs/guides/gpu-and-disk.md) applies. Matting runs on this notebook (O-11).

## Tests

```sh
tools/matting/run pytest
```

The suite needs no torch. CI's job `matting-tool` runs it on every push (O-6). The tests cover:
- the backdrop fit, the haze and connectivity, the choke and the automatic choices;
- the plate writer and the record text;
- the source registry and its output check;
- the previews;
- the contained environment.

`tests/test_round_trip.py` runs the whole frame on the committed fixture clip
(`crates/asset_baker/tests/fixtures/plates/`):
- the steps are decode, source, haze, plates and `plates verify`;
- the source is a test double that replays the fixture's committed real alpha;
- the baker must parse the record and pass P-1 to P-7;
- a misplaced matte must be refused before it reaches the plates root.

## Licences

| Part | Licence | Notes |
|---|---|---|
| This tool | The repository's | — |
| NumPy 2.5.4 | BSD-3-Clause (bundled parts: 0BSD, MIT, Zlib, CC0-1.0) | PyPI wheel, hash-pinned in `uv.lock` |
| SciPy 1.18.1 | BSD-3-Clause | PyPI wheel, hash-pinned |
| OpenCV (`opencv-python-headless` 5.1.0.95) | Apache-2.0 | PyPI wheel, hash-pinned |
| pytest 9.2.0, pluggy 1.7.0, iniconfig 2.3.1 | MIT | test-only (`dev` group) |
| packaging 26.4 | Apache-2.0 or BSD-2-Clause | test-only |
| Pygments 2.21.0 | BSD-2-Clause | test-only |
| colorama 0.4.6 | BSD-3-Clause | test-only, Windows only (not installed here) |
| CPython 3.12 (uv-managed) | PSF-2.0 | downloaded by uv into `MATTING_HOME/python/` |

These are the alpha sources' licences (WP-T2). Each is recorded in every plate set's `alpha_source.models[].licence`:

| Source | Model | Licence |
|---|---|---|
| `matanyone2_haze` | `pq-yang/MatAnyone2` at `0079197a…`, weights `matanyone2.pth` sha256 `5e9821e4…af5914` | **S-Lab License 1.0, non-commercial use only.** Acceptable because the game is non-commercial (owner, 2026-12-09). If the game ever becomes commercial, this dependency and the assets baked with it must be revisited |
| `birefnet_haze` (seeder) | `ZhengPeng7/BiRefNet-matting` at `eccde0a8…`, weights sha256 `a9875de5…` | MIT |
