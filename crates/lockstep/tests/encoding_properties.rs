//! Property tests of the command encoding, over every kind of order.
//!
//! # Responsibility
//! Any command a player can give survives the round trip in one canonical form, and no input
//! makes the decoder panic or accept what it would not itself write.

use lockstep::{decode_command, encode_command, WireError};
use proptest::prelude::*;
use sim_types::{
    AutocastKey, EntityId, FollowKind, ModeDirection, PlayerCommand, PlayerId, RallyTarget,
    ResourceNodeId, SimScalar, SimVec2, UnitOrder, UnitTypeId,
};

fn entity() -> impl Strategy<Value = EntityId> {
    any::<u32>().prop_map(EntityId)
}

fn kind() -> impl Strategy<Value = UnitTypeId> {
    any::<u16>().prop_map(UnitTypeId)
}

fn point() -> impl Strategy<Value = SimVec2> {
    let raw = || any::<i64>().prop_map(SimScalar::from_raw);
    (raw(), raw()).prop_map(|(x, y)| SimVec2::new(x, y))
}

fn rally() -> impl Strategy<Value = RallyTarget> {
    prop_oneof![
        point().prop_map(RallyTarget::Point),
        entity().prop_map(RallyTarget::Unit),
        any::<u32>().prop_map(|node| RallyTarget::Node(ResourceNodeId(node))),
    ]
}

fn autocast() -> impl Strategy<Value = AutocastKey> {
    prop_oneof![
        Just(AutocastKey::AttackDash),
        kind().prop_map(|into| AutocastKey::Morph { into }),
        Just(AutocastKey::AcquireExcluded),
        any::<u8>().prop_map(|mode| AutocastKey::LeaveMode { mode }),
        (kind(), any::<u8>()).prop_map(|(holder, index)| AutocastKey::Ability { holder, index }),
    ]
}

fn bare_order() -> impl Strategy<Value = UnitOrder> {
    prop_oneof![
        Just(UnitOrder::Idle),
        Just(UnitOrder::HoldPosition),
        Just(UnitOrder::Stop),
        Just(UnitOrder::UseStim),
        Just(UnitOrder::ReturnCargo),
        Just(UnitOrder::CancelConstruction),
        Just(UnitOrder::UnloadAll),
        Just(UnitOrder::LoadAll),
        Just(UnitOrder::HangarBuild),
        Just(UnitOrder::HangarCancelLast),
        Just(UnitOrder::CancelMorph),
        Just(UnitOrder::CancelChannel),
        Just(UnitOrder::Surrender),
    ]
}

fn simple_order() -> impl Strategy<Value = UnitOrder> {
    prop_oneof![
        point().prop_map(|target| UnitOrder::Move { target }),
        point().prop_map(|target| UnitOrder::AttackMove { target }),
        point().prop_map(|target| UnitOrder::UnloadAt { target }),
        entity().prop_map(UnitOrder::attack),
        entity().prop_map(|foundation| UnitOrder::Construct { foundation }),
        entity().prop_map(|carrier| UnitOrder::Load { carrier }),
        entity().prop_map(|passenger| UnitOrder::LoadUnit { passenger }),
        kind().prop_map(|unit_type| UnitOrder::Produce { unit_type }),
        kind().prop_map(|into| UnitOrder::Morph { into }),
        any::<u32>().prop_map(|node| UnitOrder::Harvest {
            target: ResourceNodeId(node)
        }),
        any::<u32>().prop_map(|upgrade| UnitOrder::Research { upgrade }),
        any::<u32>().prop_map(|job_index| UnitOrder::CancelProduction { job_index }),
        any::<bool>().prop_map(|enabled| UnitOrder::SetHangarAutoBuild { enabled }),
        any::<bool>().prop_map(|on| UnitOrder::SetCreepGeneration { on }),
    ]
}

fn compound_order() -> impl Strategy<Value = UnitOrder> {
    let direction = prop_oneof![Just(ModeDirection::Enter), Just(ModeDirection::Leave)];
    let follow = prop_oneof![Just(FollowKind::Move), Just(FollowKind::AcquireMove)];
    let place = proptest::option::of(point());
    prop_oneof![
        (kind(), any::<u32>(), any::<u32>()).prop_map(|(structure_type, cell_x, cell_y)| {
            UnitOrder::Build {
                structure_type,
                cell_x,
                cell_y,
            }
        }),
        (any::<u8>(), place, proptest::option::of(entity())).prop_map(
            |(ability_index, target_pos, target_entity)| UnitOrder::CastAbility {
                ability_index,
                target_pos,
                target_entity,
            }
        ),
        (any::<u8>(), direction, proptest::option::of(point())).prop_map(
            |(ability_index, direction, target)| UnitOrder::SwitchMode {
                ability_index,
                direction,
                target,
            }
        ),
        (rally(), any::<Option<u8>>())
            .prop_map(|(target, slot)| UnitOrder::SetRally { target, slot }),
        (entity(), follow).prop_map(|(target, kind)| UnitOrder::Follow { target, kind }),
        (autocast(), any::<bool>())
            .prop_map(|(ability, on)| UnitOrder::SetAutocast { ability, on }),
        (kind(), point()).prop_map(|(product, point)| UnitOrder::WarpIn { product, point }),
        proptest::option::of(entity()).prop_map(|partner| UnitOrder::Merge { partner }),
    ]
}

prop_compose! {
    fn command()(
        entities in proptest::collection::vec(entity(), 0..40),
        order in prop_oneof![bare_order(), simple_order(), compound_order()],
        queue in any::<bool>(),
        player in 0_u8..8,
    ) -> PlayerCommand {
        PlayerCommand { player_id: PlayerId(player), entities, order, queue }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(4_000))]

    #[test]
    fn a_command_survives_the_round_trip(command in command(), tail in any::<[u8; 3]>()) {
        let mut bytes = Vec::new();
        prop_assert_eq!(encode_command(&command, &mut bytes), Ok(()));
        let length = bytes.len();
        bytes.extend(tail);
        let (decoded, rest) = decode_command(&bytes, command.player_id)
            .map_err(|error| TestCaseError::fail(error.to_string()))?;
        prop_assert_eq!(decoded, command);
        prop_assert_eq!(rest, tail);
        // Every shorter input asks for more, which is what lets a stream arrive in pieces.
        for end in 0..length {
            prop_assert_eq!(decode_command(&bytes[..end], PlayerId(0)), Err(WireError::Truncated));
        }
    }

    #[test]
    fn any_bytes_are_refused_or_canonical(bytes in proptest::collection::vec(any::<u8>(), 0..64)) {
        if let Ok((command, rest)) = decode_command(&bytes, PlayerId(0)) {
            let mut again = Vec::new();
            prop_assert_eq!(encode_command(&command, &mut again), Ok(()));
            prop_assert_eq!(&again[..], &bytes[..bytes.len() - rest.len()]);
        }
    }
}
