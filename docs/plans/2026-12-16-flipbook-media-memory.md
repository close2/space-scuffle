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
- Owner decisions: §12 and [Q0237](../questions/closed/0237-flipbook-memory-budget-and-frames.md), each with the
  default agents build meanwhile.
- Numbers (pre-assigned): Q0237, Q0240 (Amendment 1), Q0241 (Amendment 2); **B-392** reserved for WP0's aliasing measurement (registered only if WP0 shows it);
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

D-8; tests marked 4. **Built** (branch `media-memory-wp4`, `a03cc0e8`; see "As built: WP4" below, before "As built: WP1b").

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

[Q0237](../questions/closed/0237-flipbook-memory-budget-and-frames.md), defaults in bold:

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
- **O-8. Cross-fade of construction animations.** WP4 leaves `Constructing` stepped by build progress (decision WP4-1,
  "As built: WP4"). Blending it needs construction lanes on the flipbook clock: play the slice once over the remaining
  build time and re-time it whenever the build rate changes. That is a future amendment, not scheduled.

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

---

## Amendment 2 (orchestrator, 2026-12-17): the owner's answers to Q0237: 48 frames, a 4096/2048 MiB budget ladder, the owner's look as the BC7 acceptance, PNG masters in the media repository

**Trigger.** The owner answered [Q0237](../questions/closed/0237-flipbook-memory-budget-and-frames.md) on `main`
(`79dce325`):

- (a) the budget targets **4096 MiB**, so that 48 frames and the separate damaged clips (about 2.25 GiB for the
  largest match) load at full quality, while a **2048 MiB** budget still works through the automatic step-down
  (damaged clips first, then half resolution);
- (b) **48 frames per clip**, made affordable by BC7, mips, trim and the per-match working set;
- (c) keep **only the compressed KTX2 files** in the game repository and the **PNG masters in the media repository**
  (`close2/space-scuffle-media-pipeline`, local clone `~/scratch/media-pipeline`);
- (d) agents convert today's approved atlases to BC7/KTX2 and give the owner a side-by-side comparison sheet,
  including the 8 most-changed frames, **before the game switches**.

The owner had not seen [Q0240](../questions/closed/0240-bc7-acceptance-and-fallback.md) (on branch
`media-memory-wp1`, `c77a3377`). There, WP1's pre-registered bars both stopped the work. D-7 stopped it at S-1, and
D-7′ (Amendment 1) stopped it at S-1′: all 153 atlases miss. The diagnosis (evidence §6 on that branch;
`~/scratch/bc7-diag/REPORT.md`) found BC7 at normal quality for its kind: `texture-compressor` matches `bc7enc_rdo`
and `bc7e` at their best settings. The bars are simply stricter than any BC7 encoder reaches. Answers (b) and (d)
settle what Q0240 asked. Uncompressed files (Q0240's default (d)) cannot hold 48 frames: the largest match would need
9.0 GiB even trimmed (§A2.2). The owner asked for BC7 and named their own look at the sheet as the step before the
switch. That is Q0240's option **(e)**: compression everywhere, judged by the owner's look. This amendment adopts it
and closes Q0240 with that resolution.

Where the sections Amendment 2 builds on live: Amendment 1 (§A1.1–§A1.5) is on this branch
(`plan-media-memory-a2`, merged from `plan-media-memory-a1` `8e104aa9`). WP1's as-built sections (§As built: WP1,
§A1.6) and evidence §4–§6 stay on branch `media-memory-wp1` (`c77a3377`), whose commits mix code and documents. They
reach `main` when that branch merges. That branch merges this one first (§A2.8), so the two sets of sections meet
there.

