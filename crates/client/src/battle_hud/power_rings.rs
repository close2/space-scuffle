//! The power-field rings: where the viewer's power fields reach, while a power user is placed or a
//! unit is warped in.
//!
//! # Responsibility
//! Owns [`PowerRingPool`] and [`update_power_rings`]. While [`CommandMode::Place`] of a structure
//! that needs power or [`CommandMode::WarpIn`] is armed, every active field of the viewer on the
//! network that order needs is outlined by one ring on the ground: a UI decal, as 5.0.14 shows
//! its power fields while a Protoss structure is placed or a unit warped in (plan
//! `2026-12-02-morphs-larva-warpin-power` §7, WP8). A fast field (level 2 and up, where a warp-in
//! takes a third of the time) is drawn in a brighter colour. No other mode shows a ring.
//!
//! # How it fits
//! Reads the fields from [`HudModel::view`](super::model::HudModel)'s `power_fields`, which the
//! simulation derived for the viewer at the latest tick, so the rings show exactly the fields the
//! simulation judges placement and warp-in by, and only the viewer's. Which network an order
//! needs comes from the catalog: a structure's `power_user`, or the warp ability of a selected
//! gate that warps the unit in. The ground under each ring comes from the map's presentation
//! altitude ([`sim_map::SimMap::terrain_altitude_at`]), the surface the placement ghost and the
//! selection rings stand on.
//!
//! # Invariants
//! - Nothing here decides anything: a ring is sight only. Placement and warp-in are judged by the
//!   simulation's admission.
//! - A ring is meshed only when the set of shown fields changes, so a frame on which it does not
//!   allocates nothing and touches no asset.
//! - Ring entities are pooled: one is spawned only when more rings are shown at once than ever
//!   before, and the rest are hidden.
//! - Nothing here names a unit or a structure: every rule reads capabilities.

use bevy::pbr::NotShadowCaster;
use bevy::prelude::*;
use bevy::render::mesh::{Indices, PrimitiveTopology};
use bevy::render::render_asset::RenderAssetUsages;
use sim_core::UnitCatalog;
use sim_map::SimMap;
use sim_types::{EntityId, PowerFieldView, PowerNetworkId, SimScalar, SimVec2};

use super::model::{HudModel, SelectedFact};
use crate::battle_input::command_mode::CommandMode;
use crate::battle_pipeline::session::BattleSession;

/// Line segments around one ring: fine enough to read as a circle at a field's 6.5 to 7 world
/// units on screen, coarse enough to mesh in microseconds.
pub const RING_SEGMENTS: u32 = 96;

/// The ring's width in world units, drawn inward from the field's edge so the outer edge is
/// exactly where coverage ends.
pub const RING_WIDTH: f32 = 0.18;

/// Height above the ground in world units, which keeps the ring out of the terrain surface (the
/// placement ghost's clearance).
const RING_GROUND_CLEARANCE: f32 = 0.08;

/// Linear RGBA of a field that powers (level 1).
const POWERED_COLOR: Color = Color::srgba(0.35, 0.7, 1.0, 0.6);

/// Linear RGBA of a fast field (level 2 and up).
const FAST_COLOR: Color = Color::srgba(0.6, 1.0, 1.0, 0.75);

/// What the armed order needs of a field: its network and the least level that serves it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RingRequest {
    /// The network the order needs.
    pub network: PowerNetworkId,
    /// The least level a field must provide to be shown.
    pub min_level: u8,
}

/// One ring as shown: the field's source, its level and its circle in world units.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShownRing {
    /// The structure providing the field.
    pub source: EntityId,
    /// The highest level the source provides on the network.
    pub level: u8,
    /// The field's centre, world units `[x, y]` (Bevy `x` and `z`).
    pub centre: [f32; 2],
    /// The field's radius, world units.
    pub radius: f32,
}

