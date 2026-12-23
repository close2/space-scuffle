# Guide: The Media Pipeline

This guide says how unit and structure media are made, handed in and baked, and which owner decisions bind the
prompts. The rules and their reasons are in plan
[`docs/plans/2026-12-09-grey-backdrop-ml-matting.md`](../plans/2026-12-09-grey-backdrop-ml-matting.md) (the grey
matting plan); this guide links its amendments rather than restating them. Hand-in folders and the media checkout
are described in [`docs/media/README.md`](../media/README.md).

**The media repository** holds the raw media: keyframes, clips, prompts, plate sets and matting logs. Its URL is the
one in `assets/media/media_repository.ron` (<https://github.com/close2/space-scuffle-media-pipeline>). Main holds only
the baked atlases, their provenance records and the request ledger (Amendment 7). Below, `<media>/` stands for the
root of a checkout of it, wherever it is.

## 1. Stages

1. **Idle keyframe.** One picture of the identity at rest, in a 3/4 view toward the lower right.
2. **State keyframes.** Walk, constructing and damaged pictures made from the idle keyframe as a reference, with
   the same design, colours, proportions, size and view. Cast gets no keyframe, attack only for a raised weapon (§2).
3. **Grey flatten.** Composite each keyframe onto exact #808080.
4. **Clip.** A 4-second clip whose start frame and end frame are the same picture: the state's own grey keyframe,
   or the idle keyframe for a cast clip and for an attack clip without a keyframe of its own.
5. **Matting.** `tools/matting/run matte --clip <mp4> --source matanyone2_haze --plates-root <dir> --seed-mask
   <keyframe.png>` writes the clip's plate set. `tools/matting/README.md` names every option and figure.
6. **Commit to the media repository:** the clip under `<media>/raw/`, its prompt under `<media>/prompts/`, its plate
   set under `<media>/plates/g3/`, and the matting script and log under `<media>/matting/runs/`. Push before
   anything in main names the commit (Amendment 7 §A7.3 and §A7.4).
7. **Hand-in v2.** `asset_baker import-handin --media <checkout> --clip <stem> --agent <who> --ledger
   docs/evidence/veo/ledger.jsonl` writes the clip's ledger line.
8. **Bake.** `asset_baker bake-unit-videos --unit <slug> --media-source <checkout>=<commit> --plates <STATE>=<dir>`
   (one `--plates` per state) bakes the atlas from the clips and plate sets of that commit. Add `--fps 24`, the clips' own
   rate: the 48 pictures kept are then every second frame; at the default 15 their steps are uneven. An identity ships whole
   or not at all (§A7.7).
9. **Check.** `asset_baker audit-media --strict --ledger docs/evidence/veo/ledger.jsonl --report <file>` must pass,
   and `asset_baker verify-media` must pass against the media repository. `tools/media_verify/run` runs the
   verification as the `media-verify` CI job does.
10. **Placeholder retirement.** The commit that installs an identity's real atlas deletes its entry from
    `assets/media/interim_placeholders.ron`. A package that re-bakes a donor (an identity named as `donor` there)
    runs `asset_baker placeholders install --ledger docs/evidence/veo/ledger.jsonl` in the same commit
    ([Amendment 9](../plans/2026-12-09-grey-backdrop-ml-matting.md)). The commit that installs a mode atlas re-baked
    from re-created clips deletes its `mode_atlases` entry there too (retained mode atlases, owner decision of
    2026-12-16; [`docs/media/README.md`](../media/README.md) §6).

The checks the plates must pass (P-1 to P-9) are Amendments 3 to 6 and 8 of the grey matting plan. The per-faction
hand-in packages and the per-commit size limit are its §A7.7, and what each package did is in §A7.11 onward.

## 2. Prompt rules (owner decisions)

Every new keyframe or clip prompt follows these rules:

- **Attack and cast start and end on the idle frame,** except an attack whose weapon stays raised between shots (owner,
  2026-12-23): it starts and ends on its own keyframe `<slug>_attack.png`, which `import-handin` accepts when the
  generation log names it and the checkout holds it.
- **The ending.** A clip prompt carries its generation's sentence. A movement that sentence forbids needs a second one,
  registered per state in `media_style.ron` (`state_texts`) with the reason the generation log gives; Walk has one for a
  gallop.
- **Speed is data.** A clip that should play faster than filmed gets a rate in `assets/catalog/playback_rates.ron`; it is
  not re-made or re-baked for it.
- **Close range or projectile.** Every attack or cast prompt says whether the strike is at close range or fires a
  projectile, as the unit's weapon data say.
- **No speed lines on flyers.** A flying unit's prompts forbid speed lines, air streaks and motion lines. The first
  g3 Walk prompts of flyers still asked for faint air streaks; a regenerated clip follows this rule.
- **Flat backdrop, static camera.** The background is flat #808080, the camera does not move, and the subject keeps
  its size and place in the frame.

## 3. Owner decisions of 2026-12-15

Recorded in the grey matting plan's §A7.15 to §A7.17:

- **Scale-lock seam refusals.** When the default scale lock refuses a state's seam repair, the state gets
  `scale_lock: false` in `loops.overrides` of `media_style.ron`, with a comment citing the decision and the
  figures. Its cross-fade is 0 when a cross-fade of 2 doubles the whole body at the restart, and the default of 2
  otherwise.
- **Review sheets are pre-approved.** The owner approved the review sheets of every WP-H4 package in advance; a
  package does not stop for sheet review. The owner can remake any media later.

## 4. Memory rules

These rules bind every agent on any machine; [`docs/guides/gpu-and-disk.md`](gpu-and-disk.md) names the
commands that check memory on the shared server.

- **Never loop `cargo test` over the client's GPU test targets.** Use `cargo gate`, which gives each target its
  thread count and memory estimate from `crates/gate/suites.ron`.
- **Run a single GPU target directly only with `--test-threads=1`.**
- **Run `cargo gate` alone.** It sizes itself to its cgroup, and the allocation count test
  (`crates/client/tests/sync_allocation_count_tests.rs`) needs most of the machine: the comment on its target in
  `crates/gate/suites.ron` records its estimate and peak and the hang it caused beside other jobs. Start no other
  heavy job beside a gate run.
- **Give `cargo gate` fewer CPUs on a machine with many CPUs and little free memory.** The allocation count test
  starts one valgrind child per CPU it may use (`std::thread::available_parallelism`), so its memory grows with
  the CPU count. Start the gate under a reduced CPU affinity with `taskset -c <cpus>`: the affinity limits what the
  test sees, and a cgroup cpuset may not be available to user services. On 2026-12-16 the gate at 24 CPUs needed
  about 80 GB including swap, and at 8 CPUs it passed at a peak of 41.6 GB with 20.5 GB of swap.
- **Run one matting job at a time.**
- **Check memory headroom before every heavy job,** as the gpu-and-disk guide says.
- **Put long jobs in memory-capped units,** so that the OOM killer takes them before desktop applications. On
  2026-12-15 a GPU test loop at the default thread count filled 61 GB of RAM and 94 GB of swap, and the kernel
  killed desktop applications instead of the tests.

## 5. Two ways to create media

**`docs/media/missing-media.md` is the owner's handover file for their local notebook agent only** (owner, Q0239,
2026-12-18). Do not add items to it: project agents make the media they need themselves, respecting the media budget and
the paid-generation rules.