Numbers: **Q0241** (the owner's look at the sheet, the history rewrite, the budget on 2 GiB cards; §A2.7). No new bug
and no schema number.

### A2.1 48 frames per slice (D-6 amended)

- `media_style.ron`'s `frame_budget` default becomes `(per_slice: 48, max_per_atlas: 256, trim_margin_mip: 3)`.
- 48 of the 96 source frames is every second frame: 12 distinct frames a second, still cross-faded by D-8. The
  source clips already hold every frame, so nothing new is generated or matted.
- **The layer cap counts the companion.** The client composes an identity's atlas and its damaged companion into one
  array (D-4), so the cap applies to the composed array, not to either file:
  `frames_per_state = min(per_slice, source frames, floor(max_per_atlas / (slices + companion slices)))`.
  - An identity with 4 slices and a damaged companion has 5 × 48 = 240 layers, which is within 256.
  - `concept_video` (6 slices, no companion) gets floor(256 / 6) = 42.
  - The bake refuses a composed count above `max_per_atlas` with a typed error. WP3's composition checks the same
    bound against the device's `max_texture_array_layers`.
- As before, agents re-bake nothing (§10). Today's atlases keep their 8 to 32 frames per slice until the owner
  re-bakes them (`rebake --frames 48`, or the default once it is 48).

### A2.2 Memory at 48 frames (supersedes §3.3's working figures and §A1.3's columns)

The method is §3.3's: 150 default identities with *F* frames per slice, plus a damaged companion of *F* frames each.
Bytes scale linearly with frames, so each figure is §3.3's 24-frame figure × 2. The untrimmed working-set figures are
§A1.3's 24-frame figures × 2. Values in GiB of GPU memory:

| Frames | Damaged | RGBA8 | BC7 | BC7 + mips | + trim | Working set, untrimmed (before WP5) | Working set, trimmed |
|---|---|---|---|---|---|---|---|
| 24 | yes | 12.02 | 3.01 | 4.01 | 1.96 | 2.29 | 1.13 |
| 48 | no | 17.02 | 4.25 | 5.67 | 2.77 | 3.24 | **1.60** |
| **48** | **yes** | **24.04** | 6.01 | 8.01 | 3.92 | 4.58 | **2.26** |

Each budget tier of the largest match at 48 frames, against the two budgets. The tier the ladder picks is in bold.

| Tier (`first_mip`, damaged) | Trimmed | Untrimmed | Budget 4096 MiB (4.00 GiB) | Budget 2048 MiB (2.00 GiB) |
|---|---|---|---|---|
| `full` (0, yes) | 2.26 | 4.58 | trimmed: **picked**; untrimmed: too much | too much |
| `full_without_damaged` (0, no) | 1.60 | 3.24 | untrimmed: **picked** | trimmed: **picked**; untrimmed: too much |
| `half` (1, yes) | 0.56 | 1.15 | – | untrimmed: **picked** |
| `half_without_damaged` (1, no) | 0.40 | 0.81 | – | – |
| `quarter_without_damaged` (2, no) | 0.10 | 0.20 | – | – |

Reading:

- With trim (WP5), the 4096 MiB budget shows 48 frames and damaged clips at full resolution, as the owner asked.
- A 2048 MiB budget steps down to full resolution without damaged clips.
- Before WP5 the ladder still works, one tier lower in each column. So WP5 is ordered before the owner's 48-frame
  re-bakes (§A2.8).
- Uncompressed (Q0240 (d), RGBA8 + mips, trimmed working set) would need 9.0 GiB at `full`. Under 4096 it falls
  to `half` (2.26 GiB): half resolution everywhere. BC7 is therefore a precondition of answer (b), not an option beside it.
- **Today's atlases** (8 to 32 frames, no companions) take 1,599 MiB of BC7 + mips for all 153 (evidence §4). That
  fits `full` under either budget before and after WP5.

**Disk.** Measured in evidence §4: Zstandard-supercompressed BC7 + mips takes about 72 KiB a frame untrimmed
(335.9 MiB for 4,778 frames). Trim lowers this a little, since transparent blocks already compress to almost nothing.
A full re-bake at 48 frames with damaged companions has about 24,600 frames:

| Store | Size |
|---|---|
| KTX2, game repository | ≈ 1.7 GiB (upper bound, untrimmed) |
| PNG masters, media repository | ≈ 4.2 GiB (180 KiB a frame, §3.3) |

GitHub refuses a single push over 2 GiB, so the owner pushes a full re-bake of KTX2 files in batches (§10 step 3).

**CI's 13 GiB per target (B-388).** On lavapipe, texture bytes are host memory.

- Today `main` uploads 4.01 GiB of RGBA8 at startup. B-388 measured a peak of 7.0 GiB with it, so non-texture memory
  is about 3 GiB.
- After WP3, a test session uploads only its working set at its tier:
  - at most 3.24 GiB at 48 frames under 4096 before WP5;
  - 2.26 GiB after WP5;
  - 1.56 GiB with today's frames.
- So per-session tests fall below today's peak even after the owner's 48-frame re-bakes. **CI tests do not need to
  load fewer atlases per session.**

**Tests that cycle the whole catalog must not upload it all at once.** These are the attack snapshots, the Lab cycle,
`unit_cycling` and any test that spawns every identity. At 48 frames with companions the whole catalog is:

| Catalog form | GPU memory | Peak with the ~3 GiB rest |
|---|---|---|
| untrimmed | 8.01 GiB | 11 GiB: inside 13, but no margin |
| trimmed | 3.92 GiB | inside 13, with margin |

Rule (WP3): such a test walks the catalog **faction by faction**, each faction one working set released before the
next. The test harness asserts that uploaded atlas bytes never exceed the session budget (§A2.5). WP6's bar for peak
memory in CI is **≤ 10 GiB per test process** (3 GiB under the limit), measured after WP3, after WP5 and after the
owner's first 48-frame re-bake.

### A2.3 D-7 and D-7′ are reported, no longer acceptance bars; the owner's sheet is the acceptance (D-7 amended)

- **Retired as bars:**
  - D-7's BC7 bar (colour PSNR 40 dB, alpha PSNR 44 dB, max alpha error 24 at mip 0);
  - D-7′'s P1, P2 and P3 (§A1.2);
  - stop rules S-1 and S-1′.
- **Still computed:** `encode-gpu --report` computes both every run and writes them to the evidence and the sheet's
  index as **information**: per atlas the worst level and backdrop, and the margin to the old bar. Nothing fails on
  them, and nothing is tuned to them.
- **D-7's other checks stay as bars**, because they test our pipeline rather than BC7's quality:
  - KTX2 structure, digest, layers and mip chain (`encode-gpu --check`);
  - byte reproduction (`--check --exact`);
  - the trimmed-against-untrimmed GPU draw within 1/255 (WP5).
- **The GPU check (WP2) changes its reference.** A bubble drawn from the KTX2 is compared with the **CPU decode of
  the same KTX2**, sampled by the CPU trilinear sampler of §A1.6 (`gpu_texture::sampler`). The tolerance is 2/255 per
  channel, the filtering rounding. It is no longer compared with the PNG within BC7 bars: the GPU path must be exact,
  and the owner judges how BC7 looks.
- **The per-identity RGBA8 fallback stays as a mechanism.** Its trigger changes from "misses D-7′" to "**the owner
  names the identity**":
  - `media_style.ron` gains `gpu_format: (rgba8: [])`, a list of atlas names, empty by default. Data, not code
    (C5, C6).
  - `encode-gpu` writes a listed identity and its companions as RGBA8, with `ss.fallback = "owner"`.
  - The client rule of §A1.4 is unchanged: BC7, or RGBA8 with `ss.fallback`.
  - Each listed identity costs about 3× its BC7 bytes more, and WP3's tier arithmetic counts it.

**The sheet (acceptance step, before the switch).** WP1's continuation renders it once from the encode it would commit,
into `~/scratch/media-memory-wp1/run4/owner-sheet/`, with `sheet.md` as the index. Rows:

1. **8 seeded identities**, D-7's seeded draw from the catalog, 2 per faction.
2. **The 8 most-changed frames.** The ranking is fixed before the run:
   - every frame of every shipped atlas is ranked by the 99th percentile of ΔE₀₀ over its footprint (§A1.2), at
     mip 0, composited over mid grey (sRGB 128);
   - at most one frame per atlas, so that the 8 rows show 8 atlases; the full per-frame ranking is in the report;
   - ties go to the atlas name, then the frame index.

   The sheet names the rank, atlas, slice and frame of each row.

Columns of each row:

| Column | Contents |
|---|---|
| (1) | PNG master and BC7 decode side by side at 512 px, over a checkerboard |
| (2) | the same over the terrain's mid tone |
| (3) | the play-scale pair at 262, 58 and 19 px (the CPU trilinear sampler, as run3), each also 4× nearest-neighbour |
| (4) | a ΔE₀₀ heat map at a fixed scale of 0 to 10 |

The sheet also carries 2-second side-by-side animations (24 fps, D-8 blending) of the 8 most-changed rows. Its index
lists the reported D-7 and D-7′ numbers of each row.

**Acceptance.** The owner answers [Q0241](../questions/closed/0241-bc7-sheet-history-and-small-gpus.md) (a). Until then
the game does not switch: no KTX2 is committed under `assets/`, and WP2 does not merge to `main`. The code of WP2,
WP3, WP-M1 and WP4 may be built and merged meanwhile, on fixtures, as long as it does not make the client read
shipped KTX2s.

Possible answers:

| Answer | What happens |
|---|---|
| "accept" | WP1b commits the files |
| "accept except X, Y" | X and Y go to `gpu_format.rgba8`, with the memory cost reported |
| "reject" | a new amendment |

### A2.4 Digest of the master in the KTX2 (D-2 amended)

`ss.source_png_blake3` becomes **`ss.source_png_sha256`**, the PNG master's SHA-256. This is the digest the provenance
already records as `atlas_sha256` (`provenance.rs`), so one digest links master, provenance and GPU file.

Client admission (WP2) compares that key with the identity's provenance `atlas_sha256` as a string. It no longer reads
or hashes the PNG.

- `SharedAtlases` is keyed by `(ss.source_png_sha256, frame split)` from the KTX2 header, replacing the PNG's blake3.
- `AtlasSource.png_digest` becomes `master_sha256`.

This is needed for answer (c) (§A2.6), and WP1 changes it before any KTX2 is committed, so no committed file changes.

### A2.5 Budget ladder (D-5 and §6.2 amended)

`assets/catalog/media_budget.ron` becomes:

```ron
(
    format_version: 1,
    // GPU bytes of the session's flipbook atlases (KTX2 level sizes), in MiB. The owner's target (Q0237 (a)):
    // 48 frames with damaged clips at full resolution on a 4 GiB card. The client never queries the device.
    budget_mib: 4096,
    // Named budgets a player (or a test) selects with `--media-budget <name>`; the default is `budget_mib`.
    presets: [(name: "4gib", budget_mib: 4096), (name: "2gib", budget_mib: 2048)],
    tiers: [
        (name: "full", first_mip: 0, damaged: true),
        (name: "full_without_damaged", first_mip: 0, damaged: false),
        (name: "half", first_mip: 1, damaged: true),
        (name: "half_without_damaged", first_mip: 1, damaged: false),
        (name: "quarter_without_damaged", first_mip: 2, damaged: false),
    ],
)
```

- **Command line:**
  - `--media-budget <preset>` and `--media-budget-mib <n>` select the budget;
  - `--media-tier` still forces a tier;
  - an unknown name is a typed error.
- **Step-down:** within the chosen budget it is automatic and deterministic, exactly as D-5 says.
- **What the game cannot do:** pick `2gib` by itself on a 2 GiB card. It cannot know the card's memory without O-5's
  device query.
- **On a 2 GiB card under the default `4gib`:** the largest match asks for 2.26 GiB, and the driver pages; it runs
  slower and does not fail.
- **The media summary line** names the budget and the tier, for example "Media: full detail with damaged clips,
  2.26 of 4.00 GiB (4gib)".
- **The owner's choice:** whether the game should read the driver's memory hint to pick the preset (O-5, reopened as
  a question) is Q0241 (c). The default is no: the player's setting.
- **WP3 tests:** the shipped file loads; and the tier choice is checked for the largest match's 48-frame working set
  under both presets, trimmed and untrimmed, on synthetic headers, against the table of §A2.2.

### A2.6 PNG masters move to the media repository (answer (c)); new work packages WP-M1 to WP-M4

**What reads the masters today** (survey of `main` `79dce325`, 2026-12-17). There is no Git LFS: the 153 atlas PNGs
are 908 MiB of plain blobs under `assets/textures/`.

| Reader | Needs | Becomes |
|---|---|---|
| `client::media` `SharedAtlases::admit` (`read_unit_media` blake3, `decode`, upload) | digest, pixels | KTX2 header and upload (WP2, §A2.4) |
| `client_diagnostics` `runtime_capture/media.rs` | decode, frame size, digest | KTX2 header: layers, size, `ss.source_png_sha256` (WP-M2) |
| `client_diagnostics` `showcase/mod.rs`, `storyboard.rs` (`load_unit_media` as "has media") | decode | manifest and KTX2 header (WP-M2) |
| `client_diagnostics` `frame_budget/fixture.rs` (hard-links `textures/`) | files exist | unchanged; links KTX2s |
| `asset_baker` `media_audit` (`load_unit_media`, digest, mode atlas `png.is_file()`) | pixels, digest, existence | split: the **repository part** (manifests, provenance, KTX2 header, digest equality, placeholders) stays offline; the **master part** (SHA-256 and pixel checks of the master) runs in the media verification (WP-M1) |
| `asset_baker` `provenance::check_files`, placeholder `donor_atlas_sha256` | SHA-256 of the PNG | the master's file in the media checkout (WP-M1); in the repository, the KTX2's `ss.source_png_sha256` equals `atlas_sha256` |
| `asset_baker` `media_verify` (`check_files`, `check_rebake`) | SHA-256; re-bake byte equality | also fetches the master at its pinned commit; adds `encode-gpu --check --exact` from it (WP-M1) |
| `asset_baker` `matte_check`, `matte_sheet`, `encode-gpu` | pixels | read masters from `--media-checkout <dir>` (WP-M1) |
| `asset_baker` `placeholders install` | copies the donor PNG | copies the donor KTX2 and records (WP-M3) |
| `asset_baker` bake, `rebake`, `bake-mode-videos` | write the PNG | write the PNG into the media checkout (`<dir>/masters/textures/`) and the KTX2 and records into `assets/textures/` (WP-M1) |
| client tests: `runtime_media_tests` (digest, copies, `exists`, pixel-exact c4), `lab_portrait_gpu_tests`, `round2_visual_tests`, `battle_card_tests`/`support/fixture_root.rs` | digest, pixels, copies | KTX2 digest; pixels from a CPU BC7 decode of the KTX2 (`bcdec_rs`, a dev-dependency of `client`); copy KTX2s (WP-M2) |
| asset_baker tests: `media_tests`, `provenance_tests::every_shipped_provenance_file_verifies`, `placeholder_tests`, `matte_v2_tests`, `plates_tests` (shipped atlases) | pixels, SHA-256 | the repository part offline; master parts on committed fixtures, as `plates_tests` T-M1/T-M2 already do for clips (WP-M1, WP-M3) |
| `crates/gate/suites.ron` "shipped atlases", "media" (`assets/textures/**`) | paths | unchanged: KTX2 changes still match |

**Where the masters live.** In the media repository at `masters/textures/<atlas>.png`. This covers default atlases,
`<slug>.damaged`, `<slug>-<mode>` and `concept_video`. Masters are content-addressed by the provenance's existing
`atlas_sha256`.

- **The citation.** Each provenance record gains an optional `master: (commit: "<40 hex>", path:
  "masters/textures/<atlas>.png")`. It names the repository of `assets/media/media_repository.ron`, the same pattern as
  the clips' and plate sets' `media` citation of plan `2026-12-09-grey-backdrop-ml-matting` Amendment 7.
  - Absent means the master is still in this repository. Records keep their bytes until WP-M3 writes it.
  - After WP-M3 it is required.
  - The commit must be an ancestor of the media repository's `main`, as for clips.
- **How tools find masters locally.** `asset_baker --media-checkout <dir>` (default `$SPACE_SCUFFLE_MEDIA`) points at a
  clone such as `~/scratch/media-pipeline`. A tool that needs a master's pixels reads `<dir>/<path>` and checks its
  SHA-256 against `atlas_sha256`. A missing file, or a different digest because the checkout is at another commit,
  is a typed error that names the commit and path. Nothing falls back (charter §1.2).
- **Pinning.** `asset_baker masters pin --commit <sha>`:
  - fills `master` for each record whose master file at that media commit has the recorded `atlas_sha256`;
  - refuses a record whose master is missing there.
  - The owner runs it after pushing the media repository and before committing the game repository (§10). The audit
    on `main` refuses an unpinned record once WP-M3 has landed.

**CI without the media repository.** Every game-repository job needs no masters after WP-M2: gate, tests, GPU tests,
determinism and the throughput job. Shipped KTX2s are the runtime assets (charter §1.2, real files from runtime
paths). `cargo gate` stays offline.

The existing **`media-verify` job** already makes a blobless clone of the public media repository and sparse
checkouts of pinned paths. Its key gains `masters/`, and it adds `masters/textures/<atlas>.png` at each record's
`master.commit`. Over them it runs:

- the master's SHA-256;
- `encode-gpu --check --exact`, which re-derives the KTX2 byte for byte (`texture-compressor` is deterministic,
  evidence §4);
- the existing re-bake.

So every committed KTX2 is proven to come from a cited master, and every master from its cited clips and plates.

**History size.** Measured 2026-12-17, after the history rewrite of that day:

- The game repository's pack is 2.45 GiB.
- Its history holds 191 atlas PNG blobs (152 paths), **1.02 GiB packed**.

Removing the PNGs from the tree (WP-M3) shrinks a checkout by 908 MiB. It does **not** shrink a clone: the old blobs
stay in history until a rewrite. The real gain is future growth:

| Per full 48-frame re-bake with companions | Size |
|---|---|
| Game repository grows by (KTX2 only) | ≈ 1.7 GiB |
| Media repository grows by (masters) | ≈ 4.2 GiB |
| Game repository would grow by, if masters stayed | ≈ 5.9 GiB |

A rewrite that drops the PNG blobs from the game repository's history saves about 1.0 GiB, 42 % of the pack. It is the
owner's decision (Q0241 (b); force push needs ruleset 26393726 disabled for a moment, as on 2026-12-17). It is WP-M4,
and is not done by default.

**The move does not touch:** manifests, provenance clip and plate citations, interim-placeholder sanction
(`assets/media/interim_placeholders.ron`: a placeholder is still a byte-identical copy of its donor, now its KTX2 plus
records; audited `InterimPlaceholder`, labelled in the client).

### A2.7 Q0241 (new) and Q0240 (closed)

- **Q0240** moves to `closed/`. Its resolution: answered by the owner's Q0237 (b) and (d) (2026-12-17). The answer is
  option (e): BC7 everywhere; D-7 and D-7′ are reported only; the owner's look at the sheet is the acceptance; the
  RGBA8 fallback applies only to identities the owner names. This is Amendment 2 §A2.3.
- **[Q0241](../questions/closed/0241-bc7-sheet-history-and-small-gpus.md)** asks three things:
  - (a) the owner's look at the sheet (accept, accept except named identities, or reject). Default: nothing switches
    until answered.
  - (b) rewrite the game repository's history to drop the old PNG blobs. Default: no.
  - (c) whether the game picks the `2gib` budget by itself from the driver's memory hint. Default: no; the player's
    `--media-budget` setting.

### A2.8 Work packages, in order (supersedes §8's order)

| # | WP | Size, crates | Depends on | Notes |
|---|---|---|---|---|
| 1 | **WP1 (continued)**: §A2.9 | M; `asset_baker` | – | code and evidence only; the sheet for Q0241 (a); no KTX2 under `assets/` |
| 2 | **WP-M1**: masters in the media repository, tool side | M; `asset_baker`, `tools/media_verify/run`, `.github/workflows/ci.yml` | WP1 merged | the `master` citation (optional), `--media-checkout`, `masters pin`, bake and re-bake writing masters to the checkout, master part of `media_audit` and `media_verify`, `encode-gpu --check --exact` in `media-verify`; tests on a committed fixture media repository (the T-M1/T-M2 pattern) |
| 3 | **WP2**: the client reads KTX2 | M; `client` | WP1 merged | §A2.3's GPU reference (KTX2 CPU decode); §A2.4's admission by `ss.source_png_sha256`; built and merged in parallel with WP-M1 (one `asset_baker` builder, one `client` builder); **does not merge until WP1b** |
| 4 | **WP1b**: commit the converted set | S; `assets/textures/` | Q0241 (a) accepted | `encode-gpu --all` with the accepted code, byte-identical to the sheet's encode (`--check --exact`); the `media_tests` shipped-set check; `gpu_format.rgba8` from the answer |
| 5 | **WP3**: working set, the 4096/2048 ladder, companions | L; `client`, `assets/catalog/media_budget.ron` | WP2 | §A2.5; the faction-by-faction rule and the upload-bytes assertion for catalog-cycling tests (§A2.2) |
| 6 | **WP-M2**: game-side readers off the PNG | M; `client`, `client_diagnostics`, their tests | WP2 | §A2.6 table rows for `client`/`client_diagnostics`; `bcdec_rs` dev-dependency; re-records only shots that read atlas pixels, listed |
| 7 | **WP5**: trim | M; `asset_baker`, `client` shader | WP2 | before the owner's 48-frame re-bakes (§A2.2) |
| 8 | **WP4**: cross-fade every slice | S; `client`, shader | – | any time |
| 9 | **WP-M3**: the move | M; `assets/textures/`, media repository, `placeholders`, tests | WP1b, WP-M1, WP-M2 | the orchestrator commits and pushes the 153 masters (and mode atlases, `concept_video`) to the media repository's `masters/textures/`; `masters pin`; `git rm` of the PNGs; `placeholders install` copies KTX2s; `cargo gate full`; **before** any 48-frame re-bake reaches `main`, so no new master enters the game repository |
| 10 | **WP-O**: the owner's re-bakes at 48 frames and damaged companions | owner | WP3, WP5, WP-M3; damaged-media WP2, WP3 | §10 as amended in §A2.10 |
| 11 | **WP6**: acceptance | S; verifier | WP3; again after WP5 and after WP-O's first batch | peaks ≤ 10 GiB per CI test process; the tier per preset; a capture for the owner |
| 12 | **WP-M4**: history rewrite | S; orchestrator | Q0241 (b) = yes, after WP-M3 | `git filter-repo` of `assets/textures/*.png`, backups and `refs/prereg` as on 2026-12-17 |

### A2.9 What the `media-memory-wp1` builder does next

1. **Merge.** Merge `plan-media-memory-a2` into `media-memory-wp1`. Three conflicts are expected:
   - the plan's tail: keep §A1.6 before Amendment 2;
   - `docs/plans/README.md`'s row: take this branch's row and append WP1's as-built words;
   - `docs/questions/open/0240-…`, deleted here and edited there: take the deletion, since the closed file here
     carries that branch's full text.
2. **Retarget the code** (no new module):
   - `encode_identity` falls back to RGBA8 only for atlases listed in `media_style.ron`'s new `gpu_format.rgba8`,
     with `ss.fallback = "owner"`;
   - D-7 and D-7′ stay in `--report`, marked as information, and nothing fails on them;
   - `ss.source_png_blake3` becomes `ss.source_png_sha256` (§A2.4);
   - `frame_budget.per_slice` becomes 48, with the composed-layer cap of §A2.1 and its typed error;
   - `--owner-sheet` renders §A2.3's sheet, including the fixed most-changed ranking and the heat map.
3. **Tests:**
   - the fallback by list (an unlisted identity never falls back, whatever D-7′ says);
   - the sha256 key round trip and a stale digest refused;
   - the 48-frame default and the cap with a companion (4 slices + companion = 240 accepted; a composed count over 256
     refused);
   - the most-changed ranking on a fixture: one per atlas, the tie order;
   - remove the tests of S-1′ behaviour.
4. **Run once:** `encode-gpu --all --check --exact --report --owner-sheet` over a scratch copy of `assets/textures/`
   into `~/scratch/media-memory-wp1/run4/`. Write evidence §7 with the sizes, the reported D-7 and D-7′ table, the
   most-changed list and the sheet path.
5. **Commit code and evidence, no KTX2.** Then `git merge origin/main`, clippy, fmt, `cargo gate quick`, and hand
   back. The orchestrator relays the sheet to the owner through Q0241 (a).

### A2.10 §10, §11, §12 and the damaged-media plan

- **§10 (owner hand-off) becomes:**
  1. Bake into a media checkout: `--media-checkout ~/scratch/media-pipeline`, so the master PNG goes to
     `masters/textures/`, and the KTX2 and records go to `assets/textures/`.
  2. `matte-sheet` review.
  3. Commit and push the media repository.
  4. `asset_baker masters pin --commit <media sha>`.
  5. `audit-media --strict`, `encode-gpu --all --check` and `tools/media_verify/run`.
  6. Commit the game repository, in pushes under 2 GiB.

  The default frames are 48. `rebake --frames 48 <slug>` raises an existing identity.
- **§11.** The damaged-media plan gains its Amendment 2: companions at 48 frames, the composed-layer cap, the memory
  at 48 frames, and masters in the media repository.
- **§12.** Q0237 is answered as above. Q0240 is closed by it, and Q0241 is open.
- **§13 O-5** (reading the device's memory) is reopened as Q0241 (c) and stays out of scope by default.

### A2.11 As built (branch `media-memory-wp1`, 2026-12-17): §A2.9 steps 1–5

- **Merge (step 1):** `plan-media-memory-a2` merged with the three expected conflicts resolved as §A2.9 says (§A1.6
  kept before Amendment 2; this branch's README row with WP1's as-built words appended; Q0240's open file deleted).
- **Code (step 2):**
  - `gpu_texture::GpuFormatPolicy` reads `media_style.ron`'s new `gpu_format: (rgba8: [])`; `encode_identity` writes an
    identity RGBA8 with `ss.fallback = "owner"` exactly when the list names its own atlas or a companion, otherwise
    BC7, whatever D-7′ says. `check_atlas(dir, atlas, policy, measure)` refuses an RGBA8 file the owner did not name,
    a BC7 file of a named identity, and any `ss.fallback` other than `owner`; it no longer fails on D-7 or D-7′
    (`GpuTextureError::Bars` is gone). An `--all` run refuses a list naming an atlas the directory does not hold.
  - `ss.source_png_blake3` became `ss.source_png_sha256` (the provenance's `atlas_sha256`).
  - `frame_budget.per_slice` is 48. `AtlasFrameBudget::composed_frames_per_state(slices, companion_slices)` and
    `composed_layers(&[layers])` implement §A2.1; `encode_identity` refuses an identity whose atlases hold more than
    `max_per_atlas` layers together (`GpuTextureError::Budget` with `FrameBudgetError::ComposedLayers`). The bakes keep
    calling `frames_per_state(slices)` (no companion exists yet); the damaged-media bake (its WP2) passes its companion
    slices to `composed_frames_per_state`. **Decision (scope):** the cap is enforced at the GPU encode every bake runs,
    not inside the PNG bake, so a companion baked later than its identity is refused at the same step.
  - `perceptual::AtlasSums` records each frame's change (the exact 99th percentile of ΔE₀₀ over the mip-0 footprint
    over sRGB 128; `PerceptualReport::changes`), and `perceptual::most_changed` ranks frames, one per atlas, ties by
    atlas name then frame. `--report` appends the full per-frame ranking.
  - `encode-gpu --owner-sheet <dir>` (`gpu_sheet::write_owner_sheet`) renders §A2.3's sheet from the written KTX2s:
    8 seeded identities (seed 237, two per faction, middle frame) and the 8 most-changed frames, each with columns
    (1) checkerboard pair at 512 px, (2) mid-grey pair, (3) the play-scale pair at 262/58/19 px with 4× magnification,
    (4) a ΔE₀₀ heat map on a fixed 0–10 scale with its legend; animations of the most-changed rows; `sheet.md`.
    **Decision:** "the terrain's mid tone" is sRGB 128, as in run3's play-scale sheet.
  - `encode-gpu --check --exact` re-encodes without measuring (`EncodeOptions::measure = false`).
- **Tests (step 3):** `bake_integrity_tests.rs`: the shipped 48-frame default and the cap with a companion; the
  SHA-256 key equal to the master's digest; a stale digest refused by the key's name; an unlisted noise atlas stays BC7
  and its check reports the retired misses without failing; an owner-named companion makes its identity RGBA8 as a
  whole (a mode atlas untouched), and unlisting, a named BC7 file, a bare or foreign `ss.fallback` and a mixed identity
  are refused; 4 slices + companion = 240 layers accepted, 264 refused. Unit tests: the cap, the exact percentile, the
  ranking's one-per-atlas and tie order, the per-frame change, the heat map's scale and footprint. The S-1′ tests
  (fallback on a missed bar) are removed. `plates_tests`' fixture atlas pin is re-recorded: the fixture bake now keeps
  48 frames per slice.
- **Run (step 4) and evidence (step 5):** evidence §7. Run once on `72aeaf82`, nothing tuned: all 153 atlases BC7
  (335.9 MiB on disk, 1599.3 MiB of levels), `check --exact` passes 153, owner sheet for Q0241 (a) written.


## As built: WP2 (branch `media-memory-wp2`, 2026-12-17)

WP2 as amended by Amendment 2 (§A2.3 GPU reference, §A2.4 admission by `ss.source_png_sha256`). No shipped KTX2
exists yet, so every test encodes a temporary file with WP1's encoder and writer
(`crates/client/tests/support/gpu_file_fixture.rs`); nothing is written under `assets/`. Per §A2.3 the branch does
not merge to `main` before WP1b.

- **Admission** (`asset_baker::gpu_media`, new): `read_unit_gpu_media` reads the manifest (`media::read_unit_manifest`,
  split out of `read_unit_media`), the provenance record and the KTX2 header only, and `check_header` refuses, in
  order: a missing key, `ss.format` ≠ 1, `ss.source_png_sha256` ≠ the record's `atlas_sha256` (string compare; the
  PNG is neither read nor hashed), a layer count ≠ `total_frames`, the fallback rule (RGBA8 only with
  `ss.fallback`), a content rectangle or level-0 size other than the whole frame, a chain other than the full one,
  and device limits. Each is a `GpuMediaError` inside the new `MediaLoadError::GpuTexture` (boxed).
- **Client** (`client::media`): an atlas (identity or mode atlas) with `<name>.ktx2` is admitted from it alone and
  never from its PNG; one without keeps the PNG path until WP1b (the summary line counts both: "Atlases: N from GPU
  files, M decoded from PNG masters"). `gpu_texture_array` builds a render-world-only `Bc7RgbaUnormSrgb` (or RGBA8
  fallback) array with every level, interleaving the file's level-major data into the layer-major order Bevy 0.15
  uploads, with a trilinear sampler (`atlas_sampler`). Copies of one master share one upload (`SharedAtlases` keyed
  by master SHA-256 and frame split). `MediaDevice` carries limits and `TEXTURE_COMPRESSION_BC`; a BC7 file on an
  adapter without BC uploads nothing and records `ClientMediaError::NoBlockCompression`. `load_registry` is public
  so the device rule is tested. `AtlasSource.png_digest` became `origin: AtlasOrigin` (`Png { blake3 }` or
  `Ktx2 { master_sha256 }`); the audit record gains `master_sha256` (omitted from JSON when absent).
- **Lab portrait:** a copy needs equal formats, so the portrait holds one image per atlas format in use
  (`LabPortrait::with_formats`; a BC7 portrait is whole zero blocks).
- **CPU readers** (`client_diagnostics` runtime capture, shell-order audit) still read the PNG and accept a `Ktx2`
  origin by the PNG's SHA-256 (WP-M2 moves them off the PNG).
- **Tests:** `gpu_media` unit tests (each refusal; trimmed rectangle refused); `client::media` unit test of the
  layer-major layout; `lab_portrait` per-format test; `runtime_media_tests.rs`: admission without a PNG as BC7 with
  its chain, stale master / layer count / fallback rule as typed failures with the PNG present and unused, and no BC
  ⇒ `NoBlockCompression` with nothing uploaded; `media_alpha_gpu_tests.rs`: an offscreen child uploads a 64-texel,
  3-layer BC7 file through the production path and samples it with `textureSampleLevel` at 216 points over every
  layer and level; every sample equals the CPU decode under `gpu_texture::sampler` within 2/255 (composited over
  sRGB 128). Green on radv (RX 580) and lavapipe; a deliberate level-major upload fails it by 255 levels. R-4 is
  thereby answered: Bevy 0.15 uploads BC7 arrays with mips.

**Decisions (scope, recorded per charter §8):**
- The shader's rectangle mapping moves to WP5, with the trim that needs it; until then admission refuses any
  rectangle other than the whole frame (`GpuMediaError::ContentRect`), so nothing is drawn wrongly.
- The RGBA upload path from PNG masters stays for atlases without a GPU file until WP1b commits the converted set
  (removing it now would leave every shipped identity without media); a GPU file present always wins, with no
  fallback to its PNG.
- The client uses the baker's strict reader (`ktx2_file::read`, libzstd) rather than a second `ktx2` + `ruzstd`
  reader: one implementation of the format, already cross-checked against the `ktx2` crate in the baker's tests.
- The GPU check samples at chosen levels of detail instead of reading a drawn bubble, whose level is set by its
  screen size; the bubble shader's `textureSample` of the atlas binding is unchanged.
- Audit records of GPU files report no alpha range (no CPU decode at startup).

## As built: WP3 part 1 (branch `media-memory-wp3`, 2026-12-17): budget, tiers, working-set rule

WP3 as amended by Amendment 2 (§A2.5 ladder, §A2.2 table), built on `media-memory-wp2`. Like WP2 it does not merge to
`main` before WP1b (§A2.3); nothing reads a shipped KTX2 (none exists), and every test uses fixtures.

- **`assets/catalog/media_budget.ron`** exactly as §A2.5 (4096 MiB default, presets `4gib` and `2gib`, the five
  tiers). **`client::media_budget`**: the strict loader (`MediaBudgetFile::load`/`parse`: unreadable file, parse
  error, unknown field, `format_version` ≠ 1, a zero budget or preset, an empty ladder, a duplicate tier or preset
  name are each a `MediaBudgetError`); `MediaBudget::resolve` against the command line (`BudgetSelection`: an unknown
  preset or tier, both `--media-budget` and `--media-budget-mib`, or `--media-budget-mib 0` are typed errors);
  `MediaBudget::choose` sums each tier's bytes from `AtlasFootprint`s (KTX2 level sizes from `first_mip` down,
  `ktx2_file::level_bytes`; a companion only under a `damaged` tier) and takes the forced tier, else the first that
  fits, else the last (`TierChoice::fits == false`); a tier starting beyond a GPU file's chain is
  `FirstMipBeyondChain`; `MediaBudget::summary` is the media summary line ("Media tier full_without_damaged (from mip
  0, no damaged clips): 3.24 of 4.00 GiB (4gib).", with "; no tier fits, the driver pages" or "(forced by
  --media-tier)").
- **Command line:** `client --media-budget <preset> | --media-budget-mib <n> [--media-tier <name>]`
  (`run_app_with_media_budget`); the graphical app loads and resolves the file at startup, so a bad file or name stops
  startup with `ClientStartupError::MediaBudget`, and inserts `MediaBudget` as a resource.
- **`client::media_working_set`**: `WorkingSet::of_factions` (every archetype of the factions, closed under
  `created_units`), `loadout_factions` (a loadout's town hall and units resolved through the catalog; an unknown slug
  is `UnknownLoadoutIdentity`), `WorkingSet::catalog_by_faction` (§A2.2's faction-by-faction walk).
  `CommittedBattleMetadata::factions` holds a session's factions (`from_definition`, and `playtest_metadata`, which
  now takes the unit catalog).
- **Footprints at admission:** each admitted atlas (identity, mode atlas, concept) records its upload key (origin
  digest and frame split, as `SharedAtlases` shares uploads) and footprint, from the KTX2 header or, for an atlas still
  decoded from its PNG master, one RGBA8 level with no chain (it costs that level in every tier).
  `ClientMediaStatus::working_set_uploads(set)` counts each shared upload once, with the concept control;
  `working_set_tier(set, budget)` is the tier.
- **Tests:** `media_budget` unit tests (the shipped file; each bad file; the command line; §A2.2's table on synthetic
  headers: the largest match at 48 frames, 9,952 default layers and 86 companions of 48, untrimmed 512 px and
  trimmed 360 px, picks `full`/`full_without_damaged` under `4gib` and `full_without_damaged`/`half` under `2gib`,
  each within 0.02 GiB of the table; at, one byte below and far below the budget; forcing; repeatability; a chain too
  short; a PNG atlas); `media_working_set` unit tests on the shipped catalog; `main.rs`'s flag test;
  `runtime_media_tests::a_working_set_tier_is_chosen_from_the_gpu_file_headers` (a 16-texel BC7 fixture: 21, 5 and 1
  blocks a layer at mips 0, 1 and 2).

**Not built yet (WP3 part 2; scope decisions recorded per charter §8):**
- **Residency** (startup uploads nothing; the session's working set is uploaded at its tier when it starts and
  released when it ends; the Lab's working set). Design and the Bevy constraint it must respect are in the finisher's
  notes (`~/scratch/media-memory-wp3/STATE.md`): an atlas image is `RENDER_WORLD`-only, so it leaves the main world's
  `Assets<Image>` once uploaded and `Assets::remove` cannot free it; the GPU texture is freed only when every strong
  handle is dropped. Until part 2, every admitted atlas is still uploaded at startup, and the tier is computed but
  not applied, so no summary line claims one.
- **Companion composition** (D-4): needs the damaged-media plan's WP1 format (`SliceKey::Damaged`, the `damaged`
  maps), which is on branch `damaged-media-wp1` and not on `main` or this branch. `UploadFootprint::companion` and
  the `damaged` tier flag are in place; admission of `<slug>.damaged` files, the composed array and the shifted
  manifest follow once that format is merged.
- **Catalog-cycling tests** walking faction by faction with an upload-bytes assertion (§A2.2), and `DESIGN.md`'s
  presentation row: with residency, since only then does a test hold one working set at a time.
- **Neutrals:** every archetype has a faction (`UnitArchetype::faction` is not optional), so "identities without a
  faction" is the empty set today; `derived_from` needs no rule of its own, since a derived faction's identities are
  its own archetypes and copies of one master already share one upload.

## As built: WP3 part 2 (branch `media-memory-wp3`, 2026-12-17): residency

Built on part 1 to the finisher's design (`~/scratch/media-memory-wp3/STATE.md`). Like WP2 and part 1 it does not
merge to `main` before WP1b (§A2.3); every test uses fixtures, and on a bundle without GPU files (today's `main`)
nothing changes: PNG atlases are uploaded at startup as before and residency has nothing to do.

- **Admission uploads no GPU file** (D-4). `load_registry` reads and checks each GPU file's manifest, provenance
  record and header and records its upload key and footprint; the registry holds its manifest but no texture.
  `Admitted` keeps the upload key instead of a handle; `ClientMediaStatus::require` answers an admitted identity
  whose upload is not resident with the new `ClientMediaError::NotResident { slug }`, so a context that shows an
  identity outside its working set fails loudly. PNG atlases are uploaded at admission and are resident for the
  app's lifetime (the interim path until WP1b).
- **`client::media::residency`** (new child module of `media`). `ClientMediaStatus::apply_working_set(set, budget,
  registry, images)` chooses the tier (`working_set_tier`), releases every resident GPU upload the set does not
  need (all of them when the tier changed), and uploads the missing ones: the file is read and checked again, its
  master compared with the admitted one (`BindingChanged` otherwise), the levels finer than the tier's `first_mip`
  dropped (width and height halved per level), and the array bound in every registry slot that shares the upload
  (identity, concept and mode-atlas slots; `atlas_sources`). Releasing drops every handle the status and the
  registry hold. The tier's line (`MediaBudget::summary`) is appended to the admission summary. A failure is
  `ClientMediaError::Budget` (new, `FirstMipBeyondChain`) or the file's `Unavailable`.
- **`apply_media_residency_system`** derives the requested factions each frame: the `BattleSession`'s
  `metadata.factions`, the factions of the Lab lineup's shown identities (`LAB_LINEUP_SLOTS`, new constant) while
  the Visual Lab tab is open, and the swarm stress test's identity (`swarm_archetype`, now shared with
  `sync_swarm_stress_system`) while it runs. They are gathered into a retained vector, sorted and compared with the
  applied ones, so steady state allocates nothing; a working set is built and applied only when they or the budget
  change. It runs after `BattleSet::CommitSession` and before `BattleSet::AdvanceTicks` in the game, before the
  tick driver and the Lab and swarm systems in the headless check, and before `AdvanceTicks` in the editor's
  playtest. Reading the session resource instead of hooking `commit_battle`, the playtest start and the Lab keeps
  every start path covered without touching them, and test harnesses without the system are unaffected on PNG
  bundles.
- **Budget in every app:** `setup_bubble_assets_system` loads the shipped `media_budget.ron` (default selection)
  when the bundle has GPU files and no `MediaBudget` was inserted (headless check, editor, tests); a bad file is
  the status's failure.
- **Lab portrait:** sized and formatted from the admitted footprints (`largest_admitted_frame`,
  `admitted_formats`), since GPU atlases are not resident at startup; a tier from mip 1 copies a smaller frame
  into the same portrait.
- **Bevy constraint verified:** `a_tier_from_mip_one_…` and the catalog walk run Bevy's asset tracking
  (`AssetPlugin`, `init_asset::<Image>`) and assert that a released atlas leaves `Assets<Image>` on the next update;
  in the client the render world then drops its `GpuImage`. A material that still binds a released atlas keeps it
  until its bubble is despawned.
- **Tests** (`runtime_media_tests.rs`): `cycling_the_catalog_faction_by_faction_keeps_one_working_set_resident`
  (every shipped identity as a 16-texel BC7 fixture naming its own master; startup uploads none; for each faction
  of `WorkingSet::catalog_by_faction` every identity is presentable, one upload per distinct atlas is resident,
  the uploaded bytes equal the tier's count and are within the budget, the previous faction's unshared uploads are
  freed, and identities outside the set that share no upload are `NotResident`);
  `a_tier_from_mip_one_uploads_from_the_second_level_and_a_tier_change_re_uploads` (8 texels, 2 levels, summary
  "Media tier half (from mip 1 …) (forced by --media-tier)"; the same set and tier upload nothing; a tier change
  re-uploads and frees the old array); `the_residency_system_follows_the_lab_tab_and_is_idle_in_steady_state`; the
  WP2 admission test now checks that startup uploads nothing and the upload follows the working set.
  `sync_steady_state_tests`, `system_ownership_tests` and the client's library tests are unchanged and green.

**Decisions (scope, recorded per charter §8):**
- **Companion composition (D-4) is deferred.** It needs the damaged-media plan's WP1 format (`SliceKey::Damaged`
  and the `damaged` maps, branch `damaged-media-wp1`), which is on neither `main` nor this branch.
  `UploadFootprint::companion`, the tiers' `damaged` flag and the residency's per-key upload are in place; admission
  of `<slug>.damaged` files, the composed array (levels concatenated layer-major as `gpu_texture_array` lays them
  out, companion slices shifted by N into the manifest's `damaged` map, composed layers checked against
  `max_texture_array_layers`) follow in a later package once that format is merged.
