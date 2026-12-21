//! The boundary digest: what the client reads from the simulation, hashed and committed.
//!
//! # Responsibility
//! Recomputes, from the shipped assets the binaries load, a digest of everything the client
//! takes from the simulation crates, and compares it with the committed file
//! `fixtures/boundary_digest.ron` (plan `2026-12-19-gate-boundary-and-sim-split` D-1, D-3). The
//! file holds one entry per section, fixture or scenario, and checkpoint, so a failing
//! comparison names what moved:
//!
//! 1. `golden`: each of the four golden fixtures, replayed by the shared driver
//!    (`support/golden.rs`) at each of its checkpoints: the world checksum, the SHA-256 of the
//!    RON text of the `RenderSnapshot` that tick's step wrote, and of each player's `PlayerView`.
//! 2. `scenario`: each `assets/scenarios/*.ron`, started as the client starts it
//!    (`scenario::load_scenario_battle`, with its initial orders) and played with no input to
//!    ticks 0, 250, 500, 1000 and 2000: the same three digests (tick 0 has no step and so no
//!    snapshot), the simulation diagnostics drained since the previous checkpoint, and the
//!    admission queries (below).
//! 3. `catalog`: the SHA-256 of the `{:#?}` text of the `RuntimeCatalogs` loaded from
//!    `assets/catalog/`.
//! 4. `map`: for each `assets/maps/*.scmap.ron`, a sweep over every cell of the `sim_map`
//!    queries the client calls: the cell record (flags, cliff level, pathability per layer),
//!    `cell_to_world_center`, `terrain_altitude_at` and `terrain_altitude_scalar` at the
//!    centre, `cliff_span_at`, and `ramp_profile` with `height_at` at its four corners.
//!
//! # The client's call list (D-3 item 5)
//! Derived on 2026-12-19 by `grep` of `crates/client/src` for the public methods of
//! `sim_core` and `sim_map` the client calls (intersecting `pub fn` names of
//! `crates/sim_{core,map}/src` with `.name(` call sites in `crates/client/src`), keeping the
//! queries it makes before it sends a command or draws a placement:
//! - per unit, from `battle_pipeline/commands.rs`, `battle_hud/{card,model,queue}.rs` and
//!   `battle_input/{command_mode,context_order,mod}.rs`: `SimWorld::would_accept_cast_order`
//!   (for each ability: no target, the unit's own position, the unit itself),
//!   `SimWorld::switch_order_admission` (each ability, both directions), `Entity::settled_mode`,
//!   `Entity::settled_stance_orders`, `Entity::settled_attack_command`,
//!   `SimWorld::stance_cannot_move`, `SimWorld::cargo_is_armed`, `SimWorld::cargo_takes_order`
//!   (`Stop`) and `SimWorld::is_entity_available_for_combat` (by each other player). The
//!   publishable-actions rule is not on the list: it moved to `asset_baker` (plan Amendment 1,
//!   WP-P1), outside the simulation crates, and its inputs are the catalog the `catalog`
//!   section hashes;
//! - per player, from `battle_hud/placement.rs` and `battle_hud/catalog.rs`:
//!   `UnitArchetype::can_raise` (which structures the player's units can build) and
//!   `SimWorld::preview_site` for each such structure on every eighth cell in both axes.
//!
//! The plan names `would_admit_cast` and `cast_states`; the client calls neither directly
//! (`would_accept_cast_order` calls `would_admit_cast`), so they are covered through it. To
//! refresh the list, rerun the grep and add any new admission query to [`admission_digest`].
//!
//! # How it fits
//! The gate's boundary skip (`crates/gate/src/boundary.rs`) prunes client targets selected
//! only by a simulation crate's downstream contract when the simulation's public API and this
//! file are both unchanged and this test passes in the same gate. A change that moves any
//! output fails here; re-recording the file changes it, which turns the skip off.
//!
//! # Invariants
//! - No input reaches the scenarios; every value is a function of the shipped assets and the
//!   code, so two runs on one tree write identical files (stop rule S-B1).
//! - On a mismatch the recomputed file is written to `$CARGO_TARGET_TMPDIR/boundary_digest.ron`
//!   and its path printed; re-recording is copying it over the committed file.
//! - The digest is sensitive: one extra move order changes a scenario's entries
//!   ([`one_extra_order_changes_the_scenario_digest`]), so a digest that hashes nothing passes no
//!   test.

