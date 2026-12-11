# The matting tool (`tools/matting/`)

This tool turns a committed grey-backdrop clip into a **plate set**: one 8-bit alpha plane per source frame, and a
`plates.ron` record. `asset_baker` verifies the plate set (checks P-1 to P-8) and computes the colour from it. The
tool writes alpha only; the baker owns the colour (owner decision O-3). The design is in
[`docs/plans/2026-12-09-grey-backdrop-ml-matting.md`](../../docs/plans/2026-12-09-grey-backdrop-ml-matting.md): D-1 to
D-3, D-13 and Amendment 3 §A3.9.

The tool has two parts:
- **the frame** (WP-T1): the decode, the backdrop fit, the haze and choke, the plate writer, the previews, the plugin
  registry, the tests and the contained environment;
- **the alpha sources** (WP-T2): the production source `matanyone2_haze` and `birefnet_haze`, its first-frame seeder,
  with their vendored model code, hash-checked weights and an opt-in model test.

## The contained environment (owner rule O-5)

Run everything through `tools/matting/run`. The script keeps the whole environment under one root, `MATTING_HOME`
(default `~/scratch/matting-env/`):

| Variable | Under `MATTING_HOME` | Holds |
|---|---|---|
| `UV_PROJECT_ENVIRONMENT` | `venv/` | the virtual environment |
| `UV_CACHE_DIR` | `uv-cache/` | uv's download and build cache |
| `UV_PYTHON_INSTALL_DIR`, `UV_PYTHON_BIN_DIR` | `python/`, `python-bin/` | the managed CPython 3.12 (`UV_PYTHON_PREFERENCE=only-managed`) |
| `UV_TOOL_DIR`, `UV_TOOL_BIN_DIR` | `uv-tools/`, `uv-tools-bin/` | unused; set so that nothing could land in the user's tool directories |
| `HF_HOME`, `TORCH_HOME` | `huggingface/`, `torch/` | library caches; the sources download nothing into them |
| (fixed path) | `weights/` | the models' weights, `weights/<model>/<revision>/<file>` (see below) |
| `XDG_CACHE_HOME`, `PYTHONPYCACHEPREFIX` | `xdg-cache/`, `pycache/` | library caches and byte code, so that nothing is written into the repository |
| `MATTING_WORK` | `work/` | the default work directory: decodes, staging, previews |

The script also sets the following:
- `UV_NO_CONFIG=1`, so no user `uv.toml` is read;
- `PIP_NO_INPUT=1`;
- `PYTHONNOUSERSITE=1`, so no user site-packages are seen;
- `PYTHONPATH` to this directory.

It unsets any active virtual environment. It then runs `uv run --locked --no-config`. Dependencies are installed only
from `uv.lock`, and every wheel in it carries its SHA-256.

**The model group.** torch and the libraries of the vendored models form the dependency group `model` of
`pyproject.toml`. It is not a default group. The wrapper adds `--group model` only for `matte`, for `--sync-model`, and
for `pytest` when `MATTING_MODEL_TESTS=1`. Every other command runs without it, and so does CI's job.
- torch 2.15.0 and torchvision 0.29.2 are the CPU wheels of the PyTorch index
  (`https://download.pytorch.org/whl/cpu`), the build the MatAnyone 2 trial ran. The models run on the CPU: neither this
  notebook's Radeon 890M nor the server's RX 580 is used.
- `--no-config` skips discovered configuration files: `uv.toml`, the user's settings and parent directories. It still
  reads this project's own `[tool.uv]` tables. So the index and the sources declared there resolve, and `uv.lock`
  records `source = { registry = "https://download.pytorch.org/whl/cpu" }` for both packages. This was checked with uv
  0.13.13, and `tests/test_environment.py` asserts it on the lock.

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
| `tools/matting/run --sync-model` | The same, with the model group (torch) |
| `tools/matting/run pytest` | The test suite (see below) |
| `tools/matting/run matte --clip <mp4> --source matanyone2_haze --plates-root <dir> [--seed-mask <keyframe.png>]` | Matte one clip |
| `tools/matting/run weights` | The weights' state; `--fetch` downloads the missing ones, `--import <model-id>=<file>` copies a local file after checking its hash |
| `tools/matting/run verify --clip <mp4> --plates <set-dir>` | `asset_baker plates verify`, printed |
| `tools/matting/run sources` | The registered alpha sources |
| `tools/matting/run hashes` | The tool's id, version, `tree_sha256` and `lock_sha256`: the values an `accepted_tools` entry names |
| `tools/matting/run --relock` | Re-resolve `uv.lock` after a change to `pyproject.toml` (needs network) |
| `tools/matting/run --print-env` | Print the variables above; creates nothing |