- **The catalog-cycling tests run on the CPU** over the whole shipped catalog with fixture GPU files, not inside
  the GPU cycling captures (`attack_snapshot_gpu_tests`, the Lab cycle, `unit_cycling`): on `main` those use PNG
  atlases, which residency never releases, so a byte assertion there would check nothing until WP1b. The GPU side
  of an upload (BC7 with its chain) is covered by `media_alpha_gpu_tests.rs`.
- **The concept control is in every working set** (D-4), so with GPU files it becomes resident on the first frame
  the residency system runs, not at admission.
- **Releasing on a tab change:** leaving the Visual Lab or the swarm stress test releases their factions' atlases
  unless the battle session's working set holds them; returning uploads them again (an event, not steady state).

## As built: WP-M1 (branch `media-memory-wpm1`, 2026-12-17): masters in the media repository, tool side

Built from `media-memory-wp1` (`72aeaf82`) as §A2.8 row 2 says. No PNG left `assets/`, nothing was pushed to the
media repository and no paid call was made.

- **Citation.** `MediaProvenance::master: Option<MasterReference { commit, path }>` (module `asset_baker::masters`),
  absent and then not written, so every record keeps its bytes. `masters::master_problem` is the form check: 40
  lowercase hex digits, the path exactly `masters/textures/<atlas>.png`, and none on an interim placeholder's record.
  The offline audit runs it in `check_identity` (default and mode atlases alike) as
  `UnverifiedReason::MasterCitationInvalid`.