The owner asked for both ways to be presented. Clips can come from either; keyframes come from Flow only (§5.3).

### 5.1 Flow in a browser

- The driver scripts are in `<media>/flow/`: `chain_g3.sh` runs the steps in order, `kf_g3.py` (idle keyframes),
  `kf_states.py` (state keyframes), `flatten_g3.py` (grey flatten) and `clips_g3.py` (clips). Each step skips files
  that exist. The media repository's README says how the driver attaches to a signed-in browser.
- Keyframes are made with Nano Banana 3, clips with Omni 1.2 Flash in Frames mode at 720p and 4 s, the grey
  keyframe as both start and end frame. `<media>/raw/videos_g3/log.md` records this for every g3 clip.
- Flow's credits pay for it.
- The clips enter the ledger through `import-handin` (stage 7).

### 5.2 The API

- `asset_baker generate-veo --model gemini-omni-1.2-flash` calls Gemini Omni on the Vertex AI Interactions API
  (`crates/asset_baker/src/omni_client.rs`). Pass `--model` explicitly: without it, `generate-veo` uses a Veo model.
- It sends a start frame and, for a state whose `loops` entry in `media_style.ron` sets `pin_end`, the same picture
  as the end frame, at 720p (the default `--resolution`) and the 4 s of `assets/media/veo_request.ron`.