To remove the environment, delete `MATTING_HOME`. The repository holds nothing of it. Measured on 2026-12-11:
- without the model group (WP-T1), the environment is 0.8 GiB: the managed Python, 108 MiB; the virtual environment,
  346 MiB; uv's cache, 348 MiB; byte code, 13 MiB;
- with the model group, it is about 3.7 GiB: the managed Python, 108 MiB; the virtual environment, 1.3 GiB; uv's cache,
  1.3 GiB; byte code, 92 MiB; and the two models' weights, 979 MiB.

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
   record keeps the decode's `decoded_sha256`, which P-2 compares with the bake's own decode. The backdrop, the haze,
   the colour and every P-check use these frames.
   - **Model input (plan Amendment 5).** The alpha source's models read a second decode: FFmpeg's `scale` filter
     (BT.601 limited range in, full range out, `spline+accurate_rnd+full_chroma_int`) to 16-bit `rgb48le`, at the
     clip's own size, as the pilot's trial fed MatAnyone 2. The FFmpeg is `--ffmpeg`, `$MATTING_FFMPEG` or
     `/usr/bin/ffmpeg`.
   - The canonical 8-bit conversion opened a hole in `siege_workshop_idle`'s wall behind passing smoke (S-P3); the
     spline decode does not.
   - Before any model runs, the tool checks that the two decodes lie on one grid: the same frame count and size,
     every frame's luma correlated at least 0.999 with the canonical frame of its index, and at least 90 % of the
     frames correlated best with their own index (`model_input.check_grid`).
   - The record keeps the decode as `model_input_decoder`, the SHA-256 of its raw stream as `model_input_sha256`
     beside `decoded_sha256`, and its parameters under `model_input.` in `params`.
2. **Backdrop.** For each frame it fits a robust quadratic surface in linear light to the 40 px border band, then takes
   a 9-frame temporal median. The noise floor is the median plus 5 robust sigmas of the band's OKLab distance. The
   record keeps the centre colour, the surface's spatial range and the noise floor; P-3 compares them with the baker's
   fit.
3. **Subject alpha.** The chosen alpha source computes it (see "The alpha sources" below), and its output is checked
   for shape, type and range.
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
8. **Verify, then install.** `asset_baker plates verify` judges the staged set against `media_style.ron`'s limits
   (P-1 to P-7, and P-9, the persistent core hole of Amendment 5).
   - Only a set the baker accepts is copied to `<plates-root>/<stem>/<id>/`: `assets/plates/` in production (O-4 (a)),
     or a scratch store.
   - A refused set stays in the staging directory until the next run, and the error carries the baker's figures. There
     is no fallback (stop rule S-P5).

Every parameter of steps 2 to 5, and every parameter the source reports, is recorded in `plates.ron`.

## The alpha sources

`tools/matting/run sources` lists them. Each source's models, revisions, weight hashes and parameters go into the plate
set's record, and `asset_baker` accepts in strict mode only what `media_style.ron`'s `accepted_tools` lists (P-8).

**`matanyone2_haze`, the production source.** It is MatAnyone 2 run twice round the loop: the trial's variant C2
(`~/scratch/video-qa/matanyone2/REPORT.md`, `scripts/ma2_run.py`), ported unchanged.
1. **The first-frame mask.**
   - With `--seed-mask`, it is the hand-in's mask. That is normally the keyframe itself: a Nano Banana 3 RGBA PNG,
     whose alpha is resized to the clip's size with area averaging. The file's SHA-256 becomes the record's
     `seed_mask_sha256`, and no BiRefNet runs. A grey PNG of the clip's size is accepted too.
   - Without a seed mask, it is BiRefNet's frame-0 alpha (below).
   - Either is thresholded above 0.5, then closed: dilated and then eroded by a 10 px ellipse, as the upstream
     inference script does.
2. **Warm-up.** The mask is given on frame 0, and frame 0 is predicted 10 more times.
3. **Two passes.** The model runs frames 1 … 95, then 0 … 95 again, and keeps only the second pass. Frame 0 is
   therefore predicted with memory of frame 95, which removes the first-frame veil of a single pass. That is 202 steps
   for a 96-frame clip.
4. **fp32 at full size.** bf16 changed 0.16 % of the pixels by more than 0.05 in the trial, so it is not used.

Parameters (`--source-param NAME=VALUE`): `warmup` (10), `passes` (2), `mask_close_px` (10), `seed_threshold` (0.5).

