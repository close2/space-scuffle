# Blueprint: Flipbook Media Memory and Frame Budget (Compressed Atlases, a Match Working Set, Budget Tiers)

The owner (chat, 2026-12-16), on the damaged-media plan, which fits each damaged clip into its identity's 32-frame atlas
and so cuts the other clips to 10 or 8 frames: "Can we determine if enough GPU is available and only load the damaged
videos if there is enough? How do other games handle this? Are there other techniques to improve this? (10 frames
sounds very low)".

This plan answers the three questions (§2 survey, §3 measurements) and designs a combination that lets every state
keep or raise its frame count (target: **24 frames per state**, from 10 to 16 today) and gives the damaged clip its own
atlas, loaded only for the identities of a match and only when the budget allows. It amends the damaged-media plan's
D-2 (§11).

**Status of this document:** a stage 1 blueprint under charter §6, written on 2026-12-16 against `main` at `87797f01`
and the media repository at `~/scratch/media-pipeline`. Presentation, baker and client only: no simulation crate,
golden replay, checksum schema or gameplay value changes (§9).

- Line numbers drift, so search for the quoted symbol.
- Claims not confirmed while planning are marked **verify**; each is checked by the work package that names it.
- Later decisions are appended as `## Amendment N (orchestrator, YYYY-MM-DD): <decision>`, numbered from 1.
- An `## As built` section follows each merge.
- Owner decisions: §12 and [Q0237](../questions/open/0237-flipbook-memory-budget-and-frames.md), each with the
  default agents build meanwhile.
- Numbers (pre-assigned): Q0237, Q0240 (Amendment 1); **B-392** reserved for WP0's aliasing measurement (registered only if WP0 shows it);
  **B-393** released. No schema number.

---

## Contents

1. What exists today
2. Survey: how games handle texture memory and low-frame flipbooks
3. Measurements and projections
4. Requirements and charter mapping
5. Design decisions
6. Data and file formats
7. Tests
8. Work packages
9. Determinism, goldens and CI memory
10. Hand-off: what the owner delivers
11. Amendment to the damaged-media plan
12. Decisions for the owner
13. Out of scope and recorded decisions
14. Risks and stop rules

---

## 1. What exists today