- **Finding masters (`masters::AtlasStore`).** One resolver serves `encode-gpu`, the bakes' GPU encode, `matte-sheet`
  (`matte_check::load_atlas`) and `verify-media`. `<textures>/<atlas>.png` when present; else a cited master at
  `<checkout>/<path>`, or an uncited one at `<checkout>/masters/textures/<atlas>.png` (baked, not yet pinned). A master
  read from a checkout must hash as `atlas_sha256`. Without a checkout, a cited master is
  `MasterError::CheckoutRequired`, which names the commit and path; a missing file or another digest is also typed.
  `verify-media` uses `MasterCheckout::PerCommit`, which always reads a cited master at `<checkouts>/<commit>/`, even
  when a PNG is still in `assets/`.
- **`--media-checkout <dir>`** is a global option (clap `env` feature: default `$SPACE_SCUFFLE_MEDIA`). After the
  GPU encode, `bake-unit-videos`, `modes bake-mode-videos` and `rebake` move the new PNG into
  `<dir>/masters/textures/`: copied beside, renamed, then removed from `assets/textures/`, after a digest check
  against the new record. Without the option, bakes write the PNG into `assets/textures/` as before.
  - **Decision:** making the option required belongs to WP-M3, once no master is left in this repository.
  - **Decision:** a re-bake that reproduces the cited master byte for byte keeps its citation. One that changes it
    leaves the record unpinned, for `masters pin` after the push.
  - The test harness (`tests/common/cli.rs`) removes `SPACE_SCUFFLE_MEDIA`, so a developer's variable can never make
    a test bake write into their media checkout.