#[path = "support/golden.rs"]
mod golden;

use golden::{replay_checksums, GoldenReplay, ReplayObserver, FIXTURES};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};
use sim_core::catalog::RuntimeCatalogs;
use sim_core::scenario::load_scenario_battle;
use sim_core::SimWorld;
use sim_map::{MapFile, SimMap};
use sim_types::{
    EntityId, ModeDirection, PlayerCommand, PlayerId, PlayerView, RenderSnapshot, SimScalar, Tick,
    TickBundle, UnitOrder,
};
use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

/// Ticks at which each shipped scenario is sampled, counted in ticks played.
const SCENARIO_CHECKPOINTS: [u32; 5] = [0, 250, 500, 1000, 2000];

/// Spacing, in cells along each axis, of the grid of placement previews.
const PREVIEW_GRID_STEP: usize = 8;

/// Tick, counted from the start, on which the sensitivity test issues its extra order.
const EXTRA_ORDER_TICK: u32 = 100;

/// Ticks the sensitivity test plays: the first scenario checkpoint after the extra order.
const SENSITIVITY_TICKS: u32 = 250;

/// The shipped scenario the sensitivity test plays with one extra order.
const SENSITIVITY_SCENARIO: &str = "skirmish";

/// Result type of this file's helpers.
type Outcome<T> = Result<T, Box<dyn Error + Send + Sync>>;

/// One digest entry: what one section, fixture or scenario, and checkpoint hashed to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct DigestEntry {
    /// `golden`, `scenario`, `catalog` or `map`.
    section: String,
    /// The fixture, scenario or map name (file stem); `runtime` for the catalog.
    name: String,
    /// Ticks played at the checkpoint; 0 for the catalog and maps.
    tick: u32,
    /// Each digest by key (`checksum`, `snapshot`, `view_p<n>`, `admission`, …), as hex text.
    digests: BTreeMap<String, String>,
}

impl DigestEntry {
    /// The entry's identity, as failure messages name it.
    fn label(&self) -> String {
        format!("{}/{}@{}", self.section, self.name, self.tick)
    }
}

/// The whole committed file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct BoundaryDigest {
    /// Every entry, in section order, then by name, then by tick.
    entries: Vec<DigestEntry>,
}

/// A SHA-256 that text is written into, so large sweeps are hashed without building a string.
struct HashWriter(Sha256);

impl HashWriter {
    fn new() -> Self {
        Self(Sha256::new())
    }

    /// The digest as lowercase hex.
    fn finish(self) -> String {
        hex(&self.0.finalize())
    }
}

impl std::fmt::Write for HashWriter {
    fn write_str(&mut self, text: &str) -> std::fmt::Result {
        self.0.update(text.as_bytes());
        Ok(())
    }
}

/// Lowercase hex of `bytes`.
fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    bytes
        .iter()
        .flat_map(|byte| [byte >> 4, byte & 0x0f])
        .map(|nibble| char::from(DIGITS[usize::from(nibble)]))
        .collect()
}

/// The SHA-256 of `value`'s compact RON text, as hex.
fn ron_digest<T: Serialize>(value: &T) -> Outcome<String> {
    let mut hasher = HashWriter::new();
    hasher.write_str(&ron::to_string(value)?)?;
    Ok(hasher.finish())
}

/// The workspace's shipped asset root, as the binaries resolve it in a checkout.
fn assets_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets")
}

/// The committed digest file.
fn committed_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/boundary_digest.ron")
}

