//! # Integration Test: the route layer treats both starts of an offered map alike
//!
//! # Responsibility
//! Every map the skirmish setup offers is its own image under half a turn about its middle
//! (`scenario_tests.rs`). This file asks the layer units really walk by,
//! `sim_core::movement::cleanroom::route`, whether that also holds for the WAYS: a way and its
//! image under the half turn are walked as points, and their lengths compared, for
//! - start to start, there against back;
//! - each start to its own second resource field;
//! - second field to second field, there against back;
//! - one start to each watchtower against the other start to the tower's image;
//!
//! each for the smallest and the largest ground terrain radius of the catalog. A second test
//! shifts a wall onto one side's way of a map copy in memory and asks that the comparison
//! notices.
//!
//! # How it fits
//! The layer is built as `cleanroom::tick` builds a match's: the ground terrain walls with every
//! standing resource node, all radius classes at load. No hall is stamped (a player's own
//! structures are its belief), so a way starts and ends on the middle of a start's footprint.
//! `cleanroom_route_rows_tests.rs` checks the same walks against an exact oracle on generated
//! layouts; this file checks the shipped maps against themselves.
//!
//! # Invariants
//! Places come from the map data: no map is named here. The second field of a start is the
//! resource cluster with the shortest way from it, its own aside; its place is chosen for slot 0
//! and turned for slot 1, so the two goals are exact images. Lengths are compared within
//! [`FAIR_CELLS`], never bit for bit: of two equally long ways round an obstacle the search may
//! take either. `cargo test -p sim_core --test route_fairness_tests -- --nocapture` prints the
//! table of every pair.

#![allow(
    clippy::expect_used,
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    reason = "integration test: fixtures are expected to load, and lengths are reported as f64"
)]

use std::path::{Path, PathBuf};

use serde::Deserialize;
use sim_core::movement::cleanroom::route::{
    RouteBudget, RouteError, RouteLayer, RouteMode, RouteQuery,
};
use sim_map::fields::{RadiusClass, RadiusClasses, WallMask};
use sim_map::{CellFlags, GameMap, MapDocument, MapFile};
use sim_types::{MoverType, SimScalar, SimVec2};

type TestResult = Result<(), Box<dyn std::error::Error>>;

/// How much longer one side's way may be than the other's, world units (cells).
///
/// Measured on the shipped maps (2026-12-28): at most 1.59 cells, 4.1 % (the largest body
/// between a second field and its start, a way of 37 cells on which the two sides' ways run up
/// to 4.7 cells apart), and at most 0.52 cells on the other map; most pairs are within 0.3. Why two: most ground units of the catalog move
/// about 3 cells a second (0.126 a tick at 25 ticks), so two cells are two thirds of a second
/// on a way of 50 to 110 cells, less than the length of the column a group walks in and less
/// than a player's delay in sending it. One side's scouts and reinforcements arriving a second
/// or more early in every match is what a player could come to notice, and that starts above
/// this bound. Below it the bound leaves room for what is no unfairness: a tie between equally
/// long ways broken either way, and a quarter-cell lattice that the half turn maps onto itself
/// while the search's order of neighbours is not turned with it.
const FAIR_CELLS: f64 = 2.0;

/// Raw Q32.32 walk step: a quarter world unit per tick, one lattice step.
const STEP_RAW: i64 = 1 << 30;

/// Resource nodes nearer than this to another, world units, belong to the same field.
const FIELD_LINK: f64 = 8.0;

/// Free lattice steps (quarter cells) wanted on every side of a second field's place: room for
/// the largest ground body with a cell to spare.
const PLACE_ROOM: i64 = 10;

/// The offer file's list of maps left out of the skirmish setup.
#[derive(Deserialize)]
struct SkirmishOffer {
    not_offered: Vec<String>,
}

fn asset(rel: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../assets")
        .join(rel)
}