- **`masters pin --commit <sha> [--atlas …] [--textures-dir …]`** pins every record that has no citation, or exactly
  the `--atlas` names, and cites `<checkout>/masters/textures/<atlas>.png` with the recorded digest. It is all or
  nothing: one missing or different master refuses the command and nothing is written.
  - **Decision:** the baker never runs git, so the checkout is taken to hold `--commit`. `verify-media` checks out
    each cited commit itself and proves it, including that the commit is an ancestor of `main`.
  - **Decision:** interim placeholders are never pinned, since their master is their donor's. Pinning a donor
    rewrites its record, so pin refreshes each such placeholder's `donor_provenance_sha256`; otherwise D-3's donor
    check would fail.
  - `concept_video` has no provenance record and so cannot be pinned. WP-M3 decides how its master moves.
- **`verify-media` (the master part of the audit, §A2.6 table).** It selects records with media slices **or** a
  citation. `--print paths` adds each selected record's master, and the masters of its identity's companions (the
  GPU encode reads the whole identity, and a shard boundary may split an identity). For a cited record:
  - the master's SHA-256 at its commit (`check_files`; a PNG still in `assets/` must hash the same);
  - `encode-gpu --check` against it: decode, strip size against the manifest, and the KTX2 header with
    `ss.source_png_sha256`;
  - with the new `--gpu-exact`, the KTX2 re-encoded byte for byte (`encode-gpu --check --exact`);
  - the re-bake, as before, but only for a record that has media slices (one without has nothing to re-bake from).