/// File stems of the files in `directory` whose names end in `suffix`, sorted.
fn stems(directory: &Path, suffix: &str) -> Outcome<Vec<String>> {
    let mut names = Vec::new();
    for entry in std::fs::read_dir(directory)? {
        let name = entry?.file_name().to_string_lossy().into_owned();
        if let Some(stem) = name.strip_suffix(suffix) {
            names.push(stem.to_owned());
        }
    }
    names.sort();
    Ok(names)
}

/// The players that own an entity in `world`, in ID order.
fn players_of(world: &SimWorld) -> Vec<PlayerId> {
    let owners: BTreeSet<PlayerId> = world
        .entities
        .values()
        .map(|entity| entity.owner)
        .filter(|owner| owner.slot().is_some())
        .collect();
    owners.into_iter().collect()
}

/// The checksum, snapshot and player-view digests of `world` at a checkpoint. `snapshot` is
/// `None` before the first step.
fn output_digests(
    world: &SimWorld,
    snapshot: Option<&RenderSnapshot>,
    players: &[PlayerId],
) -> Outcome<BTreeMap<String, String>> {
    let mut digests = BTreeMap::new();
    digests.insert(
        "checksum".to_owned(),
        format!("{:#018x}", world.compute_checksum()),
    );
    if let Some(snapshot) = snapshot {
        digests.insert("snapshot".to_owned(), ron_digest(snapshot)?);
    }
    let mut view = PlayerView::default();
    for player in players {
        world.write_player_view(*player, &mut view);
        digests.insert(format!("view_p{}", player.0), ron_digest(&view)?);
    }
    Ok(digests)
}

/// Collects the `golden` entries of one fixture at each of its checkpoints.
struct GoldenDigests {
    name: String,
    players: Vec<PlayerId>,
    entries: Vec<DigestEntry>,
}

impl ReplayObserver for GoldenDigests {
    fn prepare(&mut self, world: &mut SimWorld) -> Result<(), Box<dyn Error>> {
        self.players = players_of(world);
        Ok(())
    }

    fn before_step(&mut self, _world: &SimWorld) -> Result<(), Box<dyn Error>> {
        Ok(())
    }

    fn after_step(&mut self, _world: &SimWorld) -> Result<(), Box<dyn Error>> {
        Ok(())
    }

    fn at_checkpoint(
        &mut self,
        ticks_played: u32,
        world: &SimWorld,
        snapshot: &RenderSnapshot,
    ) -> Result<(), Box<dyn Error>> {
        let digests = output_digests(world, Some(snapshot), &self.players)
            .map_err(|error| error.to_string())?;
        self.entries.push(DigestEntry {
            section: "golden".to_owned(),
            name: self.name.clone(),
            tick: ticks_played,
            digests,
        });
        Ok(())
    }
}

/// The `golden` entries of the fixture `name` with RON text `source`.
fn golden_entries(name: &str, source: &str) -> Outcome<Vec<DigestEntry>> {
    let replay: GoldenReplay = ron::from_str(source)?;
    let mut observer = GoldenDigests {
        name: name.to_owned(),
        players: Vec::new(),
        entries: Vec::new(),
    };
    replay_checksums(&replay, &mut observer).map_err(|error| error.to_string())?;
    Ok(observer.entries)
}

