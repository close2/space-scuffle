//! Characterisation tests for the editor's single-cell entity placement under symmetry.
//!
//! # Responsibility
//! Pins the exact [`EditCommand`] that [`place_entity_command`] builds for minerals, gas geysers
//! and watchtowers: the entity kind and payload, the document's next entity ID for the primary,
//! the following ID for its mirror, and the mirrored cell. Phase 9 (WP6, 9.2) split the function
//! into one helper per entity family; these tests keep that refactor honest.
//!
//! # Invariants checked
//! 1. Without symmetry exactly one entity is added, with [`MapDocument::next_entity_id`].
//! 2. Under symmetry the mirror is added with the next ID after the primary, at the mirrored cell.
//! 3. A cell that mirrors onto itself (on the symmetry axis) is placed once.
//!
//! Start locations are covered by `editor_core_tests.rs`.

#![allow(clippy::expect_used, clippy::panic)]

use client::editor::commands::{EditCommand, MapEntity};
use client::editor::symmetry::SymmetryMode;
use client::editor::tools::{
    place_entity_command, EntityToolKind, DEFAULT_GAS_AMOUNT, DEFAULT_MINERAL_AMOUNT,
    DEFAULT_WATCHTOWER_CAPTURE_RADIUS_TENTHS, DEFAULT_WATCHTOWER_REVEAL_RADIUS_TENTHS,
};
use sim_map::grid::ResourceKind;
use sim_map::map_format::{MapDocument, MapEntityId, MapMetadata, MapResource, MapWatchtower};

/// A blank document of `width × height` cells with no entities, so its next entity ID is 1.
fn blank_document(width: u32, height: u32) -> MapDocument {
    let metadata = MapMetadata {
        title: "Placement Test Map".to_string(),
        author: "Editor Placement Tests".to_string(),
        description: "Fixture map for entity placement characterisation".to_string(),
        theme: "orbital_foundry".to_string(),
    };
    MapDocument::new_blank(width, height, metadata).expect("invariant: valid fixture dimensions")
}

/// The entity `kind` would place with ID `id` at `cell`.
fn expected_entity(kind: EntityToolKind, id: u32, cell: (u32, u32)) -> MapEntity {
    let id = MapEntityId(id);
    match kind {
        EntityToolKind::Mineral => MapEntity::Resource(MapResource {
            id,
            kind: ResourceKind::Mineral,
            cell,
            amount: DEFAULT_MINERAL_AMOUNT,
        }),
        EntityToolKind::Gas => MapEntity::Resource(MapResource {
            id,
            kind: ResourceKind::Gas,
            cell,
            amount: DEFAULT_GAS_AMOUNT,
        }),
        EntityToolKind::Watchtower => MapEntity::Watchtower(MapWatchtower {
            id,
            cell,
            capture_radius_tenths: DEFAULT_WATCHTOWER_CAPTURE_RADIUS_TENTHS,
            reveal_radius_tenths: DEFAULT_WATCHTOWER_REVEAL_RADIUS_TENTHS,
        }),
        EntityToolKind::StartLocation { .. } => {
            panic!("start locations are not single-cell entities")
        }
    }
}

const SINGLE_CELL_KINDS: [EntityToolKind; 3] = [
    EntityToolKind::Mineral,
    EntityToolKind::Gas,
    EntityToolKind::Watchtower,
];

#[test]
fn without_symmetry_one_entity_is_added_with_the_next_id() {
    let doc = blank_document(16, 16);
    for kind in SINGLE_CELL_KINDS {
        let command = place_entity_command(
            &doc,
            kind,
            (3, 4),
            SymmetryMode::None,
            &sim_map::ResourceFootprints::NONE,
        );
        assert_eq!(
            command,
            EditCommand::AddEntities {
                entities: vec![expected_entity(kind, 1, (3, 4))],
            },
            "{kind:?}"
        );
    }
}

#[test]
fn under_symmetry_the_mirror_takes_the_following_id_and_the_mirrored_cell() {
    let doc = blank_document(16, 16);
    for (symmetry, mirrored) in [
        (SymmetryMode::MirrorX, (12, 4)),
        (SymmetryMode::MirrorY, (3, 11)),
        (SymmetryMode::Rotate180, (12, 11)),
    ] {
        for kind in SINGLE_CELL_KINDS {
            let command = place_entity_command(
                &doc,
                kind,
                (3, 4),
                symmetry,
                &sim_map::ResourceFootprints::NONE,
            );
            assert_eq!(
                command,
                EditCommand::AddEntities {
                    entities: vec![
                        expected_entity(kind, 1, (3, 4)),
                        expected_entity(kind, 2, mirrored),
                    ],
                },
                "{kind:?} under {symmetry:?}"
            );
        }
    }
}