- **`tools/media_verify/run`:** runs `--rebake --gpu-exact` over the atlases it re-bakes (the same diff rule). A
  touched `.ktx2` counts as a touched atlas. The checkouts include the masters through `--print paths`. In
  `.github/workflows/ci.yml` the `media-verify` job is unchanged apart from its comments: the cache key already
  hashes the records, which now name the master paths.
- **Out of scope, recorded:** the PNG-free offline audit is WP-M3's. Reading a pinned record's KTX2 header in place
  of a PNG that is no longer in `assets/` needs WP-M2's readers, and before WP-M3 every PNG is still in `assets/`.
  `placeholders install` copying KTX2s is WP-M3's.
- **Tests:**
  - `masters` unit tests: the path, the citation form, the resolver's order and per-commit rule, the
    checkout-required, missing and digest errors, the move and its refusal, and all-or-nothing pinning with the
    placeholder refresh.
  - `provenance` round trip: a record without a citation writes no `master`; a pinned one round-trips; a wrong path
    is refused.
  - `plates_tests` **T-M3** on the committed fixture laid out as a media checkout (the T-M1/T-M2 pattern):
    1. bake with `--media-checkout`; the master moves, and the KTX2 and records stay;
    2. `encode-gpu --check --exact` fails without the checkout and passes with it;
    3. pin refuses a bad commit, then pins, and a second pin pins nothing;
    4. `--print paths` lists the master;
    5. `verify-media --rebake --gpu-exact` passes;
    6. a flipped master byte fails, naming the commit and path; a flipped KTX2 byte fails `encode-gpu --check`;
    7. `rebake --media-checkout` keeps the citation and moves the reproduced master.

## As built: WP5 (branch `media-memory-wp5`, 2026-12-17): trim

Built on `media-memory-wp3` (WP1–WP3) with `media-memory-wpm1` merged. Like WP2 and WP3 it does not merge to `main`
before WP1b (§A2.3); no KTX2 is written under `assets/` (Q0241 (a)).

- **Encoder (`gpu_texture`, `mips`).** `encode-gpu` trims each identity to D-3's rectangle: the union of every
  member's visible texels (`<slug>` and its companions, so a composed companion has the same size; members of
  different frame sizes are refused), grown by `2^trim_margin_mip` texels and rounded out to the **trim granule
  `4 · 2^m`** (32 px at the shipped m = 3; `mips::trim_granule`), clamped to the frame. Every level of the file holds
  only the rectangle, level 0 is its size, the chain runs to 4 texels on its longer side, and `ss.content_rect`
  records it in frame pixels. RGBA8 (owner-named) files are trimmed alike.
- **Checks.** `check_atlas` accepts a rectangle of whole 4-texel blocks inside the frame that drops no visible texel
  of the master ("drops the visible texel (x, y) of frame n" otherwise), with level 0 its size; the D-7/D-7′
  measures compare against the master's trimmed chain; the owner sheet and `frame_pair` place trimmed levels back
  into the frame (`ContentRect::untrim`).
- **Admission (`gpu_media::check_header`)** accepts any such rectangle (the WP2 refusal is lifted) and returns it
  (`UnitGpuMediaFiles::content_rect`); a frame side above 65,535 px is refused (16-bit shader lanes).
- **Client.** `ContentWindow` (`bubble_shader`): the rectangle and frame as 16-bit pairs, `None` for a whole frame.
  The uniform's three padding lanes became `content_origin`, `content_size`, `content_frame` (still 192 bytes; all 0
  = whole frame, sampled exactly as before). Residency records each resident trimmed upload's window in
  `FlipbookRegistry::content_windows` and drops it on release; every bubble uniform built from a texture
  (battle, Lab preview, swarm, showcase, attack snapshots) takes `.with_content_window(registry.content_window(..))`.
  `bubble_dome.wgsl`'s `sample_media` maps `(uv · frame − origin) / size` and returns transparency where the
  frame-clamped UV is outside the rectangle (in frame pixels, so a rectangle touching an edge keeps clamp-to-edge
  behaviour). The Lab portrait draws a trimmed frame at its place in the 200 px square (`ContentWindow::frame_share`).
  A tier whose first level of a BC7 file is not whole 4×4 blocks is the typed `MediaBudgetError::PartialBlocks`.
- **Tests.** `mips` unit tests (granule, parse/fits/crop/untrim/visible_outside, a trimmed chain equals the cropped
  untrimmed chain down to the margin level); `gpu_media` (a trimmed header admitted with its rectangle; malformed,
  outside, unaligned or wrong-size rectangles refused); `bake_integrity_tests::encode_gpu_trims_an_identity_to_its_content_rectangle`
  (union over a companion, `0 32 96 64` in a 128 px frame, 6 levels, check passes, levels 0–3 decode **identically**
  to the in-memory BC7 of the untrimmed chain, a rectangle dropping a visible texel or not whole blocks refused);
  `bubble_shader` unit tests (packing, whole frame, refusals, registry lookup);
  `runtime_media_tests::a_trimmed_gpu_file_is_resident_with_its_content_window` (12×8 upload, window and uniform
  lanes, released with the upload, `half` tier → `PartialBlocks`);
  `media_alpha_gpu_tests::a_trimmed_gpu_file_draws_as_the_untrimmed_one_on_the_real_renderer` (D-7's trim check:
  the real bubble shader draws the baker's trimmed BC7 file and an untrimmed file of the same frames within 1/255
  per channel over the judged disc, with the media visible).

**Decisions (scope, recorded per charter §8):**
- **The granule is `4 · 2^m`, not 4 texels** (D-3 said "4-texel blocks"). Only with edges on blocks of level m does
  each level j ≤ m start on a whole texel and BC7 block, so the trimmed file holds exactly the untrimmed file's
  blocks at those levels (the 1/255 bar holds by construction, and the owner's sheet for Q0241 (a) is unchanged at
  levels 0–3) and a tier from mip ≤ m uploads whole blocks. Cost: rectangles grow by up to 31 px a side at 512 px
  over §A2.2's 4-texel estimate; measured in the evidence of the encode run below.
- Levels coarser than m differ from the untrimmed file's (different block alignment, the shader's transparent
  outside); a bubble is drawn there only when smaller than 1/8 of the frame on screen.
- **Run (`encode-gpu --all`, then `--check --exact`), once, into `~/scratch/media-memory-wp5/encode/` only** (a
  scratch copy of `assets/textures/`; no KTX2 under `assets/` before WP1b, Q0241 (a)): 153 atlases BC7, 0 RGBA8;
  334.7 MiB on disk (WP1: 335.9), **920.3 MiB of levels on the GPU (WP1 untrimmed: 1,599.3 MiB, −42.5 %)**; content
  area per atlas min 23.4 %, median 50.7 %, mean 57.8 %, 27 atlases whole (opaque or full-frame content);
  `--check --exact` passes 153 (byte-reproducible). Encode 734 s, check 621 s on 14 jobs. Report:
  `encode-report.md` there.
- **GPU check (radv, RX 580):** the trimmed-against-untrimmed draw differs by at most 1 level of 255 (fixture
  rectangle `64 32 160 160` in 256 px frames, 3,577 judged pixels, 1,394 showing media). An earlier run of both
  windowed tests timed out at the child's 120 s limit while the encode ran at load average ~280; unrelated to WP5
  (the pre-existing G-2 test timed out alike), green when re-run.

## As built: companion composition (branch `damaged-companion`, 2026-12-17)