/// The admission queries the client makes (the module's call list), over every owned unit
/// of `world` and every player of `players`, hashed.
fn admission_digest(world: &SimWorld, players: &[PlayerId]) -> Outcome<String> {
    let mut out = HashWriter::new();
    for (id, entity) in &world.entities {
        if entity.owner.slot().is_none() {
            continue;
        }
        let arch = world.catalog.get(entity.unit_type_id)?;
        writeln!(
            out,
            "{id:?} mode={:?} stance={:?} attack={:?} pinned={} cargo_armed={} cargo_stop={}",
            entity.settled_mode(arch).map(|mode| &mode.mode_name),
            entity.settled_stance_orders(arch),
            entity.settled_attack_command(arch),
            world.stance_cannot_move(entity, arch),
            world.cargo_is_armed(entity.owner, *id),
            world.cargo_takes_order(entity.owner, *id, &UnitOrder::Stop),
        )?;
        for player in players.iter().filter(|player| **player != entity.owner) {
            write!(
                out,
                " targetable_by_{}={}",
                player.0,
                world.is_entity_available_for_combat(*player, *id)
            )?;
        }
        for index in 0..arch.abilities.len() {
            let index = u8::try_from(index)?;
            writeln!(
                out,
                " ability {index}: cast={} at_self={} on_self={} enter={:?} leave={:?}",
                world.would_accept_cast_order(*id, index, None, None),
                world.would_accept_cast_order(*id, index, Some(entity.position), None),
                world.would_accept_cast_order(*id, index, None, Some(*id)),
                world.switch_order_admission(*id, index, ModeDirection::Enter, None, false),
                world.switch_order_admission(*id, index, ModeDirection::Leave, None, false),
            )?;
        }
    }
    for player in players {
        placement_previews(world, *player, &mut out)?;
    }
    Ok(out.finish())
}

/// Writes `player`'s placement previews into `out`: each structure one of the player's units
/// can raise, on every [`PREVIEW_GRID_STEP`]th cell.
fn placement_previews(world: &SimWorld, player: PlayerId, out: &mut HashWriter) -> Outcome<()> {
    let mut builders = BTreeSet::new();
    for entity in world.entities.values().filter(|e| e.owner == player) {
        builders.insert(entity.unit_type_id);
    }
    let mut builder_archetypes = Vec::new();
    for kind in &builders {
        builder_archetypes.push(world.catalog.get(*kind)?);
    }
    let mut structures: Vec<_> = world
        .catalog
        .archetypes()
        .filter(|structure| {
            builder_archetypes
                .iter()
                .any(|builder| builder.can_raise(structure))
        })
        .map(|structure| structure.unit_type_id)
        .collect();
    structures.sort();
    for structure in structures {
        write!(out, "player {} structure {structure:?}:", player.0)?;
        for y in (0..world.map.height()).step_by(PREVIEW_GRID_STEP) {
            for x in (0..world.map.width()).step_by(PREVIEW_GRID_STEP) {
                write!(out, " {:?}", world.preview_site(player, structure, x, y))?;
            }
        }
        writeln!(out)?;
    }
    Ok(())
}

/// An order the sensitivity test adds to a scenario: the first mobile unit of player 0
/// moves to the first entity of player 1.
fn extra_order(world: &SimWorld) -> Outcome<PlayerCommand> {
    let mut mover = None;
    for (id, entity) in &world.entities {
        if entity.owner == PlayerId(0)
            && !world
                .catalog
                .get(entity.unit_type_id)?
                .is_immobile_by_default()
        {
            mover = Some(*id);
            break;
        }
    }
    let mover: EntityId = mover.ok_or("player 0 has no mobile unit")?;
    let target = world
        .entities
        .values()
        .find(|entity| entity.owner == PlayerId(1))
        .map(|entity| entity.position)
        .ok_or("player 1 has no entity")?;
    Ok(PlayerCommand {
        player_id: PlayerId(0),
        entities: vec![mover],
        order: UnitOrder::Move { target },
        queue: false,
    })
}