#[test]
fn a_cell_on_the_symmetry_axis_is_placed_once() {
    // On a 17-wide map (odd, so it has a centre column), column 8 mirrors onto itself under
    // MirrorX.
    let doc = blank_document(17, 17);
    for kind in SINGLE_CELL_KINDS {
        let command = place_entity_command(
            &doc,
            kind,
            (8, 3),
            SymmetryMode::MirrorX,
            &sim_map::ResourceFootprints::NONE,
        );
        assert_eq!(
            command,
            EditCommand::AddEntities {
                entities: vec![expected_entity(kind, 1, (8, 3))],
            },
            "{kind:?}"
        );
    }
}

/// Decor tool (plan `docs/plans/2026-12-16-map-look.md` WP6, T-8): a placement the shared
/// validation refuses is refused in the editor with its reason, and the file is unchanged.
/// Looks are chosen by class from the shipped catalog, never by slug (check C5).
#[test]
fn a_decor_placement_that_validation_refuses_is_refused_with_its_reason() {
    use asset_baker::doodads::decor::DecorError;
    use asset_baker::doodads::site::DecorSite;
    use asset_baker::doodads::{DoodadCatalog, LookKind, SpriteClass};
    use client::editor::decor::{
        empty_decor, move_decor_command, place_decor_command, DecorContext,
    };

    let assets = client::resolve_assets_dir();
    let catalog = DoodadCatalog::load_from_assets(&assets).expect("the catalog loads");
    let doc = blank_document(24, 24);
    let theme = catalog
        .theme(&doc.metadata.theme)
        .expect("the theme has doodads");
    let site = DecorSite::from_document(&doc);
    let ctx = DecorContext {
        theme_slug: &doc.metadata.theme,
        theme,
        site: &site,
    };
    let of_class = |class: SpriteClass| {
        theme
            .looks
            .iter()
            .find(|look| matches!(look.kind, LookKind::Sprite { class: c, .. } if c == class))
            .map(|look| look.slug.clone())
            .expect("a look of the class")
    };
    let file = empty_decor(&doc.metadata.theme);
    let centre = (12 * 64 + 32, 12 * 64 + 32);

    // A tall look on open walkable ground (Q0233 default).
    let tall = place_decor_command(&file, &ctx, &of_class(SpriteClass::Tall), centre, 0, 100);
    assert!(
        matches!(
            tall,
            Err(DecorError::TallOnOpenGround {
                index: 0,
                x: 12,
                y: 12,
                ..
            })
        ),
        "{tall:?}"
    );
    let message = tall.expect_err("refused").to_string();
    assert!(message.contains("open, walkable"), "{message}");

    // A look the catalog lacks, an anchor outside the map, a scale beyond the radius limit.
    let unknown = place_decor_command(&file, &ctx, "no_such_look_anywhere", centre, 0, 100);
    assert!(
        matches!(unknown, Err(DecorError::UnknownLook { index: 0, .. })),
        "{unknown:?}"
    );
    let small = of_class(SpriteClass::Small);
    let outside = place_decor_command(&file, &ctx, &small, (-5, 40), 0, 100);
    assert!(
        matches!(outside, Err(DecorError::OutsideMap { .. })),
        "{outside:?}"
    );
    let huge = place_decor_command(&file, &ctx, &small, centre, 0, u16::MAX);
    assert!(
        matches!(huge, Err(DecorError::SpriteScale { .. })),
        "{huge:?}"
    );

    // A valid placement, then a move the rules refuse: the file stays as it was.
    let command = place_decor_command(&file, &ctx, &small, centre, 0, 100).expect("valid");
    let mut placed = file.clone();
    command.apply(&mut placed);
    let moved = move_decor_command(&placed, &ctx, 0, (24 * 64 + 10, 40));
    assert!(
        matches!(moved, Err(DecorError::OutsideMap { .. })),
        "{moved:?}"
    );
    assert_eq!(placed.placements.len(), 1);
}