**`birefnet_haze`, the seeder, also selectable on its own.** It is BiRefNet-matting as the pilot's pipeline ran it:
- one square crop for the clip, measured by the model on 5 letterboxed frames;
- the model on each frame's crop at 768², pasted back;
- a 32 px feather towards crop edges inside the frame;
- a motion-gated 3-tap temporal smoothing.

As the seeder it runs the crop pass and frame 0 only, before the feather and the smoothing. Parameters: `res` (768),
`crop_margin`, `crop_pad_px`, `crop_min_px`, `bbox_frames`, `bbox_alpha`, `feather_px`, `smooth_gate` and
`seed_threshold`, with the pilot's values as defaults. It takes no seed mask.

**Vendored code.** The model code is copied verbatim into `matting/vendor/` and is never fetched. The tool never uses
`trust_remote_code`. Each directory has a `SOURCE.txt` naming its upstream, revision, licence and the files copied:
- `matanyone2/`: `pq-yang/MatAnyone2` at `0079197acd6d16a741f71558809c06c586c579e0`, the inference closure of the
  package `matanyone2/` and its configuration, with `LICENSE.txt`;
- `birefnet/`: `ZhengPeng7/BiRefNet-matting` at `eccde0a8cbdce7ac5fecfeb06340fe7b949e85d9`, `birefnet.py` and
  `BiRefNet_config.py`, with the MIT `LICENSE`.

`matting/models.py` pins each directory's tree hash and refuses to import an edited copy (stop rule S-P2). The
charter's module-docstring check (C4) skips these files, because they keep their upstream form.

**Weights.** They never go into git. They live in `MATTING_HOME/weights/<model>/<revision>/` and are checked against
their pinned size and SHA-256 **before** they are loaded. A mismatch stops the run and is never re-pinned (S-P2).

| Model | File | Bytes | SHA-256 | Fetched from |
|---|---|---|---|---|
| `pq-yang/MatAnyone2` | `matanyone2.pth` | 141,429,115 | `5e9821e4087231427376b437c85bb6e072b41e582314f06fd524f75bc4af5914` | the GitHub release v1.0.0 |
| `ZhengPeng7/BiRefNet-matting` | `model.safetensors` | 884,878,856 | `a9875de5b1e6c8eb5fdaa8c727a82927ce442cdc87ba3abee6a77e6fa46c25bb` | Hugging Face, at the revision |

- `tools/matting/run weights --fetch` downloads the missing files.
- `--import <model-id>=<file>` copies a file already on disk, such as the trial's download, after checking it.

MatAnyone 2's weights load with `torch.load(weights_only=True)`, which reads tensors only. Its ResNet backbone is
built without the ImageNet download, because the checkpoint overwrites it; the trial found the output bit-identical.
BiRefNet's weights are a `safetensors` file, and its backbone is built with `bb_pretrained=False`.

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

**With `matanyone2_haze`** (WP-T2, measured on 2026-12-11 on the same notebook, on AC power, `--threads 20`, the
release `asset_baker`, keyframe seeds, one model job at a time):

| Clip (96 frames, 1280×720) | Wall time | Peak resident memory |
|---|---|---|
| `aether_automaton_idle` (the fixture) | 336 s | 3.03 GiB |
| `flesh_forge_idle` (pilot v4) | 389 s | 3.05 GiB |
| `siege_workshop_idle` (pilot v4) | 354 s | 2.90 GiB |

- The model takes 1.25 to 1.6 s per step, and a clip takes 202 steps (two passes and the warm-up): about 5 min of the
  total.
- The decode, the frame's steps and `plates verify` take the rest, about 40 s.
- The peak is the largest process of the run (the Python process).
- Without a keyframe, BiRefNet's seeder adds about 40 s: 6 model calls at 768².
- `birefnet_haze` as the source costs about 6.6 s per frame (pilot figure).

On the shared server, the memory headroom of
[`docs/guides/gpu-and-disk.md`](../../docs/guides/gpu-and-disk.md) applies. Matting runs on this notebook (O-11).

## Tests

```sh
tools/matting/run pytest
```

The suite needs no torch. CI's job `matting-tool` runs it on every push (O-6), with `-m "not model"`. The tests cover:
- the backdrop fit, the haze and connectivity, the choke and the automatic choices;
- the plate writer and the record text;
- the source registry and its output check;
- the previews;
- the contained environment, including that the lock takes torch from the CPU index and that only `matte` and the
  model test install the model group;
- the model pins: the vendored trees hash to their pins, and an edited copy, a wrong weights file, a failed download
  and a missing `MATTING_HOME` are refused (`test_models.py`);
- the sources' torch-free parts: the two-pass step schedule, the first-frame mask, BiRefNet's crop, feather and
  smoothing, the parameters, and the keyframe seed (`test_model_sources.py`);