The D-4 companion piece deferred by WP3 part 2, built on `damaged-media-wp2` (the damaged-media plan's WP1 format and
WP2 bake; this plan's WP1–WP3, WP-M1, WP5). Like WP2/WP3 it does not merge to `main` before WP1b; every test uses
fixtures, and on `main` (no GPU file, no companion) nothing changes.

- **Baker side (`asset_baker`).** `gpu_media::read_companion_gpu_media` reads `<slug>.damaged`'s manifest, record
  digest and KTX2 header as `read_unit_gpu_media` reads an identity. `gpu_media::check_companion` checks that it
  composes: `validate_companion` of the manifests, equal format, level-0 size, content rectangle and level count, and
  the composed layers at most the cap (typed `GpuMediaError::Companion`, `GpuMediaError::ComposedLayers`).
  `gpu_media::compose_companion` concatenates each level (identity's layers, then the companion's; both files are
  level-major). `FlipbookAtlasMeta::composed_with_companion` is the identity's manifest with `total_frames` summed and
  the companion's slices shifted by N into `damaged`; it also refuses an identity that already packs damaged slices
  and a companion of another alpha meaning or frame rate (one array is sampled and played as one atlas).
- **Client (`client::media::companion`, new).** Admission of a GPU-file identity reads its companion when any of its
  files exists (`admit_companion`), CPU-only; a companion that does not compose makes the identity unavailable with
  the reason. The layer cap is `min(device max_texture_array_layers, MAX_ATLAS_FRAMES = 256)`. The composed array is
  its own upload (`UploadKey` with both masters joined by `+` and the composed frame count), registered in the
  residency as `Slot::Composed`, which binds the texture and the composed manifest and, when released, puts the
  plain manifest back. `working_set_uploads` gives the identity's own upload its companion's footprint, so
  `MediaBudget::choose` counts it only under a `damaged` tier; `apply_working_set` asks for the composed key under a
  `damaged` tier and the plain key otherwise, so a tier change swaps one for the other and frees the old array. The
  upload reads both files again, re-checks both masters against the key and the composition, and composes before the
  tier's levels are dropped. `ClientMediaStatus::presentable` accepts an identity resident either way and requires the
  registry to bind the matching manifest (composed or plain) with the resident texture.
- **Decision (scope, charter §8): no composition on the PNG path.** An identity still decoded from its PNG master that
  ships a companion is refused at admission (`GpuMediaError::Companion`, "composes only with a GPU file"), never shown
  without it. Companions are made with `encode-gpu`'s identity members, so a shipped companion comes with its
  identity's GPU file; none ships today.
- **Decision: residency stays per identity's own atlas only.** Mode atlases have no companion (the bake refuses one).
- **Tests.** `gpu_media` unit tests (a companion composes only when it matches; composing appends the companion's
  layers at every level; the composed manifest shifts the companion into `damaged` and refuses alpha, fps, base state
  and an already packed identity); `client::media::companion` unit tests (layer cap, key);
  `runtime_media_tests::a_damaged_companion_is_composed_into_its_identitys_array_only_under_a_damaged_tier` (fixture
  BC7 identity and 2-frame companion: the working set's upload carries the companion footprint; tier `full` makes an
  N+2-layer array resident with damaged Idle at frames N..N+2 in the registry's manifest; `full_without_damaged` binds
  the plain N-layer array and manifest with no `damaged` map and frees the composed array; a companion of 8-texel
  frames makes its identity unavailable).
- **Not built here:** the damaged-media plan's WP3 (the switch a bubble makes to its damaged clip).

## As built: WP-M2 (branch `media-memory-wpm2`, 2026-12-17): game-side readers off the PNG

Built on `media-memory-wp3` (WP1, WP2, WP3 parts 1 and 2) to §A2.6's `client`/`client_diagnostics` rows. Like WP2
and WP3 it does not merge to `main` before WP1b (§A2.3); nothing reads a shipped KTX2 (none exists), the KTX2 paths
are tested on fixtures, and on today's PNG-only bundle every reader behaves as before.

**Rule:** no `client` or `client_diagnostics` code or test opens a shipped `<atlas>.png` directly any more. Each reads
an atlas on admission's path: the GPU file (manifest, provenance record, KTX2 header; levels only where texels are
compared) when `<atlas>.ktx2` ships, else the PNG master, the path WP1b and WP-M3 remove.