/// The maps the skirmish setup offers, with their file names, in name order.
fn offered_maps() -> Vec<(String, MapDocument)> {
    let text = std::fs::read_to_string(asset("maps/skirmish.ron")).expect("the offer reads");
    let offer: SkirmishOffer = ron::from_str(&text).expect("the offer parses");
    let mut maps: Vec<(String, MapDocument)> = std::fs::read_dir(asset("maps"))
        .expect("the maps directory")
        .map(|entry| entry.expect("a map entry").path())
        .filter(|path| path.to_string_lossy().ends_with(".scmap.ron"))
        // By path components: Windows lists the directory with backslashes.
        .filter(|path| !offer.not_offered.iter().any(|out| path.ends_with(out)))
        .map(|path| {
            let doc = MapFile::load(&path)
                .expect("an offered map loads")
                .decode()
                .expect("an offered map decodes");
            let name = Path::new(path.file_name().expect("a file name"))
                .display()
                .to_string();
            (name, doc)
        })
        .collect();
    maps.sort_by(|a, b| a.0.cmp(&b.0));
    assert!(maps.len() >= 2, "a choice of maps");
    maps
}

fn vec2(x: f64, y: f64) -> SimVec2 {
    SimVec2::new(SimScalar::from_num(x), SimScalar::from_num(y))
}

fn to_f64(v: SimVec2) -> (f64, f64) {
    (f64::from(v.x.to_f32()), f64::from(v.y.to_f32()))
}

/// One offered map as the route layer sees it at the start of a match.
struct Site {
    /// The map with its resource nodes placed.
    map: GameMap,
    /// The map's size, world units: `size - p` is `p` after half a turn.
    size: SimVec2,
    /// The smallest and the largest ground terrain radius of the catalog, world units.
    radii: [SimScalar; 2],
    /// The middles of the two starts' footprints, slot 0 first.
    starts: [SimVec2; 2],
    /// The watchtowers' cell middles.
    towers: Vec<SimVec2>,
}

impl Site {
    fn new(doc: &MapDocument) -> Self {
        let world = sim_fixtures::world(doc.to_game_map().expect("the map converts"), 1);
        let radii: Vec<SimScalar> = world
            .catalog
            .archetypes()
            .filter(|arch| arch.shape.footprint().is_none())
            .filter(|arch| arch.default_locomotion.mover_type == MoverType::Ground)
            .map(|arch| arch.default_locomotion.terrain_radius)
            .collect();
        let radii = [radii.iter().min(), radii.iter().max()].map(|r| *r.expect("ground units"));
        let mut starts = doc.start_locations.clone();
        starts.sort_by_key(|start| start.player_slot);
        let starts: Vec<SimVec2> = starts
            .iter()
            .map(|start| {
                vec2(
                    f64::from(start.cell.0) + f64::from(start.footprint.0) / 2.0,
                    f64::from(start.cell.1) + f64::from(start.footprint.1) / 2.0,
                )
            })
            .collect();
        let towers = doc.watchtowers.iter();
        let towers = towers
            .map(|tower| vec2(f64::from(tower.cell.0) + 0.5, f64::from(tower.cell.1) + 0.5))
            .collect();
        Self {
            map: world.map,
            size: vec2(f64::from(doc.width), f64::from(doc.height)),
            radii,
            starts: starts.try_into().expect("two starts"),
            towers,
        }
    }

    /// `p` after half a turn about the map's middle.
    fn turned(&self, p: SimVec2) -> SimVec2 {
        self.size - p
    }

    /// The walls a match's route layer starts with: ground terrain and every standing node.
    fn walls(map: &GameMap) -> Result<WallMask, RouteError> {
        let mut walls = WallMask::terrain(map)?;
        let mut standing = 0;
        for placed in map.resources().iter().filter_map(|node| node.placed) {
            walls.stamp_footprint(&placed.footprint);
            standing += 1;
        }
        assert!(standing > 0, "the map's resource nodes stand");
        Ok(walls)
    }