/// Plays the shipped scenario `name` to `last_tick` with no input (or with
/// [`extra_order`] on [`EXTRA_ORDER_TICK`] when `with_extra_order`) and returns its entry at
/// each [`SCENARIO_CHECKPOINTS`] tick up to `last_tick`.
fn scenario_entries(
    name: &str,
    last_tick: u32,
    with_extra_order: bool,
) -> Outcome<Vec<DigestEntry>> {
    let path = PathBuf::from("scenarios").join(format!("{name}.ron"));
    let mut world = load_scenario_battle(&assets_root(), &path)?;
    let players = players_of(&world);
    let mut entries = Vec::new();
    let mut diagnostics = HashWriter::new();
    let mut entry = |world: &SimWorld,
                     snapshot: Option<&RenderSnapshot>,
                     diagnostics: HashWriter|
     -> Outcome<()> {
        let mut digests = output_digests(world, snapshot, &players)?;
        digests.insert("diagnostics".to_owned(), diagnostics.finish());
        digests.insert("admission".to_owned(), admission_digest(world, &players)?);
        entries.push(DigestEntry {
            section: "scenario".to_owned(),
            name: name.to_owned(),
            tick: world.current_tick,
            digests,
        });
        Ok(())
    };
    entry(&world, None, HashWriter::new())?;
    for played in 0..last_tick {
        let mut commands = Vec::new();
        if with_extra_order && played == EXTRA_ORDER_TICK {
            commands.push(extra_order(&world)?);
        }
        let snapshot = world.step(&TickBundle {
            tick: Tick(world.current_tick),
            commands,
            state_checksum: None,
        });
        for diagnostic in world.drain_diagnostics() {
            writeln!(diagnostics, "{diagnostic:?}")?;
        }
        if SCENARIO_CHECKPOINTS.contains(&world.current_tick) {
            entry(
                &world,
                Some(&snapshot),
                std::mem::replace(&mut diagnostics, HashWriter::new()),
            )?;
        }
    }
    Ok(entries)
}

/// The `catalog` entry: the `{:#?}` text of the shipped runtime catalogs, hashed.
fn catalog_entry() -> Outcome<DigestEntry> {
    let catalogs = RuntimeCatalogs::load_from_directory(assets_root().join("catalog"))?;
    let mut out = HashWriter::new();
    write!(out, "{catalogs:#?}")?;
    Ok(DigestEntry {
        section: "catalog".to_owned(),
        name: "runtime".to_owned(),
        tick: 0,
        digests: BTreeMap::from([("runtime_catalogs".to_owned(), out.finish())]),
    })
}

/// The `map` entry of the shipped map `name`: the client's `sim_map` queries over every cell.
fn map_entry(name: &str) -> Outcome<DigestEntry> {
    let path = assets_root().join("maps").join(format!("{name}.scmap.ron"));
    let map: SimMap = MapFile::load(&path)?.decode()?.to_game_map()?;
    let mut out = HashWriter::new();
    for y in 0..map.height() {
        for x in 0..map.width() {
            let centre = map.cell_to_world_center(x, y)?;
            write!(
                out,
                "{x},{y} {:?} {centre:?} {:#010x} {:?} {:?}",
                map.cell(x, y)?,
                map.terrain_altitude_at(centre).to_bits(),
                map.terrain_altitude_scalar(centre),
                map.cliff_span_at(centre),
            )?;
            if let Some(ramp) = map.ramp_profile(x, y) {
                let corners = [SimScalar::ZERO, SimScalar::ONE];
                write!(out, " ramp={ramp:?}")?;
                for fy in corners {
                    for fx in corners {
                        write!(out, " {:?}", ramp.height_at(fx, fy))?;
                    }
                }
            }
            writeln!(out)?;
        }
    }
    Ok(DigestEntry {
        section: "map".to_owned(),
        name: name.to_owned(),
        tick: 0,
        digests: BTreeMap::from([("sweep".to_owned(), out.finish())]),
    })
}