- the model-input decode: on the fixture it has the canonical decode's frame count and size, luma correlation and
  frame alignment, and a shifted, mirrored or truncated decode is refused (`test_model_input.py`).

`tests/test_round_trip.py` runs the whole frame on the committed fixture clip
(`crates/asset_baker/tests/fixtures/plates/`):
- the steps are decode, source, haze, plates and `plates verify`;
- the source is a test double that replays the fixture's committed real alpha;
- the baker must parse the record and pass P-1 to P-7 and P-9;
- a misplaced matte must be refused before it reaches the plates root.

**The opt-in model test** runs the real models on the bake machine, as the verifier's checklist does:

```sh
MATTING_MODEL_TESTS=1 tools/matting/run pytest tools/matting/tests/test_model_e2e.py
```

- It runs `matanyone2_haze` and `birefnet_haze` through `matte` and `plates verify` on a lossless cut of the fixture
  clip's first 8 frames, whose canonical and model-input decodes it asserts equal to the fixture's.
- It compares their plates with the committed fixture plates within measured mean |Δα| bounds.
- It checks that BiRefNet's frame-0 seed matches the keyframe mask (IoU).

Without the variable the tests skip, and under `CI=true` they fail instead, as GPU opt-outs do.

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

The model group (`--group model`, never installed in CI). Every package is hash-pinned in `uv.lock`, and torch and
torchvision are the CPU wheels of the PyTorch index:

| Part | Licence | Used by |
|---|---|---|
| torch 2.15.0+cpu | BSD-3-Clause, with bundled Apache-2.0, BSL-1.0, ISC, MIT and Zlib parts | both models |
| torchvision 0.29.2+cpu | BSD-3-Clause | both models |
| hydra-core 1.3.2 | MIT | MatAnyone 2's configuration |
| omegaconf 2.3.0, antlr4-python3-runtime 4.9.3 | BSD-3-Clause | MatAnyone 2's configuration |
| huggingface-hub 0.36.2, hf-xet 1.8.2 | Apache-2.0 | imported by both models' code; nothing is downloaded through it |
| imageio 2.25.0 | BSD-2-Clause | imported by MatAnyone 2's inference core |
| Pillow 13.0.0 | MIT-CMU | imported by MatAnyone 2's inference core |
| tqdm 4.70.1 | MPL-2.0 and MIT | imported by MatAnyone 2's inference core |
| transformers 4.57.6, tokenizers 0.22.2, safetensors 0.8.0 | Apache-2.0 | BiRefNet's base classes and weights file |
| timm 1.0.31 | Apache-2.0 | BiRefNet's backbone layers |
| kornia 0.9.2, kornia-rs 0.2.0 | Apache-2.0 | BiRefNet |
| einops 0.8.2 | MIT | BiRefNet |
| regex 2026.12.10 | Apache-2.0 and CNRI-Python | transformers |
| sympy 1.14.0, mpmath 1.3.0, networkx 3.7, Jinja2 3.1.6, MarkupSafe 3.0.4, fsspec 2026.9.0, idna 3.22 | BSD-3-Clause | torch and the libraries above |
| filelock 4.5.1, PyYAML 6.0.4, urllib3 2.8.0, charset-normalizer 3.5.3, setuptools 84.2.1 | MIT | the libraries above |
| requests 2.34.2 | Apache-2.0 | the libraries above |
| certifi 2026.11.20 | MPL-2.0 | the libraries above |
| typing-extensions 4.16.0 | PSF-2.0 | the libraries above |

These are the alpha sources' licences (WP-T2). Each is recorded in every plate set's `alpha_source.models[].licence`:

| Source | Model | Licence |
|---|---|---|
| `matanyone2_haze` | `pq-yang/MatAnyone2` at `0079197a…`, weights `matanyone2.pth` sha256 `5e9821e4…af5914` | **S-Lab License 1.0, non-commercial use only.** Acceptable because the game is non-commercial (owner, 2026-12-09). If the game ever becomes commercial, this dependency and the assets baked with it must be revisited |
| `birefnet_haze` (also `matanyone2_haze`'s seeder) | `ZhengPeng7/BiRefNet-matting` at `eccde0a8…`, weights sha256 `a9875de5…` | MIT. The model card declares it; the licence text is the code's home repository's (`matting/vendor/birefnet/LICENSE`) |

The licence texts are committed with the vendored code: `matting/vendor/matanyone2/LICENSE.txt` (S-Lab 1.0, verbatim)
and `matting/vendor/birefnet/LICENSE` (MIT, verbatim). A plate set made with `matanyone2_haze` carries MatAnyone 2's
licence in its record, so every atlas baked from it can be traced back to it.