    /// A place beside each resource field of the map: the lattice point nearest to the middle
    /// of each cluster of nodes that has [`PLACE_ROOM`] free steps on every side.
    fn field_places(map: &GameMap) -> Result<Vec<SimVec2>, RouteError> {
        let nodes: Vec<(f64, f64)> = map.resources().iter().map(|n| to_f64(n.pos)).collect();
        let mut field_of: Vec<usize> = (0..nodes.len()).collect();
        // Single-link clusters, by relabelling until nothing changes (a hundred nodes at most).
        loop {
            let mut changed = false;
            for a in 0..nodes.len() {
                for b in 0..nodes.len() {
                    let apart = (nodes[a].0 - nodes[b].0).hypot(nodes[a].1 - nodes[b].1);
                    if apart < FIELD_LINK && field_of[b] < field_of[a] {
                        field_of[a] = field_of[b];
                        changed = true;
                    }
                }
            }
            if !changed {
                break;
            }
        }
        let walls = Self::walls(map)?;
        let lattice = walls.lattice();
        let room = |px: i64, py: i64| {
            (-PLACE_ROOM..=PLACE_ROOM).all(|dy| {
                (-PLACE_ROOM..=PLACE_ROOM).all(|dx| {
                    lattice
                        .index(px + dx, py + dy)
                        .is_some_and(|point| !walls.is_wall(point))
                })
            })
        };
        let reach = 12 * 4;
        let labels = (0..nodes.len()).filter(|&label| field_of[label] == label);
        Ok(labels
            .filter_map(|label| {
                let own = || (0..nodes.len()).filter(|&i| field_of[i] == label);
                let count = own().count() as f64;
                let cx = (own().map(|i| nodes[i].0).sum::<f64>() / count * 4.0).round() as i64;
                let cy = (own().map(|i| nodes[i].1).sum::<f64>() / count * 4.0).round() as i64;
                let (dx, dy) = (-reach..=reach)
                    .flat_map(|dy| (-reach..=reach).map(move |dx| (dx, dy)))
                    .filter(|&(dx, dy)| room(cx + dx, cy + dy))
                    .min_by_key(|&(dx, dy)| (dx * dx + dy * dy, dy, dx))?;
                lattice.index(cx + dx, cy + dy)
            })
            .map(|point| lattice.position(point))
            .collect())
    }

    /// The place of slot 0's second resource field: of [`Self::field_places`], the one with the
    /// second shortest way from the start for the smallest body (the shortest is the start's
    /// own field). Slot 1's is its turned image.
    fn second_field(&self) -> Result<SimVec2, Box<dyn std::error::Error>> {
        let class = RadiusClass::from_terrain_radius(self.radii[0])?;
        let classes = RadiusClasses::from_radii([self.radii[0]])?;
        let walls = Self::walls(&self.map)?;
        let mut layer = RouteLayer::new(&walls, classes, 1, RouteBudget::Unlimited);
        let mut ways = Vec::new();
        for place in Self::field_places(&self.map)? {
            if let Some(way) = walk(&mut layer, class, self.starts[0], place)? {
                ways.push((way.length, place));
            }
        }
        ways.sort_by(|a, b| a.0.total_cmp(&b.0));
        Ok(ways.get(1).expect("a second field for each start").1)
    }
}

/// One walk: its length in world units and the positions passed.
struct Way {
    length: f64,
    path: Vec<(f64, f64)>,
    /// Where the walk ended (the goal, or the point the layer snapped it to).
    end: SimVec2,
}

/// Walks a point from `start` to `goal` on player 0's belief, one [`STEP_RAW`] per tick along
/// the route direction, as `cleanroom_route_rows_tests.rs` does. A goal the body does not fit
/// on (a watchtower's cell) is walked to where the layer snaps it. `None` when the goal is not
/// reached within the step budget.
fn walk(
    layer: &mut RouteLayer,
    class: RadiusClass,
    start: SimVec2,
    goal: SimVec2,
) -> Result<Option<Way>, RouteError> {
    let step = SimScalar::from_raw(STEP_RAW);
    let mut at = start;
    let mut way = Way {
        length: 0.0,
        path: vec![to_f64(start)],
        end: start,
    };
    for _ in 0..20_000 {
        layer.tick()?;
        let query = RouteQuery {
            position: at,
            class,
            goal,
            group: None,
            moving: false,
        };
        let answer = layer.route(0, &query)?;
        let left = answer.goal - at;
        let next = match answer.mode {
            RouteMode::Stopped => {
                way.end = at;
                return Ok(Some(way));
            }
            // Unlimited budget: the field is ready on the next tick.
            RouteMode::NotReady => continue,
            RouteMode::Straight if left.length() <= step => answer.goal,
            RouteMode::Straight | RouteMode::Field | RouteMode::Embedded => {
                at + answer.direction * step
            }
        };
        way.length += f64::from((next - at).length().to_f32());
        at = next;
        way.path.push(to_f64(at));
        if at == answer.goal {
            way.end = at;
            return Ok(Some(way));
        }
    }
    Ok(None)
}