/// Recomputes the whole digest from the shipped assets. Each fixture and scenario plays on
/// its own thread; the entries are joined in a fixed order.
fn compute_digest() -> Outcome<BoundaryDigest> {
    let root = assets_root();
    let scenarios = stems(&root.join("scenarios"), ".ron")?;
    let maps = stems(&root.join("maps"), ".scmap.ron")?;
    let last = SCENARIO_CHECKPOINTS[SCENARIO_CHECKPOINTS.len() - 1];
    let (golden, played) = std::thread::scope(|scope| {
        let golden: Vec<_> = FIXTURES
            .iter()
            .map(|(name, source)| scope.spawn(move || golden_entries(name, source)))
            .collect();
        let played: Vec<_> = scenarios
            .iter()
            .map(|name| scope.spawn(move || scenario_entries(name, last, false)))
            .collect();
        let join = |handles: Vec<std::thread::ScopedJoinHandle<'_, Outcome<Vec<DigestEntry>>>>| {
            handles
                .into_iter()
                .map(|handle| handle.join().map_err(|_| "a digest thread panicked")?)
                .collect::<Outcome<Vec<_>>>()
        };
        (join(golden), join(played))
    });
    let mut entries: Vec<DigestEntry> = golden?.into_iter().flatten().collect();
    entries.extend(played?.into_iter().flatten());
    entries.push(catalog_entry()?);
    for name in &maps {
        entries.push(map_entry(name)?);
    }
    Ok(BoundaryDigest { entries })
}

/// Renders `digest` as the committed file's text.
///
/// The line ending is pinned to `\n`: `ron` defaults `PrettyConfig::new_line` to `\r\n` when
/// built for Windows, which made this text differ from the committed (LF) file there while every
/// entry compared equal.
fn render(digest: &BoundaryDigest) -> Outcome<String> {
    let config = ron::ser::PrettyConfig::new()
        .struct_names(false)
        .new_line("\n".to_string());
    Ok(format!("{}\n", ron::ser::to_string_pretty(digest, config)?))
}

/// The labels of the entries that differ between `committed` and `actual`, or are in only one.
fn differing_labels(committed: &BoundaryDigest, actual: &BoundaryDigest) -> Vec<String> {
    let by_label = |digest: &BoundaryDigest| -> BTreeMap<String, DigestEntry> {
        digest
            .entries
            .iter()
            .map(|entry| (entry.label(), entry.clone()))
            .collect()
    };
    let (old, new) = (by_label(committed), by_label(actual));
    let labels: BTreeSet<&String> = old.keys().chain(new.keys()).collect();
    labels
        .into_iter()
        .filter(|label| old.get(*label) != new.get(*label))
        .cloned()
        .collect()
}

/// Where `committed` and `actual` first differ, as text: the 1-based line number and both lines
/// (with line-ending characters shown escaped), or a note that the texts are identical.
fn first_difference(committed: &str, actual: &str) -> String {
    let mut old = committed.split('\n');
    let mut new = actual.split('\n');
    for line in 1.. {
        match (old.next(), new.next()) {
            (Some(a), Some(b)) if a == b => {}
            (Some(a), Some(b)) => {
                return format!("line {line}: committed {a:?}, recomputed {b:?}");
            }
            (Some(a), None) => return format!("line {line}: committed {a:?}, recomputed ends"),
            (None, Some(b)) => return format!("line {line}: committed ends, recomputed {b:?}"),
            (None, None) => break,
        }
    }
    "the texts are identical".to_string()
}

/// D-1 (b): the digest recomputed on this tree equals the committed file. Line endings are
/// not part of the digest: a checkout that converted the file to CRLF compares equal.
#[test]
fn the_boundary_digest_matches_the_committed_file() -> Outcome<()> {
    let actual = compute_digest()?;
    let text = render(&actual)?;
    let committed_text = std::fs::read_to_string(committed_path())
        .unwrap_or_default()
        .replace("\r\n", "\n");
    if committed_text == text {
        return Ok(());
    }
    let out = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("boundary_digest.ron");
    std::fs::write(&out, &text)?;
    let differing = match ron::from_str::<BoundaryDigest>(&committed_text) {
        Ok(committed) => differing_labels(&committed, &actual),
        Err(error) => vec![format!("the committed file does not parse: {error}")],
    };
    Err(format!(
        "the boundary digest moved: {} entries differ: {}; first difference in the text: {}.\n\
         A deliberate change to what the \
         client reads re-records it in the commit that explains why:\n    cp {} {}",
        differing.len(),
        differing.join(", "),
        first_difference(&committed_text, &text),
        out.display(),
        committed_path().display(),
    )
    .into())
}