- **Atlas on disk:** `assets/textures/<slug>.png`, a vertical strip of 512-px square frames, with
  `<slug>.flipbook.ron` (`asset_baker::manifest::FlipbookAtlasMeta`, `layout: VerticalStrip`) and
  `<slug>.provenance.ron`. The strip is capped at `asset_baker::prompts::MAX_ATLAS_STRIP_HEIGHT` = 16 384 px, so an
  atlas holds at most 32 frames, split evenly over its slices (`ffmpeg_importer::frames_per_state`:
  `(16384 / frame_size) / states`). The cap dates from when the client also uploaded the whole strip as a 2D egui
  portrait, which `max_texture_dimension_2d` bounds; since B-388 (branch `b262-diag`, `cd6ce1bb`, not yet on `main`)
  that portrait is gone and the only GPU copy is the texture array, whose bound is `max_texture_array_layers`
  (wgpu's default limit is 256; `wgpu-types` 23 `Limits::default`).
- **Atlas on the GPU:** `client::media::texture_array` uploads every admitted identity at startup
  (`media::load_registry`, called from `bubble_shader.rs`) as one `Texture2DArray` of `Rgba8UnormSrgb`, one layer per
  frame, **one mip level**, 1 MiB per frame. Byte-identical PNGs (interim placeholders) share one upload
  (`SharedAtlases`, keyed by PNG digest and frame split). On `main`, `RenderAssetUsages::default()` keeps a CPU copy as
  well; B-388's fix makes atlases render-world only.
- **Playback:** `client::flipbook_clock` plays a slice at the clip's own speed (`duration_ms`, about 4 s) and, for
  loops, cross-fades the current and next frame by the sub-frame fraction (plan
  `2026-11-04-battle-flipbook-animation.md` D-6, `ANIM_BLEND_BIT`; the shader's `flipbook_select`). Once-only and
  hold slices (attack, construction) step without blending.
- **Source media:** every clip is 1280×720, 24 fps, 4.0 s, **96 frames** (`ffprobe` of `raw/videos_g3/*.mp4`), and
  each plate set holds all 96 alpha plates (e.g. `plates/g3/abomination_behemoth_attack/a1ebb2487cbc16bd/alpha/`:
  96 files). A bake keeps an evenly spaced subset; nothing new must be generated or matted to bake more frames.
- **Damaged media:** plan `2026-12-16-damaged-media-state.md` (branch `plan-damaged-media`, `de75de10`): 150 damaged
  Idle clips; its D-2 (a) packs the damaged clip into the identity's atlas (§11 amends it).

## 2. Survey: how games handle texture memory and low-frame flipbooks

The survey is a summary in our own words; no text is copied. Sources: the Khronos KTX 2.0 and Basis Universal
specifications, the Vulkan registry (`VK_EXT_memory_budget`), the WebGPU specification and MDN's
`GPUSupportedFeatures`, Chrome's WebGPU release notes (Chrome 139), the D3D12/DXGI and Metal documentation, the
public documentation of Unreal Engine (texture streaming, flipbook motion vectors) and Unity (texture quality, VFX
Graph flipbook blending), and the wgpu 23 sources in `~/.cargo/registry`.

### 2.1 GPU block compression (the largest single lever)

Games do not keep colour textures as uncompressed RGBA8 on the GPU. They store them in a **block-compressed** format
that the texture units decode on sampling, at a fixed rate per 4×4 block:

| Format | Bytes per pixel | Where it runs | Quality for our RGBA art |
|---|---|---|---|
| RGBA8 (today) | 4 | everywhere | lossless |
| **BC7** | 1 | every desktop GPU (D3D11+, Vulkan, Metal on Apple Silicon and Intel Macs); WebGPU feature `texture-compression-bc` | near-lossless; modes with separate alpha suit straight-alpha mattes |
| BC3 (DXT5) | 1 | same | visibly worse colour than BC7 |
| BC1 (DXT1) | 0.5 | same | no usable alpha (1-bit), colour banding; unsuitable |
| ASTC 4×4 | 1 | mobile, Apple; WebGPU `texture-compression-astc` | like BC7 |
| ETC2 RGBA8 | 1 | mobile, WebGL2/GLES; WebGPU `texture-compression-etc2` | worse than BC7/ASTC |

So BC7 cuts every atlas to **a quarter** of today's memory with no visible change at its slow settings. A full mip
chain adds a third (§2.4).

**KTX 2.0** is the standard container for GPU textures: it stores any `VkFormat`, every mip level and array layer,
key/value metadata, and optional per-level supercompression (Zstandard). **Basis Universal** adds two
"supercompressed" intermediate formats (ETC1S, small and lossy; UASTC, near BC7 quality) that a transcoder turns
into BC7, ASTC or ETC2 on the player's device: one file for every platform. Its transcoder is C++; Bevy 0.15 offers it
only behind its native `basis-universal` feature.

Locally (Mesa 25.0.7, `vulkaninfo`): **lavapipe** and the RX 580 (radv) both report `textureCompressionBC = true`,
`textureCompressionETC2 = false`, `textureCompressionASTC_LDR = false`. Bevy 0.15 requests every feature the adapter
has (`bevy_render::renderer::initialize_renderer`, `WgpuSettingsPriority::Functionality`), so BC formats are
available to the client on both drivers. CI's lavapipe (Ubuntu `mesa-vulkan-drivers` on `ubuntu-latest`) is
**verify** (WP2's adapter test fails loudly if it lacks BC). Bevy 0.15 already links the `ktx2` reader and the pure-Rust
`ruzstd` decoder (`Cargo.lock`), both of which build for `wasm32`.

### 2.2 Load the working set, not the catalog

Games load what the level or match can show, not the whole game. An RTS knows at match start which factions play;
units of other factions cannot appear. Our client admits and uploads all 153 atlases at startup. The largest
two-faction match (Sylvan Swarm against its derived twin, the Nocturne Coven: 43 + 43 of 150 identities) needs
**57 %** of them; a mirror match about 29 %.

**Streaming** (Unreal's texture streamer, id Tech's virtual texturing) goes further: it keeps only the mip levels the
camera currently needs, loading finer levels as objects approach and evicting under a pool budget. It pays for that
with asynchronous I/O, a residency manager and pop-in. **Lazy loading on first use** is the simplest form: load an
asset the first time it is drawn, accepting a hitch or a placeholder until it arrives.

### 2.3 Budgets and quality tiers, not VRAM queries

What an engine can ask the platform:

| API | What it reports |
|---|---|
| Vulkan `VK_EXT_memory_budget` | per heap, the budget the OS grants this process and its current usage (native only; radv and lavapipe expose it here) |
| D3D12 / DXGI `IDXGIAdapter3::QueryVideoMemoryInfo` | budget and usage per memory segment |
| Metal `recommendedMaxWorkingSetSize`, `currentAllocatedSize` | a recommended working set |
| **WebGPU** | **nothing**: no memory size, budget or usage, by design (fingerprinting and portability); only `GPUAdapterInfo` strings and limits |
| **wgpu 23** (our version) | no memory budget or VRAM size; `AdapterInfo::device_type` (discrete, integrated, CPU); `Device::generate_allocator_report` lists only wgpu's own allocations on some backends (**verify** which); reaching `VK_EXT_memory_budget` needs `unsafe` `as_hal` calls per backend |

Even where a budget exists it moves (other applications, the compositor, the other agent on this machine's GPU), and
drivers page textures to system memory instead of failing (WDDM, radv's GTT), so running out shows as a slowdown, not
an error. So shipped games use **fixed budgets per quality tier** ("texture quality: high, medium, low"), defaults
chosen for a minimum-spec class of GPU, a user setting to override, and dropping the top mip level as the main
degradation step (half resolution, a quarter of the memory). Some read the native budget as a hint for the
default; none depend on it.

**Answer to the owner's first question:** the client cannot portably determine how much GPU memory is free (WebGPU
forbids it, wgpu does not expose it, and the native figures move), and a design that depended on it would behave
differently per driver. It can compute exactly how much its own working set needs (from the files' headers) and
compare that with a budget from data, choosing a tier that drops damaged clips, then resolution, when the budget is
exceeded (D-5). That gives "load damaged clips only if there is enough" deterministically.

### 2.4 Mip chains

A 512-px frame drawn at 120 px samples one texel in four in each direction; without mip levels it shimmers and
aliases as the camera zooms out, and wastes texture bandwidth. Every engine generates a mip chain for such textures
(a third more memory). Our atlases have none (`texture_array`: one level). B-392 is reserved for WP0 to measure the
on-screen bubble sizes and register the aliasing if shown.

### 2.5 Trimming empty space

Sprite pipelines (TexturePacker, Unity's sprite atlas "tight" packing) store only the non-transparent rectangle of a
sprite and its offset. Our matted frames are mostly transparent backdrop: the union of every frame's alpha > 0 area
covers on average **49.5 %** of the 512-px square (median 37.9 %, §3). A per-identity rectangle (shared by its frames,
so an array still has one size) halves the memory again with no change to a single visible pixel.

### 2.6 Making few frames look like many

| Technique | How | Cost | Fits us |
|---|---|---|---|
| **More frames** | bake more of the 96 source frames | memory, linear | yes, once 2.1–2.5 pay for it |
| **Cross-fade** (frame blending) | mix frame *n* and *n+1* by the sub-frame time | 2 samples; ghosting on fast motion | already on for loops (D-6 of the flipbook plan); not on attack/construction |
| **Motion-vector flipbook blending** (Unreal's "flipbook motion vectors", Unity VFX Graph, the real-time VFX community's "optical flow" flipbooks) | at bake, compute per-frame optical flow; store it as a two-channel texture (BC5); the shader warps frame *n* forward and *n+1* backward along the flow and blends | +50–100 % memory for the flow (BC5 is 1 byte/pixel; half resolution is common), a flow estimator in the baker, artefacts where motion is not 2D flow (fire, smoke, transparency changes) | later, only if 24 frames with cross-fade is still not smooth (O-4) |
| **Lower frame size** for small units | bake 384 or 256 px frames | look change per identity | not needed: mip tiers do it at run time |

**Answer to the owner's third question:** yes: block compression (×4), loading only the match's factions (×~2),
trimming the transparent border (×~2) and a mip chain (+⅓) together pay for 24 frames per state plus a separate
damaged clip, at about half of today's texture memory (§3.3); cross-fade extended to every slice smooths the rest.

## 3. Measurements and projections

Scripts and outputs: `~/scratch/plan-media-memory/` (`m.py`, `proj.py`, `bbox.py`). All on `main` `87797f01`.

### 3.1 Today

| What | Value |
|---|---|
| Atlases in `assets/textures/` | 153 (150 default, 2 mode atlases, `concept_video`); all 512×512 frames |
| Frames | 4,778; atlases of 32 frames: 94, of 30: 59 |
| Slice shapes | 2 slices × 16: 83 atlases; 3 × 10: 59; 4 × 8: 6; 1 × 32: 4; `concept_video` 6 × 32 |
| States | `Idle` 153, `Walk` 76, `Constructing` 72, `Attack` 66, `Cast` 5, `Enter`/`Leave` 2, `Die` 1 |
| Decoded RGBA8, every atlas | **4.67 GiB** |
| Distinct PNGs (digest and split) | 131, **4.01 GiB** decoded (B-388 measured 2.99 GiB on `a86c5f97`, before the Coven g3 atlases replaced 30 shared placeholders), 729 MiB of PNG |
| `assets/textures/` on disk | 898 MB |
| Distinct frame rate of a 4 s slice | 10 frames: 2.5 per second; 16: 4; 24: 6; 32: 8; source: 24 |
| Union alpha > 0 rectangle (4-px aligned) per distinct atlas | mean 49.5 % of the square, median 37.9 %, min 15.2 %, 4 opaque atlases at 100 % |

### 3.2 Device facts (local)

| Driver | BC | ETC2 | ASTC | `VK_EXT_memory_budget` |
|---|---|---|---|---|
| lavapipe, Mesa 25.0.7 (LLVM 19.1.7) | yes | no | no | yes |
| radv, RX 580 (Polaris10), Mesa 25.0.7 | yes | no | no | yes |

On lavapipe "device memory" is host memory, so texture bytes count against CI's 13 GiB per-target limit directly.

### 3.3 Projections

Frames if every one of the 150 default identities is baked with *F* frames per slice, plus a damaged slice of *F*
frames each; each identity counted (the final shape once interim placeholders are retired). GiB of GPU memory:

| Frames per state | Damaged | RGBA8 (today's format) | BC7 | BC7 + mips | BC7 + mips + trim | Working set (57 %), BC7 + mips + trim |
|---|---|---|---|---|---|---|
| 10 | no | 3.54 | 0.89 | 1.18 | 0.58 | 0.33 |
| 16 | no | 5.67 | 1.42 | 1.89 | 0.93 | 0.53 |
| 16 | yes | 8.02 | 2.00 | 2.67 | 1.31 | 0.75 |
| **24** | no | 8.51 | 2.13 | 2.84 | 1.39 | 0.80 |
| **24** | **yes** | **12.02** | 3.01 | 4.01 | 1.96 | **1.13** |
| 32 | yes | 16.03 | 4.01 | 5.34 | 2.62 | 1.50 |

The half-resolution tier (mip 0 not uploaded) is a quarter of each BC7 figure: 24 frames with damaged clips, working
set, trimmed: **0.28 GiB**.

Reading: in today's format, 24 frames with damaged clips would need 12 GiB, impossible. With compression, trim and
the working set it needs **1.13 GiB**, a quarter of what `main` uploads today (4.01 GiB) and well inside CI's limit.
Compression alone (all identities loaded, no trim) gives 4.01 GiB, which equals today; that is the fallback if the
trim (WP5) were dropped.

Disk: the PNG masters grow with the frame count (today 180 KiB a frame on average: ≈ 2.2 GB for 24 frames with damaged
clips); the GPU files (KTX2, BC7, mips, trimmed, Zstandard) add about 0.2 MiB a frame before supercompression
(**verify** the Zstandard ratio in WP1). §12 (c) asks the owner about repository size.

## 4. Requirements and charter mapping

| # | Requirement | Charter | Where |
|---|---|---|---|
| R1 | Every state can hold ≥ 24 frames; the damaged clip does not take frames from other states | owner request | D-1, D-6 |
| R2 | Damaged clips have their own atlas, loaded only for identities in the match and only when the budget allows | owner request | D-4, D-5 |
| R3 | No dependence on a VRAM query; the same inputs choose the same tier on every machine | §1.1, §3.1 spirit | D-5 |
| R4 | GPU memory of the largest match ≤ today's; CI's 13 GiB per-target limit respected | B-388 | D-2, D-3, D-4, D-7 |
| R5 | lavapipe (CI) and radv render the compressed atlases; a device without BC fails loudly | §1.2 | D-2, WP2 |
| R6 | The owner-approved look is unchanged except for measured BC7 error within a pre-registered bar | §1.2, review | D-2, D-7, WP1 |
| R7 | PNG masters, manifests and provenance stay the audited truth; GPU files are derived and checked | §1.2 | D-2, WP1 |
| R8 | Budget, tiers and frame counts are data; no identity named | §1.1, §3.3, C5, C6 | D-5, D-6 |
| R9 | Zero allocations and no texture changes in steady state; uploads only at session start | §3.3 | D-4 |
| R10 | No simulation change, no golden moves | §3.1 | §9 |

## 5. Design decisions

### D-1. The frame cap is the array-layer limit, not the strip height

- `MAX_ATLAS_STRIP_HEIGHT` stops bounding frames. A new `MAX_ATLAS_FRAMES` = 256 (wgpu's default
  `max_texture_array_layers`, which WebGPU also guarantees) bounds an atlas; the client keeps checking the device's
  own limit (`TextureLimits::max_array_layers`). The PNG master stays a vertical strip (`layout: VerticalStrip`); a
  512 × 49 152 px PNG (96 frames) is an ordinary file for `image` 0.25 (96 MiB decoded, inside its default allocation
  limit, **verify**), and nothing uploads the strip as a 2D texture after B-388. `TextureLimits::max_dimension_2d`
  stops applying to the strip height (its doc comment already names the portrait, which B-388 removed).
- Precondition: B-388's fix (`b262-diag`) is on `main` before WP1 merges (it removes the last 2D strip upload).
- Every existing manifest and provenance record keeps its bytes: they already satisfy the new rule.

### D-2. GPU files are KTX2, BC7 sRGB with a full mip chain, derived from the PNG master

- **Format:** `assets/textures/<slug>.ktx2`, KTX 2.0, `vkFormat` `BC7_SRGB_BLOCK`, one array layer per frame, a full
  mip chain down to 4×4, Zstandard supercompression per level if WP1 measures a gain of at least 10 % (else none,
  recorded). Key/value metadata (KTX2 `kvData`): `ss.source_png_blake3` (the PNG's digest), `ss.encoder` (crate,
  version, profile), `ss.mip_filter`, `ss.content_rect` (D-3), `ss.format` = 1.
- **Why BC7 and not Basis Universal:** every target the client builds for today (native Linux, Windows, macOS) and
  both drivers we test have BC; BC7 is near-lossless for straight-alpha art; the client then needs no transcoder
  (only `ktx2` and `ruzstd`, already locked, pure Rust). A web or mobile client (O-2) would add UASTC files and a
  transcoder, or ASTC files, as a second GPU format beside BC7; the PNG master and this plan's container do not change.
- **Encoder:** in `asset_baker` (`gpu_texture` module, new), BC7 at a slow, high-quality profile. Candidate crates:
  `intel_tex_2` (Intel ISPC Texture Compressor kernels, MIT, prebuilt for x86_64 and aarch64 Linux, Windows and
  macOS) or a pure-Rust encoder if one meets the bar; WP1 picks, records the licence and the reason. Mips: each level
  halves the previous with a box filter on **premultiplied linear** colour, then stores straight sRGB (filtering
  straight alpha would bleed backdrop colour into edges).
- **Reproducibility:** the PNG master remains the reproducible artefact (`rebake` reproduces it byte for byte). The
  KTX2 is checked by **decoding it and comparing with the PNG** (D-7), not by bytes: ISPC kernels dispatch by CPU
  instruction set, so byte equality across machines is not promised (**verify** in WP1 whether it holds on one
  machine; if it does, `encode-gpu --check` also compares bytes there).
- **Client admission:** reads the manifest and the KTX2's header and key/value data (not the PNG pixels); refuses a
  KTX2 whose `ss.source_png_blake3` differs from the PNG's digest, whose layer count differs from `total_frames`, or
  whose format is not BC7 sRGB, each a typed `MediaLoadError`. The PNG is still hashed at admission, as today (I/O only,
  no decode). An adapter without `TEXTURE_COMPRESSION_BC` stops presentation with
  `ClientMediaError::NoBlockCompression` through `media::reject`, never a silent RGBA fallback (charter §1.2).
- **Readers of CPU pixels** (runtime capture, shell-order audit, GPU-test readiness: `FlipbookRegistry::atlas_sources`
  after B-388) keep reading the PNG master, so their results do not change.

### D-3. Trim each identity to the rectangle its frames use

- At encode, the union of every frame's alpha > 0 texels of the identity (all slices, damaged companion included,
  D-4) gives a rectangle, grown by a margin of 2^m texels on each side (m = the coarsest mip level a bubble is
  expected to sample at, from data, default 3: 8 px) so that filtered lower levels see transparent texels at the edge,
  rounded out to 4-texel blocks and clamped to the frame. The KTX2 holds only that rectangle; `ss.content_rect` records
  it in frame pixels.
- The bubble shader maps the frame UV into the rectangle (`(uv · frame_size − rect.min) / rect.size`) and returns
  transparent outside it; the rectangle is per material (identity), next to the texture, so a switch of slice is still
  a lanes change only.
- Opaque atlases (4 today) get the whole square; the rule needs no exception.
- Pixels outside the rectangle are transparent in the master, so trimming changes no visible pixel; WP5's GPU test
  compares a trimmed and an untrimmed draw of the same identity (D-7).

### D-4. A match uploads its working set at session start; damaged clips are a companion atlas composed in

- **Admission at startup is CPU-only:** manifests, provenance and KTX2 headers of every catalog identity are read and
  checked as today (the summary and per-identity diagnostics stay complete). No atlas is uploaded at startup.
- **Working set:** when a `BattleSession` starts, the identities of the factions of its players (resolved through
  `FactionDef` and `derived_from`, never by name), every identity without a faction (neutrals), the mode atlases of
  those identities, and `concept_video`. The Lab's working set is the faction of the identity it shows, recomputed when
  its selection changes faction. Uploads happen once, in the session's loading step; handles are dropped when the
  session ends, which frees the GPU textures (Bevy removes the render asset).
- **Companion atlas:** the damaged clip of an identity is a separate atlas `<slug>.damaged` (`<slug>.damaged.png`,
  `.flipbook.ron`, `.provenance.ron`, `.ktx2`; a dot cannot occur in a slug, so it cannot collide with a mode atlas
  `<slug>-<mode>`). When the tier includes damaged clips (D-5), the client **composes one texture array per identity**
  from the identity's KTX2 and its companion's KTX2 (same frame size, rectangle and mip count by construction, D-3;
  checked, typed error otherwise): layers `0..N` are the default atlas, `N..N+M` the companion; the composed manifest
  is the default manifest plus the companion's slices shifted by `N` into the damaged-media plan's `damaged` map. When
  the tier excludes them, the companion is not read and the composed manifest has no `damaged` map, so the
  damaged-media plan's fallback (D-3 there: no damaged variant, show the undamaged clip) applies with no new rule.
- **Why compose rather than bind a second texture:** the switch to the damaged clip stays a change of lanes within one
  texture and material (the property the damaged-media plan's D-2 (a) chose for), while the files stay separate (the
  owner-approved atlases keep their bytes and frame counts).
- **Lazy loading on first crossing** (the owner's alternative) is not built: adding layers later means a new texture
  and bind group in the middle of a battle frame, an allocation and a 6–24 MiB upload in steady state (charter §3.3),
  and a visible delay; D-5's budget already gives "only when there is room". Recorded as O-3.
- **Cost:** composing allocates once per identity per session (outside steady state); the composed layers are
  concatenated per mip level (KTX2 stores levels mip-major; Bevy's `Image` takes the data order, **verify**
  `TextureDataOrder::MipMajor` in Bevy 0.15, else WP3 reorders once at load).

### D-5. Budget tiers from data; no VRAM query

`assets/catalog/media_budget.ron` (§6.2) holds a texture budget in MiB and an ordered ladder of tiers. At session
start the client computes the exact bytes of the working set for each tier from the KTX2 headers (level sizes from the
first uploaded level down, companion included or not) and picks the **first tier whose bytes fit**. If none fits, it
uses the last tier and the status line says so (not an error: the driver pages, the game runs slower). The tier is
shown in the media summary (e.g. "Media: full detail with damaged clips, 1.13 of 2.00 GiB"), so it is never silent.

- Default ladder: `full` (mip 0, damaged clips), `full_without_damaged`, `half` (from mip 1, damaged clips),
  `half_without_damaged`, `quarter_without_damaged`.
- Default budget: **2048 MiB**, chosen for a 4 GiB GPU with half its memory for flipbooks (Q0237 (a)). With the default
  frame budget (D-6), the largest match fits `full` once WP5 has trimmed (1.13 GiB); before WP5, `full` needs
  2.29 GiB and the ladder picks `full_without_damaged` (1.62 GiB).
- **Override:** the command-line flag `--media-tier <name>` (and the same field in the launcher's settings, if one
  exists by then, **verify**) forces a tier; an unknown name is a typed error.
- **Same inputs, same tier:** the choice depends only on the data file, the catalog and the files' headers, so CI,
  the RX 580 and the owner's machine pick the same tier for the same match. `AdapterInfo::device_type` and
  `VK_EXT_memory_budget` are not read (O-5).
- The ladder never changes during a session.

### D-6. The frame budget per slice is data, default 24

- `media_style.ron` gains `frame_budget: (per_slice: 24, max_per_atlas: 256)`; `frames_per_state` becomes
  `min(per_slice, source frames, max_per_atlas / slices)`. A bake records the value it used in the provenance's
  existing `max_frames_per_state` field. Existing atlases are not re-baked by any agent (§10): their manifests keep
  their 10, 16 or 8 frames until the owner re-bakes them.
- 24 of the 96 source frames is every fourth frame: 6 distinct frames a second, cross-faded (D-8). A per-state value
  (more for `Walk`, fewer for `Constructing`) is a later data change (`per_state: {…}`), not needed now.
- The damaged companion is baked with the same rule (one slice, so 24 frames by default).

### D-7. Visual acceptance of BC7 and trimming is measured, with bars registered now

- **BC7 bar (WP1, per shipped atlas, every frame, mip 0):** over texels with master alpha > 0, colour PSNR (premultiplied,
  sRGB bytes) ≥ **40 dB** and alpha PSNR ≥ **44 dB**; over the whole frame, max alpha error ≤ 24 (of 255). Measured
  once over every shipped atlas in WP1 and written to the evidence; if any atlas misses a bar, stop and report
  (S-1). Not tuned afterwards.
- **Look check by the owner:** WP1 renders a comparison sheet (PNG frame and decoded BC7 frame side by side, 8
  identities across the four factions, chosen by a seeded draw from the catalog, plus the 4 worst by PSNR) into
  `~/scratch/<branch>/`; Q0237 (d) records the owner's look.
- **GPU check (WP2):** a GPU test draws one bubble from the KTX2 and from the PNG (an RGBA texture built by the test from
  the master) on lavapipe and radv, and compares the shots within the same bars.
- **Trim check (WP5):** the same test with a trimmed and an untrimmed KTX2: identical within 1/255 per channel.

### D-8. Cross-fade every slice, not only loops

Once-only and hold slices (attack, construction, morphs) blend toward the next frame as loops do, never past the last
frame (a hold shows its last frame unblended). `flipbook_select` and its Rust mirror `flipbook_sample` gain the
`ONCE` and `ONCE_HOLD` blend branches with the same integer arithmetic, so CPU and GPU still pick the same layers
(`flipbook_clock_gpu_tests`). The Lab's frame-blend toggle covers them. This makes 24 frames read smoothly in every
state and helps today's 10-frame atlases at once.

## 6. Data and file formats

### 6.1 KTX2 (`<slug>.ktx2`, `<slug>.damaged.ktx2`, `<slug>-<mode>.ktx2`)

| Field | Value |
|---|---|
| `vkFormat` | 146 (`VK_FORMAT_BC7_SRGB_BLOCK`) |
| `pixelWidth`, `pixelHeight` | the content rectangle's size (D-3), multiples of 4 |
| `layerCount` | `total_frames` of the manifest |
| `levelCount` | full chain to 4×4 |
| `supercompressionScheme` | 2 (Zstandard) or 0, per WP1's measurement |
| `kvData` | `ss.format=1`, `ss.source_png_blake3=<hex>`, `ss.encoder=<crate> <version> <profile>`, `ss.mip_filter=box-premultiplied-linear`, `ss.content_rect=<x> <y> <w> <h>` |

### 6.2 `assets/catalog/media_budget.ron`

```ron
// assets/catalog/media_budget.ron
// How much flipbook texture memory a session may use, and how the client steps down when the
// match's working set does not fit (plan docs/plans/2026-12-16-flipbook-media-memory.md, D-5).
// Read by the client at startup; editing it needs no rebuild (charter §3.3).
(
    format_version: 1,
    // GPU bytes of the session's flipbook atlases (KTX2 level sizes), in MiB. Chosen for a 4 GiB
    // GPU with half its memory for flipbooks; the client never queries the device's memory.
    budget_mib: 2048,
    // Tiers, best first. The first whose working set fits the budget is used for the session.
    // `first_mip`: the finest mip level uploaded (0: full 512 px, 1: half, 2: quarter).
    // `damaged`: whether damaged companion atlases are composed in.
    tiers: [
        (name: "full", first_mip: 0, damaged: true),
        (name: "full_without_damaged", first_mip: 0, damaged: false),
        (name: "half", first_mip: 1, damaged: true),
        (name: "half_without_damaged", first_mip: 1, damaged: false),
        (name: "quarter_without_damaged", first_mip: 2, damaged: false),
    ],
)
```

Strict loader (the `bubble_optics.ron` pattern): missing file, parse error, empty ladder, duplicate names, `first_mip`
beyond the files' mip count, or a zero budget are typed errors that stop presentation.

### 6.3 `media_style.ron` addition

`frame_budget: (per_slice: 24, max_per_atlas: 256, trim_margin_mip: 3)` (D-3, D-6), read only by `asset_baker`.

### 6.4 Companion atlas files

`<slug>.damaged.png`, `.flipbook.ron` (one slice under the damaged-media plan's `damaged` map, `actions` empty),
`.provenance.ron`, `.ktx2`. The companion's manifest validation: frame size equal to its identity's, only `damaged`
slices, each with its base state present in the identity's manifest.

## 7. Tests

All fixtures temporary (`tempfile` bundles, frames generated by the tests); nothing written under `assets/`. Shipped
KTX2 files are loaded from their runtime paths (charter §1.2).

| Crate / file | Test (subject) | WP |
|---|---|---|
| `asset_baker` unit (`gpu_texture.rs`) | mip chain of a premultiplied edge keeps colour out of transparent texels; rectangle union, margin and block rounding; KTX2 header and `kvData` round trip | 1 |
| `asset_baker/tests/bake_integrity_tests.rs` | `encode-gpu` of a fixture atlas writes a KTX2 whose decode meets D-7's bars; a stale `ss.source_png_blake3` is refused by `encode-gpu --check`; a 96-frame strip bakes (D-1) | 1 |
| `asset_baker/tests/media_tests.rs` | every shipped `<slug>.ktx2` names its PNG's digest, matches `total_frames`, and meets D-7's bars (the shipped-set check) | 1 |
| `client/tests/runtime_media_tests.rs` | the shipped bundle admits with KTX2s; a KTX2 with a wrong digest, layer count or format is a typed error; startup uploads no atlas | 2, 3 |
| `client/tests/media_alpha_gpu_tests.rs` | a bubble drawn from the KTX2 matches the PNG within D-7's bars on lavapipe and radv; the adapter reports BC (fails loudly on CI if not) | 2 |
| `client` unit (budget loader, tier choice) | the shipped file loads; bad files are typed errors; tier choice at, below and above the budget; `--media-tier` override; same inputs give the same tier | 3 |
| `client/tests/battle_flipbook_tests.rs` | a session uploads exactly its factions' identities; a companion is composed (layers shifted, `damaged` map present) under `full` and absent under `full_without_damaged`; the session's end frees them | 3 |
| `client/tests/sync_steady_state_tests.rs` | unchanged and green: no allocation, texture or material change in steady state | 3 |
| `client` unit (`flipbook_clock.rs`) | once and hold blending: weights, no blend past the last frame, CPU mirror equals the shader formula | 4 |
| `client/tests/flipbook_clock_gpu_tests.rs` | CPU and GPU pick the same layers and weights for once and hold slices | 4 |
| `client/tests/media_alpha_gpu_tests.rs` | a trimmed and an untrimmed KTX2 of one identity draw identically within 1/255 | 5 |

New tests sit in files already named by `docs/guides/test-gates.md`; a new test file would need its catalog rule in
`crates/gate/suites.ron` and the guide's subject list.

## 8. Work packages

Order: WP0 → WP1 → WP2 → WP3 → (WP4 any time after WP0; WP5 after WP2) → WP-O → WP6. Each is one builder. The
damaged-media plan's WPs interleave as §11 says.

### WP0: measure on-screen sizes and confirm the facts (S; verifier, Sonnet)

- One capture each at the default and the farthest camera zoom of a skirmish (`with-gpu-lock`, radv): the largest and
  median bubble diameter in pixels. If bubbles are drawn below 256 px, register **B-392** (flipbook atlases have no
  mip chain; minified bubbles alias), with the capture.
- Read the Mesa version of `mesa-vulkan-drivers` from the `apt` step of the latest `main` CI run; Mesa's lavapipe has exposed BC for years (**verify** the first release). Record
  in the evidence file `docs/evidence/2026-12-16-flipbook-media-memory.md`.

### WP1: the GPU format in the baker (L; `asset_baker`)

- `gpu_texture` module: BC7 encode, premultiplied mip chain, trim rectangle (D-3 computes it; WP1 writes it but may
  store the full square until WP5 lands: `ss.content_rect` then holds the whole frame), KTX2 writer with `kvData`,
  optional Zstandard (measure; D-2).
- `asset_baker encode-gpu --unit <slug> | --all [--check]`; `bake-unit-videos` and `rebake` also write the KTX2;
  `placeholders install` copies the donor's KTX2.
- D-1: `MAX_ATLAS_FRAMES`, `frames_per_state` from `media_style.ron`'s `frame_budget`; prompts' frame arithmetic
  (`prompts.rs`) follows.
- Run `encode-gpu --all` over the shipped atlases (a format conversion of approved PNGs, Q0237 (d) default) and commit
  the 153 KTX2 files; measure D-7's bars over all of them and the comparison sheet; evidence file.
- Tests of §7 marked 1.

### WP2: the client reads KTX2 (M; `client`)

- KTX2 reader (`ktx2` + `ruzstd`, both locked) building a `Texture2DArray` image of `Bc7RgbaUnormSrgb` with its mips,
  `RenderAssetUsages::RENDER_WORLD`; a trilinear sampler for atlases; the shader's rectangle mapping (identity
  rectangle until WP5); `NoBlockCompression` error; admission checks of D-2.
- The RGBA upload path for flipbook atlases is removed (the PNG stays for CPU readers).
- Tests of §7 marked 2.

### WP3: working set, budget and companions (L; `client`, `assets/catalog/media_budget.ron`)

- Startup admission without upload; session-start upload of the working set; release at session end; the Lab's
  working set.
- `media_budget.ron`, loader, tier choice, `--media-tier`, the summary line.
- Companion composition (D-4) for the damaged-media plan's `damaged` slices (needs that plan's WP1 format on `main`).
- `DESIGN.md` §3's presentation row: compressed atlases, working set, tiers.
- Tests of §7 marked 3.

### WP4: cross-fade every slice (S; `client`, shader)

D-8; tests marked 4.

### WP5: trim (M; `asset_baker`, `client` shader)

D-3 written by `encode-gpu`; the 153 KTX2s re-encoded (`encode-gpu --all`) with their rectangles; tests marked 5.

### WP-O: the owner's re-bakes (owner, another machine)

§10. Agents do not do this step.

### WP6: acceptance (S; verifier, Sonnet)

After WP3 and again after the owner's first re-bake lands: peak memory of `attack_snapshot_gpu_tests` and of a
Swarm-against-Coven skirmish child on lavapipe in CI's environment (against B-388's 7.0 GiB), the tier chosen, a capture
for the owner; `As built`; README row.

## 9. Determinism, goldens and CI memory

No file of `sim_types`, `sim_map` or `sim_core` changes; no command, snapshot field or checksum changes; goldens and
replays are not re-recorded. The tier is chosen from data and headers only, so captures are reproducible on every
machine. CI memory falls: a test session uploads at most its working set in BC7 (for the largest match at 24 frames with damaged clips:
1.62 GiB under `full_without_damaged` before WP5, 1.13 GiB under `full` after it, against 4.01 GiB of RGBA8 today);
startup uploads nothing. Captures that compare pixels
of atlases change within D-7's bars once WP2 lands; WP2 re-records only those shots, on its own tree, and lists them.

## 10. Hand-off: what the owner delivers

With a baker built from a `main` that contains WP1:

1. **Damaged companions** (the damaged-media plan's §9, as amended in §11): matting as there; hand-in as there; bake
   **only the damaged clip** into `<slug>.damaged` (`bake-unit-videos --unit <slug> --companion damaged --damaged
   <clip> --plates damaged=<plate set> …`). The identity's own atlas is not re-baked.
2. **Raising frames (optional, per identity, any order):** `rebake --plates-store <checkout>/plates --frames 24
   <slug>` re-bakes the atlas from its recorded plate sets with 24 frames per slice (every fourth source frame); every
   other parameter comes from the provenance, so each frame looks as approved, only more of them. Review the sheet
   (`matte-sheet`) and commit. **verify** in WP1 that `rebake` can take a frame override without changing anything else;
   if not, WP1 adds it.
3. `asset_baker audit-media --strict`, `encode-gpu --all --check` and `tools/media_verify/run` pass; commit.

## 11. Amendment to the damaged-media plan

Written as Amendment 1 of `docs/plans/2026-12-16-damaged-media-state.md` on branch `plan-damaged-media`, with Q0236's
default text (c) updated. Summary:

- **D-2's default changes from (a) to (b′):** the damaged clip is a companion atlas `<slug>.damaged` (this plan's D-4),
  composed into the identity's texture array at session start when the budget tier allows; the identity's atlas is
  not re-baked and keeps its frames; the switch is still a lanes change in one texture. The memory objection to (b)
  (≈ 2.3 GiB more) no longer holds once this plan's WP1–WP3 land (§3.3).
- D-1 is unchanged (`SliceKey::Damaged`, the `damaged` maps); a companion manifest carries only `damaged` slices.
- WP2 there writes the companion (`--companion damaged`) instead of packing; WP3 there reads `damaged` from the
  composed manifest; order: damaged WP1 → this plan's WP1–WP3 → damaged WP2, WP3 → owner.
- §9 there: step 3 bakes the companion only.

## 12. Decisions for the owner

[Q0237](../questions/open/0237-flipbook-memory-budget-and-frames.md), defaults in bold:

- (a) Budget: **2048 MiB of flipbook texture memory (a 4 GiB GPU)**, stepping down by dropping damaged clips first,
  then resolution / another figure / a different order (resolution before damaged clips).
- (b) Frames per state: **24 (every fourth of the 96 source frames)** / 32 / 48.
- (c) Repository size: **keep the PNG masters and the KTX2 files in the game repository** (≈ 2 GB more after a full
  re-bake at 24 frames with damaged clips) / keep only the KTX2 files here and the PNG masters in the media repository.
- (d) Conversion of today's approved atlases to BC7: **agents convert them (WP1) and show you a comparison sheet; you
  look before WP2 merges** / you convert them yourself.

## 13. Out of scope and recorded decisions

- **O-1. Re-baking media.** The owner's (§10).
- **O-2. Web and mobile clients.** No such client builds today. They would add ASTC/ETC2 or Basis UASTC files and a
  transcoder beside BC7, selected by adapter features; WebGPU's `texture-compression-bc` is not available on every
  browser and device.
- **O-3. Lazy loading of damaged clips on first crossing.** D-4.
- **O-4. Motion-vector flipbook blending.** Revisit if the owner finds 24 frames with cross-fade not smooth enough:
  flow from the 96 source frames at bake, BC5 at half resolution (+25 % of BC7 memory), a warp in the shader.
- **O-5. Reading the device's memory budget** (`VK_EXT_memory_budget`, DXGI, Metal) as a hint for the default tier:
  needs `unsafe` `as_hal` code per backend and makes the tier machine-dependent; not done.
- **O-6. Mip streaming within a session.** The tiers' `first_mip` per session is enough at this scale.
- **O-7. Per-state frame budgets.** A data change later (D-6).

## 14. Risks and stop rules

- **S-1.** If any shipped atlas misses a D-7 bar in WP1, stop and report with the sheet; do not change the bar or the
  encoder settings per atlas without an amendment.
- **S-2.** If CI's lavapipe lacks BC (WP0/WP2), stop WP2 and report; the fix is CI's Mesa, not an RGBA fallback.
- **R-1. Encoder build on every platform.** `intel_tex_2` ships prebuilt kernels; if it fails on a CI platform the
  baker builds on, WP1 picks the other candidate.
- **R-2. Repository growth** (§3.3, Q0237 (c)).
- **R-3. Startup and session-load time.** Reading 1–2 GB of KTX2 per session start on a slow disk: WP6 measures; a
  loading indicator exists for the session's loading step (**verify**), else WP3 adds the media step to it.
- **R-4. Bevy 0.15's compressed-array support** (data order, mip upload of BC arrays): WP2's GPU test is the check; if
  Bevy cannot upload a BC7 array with mips, stop and report with the error.

## As built: WP1 (branch `media-memory-wp1`, 2026-12-17), stopped at S-1

WP1's code is built; its conversion of the shipped atlases is **stopped by S-1**: 150 of 153 atlases miss D-7's
bars (evidence `docs/evidence/2026-12-16-flipbook-media-memory.md` §4). No KTX2 is committed under `assets/`, and the
shipped-set test of §7 (`media_tests.rs`) is not added; both wait for the amendment that answers the stop. Composes
with the damaged-media format (`damaged-media-wp1`, `7f71beaf`, merged here): a companion `<slug>.damaged` is an atlas
like any other to `encode-gpu`, and its layer count is its manifest's `total_frames`.

- **D-1, D-6:** `asset_baker::frame_budget` (`AtlasFrameBudget`, `MAX_ATLAS_FRAMES` = 256): `media_style.ron` gains
  `frame_budget: (per_slice: 24, max_per_atlas: 256, trim_margin_mip: 3)`, validated on load; `FrameSpec` carries the
  budget; `frames_per_state` is `min(per_slice, max_per_atlas / slices)`; the strip-height check became a layer check;
  provenance records the budget used. `MAX_ATLAS_STRIP_HEIGHT` now bounds only effect textures. The loop and mode
  cross-fade checks use the budget. **verify** (D-1): a 512 × 49,152 px strip of 96 frames bakes and `image` 0.25
  decodes it within its default limits (`a_96_frame_strip_bakes_within_the_layer_limit`).
- **§10 verify:** `rebake` could not take a frame override; WP1 adds `rebake --frames N`. Without it a re-bake keeps
  the record's own `max_frames_per_state` (`rebake::rebake_budget`), so approved atlases keep their frames and
  `--changed-only` does not see a budget change.
- **D-2:** `asset_baker::gpu_texture` (`ktx2_file` writer and strict reader, `mips` premultiplied-linear box chain
  to 4×4 and the D-3 rectangle, `bars` BC7 decode and D-7 measures); `encode-gpu --unit <atlas> | --all [--check
  [--exact] [--report] [--sheet]]`; `bake-unit-videos`, `rebake` and `bake-mode-videos` write the KTX2;
  `placeholders install` copies the donor's (or removes a stale one). `ss.content_rect` holds the whole frame until WP5.
  **Encoder:** `texture-compressor` 0.2.4 (MIT OR Apache-2.0), BC7 `Quality`, colour under alpha 0 not scored;
  `intel_tex_2` was dropped because its prebuilt kernels need the C++ runtime at link time (evidence §4). The crate is
  deterministic across machines, so `--check --exact` compares bytes anywhere (**verify** of D-2: two full encodes on
  one machine gave identical level data). **Zstandard:** 79.0 % saved, so on (libzstd level 19); the `ktx2` crate and
  `ruzstd`, which Bevy's loader uses, read the files in a test. Data format descriptor: `KHR_DF_MODEL_BC7` (134), sRGB.
- **D-7 measurement:** run once over all 153 atlases, bars judged per atlas over all frames pooled. 150 miss; the
  median atlas has colour 39.0 dB, alpha 37.3 dB and a largest alpha error of 86. BC7 from a second encoder
  (`intel_tex_2 alpha_slow`) is no better, and even BC4 alpha alone misses the alpha bars on the probe atlas
  (43.4 dB, 26), so the bars, not the encoder, decide: the amendment must change the bars or the format (open
  question in the hand-back of this WP).

---

## Amendment 1 (orchestrator, 2026-12-17): S-1 answered: play-scale perceptual bars for BC7, a per-identity RGBA8 fallback, run once

**Trigger.** WP1 (branch `media-memory-wp1`, `a1124bf0`; evidence `docs/evidence/2026-12-16-flipbook-media-memory.md`
§4) ran D-7 once over all 153 shipped atlases: 150 miss (median colour PSNR 39.0 dB against 40, alpha PSNR 37.3 dB
against 44, max alpha error 86 against 24; only the three opaque atlases pass). `intel_tex_2` scores the same as the
`texture-compressor` encoder that was used, and BC4 on alpha alone reaches only 43.4 dB / 26 (`abomination_behemoth`).
So no 4×4 block format meets D-7's alpha bars on these mattes, and no encoder setting would change that.

### A1.1 What the owner sheet shows (planner's look, 2026-12-17)

`~/scratch/media-memory-wp1/run2/sheet/sheet.png` (12 rows; the four worst colour PSNRs among them) was viewed whole,
then the worst rows (`mechanics_lab_dome`, max alpha error 133; `shadow_visitor`; `razor_mantis`, alpha 32.0 dB, the
lowest) at 3×, and the pixel of largest composited difference in each row at 8×:

- **Whole sheet (≈ ½ scale) and 3×:** no visible difference. No halo, dark fringe, banding or block pattern, not even on
  translucent cloth, smoke wisps or the antennae.
- **8× at the worst pixels:** slight softening of one-pixel sparkles and faint 4×4 block noise on a translucent edge.
  These are visible only when the two crops are compared side by side.
- **Composited over the checkerboard,** the largest per-channel difference in any row is 33 to 51 of 255. It occurs
  on at most 16 pixels of a 512² frame, and fewer than 0.2 % of pixels differ by more than 16. A max alpha error of
  86 to 133 does not become a visible error: it falls where colour and backdrop are close, or where alpha is low.
- **Not shown by the sheet:** mip levels (WP0 measured units at 19 to 58 px, so the battle samples mips 3 to 5, never
  mip 0), and motion (edge crawl).

**Reading.** D-7 measured the wrong quantity. It measured mip 0 (drawn only above 256 px: the Lab and structures at
hi-DPI), the channels before compositing (an alpha error on a texel whose colour matches the backdrop is invisible but
scored in full), and a whole-frame maximum that a single texel decides. Lowering D-7's numbers until the set passes
would be fitting to the test set (Q0162). Instead the quantity is replaced by what the player sees, and its bars are set
from perceptual thresholds before the new metric has been computed on any shipped atlas. Nobody has computed it yet.

### A1.2 Metric: CIEDE2000 on the composited bubble at the mip level the screen samples

Metrics considered:

| Metric | Fit for premultiplied sprite edges | Verdict |
|---|---|---|
| PSNR of channels (D-7) | scores alpha and colour separately; blind to backdrop and to where the error lies | replaced |
| SSIM / MS-SSIM | structure and luminance only; ignores colour shifts; also needs compositing first | not chosen |
| **CIEDE2000 ΔE₀₀ per pixel of the composite** | the standard colour-difference formula; a just-noticeable difference (JND) of about 2.3 (Sharma, *Digital Color Imaging Handbook*; Mahy et al. 1994); deterministic and about 60 lines of Rust; Sharma–Wu–Dalal's 34 published pairs give exact unit tests | **chosen** |
| NVIDIA ꟻLIP | made for "flip between two images" at a viewing distance, so the best fit; the reference code is C++/CUDA/Python, and the Rust `nv-flip` wraps C++, the same `libstdc++` link problem that ruled out `intel_tex_2` | reported once offline if `flip-evaluator` installs; never a bar |
| Butteraugli, SSIMULACRA2 | built for still-image codecs at mip 0; heavy | not chosen |

**Why composite against black and white:** in linear light the composite error is `ΔC_premul − Δα·B`, which is affine
in the backdrop `B`. Black and white therefore bound every channel's error for **any** terrain. Mid grey (sRGB 128)
adds the typical case.

**D-7′ (replaces D-7's BC7 bar; D-7's trim and GPU checks stand, with D-7′ in place of D-7).** For each atlas and
frame, the reference chain `R_l` comes from the PNG master by D-2's premultiplied-linear box filter, and the test chain
`T_l` is the decoded KTX2. For each level `l` ∈ {0,…,5} (512 to 16 px: Lab and structures at 0–1, the default zoom at
3–4, the farthest zoom at 4–5), each backdrop `B` ∈ {sRGB 0, 128, 255}, and each frame, both chains are composited in
linear light (`C_premul + (1−α)·B`) and converted to 8-bit sRGB and then CIELAB. A trilinear draw at LOD `l` shows about
one texel of level `l` per pixel, so the composited level is the picture. ΔE₀₀ is taken per pixel over the
**footprint**: pixels where `max(α_R, α_T) > 0`, dilated by 1 px so that a halo outside the matte counts.

| Bar | Quantity | Bar | Basis |
|---|---|---|---|
| **P1 fidelity** | 99th percentile of ΔE₀₀ over the footprint, pooled over the atlas's frames, per level and backdrop | **≤ 2.3** | 99 % of visible pixels within one JND |
| **P2 blotch / halo** | per frame, the maximum over the footprint of the 3×3 box mean of ΔE₀₀, per level and backdrop | **≤ 6.9** | no 3×3 patch beyond 3 JND, the size at which a block artefact or fringe reads as a shape and not as noise |
| **P3 crawl** | WP0's sub-pixel shimmer measure (`~/scratch/media-memory-wp0/alias.py`, ported to Rust), a trilinear CPU sample of each chain at 262, 58, 37 and 19 px, five sub-pixel phases, over mid grey, every 4th frame: RMS change between phases | **T ≤ 1.10 × R + 0.5** (0–255 scale) | compression may add at most 10 % to the shimmer the filtered master already has; 0.5 absorbs rounding on near-static frames |

An atlas passes D-7′ when every bar holds at every level and backdrop. D-7's three numbers are still computed and
reported for continuity, but they are not a bar. The bars, levels, backdrops, sizes and percentile above are fixed now
and are not changed after the run.

### A1.3 Options compared

Memory, in GPU bytes (`lavapipe` counts them as host memory against CI's 13 GiB per target), against the 2048 MiB
budget. "Today" is the measured 153 shipped atlases, full square with mips: BC7 is **1,599 MiB** (evidence §4) and the
other formats scale by bytes per texel. "24 + dmg" is §3.3's largest match working set (57 %) at 24 frames per slice
with damaged companions. "Tier" is D-5's first tier that fits 2048 MiB.

| Option | B/texel | Today, all 153 | 24 + dmg, before trim (WP5): bytes → tier | 24 + dmg, trimmed: bytes → tier | Other costs |
|---|---|---|---|---|---|
| (a) BC7 as built, D-7′ bars | 1 | 1,599 MiB | 2.29 GiB → `full_without_damaged`, 1.62 GiB | **1.13 GiB → `full`** | none beyond the plan |
| (b) BC7 colour + BC4 alpha | 1.5 | 2,399 MiB | 3.43 GiB → `full_without_damaged`, 2.43 GiB, too much → `half`, 0.86 GiB | 1.70 GiB → `full` | a second texture array per material and per companion; the shader samples twice; BC4 alone still misses D-7 (43.4 dB / 26), so it fixes no bar it was meant to fix |
| (c) RGBA8 only for atlases that miss D-7′ (share *p*) | 1 + 3*p* | 1,599 × (1 + 3*p*) MiB | 2.29 × (1 + 3*p*) GiB | 1.13 × (1 + 3*p*) GiB; `full` while *p* ≤ 0.26 | two KTX2 formats in the client; with *p* = 1 it is (d) |
| (d) no compression: RGBA8 + mips, working set + trim | 4 | 6,397 MiB | 9.14 GiB → `half`, 2.29 GiB, too much → `half_without_damaged`, 1.62 GiB | 4.47 GiB → `full_without_damaged` 3.16 GiB, too much → **`half`, 1.12 GiB** | no encoder and no BC requirement (S-2 and O-2 vanish); the largest match draws 256-px frames, which is lossless in a 1080p battle (units sample mip ≥ 3, the 262-px structure mip 1) but blurrier in the Lab and at hi-DPI or 4K; KTX2 on disk ≈ 4× BC7's |

**Effect on 24 frames per slice.** Bytes scale linearly with frames. At 24 frames with damaged clips, (a) and (b) keep
full resolution after trim, and (a) has 45 % of the budget to spare. (c) keeps full resolution while at most about a
quarter of the atlases fall back. (d) can show 24 frames and damaged clips only at half resolution in the largest
match. With an owner budget of 4 GiB it would reach `full_without_damaged` (3.16 GiB) but still not `full`. Under every
option, CI's per-target memory falls compared with `main` (4.01 GiB of RGBA8 uploaded at start), because a session
uploads only its working set at the tier chosen.

### A1.4 Decision (default; Q0240)

**(a) with (c) as a pre-registered per-identity fallback.**

`encode-gpu` encodes each identity in BC7. If the identity's default atlas or any of its companions misses D-7′, the
identity and all its companions are written as **KTX2 `R8G8B8A8_SRGB` with the same mip chain and `kvData`** instead.
They fall back together so that D-4 can concatenate their layers into one array. The new key `ss.fallback` records
the failed bar, for example `P2 l=3 B=255`.

The decision is deterministic: `texture-compressor` is byte-reproducible (evidence §4), so `encode-gpu --check`
re-derives it. A mode atlas (`<slug>-<mode>`) is its own material and is decided on its own.

Why not the others:

- **(b)** costs 50 % more memory and a second binding for a fix that its own probe shows does not reach the old alpha
  bar.
- **(d)** gives up 3/4 of the memory saving, and with it full resolution in the largest match. It stays the named
  answer if the fallback share is large (S-1′).

**S-1′ (replaces S-1 for WP1).** If more than **16 of the 153** shipped atlases (10 %) fall back, or any of the three
opaque atlases misses D-7′, stop before committing any KTX2. Report the D-7′ table, the fallback list and (d)'s
numbers. The owner then chooses between (c) at that share and (d).

**Client consequences (WP2, WP3).** Admission accepts `vkFormat` `BC7_SRGB_BLOCK` or `R8G8B8A8_SRGB`, and nothing else.
`ss.fallback` must be present exactly when the format is RGBA8; any other combination is a typed `MediaLoadError`. Both
build a `Texture2DArray` with the same sampler and shader, and D-5's byte arithmetic reads the level sizes from the
header as before. `NoBlockCompression` still stops presentation when any admitted file is BC7 (charter §1.2). The §7
`media_alpha_gpu_tests` rows compare against D-7′ (levels 0 and 3, the three backdrops) instead of D-7.

### A1.5 What the WP1 builder does next (branch `media-memory-wp1`)

1. Merge `plan-media-memory-a1`, the branch carrying this amendment (docs only).
2. `gpu_texture`:
   - the reference chain from the PNG master;
   - linear compositing and CIEDE2000 (unit-tested on Sharma–Wu–Dalal's 34 pairs to 1e-4);
   - the footprint, P1, P2 and P3 (the trilinear CPU sampler for P3, unit-tested against a hand-computed 4×4 case);
   - the per-identity fallback writer (RGBA8 KTX2 with `ss.fallback`);
   - `encode-gpu --report` gains the D-7′ table (worst level and backdrop per bar, and the margin).
3. Tests (§7 rows marked 1, with D-7′):
   - `bake_integrity_tests.rs`: a fixture atlas with a hard alpha edge over saturated colour (a test fixture,
     generated in the test) still passes P1–P3 or falls back; an identity whose companion misses falls back as a
     whole; `--check` refuses an RGBA8 file without `ss.fallback`.
   - `media_tests.rs`: the shipped-set check applies D-7′ and the format rule.
4. **Run once:** `encode-gpu --all` then `--check --report --sheet` over a scratch copy of `assets/textures/`, as in
   evidence §4, with nothing tuned afterwards. Also produce a **play-scale sheet** for the owner: the same 12 rows
   drawn by the CPU trilinear sampler at 262, 58 and 19 px over the terrain's mid tone, each also magnified 4×
   nearest-neighbour, plus a 2-second animation per row (both chains side by side, 24 fps, frame blending as in
   D-8) under `~/scratch/media-memory-wp1/run3/`. Add ꟻLIP means per row if `flip-evaluator` installs offline-free;
   otherwise say it was not run.
5. Write evidence §5 with the D-7′ table, the fallback list, the shipped and 24 + dmg bytes under the result, and the
   sheet paths.
6. Then apply **S-1′**. If it holds, commit the KTX2 files (Zstandard, as measured) under `assets/textures/` with the
   `media_tests` shipped-set check, run `git merge origin/main`, clippy, fmt and `cargo gate quick`, and hand back for
   the verifier. If it fires, commit code and evidence only and hand back with the report.

Q0237 (d) still stands: the owner looks at both sheets before WP2 merges.

### A1.6 As built (branch `media-memory-wp1`, `b2d5558b`, 2026-12-17): S-1′ fired

- **Code (§A1.5 step 2):** `gpu_texture::perceptual` (CIEDE2000, CIELAB, footprint, P1 histograms, P2 box maxima,
  P3 shimmer, `D7_PRIME_BARS`, misses in a fixed order), `gpu_texture::sampler` (the CPU trilinear sampler),
  `ktx2_file::TextureFormat` (BC7 sRGB or RGBA8 sRGB, with the RGBSDA descriptor), `gpu_texture::encode_identity`
  (an identity is `<slug>` and its `<slug>.<kind>` companions; all BC7, or all RGBA8 with `ss.fallback` = the first
  missed bar, prefixed `<atlas>: ` on the other members), `check_atlas` with the format rule, identity uniformity and
  D-7′ (RGBA8 must equal the master's chain), `encode-gpu --report` in both modes and `--play-sheet`.
- **Tests (step 3):** unit tests for the 34 Sharma pairs, the hand-computed 4×4 trilinear case, histogram
  percentiles and order-independent merging, halos, and the RGBA8 container; `bake_integrity_tests.rs`: a hard alpha
  edge over saturated stripes passes or falls back consistently, an identity whose companion misses falls back as a
  whole (a mode atlas is untouched; `--exact` re-derives the decision), mixed identities and an RGBA8 file without
  `ss.fallback` (or BC7 with it) are refused. The shipped-set test is not added (S-1′).
- **Run (step 4):** all 153 atlases miss D-7′ (P1 and P2 everywhere, P3 nowhere), so all 153 would fall back,
  including the three opaque atlases. S-1′ fired: nothing under `assets/` is committed. Evidence §5; the owner's
  play-scale sheet and animations are in `~/scratch/media-memory-wp1/run3/play-sheet/`. With every atlas falling back,
  option (c) is option (d), so the owner's choice (Q0240) is between (d) and a change of the bars or the format.

**Diagnosis after S-1′ (2026-12-17; evidence §6).** The BC7 pipeline has no bug: `texture-compressor` 0.2.4 at Quality
matches `bc7enc_rdo` and `bc7e` at their highest levels (opaque 45 dB, alpha about 38 dB), and all three miss P1 and P2
by the same margins. The D-7′ bars are stricter than any BC7 encoder reaches, particularly at mips 1–5. Three ways
forward, for the owner via Q0240: RGBA8 (S-1′ as fired); new bars registered before any new measurement and calibrated
on frames outside the shipped set; BC7 for mips 0–1 with RGBA8 below (about 94 % of the texels compressed). One doc
error found and fixed: `gpu_texture::ENCODER` claimed every texel's colour is scored, but transparent texels are not
(`IgnoreTransparentColour`) and decode black; no behaviour changed.