| Reader | Before | After |
|---|---|---|
| `client::media` | – | `check_atlas_files(dir, name)` (new, public): admission's file checks without an upload or a device; a GPU file wins even when a PNG sits beside it |
| `client_diagnostics` `showcase/storyboard.rs` ("has media") | `load_unit_media` (PNG decode) | `check_atlas_files` (KTX2 header, or the PNG) |
| `client_diagnostics` `runtime_capture/media.rs` (capture binding evidence, also the shell-order audit's) | read and decode the PNG; a `Ktx2` origin compared with the PNG's SHA-256 | `AtlasOrigin::Ktx2`: `read_unit_gpu_media` (admission's header checks), the recorded master equals the file's `ss.source_png_sha256`, format, layers, and a size equal to one level of the chain (a tier from mip 1 uploads level 1); the PNG is not read. `AtlasOrigin::Png`: as before, and refused while a GPU file ships. New `CaptureError::MediaGpuFile` |
| `client_diagnostics` `frame_budget/fixture.rs` | hard-links `textures/` | unchanged (links KTX2s too) |
| client tests | `read_unit_media` digest, `image::open` of shipped PNGs, copies of `<slug>.png` | `tests/support/shipped_atlas.rs` (new): `origin` (master SHA-256 or BLAKE3, no decode), `files` (what admission reads: manifest + KTX2 + provenance, or manifest + PNG), `ShippedAtlas::load` / `frame` (level 0 as RGBA8; BC7 decoded on the CPU) / `image` (the production uploader's array) |
| `runtime_media_tests` | b388 origin from the PNG digest; c4 alpha from the PNG; `copy_media` copies PNGs; "ships" = PNG exists | origin from `shipped_atlas::origin`; c4 compares a GPU upload with the file's levels byte for byte and counts transparency on the CPU decode; the Lab portrait checked per format; `copy_media` copies admission's files; "ships" = manifest exists; `shipped_media()` makes the whole catalog resident at the first tier when the bundle has GPU files (startup uploads none since WP3 part 2) |
| `lab_portrait_gpu_tests` | `load_unit_media` + `texture_array`, RGBA8 portrait | `ShippedAtlas` + production uploader, a portrait of the atlas's format |
| `round2_visual_tests` | `image::open` of every shipped PNG (512 wide, strip height) | KTX2 header (512 × 512 layers, one per frame, ≤ 256 layers) or the PNG header (`image::image_dimensions`, no decode) |
| `support/fixture_root.rs` (opaque and Constructing fixtures) | `image::open` of the shipped PNG; links the PNG | frames from `ShippedAtlas`; the mirror also withholds `<slug>.ktx2`; links admission's files |
| `client_diagnostics` `showcase_storyboard_tests` | "has media" = PNG exists; `load_unit_media` | manifest exists; `check_atlas_files`; the withheld identity's `.ktx2` withheld too |
| `runtime_media_tests` stale-file cases ("a PNG master is present, and still not used") | copied the shipped PNG | write a decodable fixture PNG of the manifest's strip |

**CPU decode:** `bcdec_rs` is not added as a `client` dev-dependency. The tests use the baker's public decoder
(`asset_baker::gpu_texture::decode_layer`, which calls `bcdec_rs`), so there is one BC7 decode in the workspace, the
same one `encode-gpu --report` and the WP2 GPU check use. Recorded as a deviation from row 6's wording, not its
intent.

**Re-recorded shots: none.** No committed golden reads unit atlas pixels: the only committed stills are the effect
goldens of `effect_slice_gpu_tests` (`tests/data/effects/<driver>/`), drawn on bare ground without unit bubbles; the
showcase's BLAKE3 frame hashes compare two runs of one tree, not a stored file. GPU captures of bubbles measure
properties (changed pixels, alpha classes, sectors), not stored images, so BC7's pixel changes at WP1b re-record
nothing; the opaque fixture of `stance_gpu_tests` and `cliff_contact_gpu_tests` then flattens the BC7 decode.

**Left for WP1b (recorded, charter §8):**
- `concept_video` has no provenance record (the other 152 atlases have one), so it can never pass admission as a GPU
  file; WP1b must give it one (or keep it a PNG and say so) before converting it.
- `lab_portrait_gpu_tests` reads the portrait back with Bevy 0.15's `Readback`, which panics on a block-compressed
  texture (`pixel_size`). With today's PNG `concept_video` (and an RGBA8 owner fallback) it is unchanged; a BC7
  `concept_video` makes the test fail with a message naming this section, never a skip. WP1b then adds a raw
  texture-to-buffer copy of the BC7 portrait and compares blocks with the file's layer.
- `b388_…` and `c4_…` on a bundle with GPU files depend on `shipped_media()` applying the whole-catalog working set; at
  48 frames (WP-O) the whole catalog at mip 0 may exceed a CI process's memory (§A2.2), and those tests should then
  walk faction by faction as the WP3 cycling test does.

## As built: WP4 (branch `media-memory-wp4`, commit a03cc0e8, landed via batch-1218a)

WP4 is D-8 built: every flipbook slice cross-fades, not only loops. The commit touches the client and one shader
(`bubble_dome.wgsl`, `bubble_shader.rs`, `flipbook_clock.rs`, `battle_hud/attack_snapshots.rs`, and the tests
`flipbook_clock_gpu_tests.rs` and `headless_tests.rs`). No simulation crate, checksum or golden replay changed, and it
works with today's PNG atlases (no KTX2 read).

### What was built

- **Once and hold slices blend toward the next frame.** `flipbook_select` in `bubble_dome.wgsl` gained the `ONCE` and
  `ONCE_HOLD` blend branches: while a pass runs, the layer mixes toward the next layer by the sub-frame time. The last
  layer of a pass, a finished once-only slice and a hold show their frame unblended, so a blend never goes past the last
  frame. Blending lanes always carry the period as the weight's denominator (numerator 0 means no mix), so the weight
  is never 0/0. The fragment's blend condition is now "mode is not fixed, the blend bit is set and `FLAG_FRAME_BLEND`
  is on" (it was "mode is loop").
- **A loop that must not wrap.** `ANIM_NO_WRAP_BIT` (bit 3) marks a blending loop whose last layer does not blend into
  its first. A one-shot attack clip replayed as a sustained swing loop uses it, so it blends toward the next frame but
  not from the last into the first (decision WP4-2).
- **Integer Rust mirror.** `client::flipbook_clock` restructures `flipbook_sample` to the same integer operations as the
  shader, so CPU and GPU pick the same layers and weights. `LoopBlend { Off, Wrap, ToLast }` (with `for_slice(looping)`)
  replaces the old `blend: bool` of `looping`, and `FlipbookLanes::once(span, start, hold_last, blend)` takes the blend
  flag. Clip lanes (once) and morph lanes (including hold) blend; battle and scene attack loops use
  `LoopBlend::for_slice(slice.looping)`; the one-frame attack snapshot does not blend.
- **Lab toggle.** The existing frame-blend checkbox (`opt_frame_blend`, `FLAG_FRAME_BLEND`) now gates every slice.

### Tests (marked 4 in §7)

- `flipbook_clock.rs` unit tests: once and hold blending equals an exact rational reference at every clock value of a
  pass; no blend past the last layer; a finished pass is unblended, including across a clock wrap; a `ToLast` loop equals
  a `Wrap` loop except at the last layer; fixed lanes with a stray blend bit do not blend.
- `flipbook_clock_gpu_tests.rs`: the stage draws five bubbles (plain loop, wrapping loop, to-last loop, once, hold), and
  each blending bubble's centre pixel equals the mirror's mix within 2/255 at all 64 clock values; a CPU-only test
  checks that the shots cover every blend branch; the WGSL constant `ANIM_NO_WRAP_BIT` is checked against the Rust one.

### Decisions (scoping, charter §8)

- **WP4-1. Construction animations keep stepping by build progress and do not cross-fade.** The `Constructing` layer is
  a fixed lane taken from the published build progress. A blend weight that follows progress would change per tick,
  and with it the material, which D-5 forbids in steady state (the `battle_uniform` PERFORMANCE RATIONALE). A construction
  cross-fade needs construction lanes on the flipbook clock: play the slice once over the remaining build time and
  re-time it when the build rate changes. That is recorded as out of scope in §13 (O-8) and as a future amendment.
- **WP4-2. A one-shot attack clip replayed as a sustained loop blends but does not wrap** (`ANIM_NO_WRAP_BIT`), as D-8
  says "never past the last frame".

No new numbers were taken: no question, bug or schema number.

## As built: WP1b (branch `media-memory-wp1b`, 2026-12-19): the converted set

The owner answered [Q0241](../questions/closed/0241-bc7-sheet-history-and-small-gpus.md) (a) "accept" for all units,
with no `accept except` list (`732139d9`). WP1b commits the converted set on one integration tip that holds the whole
unlanded stack, so that it can be gated and landed at once.

- **The stack.** `media-memory-wp1b` = `damaged-media-wp3` (`5e8beaf7`: this plan's WP1, WP2, WP3, WP5, WP-M1, the
  damaged-media plan's WP1–WP3 and companion composition) + `media-memory-wpm2` (`f22e7b1c`; the plan's two
  appended As-built sections both kept) + `origin/main` (`444060c3`). §A2.8 and the damaged-media plan's A2.4 allow all
  of it once WP1b is in; WP-M3 (the PNG move) and WP4 (already in another batch) are not part of it.
  - **Decision (merge, charter §8):** `main`'s B-399 (a renderer-less app keeps no atlas bytes) and B-401 (PNG reads
    and decodes on a worker pool) were written against the PNG-only loader. Both are kept inside the residency loader:
    `PreparedMedia::Gpu` admits an identity with a GPU file from it with nothing decoded ahead, the PNG path keeps the
    worker pool, and `AtlasPixels::apply` drops the bytes of **every** array a renderer-less app adds, PNG-decoded or a
    resident GPU file (`Residency` carries the `AtlasPixels`), since a headless test client making a working set
    resident would otherwise hold its levels exactly as B-399 describes.
  - **Decision:** `ClientMediaStatus::require` reports a missing action before residency (a fact of the admitted
    manifest, whatever is resident).
- **The encode, once, nothing tuned** (`~/scratch/media-memory-wp1b/run/run.sh`, binary from `444060c3`):
  `encode-gpu --all --jobs 12 --report` over a scratch copy of `assets/textures/`, then `--check --exact`. 153 atlases
  BC7_SRGB, 0 RGBA8 (`gpu_format: (rgba8: [])`, the answer's empty list, unchanged), 336.4 MiB on disk, 922.5 MiB of
  levels; encode 1,289 s. Evidence §8.
- **"Byte-identical to the sheet's encode", as checked.** The sheet's files (`run4`, WP1 code `72aeaf82`) are
  untrimmed; this tree holds WP5, whose files keep only the content rectangle, so whole files cannot be byte-equal.
  What the owner judged is preserved exactly and is checked by a scratch comparator
  (`~/scratch/media-memory-wp1b/compare/`): **152 of 153 files hold, at levels 0–3 inside their rectangle, exactly
  run4's BC7 blocks** (validated first: WP5's scratch encode against run4 153 of 153; a flipped byte is caught), and
  the same 152 are byte-equal to WP5's scratch encode. Levels 4 and up differ by WP5's block alignment, as its As built
  records. The 153rd, `twin_soul_avatar`, has a new master: `main` replaced its interim placeholder with g3 media on
  2026-12-18, after the sheet; it is encoded by the same code, and the owner's answer covers all units. `--check
  --exact` on this tree reproduces every file byte for byte.
- **Committed:** 152 KTX2s under `assets/textures/` (329.2 MiB), every atlas with a provenance record.
  - **Decision (charter §8): `concept_video` stays on its PNG master.** It is not a unit and has no provenance record,
    and a GPU file is admitted by the record's digest (§A2.4), so it could never be admitted; WP-M2's note left the
    choice to WP1b. Its KTX2 (7.2 MiB) is not shipped, and the Lab portrait readback of `lab_portrait_gpu_tests`, which
    reads the concept atlas, stays RGBA8 (WP-M2's raw-copy BC7 readback is not needed). WP-M3 decides its record and
    move with the other masters.
- **The shipped-set check** (`media_tests::every_shipped_atlas_ships_a_gpu_file_its_check_and_admission_accept`): every
  atlas with a record ships `<name>.ktx2`, `check_atlas` (no measuring) accepts it against master, manifest and
  `gpu_format`, the client's `read_unit_gpu_media` admits it; no KTX2 without a record or manifest; `gpu_format.rgba8`
  names only shipped atlases.
- **Tests changed with the shipped set:** `runtime_media_tests` boots on the shipped bundle now make the catalog's
  atlases resident (`update_resident`, `make_catalog_resident`; startup uploads no GPU file, D-4); C-4 and the BC7
  admission and cycling tests check a GPU array's descriptor and count its bytes from the descriptor
  (`array_bytes`), since the renderer-less test app keeps none.
- **Gap found by shipping, fixed here (WP3 D-4): the smog showcase.** It chose its actors at startup by
  `require` (resident and bound), which no GPU atlas is at startup, so every client stopped with "no admitted mobile
  unit has its own media for the smog showcase". It now chooses by admission (`ClientMediaStatus::admits`: admitted and
  authors Walk), records them (`smog::SmogShowcaseActors`), the residency adds their factions to the Visual Lab's
  working set while the showcase runs, and `smog::bind_smog_bubble_media_system` rebinds a showcase bubble's material
  (texture and uniform) when its identity's resident atlas changes; it writes nothing in steady state.
- **Left open at hand-back (next round, recorded in `~/scratch/media-memory-wp1b/STATE.md`):**
  - **The live battle's working set is only the loadouts' factions** (`CommittedBattleMetadata::factions`). A unit of
    another faction in the world (the tests spawn catalog-chosen units such as `psi_grey`, `mothership_carrier`,
    `flying_saucer` directly; a map placement could do the same) stops the match: "the atlas of … is not resident: no
    session's media working set includes it". Proposed: the residency also takes the factions of the identities in
    the session's published snapshot, and a bubble whose atlas is not yet resident waits a frame rather than failing.
    This changes D-4's behaviour, so it needs a short amendment before it is built. Targets: `render_pool_tests`
    (8), `sync_steady_state_tests` (5), `battle_card_tests` (2), `runtime_battle_tests` (1).
  - Two radv GPU children time out at 240 s with the shipped set (`round2_visual_tests::test_real_gpu_startup_and_frame_limit_30`
    `client --lab --max-frames 30`, `runtime_battle_tests::production_plugin_schedule_initializes_terrain_and_restores_tab_camera`);
    not yet diagnosed (load average about 100 during the run; may be the Lab working set's first upload or a wait on
    residency).
- **Register:** B-392 fixed (shipped atlases carry their mip chain); B-401's cause is gone (no shipped unit atlas is
  decoded at startup) and its radv limit stays at 240 s until WP6 measures the children.

## Amendment 3 (orchestrator, 2026-12-19): D-4 working set covers the session's identities

Short note (charter §6), answering WP1b's "Left open" item on the live battle's working set. D-4 is amended:

- **Working set of a live battle.** It is the union of (a) the factions of the session's start loadouts and (b) the
  factions of every identity present in the session's world (read from the `RenderSnapshot` / `PlayerView` the client
  already reads), recomputed when a new faction first appears.
- **Admission latency, not a substitute look.** An atlas that becomes needed and is not yet resident is requested at
  once and uploaded through the existing residency path. Until it is resident the unit is drawn with no flipbook frame
  for at most the frames the upload takes, and the client never stops the match for it. No placeholder art is drawn in
  its place (charter §1.2).
- **Steady state.** Once every needed atlas is resident, sync allocates nothing (`sync_steady_state_tests`,
  `sync_allocation_count_tests`).
- **Tested by** a unit of a non-loadout faction appearing mid-match (the WP1b failures of `render_pool_tests`,
  `sync_steady_state_tests`, `battle_card_tests` and `runtime_battle_tests` are the targets).

### A3.1 As built (branch `media-memory-wp1b`, 2026-12-19)

- **Working set.** `apply_media_residency_system` now also scans the session's current `RenderSnapshot` bubbles
  (`ResidencyRequests::observe_world`) into a retained list of the factions seen. The list only grows within a
  session generation and starts afresh with a new one, so an atlas stays resident once its faction has appeared.
  It allocates only when a faction is seen for the first time, and a working set is rebuilt only when the
  requested factions change.
- **Latency, not failure.** The tick validates each record with `ClientMediaStatus::require_live`. It returns
  `Ok(false)` for an admitted identity that is not resident because the working set applied last
  (`Residency::applied`) does not include it. That identity is uploaded by the next frame's residency, and sync
  draws it with no flipbook texture until then (`LiveBubbleFrame` already takes an absent atlas). An identity
  that the applied set does include but that is not resident (its upload failed) still stops the match.
  - **Decision:** in the headless harness (one tick per frame) the wait is at most one frame.
- **Tests.** `battle_flipbook_tests::a_unit_of_a_faction_new_to_the_session_is_made_resident_and_drawn_with_its_atlas`
  spawns a mobile unit of a faction no start loadout names, mid-match. The battle keeps running, the unit is
  drawn with its own resident atlas, and it waits at most one frame. The WP1b targets are green: `render_pool_tests` 13,
  `sync_steady_state_tests` 25, `battle_card_tests` 39, `battle_flipbook_tests` 11.
- **The two GPU child timeouts were not load (B-403).** Bevy's one queue write per (layer, mip) under the
  validation layer caused them. `client::layered_upload` now writes one level of all layers per call; details are in `DESIGN.md` §4 B-403.