/// One compared pair of ways.
struct Row {
    /// Which pair.
    pair: String,
    /// The terrain radius, world units.
    radius: f64,
    /// The length of the way and of its image's way, world units; `None` if not reached.
    lengths: [Option<f64>; 2],
    /// How far the second way strays from the turned first one, world units: the largest
    /// distance from a point of either to the nearest point of the other, and that point on
    /// slot 0's side of the map.
    apart: (f64, (f64, f64)),
    /// How far apart the two ways end after the turn, world units.
    ends_apart: f64,
}

impl Row {
    /// The difference of the two lengths in world units, and as a share of the longer.
    fn difference(&self) -> Option<(f64, f64)> {
        let [Some(one), Some(other)] = self.lengths else {
            return None;
        };
        let longer = one.max(other);
        Some(((one - other).abs(), (one - other).abs() / longer.max(1.0)))
    }

    /// Whether both ways were walked and are as long as each other within the bounds.
    fn fair(&self) -> bool {
        self.difference()
            .is_some_and(|(cells, _)| cells <= FAIR_CELLS)
    }

    fn line(&self) -> String {
        let length = |l: Option<f64>| l.map_or("not reached".to_owned(), |l| format!("{l:8.2}"));
        let (cells, share) = self.difference().unwrap_or((f64::NAN, f64::NAN));
        format!(
            "{:<28} r {:.3}  {} {}  diff {:5.2} cells {:5.2} %  ways apart {:5.2} at ({:.1}, {:.1})  ends apart {:.2}{}",
            self.pair,
            self.radius,
            length(self.lengths[0]),
            length(self.lengths[1]),
            cells,
            share * 100.0,
            self.apart.0,
            self.apart.1 .0,
            self.apart.1 .1,
            self.ends_apart,
            if self.fair() { "" } else { "  UNFAIR" },
        )
    }
}

/// The largest distance from a point of one path to the nearest point of the other, and that
/// point.
fn apart(one: &[(f64, f64)], other: &[(f64, f64)]) -> (f64, (f64, f64)) {
    let from = |a: &[(f64, f64)], b: &[(f64, f64)]| {
        a.iter()
            .map(|&p| {
                let nearest = b.iter().map(|q| (p.0 - q.0).hypot(p.1 - q.1));
                (nearest.fold(f64::INFINITY, f64::min), p)
            })
            .fold(
                (0.0, (0.0, 0.0)),
                |far, next| {
                    if next.0 > far.0 {
                        next
                    } else {
                        far
                    }
                },
            )
    };
    let (there, back) = (from(one, other), from(other, one));
    if there.0 >= back.0 {
        there
    } else {
        back
    }
}

/// The pairs of the module documentation on `site`'s places: each a way of slot 0's side and
/// the way that is its image under the half turn.
fn pairs(site: &Site, second: SimVec2) -> Vec<(String, [(SimVec2, SimVec2); 2])> {
    let [start, other] = site.starts;
    assert_eq!(site.turned(start), other, "the starts are images");
    let image = |from: SimVec2, to: SimVec2| (site.turned(from), site.turned(to));
    let mut pairs = vec![
        ("start to start".to_owned(), (start, other)),
        ("start to second field".to_owned(), (start, second)),
        ("second field to start".to_owned(), (second, start)),
        (
            "second field to second field".to_owned(),
            (second, site.turned(second)),
        ),
    ];
    for (i, &tower) in site.towers.iter().enumerate() {
        pairs.push((format!("start to tower {i}"), (start, tower)));
    }
    pairs
        .into_iter()
        .map(|(name, (from, to))| (name, [(from, to), image(from, to)]))
        .collect()
}