/// The first difference is located by line, and CRLF text equals LF text once normalised (the
/// Windows failure of CI run 50843912136).
#[test]
fn first_difference_names_the_line_and_crlf_is_normalised() {
    assert_eq!(
        first_difference("a\nb\nc\n", "a\nB\nc\n"),
        "line 2: committed \"b\", recomputed \"B\""
    );
    assert_eq!(
        first_difference("a\r\nb\n", "a\nb\n"),
        "line 1: committed \"a\\r\", recomputed \"a\""
    );
    assert_eq!(
        first_difference("a\n", "a\nb\n"),
        "line 2: committed \"\", recomputed \"b\""
    );
    assert_eq!(first_difference("a\n", "a\n"), "the texts are identical");
    assert_eq!("a\r\nb\r\n".replace("\r\n", "\n"), "a\nb\n");
}

/// The rendered file uses `\n` on every host, so it can equal the committed file.
#[test]
fn the_rendered_digest_never_contains_a_carriage_return() -> Outcome<()> {
    let text = render(&BoundaryDigest {
        entries: vec![DigestEntry {
            section: "catalog".into(),
            name: "runtime".into(),
            tick: 0,
            digests: BTreeMap::from([("catalog".to_string(), "00".to_string())]),
        }],
    })?;
    assert!(!text.contains('\r'), "{text:?}");
    Ok(())
}

/// §7.2: the digest is sensitive. One extra move order on tick 100 changes the scenario's
/// snapshot, a player view and the checksum at the next checkpoint.
#[test]
fn one_extra_order_changes_the_scenario_digest() -> Outcome<()> {
    let plain = scenario_entries(SENSITIVITY_SCENARIO, SENSITIVITY_TICKS, false)?;
    let ordered = scenario_entries(SENSITIVITY_SCENARIO, SENSITIVITY_TICKS, true)?;
    let at = |entries: &[DigestEntry]| {
        entries
            .iter()
            .find(|entry| entry.tick == SENSITIVITY_TICKS)
            .cloned()
            .ok_or("no entry at the sensitivity checkpoint")
    };
    let (plain, ordered) = (at(&plain)?, at(&ordered)?);
    for key in ["checksum", "snapshot", "view_p0"] {
        assert_ne!(
            plain.digests.get(key),
            ordered.digests.get(key),
            "{key} must move when one extra order is played"
        );
    }
    Ok(())
}

/// §7.2: every shipped scenario and map has its entries in the committed file, so a new
/// scenario or map without a digest fails.
#[test]
fn every_shipped_scenario_and_map_has_a_section() -> Outcome<()> {
    let text = std::fs::read_to_string(committed_path())
        .map_err(|error| format!("{}: {error}", committed_path().display()))?;
    let committed: BoundaryDigest = ron::from_str(&text)?;
    let root = assets_root();
    for (section, names, ticks) in [
        (
            "scenario",
            stems(&root.join("scenarios"), ".ron")?,
            SCENARIO_CHECKPOINTS.to_vec(),
        ),
        ("map", stems(&root.join("maps"), ".scmap.ron")?, vec![0]),
    ] {
        for name in names {
            for tick in &ticks {
                assert!(
                    committed
                        .entries
                        .iter()
                        .any(|e| e.section == section && e.name == name && e.tick == *tick),
                    "{section}/{name}@{tick} has no entry in the committed boundary digest"
                );
            }
        }
    }
    assert!(
        committed.entries.iter().any(|e| e.section == "catalog"),
        "the committed boundary digest has no catalog entry"
    );
    for (name, _) in FIXTURES {
        assert!(
            committed
                .entries
                .iter()
                .any(|e| e.section == "golden" && e.name == name),
            "golden/{name} has no entry in the committed boundary digest"
        );
    }
    Ok(())
}