- It writes its own ledger lines, and GCP billing pays for it within `assets/media/veo_budget.ron`.
- A driver outside `asset_baker` that calls the same API on the same billing
  (`<media>/flow/omni_api.py`, which sends the request of `omni_client.rs`) writes no ledger line. It keeps a spend log
  instead (`<media>/raw/videos_g3/api_spend.md`: one row per started request, its cost and a running total), and
  `asset_baker record-external-spend --media <checkout> --spend-log <path> --driver <tool> --agent <who> --ledger
  docs/evidence/veo/ledger.jsonl` records each start the ledger does not yet hold as an `external_paid_start`
  line, so that the budget counts it. It refuses a log whose cost per start differs from the budget's price, and
  prints the spend before and after. The clips themselves are handed in as any outside clip (stage 7).
- Before a paid run, run `generate-veo --dry-run` (prints the plan, the prompts and the frames each request sends,
  and reads no credential) and `veo-preflight --model gemini-omni-1.2-flash` (free GETs that show whether the key may
  call the Interactions API). Nobody has checked the key recently, so start with the preflight.

**How the clips compare.** The model and its inputs are the same: Omni 1.2 Flash, a start and an end frame, 720p,
4 s. The known differences:

- The API folds the negative prompt into the prompt text and states the two frames' roles in the text; Flow sends
  neither.
- Only the API can set a seed (`--seed`).
- The API writes its ledger lines itself; a Flow clip gets its line from `import-handin`.
- The API composes its prompt from the catalog's video prompts and `media_style.ron`; Flow's prompts come from
  `<media>/prompts/`. Only the g3 ending sentence is the same word for word. To match a Flow clip, compare the
  dry run's prompt with Flow's.
- The API pins the end frame only where `pin_end` is set. Attack is not a looping state, so an attack clip has no
  end frame unless a `loops.overrides` entry pins it; every Flow attack clip has one.
- The API reads a state's own keyframe from `--keyframes-dir` (`<slug>_<state>.png` or `.jpg`) before it falls
  back to the identity's idle picture (its pin, or else its Idle clip's first frame). To start an attack or cast
  clip on the idle frame, as §2 requires by default, put no attack or cast keyframe there.
- Nobody has compared outputs side by side, so the same model and parameters are not proven to give the same clip.

### 5.3 Keyframes: Flow only (known gap)

Unit keyframes come from Flow, with Nano Banana 3 (`kf_g3.py`, `kf_states.py`). The owner decided on 2026-12-16
that the API path must make unit keyframes with the same image model, Nano Banana 3 (grey matting plan,
Amendment 10). Until an API keyframe path that calls Nano Banana 3 exists, keyframes come from Flow only:

- `asset_baker generate-pin` (`crates/asset_baker/src/pin_cli.rs`) makes an identity's idle start picture, but asks
  `gemini-nano-banana-2.1` by default. The image models priced in `assets/media/veo_budget.ron`, which the image
  commands accept, are `gemini-nano-banana-2.1` and `gemini-3.1-flash-image`, used for effects. Neither is
  acceptable for unit keyframes.
- No `asset_baker` command makes state keyframes (walk, constructing, damaged).
- Whoever builds the API keyframe path checks the exact Vertex AI model id of Nano Banana 3 against Google's model
  list at that time; this guide names no id for it.
- Plan [`2026-12-16-neutral-images-with-alpha`](../plans/2026-12-16-neutral-images-with-alpha.md) Amendment 1 plans
  an API call of Nano Banana 3 for the neutral map objects, compared first with a Flow keyframe (WP-G0). It makes no
  unit keyframes, but an API keyframe path can start from it once it is built.