/// Walks every pair of `site` on `map` (the site's own map, or a changed copy of it) for both
/// radii.
fn rows(site: &Site, map: &GameMap) -> Result<Vec<Row>, Box<dyn std::error::Error>> {
    let classes = RadiusClasses::from_radii(site.radii)?;
    let mut layer = RouteLayer::new(&Site::walls(map)?, classes, 1, RouteBudget::Unlimited);
    let second = site.second_field()?;
    let mut rows = Vec::new();
    for radius in site.radii {
        let class = RadiusClass::from_terrain_radius(radius)?;
        for (pair, [one, other]) in pairs(site, second) {
            let one = walk(&mut layer, class, one.0, one.1)?;
            let other = walk(&mut layer, class, other.0, other.1)?;
            let (apart, ends_apart) = match (&one, &other) {
                (Some(one), Some(other)) => {
                    let (w, h) = to_f64(site.size);
                    let turned: Vec<_> = other.path.iter().map(|p| (w - p.0, h - p.1)).collect();
                    let ends = to_f64(site.turned(other.end) - one.end);
                    (apart(&one.path, &turned), ends.0.hypot(ends.1))
                }
                _ => ((f64::NAN, (f64::NAN, f64::NAN)), f64::NAN),
            };
            rows.push(Row {
                pair,
                radius: f64::from(radius.to_f32()),
                lengths: [one.map(|w| w.length), other.map(|w| w.length)],
                apart,
                ends_apart,
            });
        }
    }
    Ok(rows)
}

/// On every offered map each way is as long as its image under the half turn, within
/// [`FAIR_CELLS`], for the smallest and the largest ground body.
#[test]
fn both_starts_of_every_offered_map_have_equally_long_ways() -> TestResult {
    let mut unfair = Vec::new();
    for (name, doc) in offered_maps() {
        let site = Site::new(&doc);
        println!(
            "{name}: second field of slot 0 at {:?}",
            to_f64(site.second_field()?)
        );
        for row in rows(&site, &site.map)? {
            println!("{name}: {}", row.line());
            if !row.fair() {
                unfair.push(format!("{name}: {}", row.line()));
            }
        }
    }
    assert!(
        unfair.is_empty(),
        "ways that differ from their image by more than {FAIR_CELLS} cells:\n{}",
        unfair.join("\n")
    );
    Ok(())
}

/// The comparison can fail: a block of rock put on slot 0's way to the other start, a quarter
/// of the way along and on that side only, makes at least one pair of every offered map unfair.
#[test]
fn a_wall_shifted_on_one_side_is_noticed() -> TestResult {
    /// Half the side of the block, cells.
    const HALF: i64 = 4;
    for (name, doc) in offered_maps() {
        let site = Site::new(&doc);
        let class = RadiusClass::from_terrain_radius(site.radii[0])?;
        let classes = RadiusClasses::from_radii(site.radii)?;
        let walls = Site::walls(&site.map)?;
        let mut layer = RouteLayer::new(&walls, classes, 1, RouteBudget::Unlimited);
        let way = walk(&mut layer, class, site.starts[0], site.starts[1])?.expect("a way");
        let (x, y) = way.path[way.path.len() / 4];
        let mut map = site.map.clone();
        for dy in -HALF..=HALF {
            for dx in -HALF..=HALF {
                let cell = (
                    u32::try_from(x as i64 + dx).ok(),
                    u32::try_from(y as i64 + dy).ok(),
                );
                if let (Some(cx), Some(cy)) = cell {
                    if let Ok(cell) = map.cell_mut(cx, cy) {
                        cell.flags = CellFlags::empty();
                    }
                }
            }
        }
        let rows = rows(&site, &map)?;
        let noticed: Vec<String> = rows.iter().filter(|r| !r.fair()).map(Row::line).collect();
        println!("{name}: rock at ({x:.1}, {y:.1}):\n{}", noticed.join("\n"));
        assert!(!noticed.is_empty(), "{name}: the rock went unnoticed");
    }
    Ok(())
}