/// The rings that need power for `mode`, if any: a structure with a `power_user` at its place
/// level, or a warp-in at level 1 on the network of the first selected gate that warps the unit
/// in. `facts` is the selection, as [`HudModel::selected_facts`] gives it.
#[must_use]
pub fn ring_request(
    mode: CommandMode,
    catalog: &UnitCatalog,
    facts: &[SelectedFact],
) -> Option<RingRequest> {
    match mode {
        CommandMode::Place(structure) => {
            let user = catalog.get(structure).ok()?.capabilities.power_user?;
            Some(RingRequest {
                network: user.network,
                min_level: user.place_level,
            })
        }
        CommandMode::WarpIn(product) => facts
            .iter()
            .filter(|fact| !fact.foundation)
            .filter_map(|fact| catalog.get(fact.unit_type).ok())
            .filter_map(|gate| gate.capabilities.warp_train.as_ref())
            .find(|spec| spec.product(product).is_some())
            .map(|spec| RingRequest {
                network: spec.network,
                min_level: 1,
            }),
        CommandMode::Normal
        | CommandMode::AttackMove
        | CommandMode::CastAtPoint(_)
        | CommandMode::CastOnUnit(_)
        | CommandMode::Rally { .. }
        | CommandMode::UnloadAt
        | CommandMode::LoadUnit
        | CommandMode::MergeWith
        | CommandMode::ZoneAtPoint(_) => None,
    }
}

/// Fills `out` with one ring per source of `fields` on the request's network at its least level
/// or above, each at the highest such level its source provides. `fields` is sorted by source,
/// network and level, as `PlayerView::power_fields` is.
pub fn shown_rings(fields: &[PowerFieldView], request: RingRequest, out: &mut Vec<ShownRing>) {
    out.clear();
    for field in fields
        .iter()
        .filter(|field| field.network == request.network && field.level >= request.min_level)
    {
        let ring = ShownRing {
            source: field.source,
            level: field.level,
            centre: field.centre,
            radius: field.radius,
        };
        match out.last_mut() {
            // A source's fields of one network come in ascending level: the last one wins.
            Some(last) if last.source == field.source => *last = ring,
            _ => out.push(ring),
        }
    }
}

/// Writes the ground ring of `ring` into `mesh`: a band [`RING_WIDTH`] wide inside the field's
/// edge, [`RING_SEGMENTS`] quads around, each vertex lifted onto the ground under it by
/// `altitude(x, z)` plus a clearance, so the ring follows ramps and cliffs. World units, Bevy
/// axes (`y` up).
pub fn mesh_ring(ring: &ShownRing, altitude: impl Fn(f32, f32) -> f32, mesh: &mut Mesh) {
    let outer = ring.radius.max(RING_WIDTH);
    let inner = outer - RING_WIDTH;
    let capacity = (RING_SEGMENTS as usize + 1) * 2;
    let mut positions = Vec::with_capacity(capacity);
    let mut indices = Vec::with_capacity(RING_SEGMENTS as usize * 6);
    for step in 0..=RING_SEGMENTS {
        #[expect(
            clippy::cast_precision_loss,
            reason = "a segment index is below a hundred"
        )]
        let angle = std::f32::consts::TAU * step as f32 / RING_SEGMENTS as f32;
        let (sin, cos) = angle.sin_cos();
        for radius in [outer, inner] {
            let x = ring.centre[0] + cos * radius;
            let z = ring.centre[1] + sin * radius;
            positions.push([x, altitude(x, z) + RING_GROUND_CLEARANCE, z]);
        }
    }
    for step in 0..RING_SEGMENTS {
        let (outer_here, inner_here) = (step * 2, step * 2 + 1);
        let (outer_next, inner_next) = (outer_here + 2, inner_here + 2);
        indices.extend_from_slice(&[
            outer_here, inner_here, outer_next, inner_here, inner_next, outer_next,
        ]);
    }
    let normals = vec![[0.0, 1.0, 0.0]; positions.len()];
    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
    mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, normals);
    mesh.insert_indices(Indices::U32(indices));
}

/// The presentation altitude of the map at Bevy world point `(x, z)`.
fn ground_at(map: &SimMap, x: f32, z: f32) -> f32 {
    map.terrain_altitude_at(SimVec2::new(
        SimScalar::from_f32_lossy(x),
        SimScalar::from_f32_lossy(z),
    ))
}

/// Marks a pooled ring entity.
#[derive(Component, Debug)]
#[require(NotShadowCaster)]
pub struct PowerRing;

/// The pooled rings and what they show.
#[derive(Resource, Debug, Default)]
pub struct PowerRingPool {
    /// Pooled ring entities, each with its own mesh, in the order they were spawned.
    rings: Vec<(Entity, Handle<Mesh>)>,
    /// What is shown: the first `shown.len()` pooled rings, in this order.
    shown: Vec<ShownRing>,
    /// Scratch for the rings wanted this frame.
    wanted: Vec<ShownRing>,
    /// The two ring materials, made on first use.
    materials: Option<(Handle<StandardMaterial>, Handle<StandardMaterial>)>,
    /// How many times a ring was meshed, the evidence that an unchanged frame meshes nothing.
    meshed: u64,
}

impl PowerRingPool {
    /// The rings on show now, in pool order.
    #[must_use]
    pub fn shown(&self) -> &[ShownRing] {
        &self.shown
    }

    /// How many times a ring was meshed since the pool was made.
    #[must_use]
    pub const fn meshed(&self) -> u64 {
        self.meshed
    }
}

/// Shows the viewer's power fields that the armed order needs, as rings on the ground, and hides
/// them otherwise.
#[expect(
    clippy::needless_pass_by_value,
    clippy::too_many_arguments,
    reason = "Bevy passes system parameters by value, one per resource the system touches"
)]
pub fn update_power_rings(
    mode: Res<'_, CommandMode>,
    model: Res<'_, HudModel>,
    session: Res<'_, BattleSession>,
    mut pool: ResMut<'_, PowerRingPool>,
    mut commands: Commands<'_, '_>,
    mut meshes: ResMut<'_, Assets<Mesh>>,
    mut materials: ResMut<'_, Assets<StandardMaterial>>,
    mut rings: Query<
        '_,
        '_,
        (&mut Visibility, &mut MeshMaterial3d<StandardMaterial>),
        With<PowerRing>,
    >,
) {
    let pool = &mut *pool;
    let world = session.world();
    let request =
        world.and_then(|world| ring_request(*mode, &world.catalog, model.selected_facts()));
    match (request, world) {
        (Some(request), Some(_)) => {
            shown_rings(&model.view.power_fields, request, &mut pool.wanted);
        }
        _ => pool.wanted.clear(),
    }
    if pool.wanted == pool.shown {
        return;
    }
    let (powered, fast) = pool
        .materials
        .get_or_insert_with(|| {
            let mut material = |base_color| {
                materials.add(StandardMaterial {
                    base_color,
                    unlit: true,
                    alpha_mode: AlphaMode::Blend,
                    cull_mode: None,
                    ..default()
                })
            };
            (material(POWERED_COLOR), material(FAST_COLOR))
        })
        .clone();
    for (index, ring) in pool.wanted.iter().enumerate() {
        let wanted = if ring.level >= 2 { &fast } else { &powered };
        if index == pool.rings.len() {
            // The ring's own mesh is meshed below; a new entity starts shown with its material.
            let mesh = meshes.add(Mesh::new(
                PrimitiveTopology::TriangleList,
                RenderAssetUsages::default(),
            ));
            let entity = commands
                .spawn((
                    PowerRing,
                    Mesh3d(mesh.clone()),
                    MeshMaterial3d(wanted.clone()),
                    Transform::default(),
                    Visibility::Inherited,
                ))
                .id();
            pool.rings.push((entity, mesh));
        }
        let (entity, mesh) = &pool.rings[index];
        if pool.shown.get(index) != Some(ring) {
            if let (Some(mesh), Some(world)) = (meshes.get_mut(mesh), world) {
                mesh_ring(ring, |x, z| ground_at(&world.map, x, z), mesh);
                pool.meshed += 1;
            }
        }
        if let Ok((mut visibility, mut material)) = rings.get_mut(*entity) {
            *visibility = Visibility::Inherited;
            if material.0 != *wanted {
                material.0 = wanted.clone();
            }
        }
    }
    for (entity, _) in pool.rings.iter().skip(pool.wanted.len()) {
        if let Ok((mut visibility, _)) = rings.get_mut(*entity) {
            *visibility = Visibility::Hidden;
        }
    }
    std::mem::swap(&mut pool.shown, &mut pool.wanted);
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim_core::{SimWorld, UnitArchetype};
    use sim_map::{CliffLevel, GameMap, MapCell};
    use sim_types::{PlayerId, ShapeKind, Tick, TickBundle, UnitTypeId};

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    const ME: PlayerId = PlayerId(0);

    fn flat_world() -> Result<SimWorld, Box<dyn std::error::Error>> {
        let map = GameMap::new(64, 64, MapCell::default_ground(CliffLevel(0)))?;
        Ok(sim_fixtures::world(map, 31))
    }

    fn structure_where(
        world: &SimWorld,
        wanted: impl Fn(&UnitArchetype) -> bool,
    ) -> Result<UnitTypeId, Box<dyn std::error::Error>> {
        Ok(world
            .catalog
            .archetypes()
            .find(|a| matches!(a.shape, ShapeKind::BuildingDome { .. }) && wanted(a))
            .ok_or("the catalog has no such structure")?
            .unit_type_id)
    }

    /// A power user and the structure whose plain field powers its network.
    fn user_and_source(
        world: &SimWorld,
    ) -> Result<(UnitTypeId, UnitTypeId, PowerNetworkId), Box<dyn std::error::Error>> {
        let user = structure_where(world, |a| a.capabilities.power_user.is_some())?;
        let network = world
            .catalog
            .get(user)?
            .capabilities
            .power_user
            .ok_or("a power user")?
            .network;
        let source = structure_where(world, |a| {
            a.capabilities
                .power_sources
                .iter()
                .any(|spec| spec.network == network && spec.requires.is_none())
        })?;
        Ok((user, source, network))
    }

    fn field(source: u32, network: u8, level: u8, x: f32) -> PowerFieldView {
        PowerFieldView {
            source: EntityId(source),
            network: PowerNetworkId(network),
            level,
            centre: [x, 4.0],
            radius: 6.5,
        }
    }

    /// Plan `2026-12-02-morphs-larva-warpin-power` WP8: a power user's placement asks for its
    /// network at its place level, a warp-in for the selected gate's network at level 1, and no
    /// other mode asks for rings.
    #[test]
    fn only_a_power_user_placement_or_a_warp_in_asks_for_rings() -> TestResult {
        let world = flat_world()?;
        let (user, _, network) = user_and_source(&world)?;
        let place_level = world
            .catalog
            .get(user)?
            .capabilities
            .power_user
            .ok_or("a power user")?
            .place_level;
        assert_eq!(
            ring_request(CommandMode::Place(user), &world.catalog, &[]),
            Some(RingRequest {
                network,
                min_level: place_level
            })
        );
        let unpowered = structure_where(&world, |a| a.capabilities.power_user.is_none())?;
        assert_eq!(
            ring_request(CommandMode::Place(unpowered), &world.catalog, &[]),
            None
        );
        let gate = structure_where(&world, |a| a.capabilities.warp_train.is_some())?;
        let spec = world
            .catalog
            .get(gate)?
            .capabilities
            .warp_train
            .clone()
            .ok_or("a warp ability")?;
        let product = spec.products.first().ok_or("a product")?.unit;
        let fact = |foundation| SelectedFact {
            id: EntityId(9),
            unit_type: gate,
            foundation,
            build_progress: 0.0,
            paused: false,
            stance_cannot_move: false,
        };
        assert_eq!(
            ring_request(CommandMode::WarpIn(product), &world.catalog, &[fact(false)]),
            Some(RingRequest {
                network: spec.network,
                min_level: 1
            })
        );
        assert_eq!(
            ring_request(CommandMode::WarpIn(product), &world.catalog, &[fact(true)]),
            None,
            "a gate still being built warps nothing"
        );
        for mode in [
            CommandMode::Normal,
            CommandMode::AttackMove,
            CommandMode::Rally { slot: 0 },
        ] {
            assert_eq!(ring_request(mode, &world.catalog, &[fact(false)]), None);
        }
        Ok(())
    }

    /// Plan WP8: one ring per source on the requested network at the least level or above,
    /// at the highest level the source gives.
    #[test]
    fn shown_rings_keep_one_ring_per_source_at_its_highest_level() {
        let fields = [
            field(3, 0, 1, 10.0),
            field(3, 0, 2, 10.0),
            field(3, 1, 2, 10.0),
            field(5, 0, 1, 30.0),
            field(7, 1, 1, 50.0),
        ];
        let mut out = Vec::new();
        let request = |min_level| RingRequest {
            network: PowerNetworkId(0),
            min_level,
        };
        shown_rings(&fields, request(1), &mut out);
        let rings: Vec<(u32, u8)> = out.iter().map(|r| (r.source.0, r.level)).collect();
        assert_eq!(rings, vec![(3, 2), (5, 1)]);
        shown_rings(&fields, request(2), &mut out);
        let rings: Vec<(u32, u8)> = out.iter().map(|r| (r.source.0, r.level)).collect();
        assert_eq!(rings, vec![(3, 2)], "a level-1 field is below the request");
    }

    /// Plan WP8: the band's outer edge lies on the field's edge, its inner edge one width
    /// inside, and every vertex stands on the ground under it.
    #[test]
    fn a_ring_follows_the_field_edge_and_the_ground() -> TestResult {
        let ring = ShownRing {
            source: EntityId(1),
            level: 1,
            centre: [10.0, 20.0],
            radius: 6.5,
        };
        let mut mesh = Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::default(),
        );
        mesh_ring(&ring, |x, _| if x > 10.0 { 2.0 } else { 0.0 }, &mut mesh);
        let Some(bevy::render::mesh::VertexAttributeValues::Float32x3(positions)) =
            mesh.attribute(Mesh::ATTRIBUTE_POSITION)
        else {
            return Err("the ring has no positions".into());
        };
        assert_eq!(positions.len(), (RING_SEGMENTS as usize + 1) * 2);
        for (index, [x, y, z]) in positions.iter().enumerate() {
            let distance = (x - 10.0).hypot(z - 20.0);
            let edge = if index % 2 == 0 {
                6.5
            } else {
                6.5 - RING_WIDTH
            };
            assert!(
                (distance - edge).abs() < 1e-4,
                "vertex {index} at {distance}"
            );
            let ground = if *x > 10.0 { 2.0 } else { 0.0 };
            assert!((y - ground - RING_GROUND_CLEARANCE).abs() < 1e-6);
        }
        assert_eq!(
            mesh.indices().map(Indices::len),
            Some(RING_SEGMENTS as usize * 6)
        );
        Ok(())
    }

    fn step(world: &mut SimWorld) {
        let tick = world.current_tick + 1;
        world.step(&TickBundle {
            tick: Tick(tick),
            commands: Vec::new(),
            state_checksum: None,
        });
    }

    fn app(world: SimWorld, mode: CommandMode) -> App {
        let mut model = HudModel::default();
        world.write_player_view(ME, &mut model.view);
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default()))
            .init_asset::<Mesh>()
            .init_asset::<StandardMaterial>()
            .insert_resource(BattleSession::default().with_world(world))
            .insert_resource(model)
            .insert_resource(mode)
            .init_resource::<PowerRingPool>()
            .add_systems(Update, update_power_rings);
        app
    }

    fn visible_rings(app: &mut App) -> usize {
        app.world_mut()
            .query_filtered::<&Visibility, With<PowerRing>>()
            .iter(app.world())
            .filter(|visibility| **visibility != Visibility::Hidden)
            .count()
    }

    /// Plan WP8: placing a power user shows one ring per field of the viewer's, not the
    /// enemy's; an unchanged frame meshes nothing; leaving the mode hides them all.
    #[test]
    fn placing_a_power_user_rings_the_viewers_fields_only() -> TestResult {
        let mut world = flat_world()?;
        let (user, source, _) = user_and_source(&world)?;
        world.spawn_structure(source, ME, 10, 10)?;
        world.spawn_structure(source, ME, 30, 30)?;
        world.spawn_structure(source, PlayerId(1), 50, 50)?;
        step(&mut world);
        let mut app = app(world, CommandMode::Place(user));
        app.update();
        app.update();
        assert_eq!(visible_rings(&mut app), 2, "the viewer's two fields");
        let pool = app.world().resource::<PowerRingPool>();
        assert_eq!(pool.shown().len(), 2);
        assert_eq!(pool.meshed(), 2, "meshed once each");
        app.update();
        assert_eq!(
            app.world().resource::<PowerRingPool>().meshed(),
            2,
            "an unchanged frame meshes nothing"
        );
        *app.world_mut().resource_mut::<CommandMode>() = CommandMode::Normal;
        app.update();
        assert_eq!(visible_rings(&mut app), 0);
        assert_eq!(app.world().resource::<PowerRingPool>().shown(), []);
        *app.world_mut().resource_mut::<CommandMode>() = CommandMode::Place(user);
        app.update();
        assert_eq!(visible_rings(&mut app), 2, "the pool is reused");
        assert_eq!(
            app.world_mut()
                .query_filtered::<(), With<PowerRing>>()
                .iter(app.world())
                .count(),
            2,
            "no ring entity was spawned again"
        );
        Ok(())
    }
}
