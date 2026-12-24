//! A player's command on the wire.
//!
//! # Responsibility
//! [`encode_command`] and [`decode_command`]: one tag byte per kind of order, then its fields.
//!
//! # How it fits
//! `stream` writes a turn as a count and its commands. The player is not written: a command
//! belongs to the player whose stream carries it, so a peer has no way to name another.
//!
//! # Invariants
//! - Decoding an encoded command gives the same command, and a decoded command encodes to the same
//!   bytes.
//! - The order of the recipients is kept, because the simulation may read it. Each is written as
//!   its difference from the one before, which takes one byte for most of a sorted selection.
//! - Only an order a player can give has an encoding: an automatically acquired attack has none.
//! - A decoded command is well formed, not legal. Whether its units exist, belong to the player
//!   and can do it is the simulation's to judge, on both machines alike.
//! - The match over [`UnitOrder`] is exhaustive, so a new order does not compile before it has a
//!   tag. Tags are never reused; a changed encoding raises `PROTOCOL_VERSION`.

use crate::wire::{Reader, WireError, Writer};
use sim_types::{
    AttackOrigin, AutocastKey, EntityId, FollowKind, ModeDirection, PlayerCommand, PlayerId,
    RallyTarget, ResourceNodeId, SimScalar, SimVec2, UnitOrder, UnitTypeId,
};

/// Most units one command may name. A player's whole supply of the smallest unit is 400.
pub const MAX_ENTITIES_PER_COMMAND: usize = 512;

/// Why a command cannot be sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum CommandError {
    /// More than [`MAX_ENTITIES_PER_COMMAND`] recipients.
    #[error("a command names {0} units, more than {MAX_ENTITIES_PER_COMMAND}")]
    TooManyEntities(usize),
    /// An attack marked as chosen by automatic targeting, which only the simulation may issue.
    #[error("an automatically acquired attack is not a player's order")]
    AcquiredAttack,
}

/// Appends the encoding of `command`, without its player, to `bytes`.
///
/// # Errors
/// Refuses a command that has no encoding; `bytes` is unchanged then.
pub fn encode_command(command: &PlayerCommand, bytes: &mut Vec<u8>) -> Result<(), CommandError> {
    check_command(command)?;
    // In place, so that a caller that records every command allocates only to grow its buffer.
    let mut writer = Writer::appending(std::mem::take(bytes));
    write_command(&mut writer, command);
    *bytes = writer.into_bytes();
    Ok(())
}

/// Reads one command from the front of `bytes`, issued by `player`, and returns it with what
/// follows it.
///
/// # Errors
/// [`WireError::Truncated`] when `bytes` ends early, or the first malformed field.
pub fn decode_command(bytes: &[u8], player: PlayerId) -> Result<(PlayerCommand, &[u8]), WireError> {
    let mut reader = Reader::new(bytes);
    let command = read_command(&mut reader, player)?;
    Ok((command, reader.rest()))
}

/// Whether `command` has an encoding.
pub(crate) fn check_command(command: &PlayerCommand) -> Result<(), CommandError> {
    if command.entities.len() > MAX_ENTITIES_PER_COMMAND {
        return Err(CommandError::TooManyEntities(command.entities.len()));
    }
    match command.order {
        UnitOrder::AttackTarget {
            origin: AttackOrigin::Acquired,
            ..
        } => Err(CommandError::AcquiredAttack),
        _ => Ok(()),
    }
}

/// Writes a command that passed [`check_command`].
pub(crate) fn write_command(writer: &mut Writer, command: &PlayerCommand) {
    writer.flag(command.queue);
    writer.unsigned(command.entities.len() as u64);
    let mut previous = 0_i64;
    for id in &command.entities {
        let id = i64::from(id.0);
        writer.signed(id - previous);
        previous = id;
    }
    write_order(writer, &command.order);
}

pub(crate) fn read_command(
    reader: &mut Reader<'_>,
    player: PlayerId,
) -> Result<PlayerCommand, WireError> {
    const WHAT: &str = "a command's unit";
    let queue = reader.flag()?;
    let count = reader.count(MAX_ENTITIES_PER_COMMAND, "a command's unit count")?;
    // Every recipient takes at least a byte, so a short input cannot reserve for a long list.
    let mut entities = Vec::with_capacity(count.min(reader.rest().len()));
    let mut previous = 0_i64;
    for _ in 0..count {
        let id = previous
            .checked_add(reader.signed()?)
            .ok_or(WireError::OutOfRange(WHAT))?;
        entities.push(EntityId(
            u32::try_from(id).map_err(|_| WireError::OutOfRange(WHAT))?,
        ));
        previous = id;
    }
    Ok(PlayerCommand {
        player_id: player,
        entities,
        order: read_order(reader)?,
        queue,
    })
}

/// The tag of `order`'s kind.
const fn tag_of(order: &UnitOrder) -> u8 {
    match order {
        UnitOrder::Idle => 0,
        UnitOrder::Move { .. } => 1,
        UnitOrder::AttackMove { .. } => 2,
        UnitOrder::AttackTarget { .. } => 3,
        UnitOrder::HoldPosition => 4,
        UnitOrder::Stop => 5,
        UnitOrder::UseStim => 6,
        UnitOrder::Produce { .. } => 7,
        UnitOrder::Harvest { .. } => 8,
        UnitOrder::ReturnCargo => 9,
        UnitOrder::Build { .. } => 10,
        UnitOrder::Construct { .. } => 11,
        UnitOrder::CastAbility { .. } => 12,
        UnitOrder::SwitchMode { .. } => 13,
        UnitOrder::CancelConstruction => 14,
        UnitOrder::Research { .. } => 15,
        UnitOrder::CancelProduction { .. } => 16,
        UnitOrder::Load { .. } => 17,
        UnitOrder::UnloadAll => 18,
        UnitOrder::UnloadAt { .. } => 19,
        UnitOrder::LoadAll => 20,
        UnitOrder::SetRally { .. } => 21,
        UnitOrder::Follow { .. } => 22,
        UnitOrder::HangarBuild => 23,
        UnitOrder::HangarCancelLast => 24,
        UnitOrder::SetHangarAutoBuild { .. } => 25,
        UnitOrder::LoadUnit { .. } => 26,
        UnitOrder::SetCreepGeneration { .. } => 27,
        UnitOrder::Morph { .. } => 28,
        UnitOrder::CancelMorph => 29,
        UnitOrder::SetAutocast { .. } => 30,
        UnitOrder::WarpIn { .. } => 31,
        UnitOrder::CancelChannel => 32,
        UnitOrder::Merge { .. } => 33,
        UnitOrder::Surrender => 34,
    }
}

fn write_order(writer: &mut Writer, order: &UnitOrder) {
    writer.byte(tag_of(order));
    match order {
        UnitOrder::Idle
        | UnitOrder::HoldPosition
        | UnitOrder::Stop
        | UnitOrder::UseStim
        | UnitOrder::ReturnCargo
        | UnitOrder::CancelConstruction
        | UnitOrder::UnloadAll
        | UnitOrder::LoadAll
        | UnitOrder::HangarBuild
        | UnitOrder::HangarCancelLast
        | UnitOrder::CancelMorph
        | UnitOrder::CancelChannel
        | UnitOrder::Surrender => {}
        UnitOrder::Move { target }
        | UnitOrder::AttackMove { target }
        | UnitOrder::UnloadAt { target } => write_point(writer, *target),
        // The origin is not written: `check_command` admits only `Explicit`.
        UnitOrder::AttackTarget { target: unit, .. }
        | UnitOrder::Construct { foundation: unit }
        | UnitOrder::Load { carrier: unit }
        | UnitOrder::LoadUnit { passenger: unit } => write_entity(writer, *unit),
        UnitOrder::Produce { unit_type } => write_type(writer, *unit_type),
        UnitOrder::Morph { into } => write_type(writer, *into),
        UnitOrder::Harvest { target } => writer.unsigned(u64::from(target.0)),
        UnitOrder::Research { upgrade: index }
        | UnitOrder::CancelProduction { job_index: index } => writer.unsigned(u64::from(*index)),
        UnitOrder::SetHangarAutoBuild { enabled: on } | UnitOrder::SetCreepGeneration { on } => {
            writer.flag(*on);
        }
        UnitOrder::Build {
            structure_type,
            cell_x,
            cell_y,
        } => {
            write_type(writer, *structure_type);
            writer.unsigned(u64::from(*cell_x));
            writer.unsigned(u64::from(*cell_y));
        }
        UnitOrder::CastAbility {
            ability_index,
            target_pos,
            target_entity,
        } => {
            writer.byte(*ability_index);
            write_option(writer, *target_pos, write_point);
            write_option(writer, *target_entity, write_entity);
        }
        UnitOrder::SwitchMode {
            ability_index,
            direction,
            target,
        } => {
            writer.byte(*ability_index);
            writer.flag(matches!(direction, ModeDirection::Leave));
            write_option(writer, *target, write_point);
        }
        UnitOrder::SetRally { target, slot } => {
            write_rally(writer, *target);
            write_option(writer, *slot, Writer::byte);
        }
        UnitOrder::Follow { target, kind } => {
            write_entity(writer, *target);
            writer.flag(matches!(kind, FollowKind::AcquireMove));
        }
        UnitOrder::SetAutocast { ability, on } => {
            write_autocast(writer, *ability);
            writer.flag(*on);
        }
        UnitOrder::WarpIn { product, point } => {
            write_type(writer, *product);
            write_point(writer, *point);
        }
        UnitOrder::Merge { partner } => write_option(writer, *partner, write_entity),
    }
}

fn read_order(reader: &mut Reader<'_>) -> Result<UnitOrder, WireError> {
    let tag = reader.byte()?;
    if let Some(order) = bare_order(tag) {
        return Ok(order);
    }
    Ok(match tag {
        1 => UnitOrder::Move {
            target: read_point(reader)?,
        },
        2 => UnitOrder::AttackMove {
            target: read_point(reader)?,
        },
        3 => UnitOrder::attack(read_entity(reader)?),
        7 => UnitOrder::Produce {
            unit_type: read_type(reader)?,
        },
        8 => UnitOrder::Harvest {
            target: ResourceNodeId(reader.narrow("a resource node")?),
        },
        10 => UnitOrder::Build {
            structure_type: read_type(reader)?,
            cell_x: reader.narrow("a cell")?,
            cell_y: reader.narrow("a cell")?,
        },
        11 => UnitOrder::Construct {
            foundation: read_entity(reader)?,
        },
        12 => UnitOrder::CastAbility {
            ability_index: reader.byte()?,
            target_pos: read_option(reader, read_point)?,
            target_entity: read_option(reader, read_entity)?,
        },
        13 => UnitOrder::SwitchMode {
            ability_index: reader.byte()?,
            direction: if reader.flag()? {
                ModeDirection::Leave
            } else {
                ModeDirection::Enter
            },
            target: read_option(reader, read_point)?,
        },
        15 => UnitOrder::Research {
            upgrade: reader.narrow("an upgrade")?,
        },
        16 => UnitOrder::CancelProduction {
            job_index: reader.narrow("a queue position")?,
        },
        17 => UnitOrder::Load {
            carrier: read_entity(reader)?,
        },
        19 => UnitOrder::UnloadAt {
            target: read_point(reader)?,
        },
        21 => UnitOrder::SetRally {
            target: read_rally(reader)?,
            slot: read_option(reader, Reader::byte)?,
        },
        22 => UnitOrder::Follow {
            target: read_entity(reader)?,
            kind: if reader.flag()? {
                FollowKind::AcquireMove
            } else {
                FollowKind::Move
            },
        },
        25 => UnitOrder::SetHangarAutoBuild {
            enabled: reader.flag()?,
        },
        26 => UnitOrder::LoadUnit {
            passenger: read_entity(reader)?,
        },
        27 => UnitOrder::SetCreepGeneration { on: reader.flag()? },
        28 => UnitOrder::Morph {
            into: read_type(reader)?,
        },
        30 => UnitOrder::SetAutocast {
            ability: read_autocast(reader)?,
            on: reader.flag()?,
        },
        31 => UnitOrder::WarpIn {
            product: read_type(reader)?,
            point: read_point(reader)?,
        },
        33 => UnitOrder::Merge {
            partner: read_option(reader, read_entity)?,
        },
        _ => return Err(WireError::Unknown { what: "order", tag }),
    })
}

/// The order without fields that `tag` stands for, if it is one.
const fn bare_order(tag: u8) -> Option<UnitOrder> {
    Some(match tag {
        0 => UnitOrder::Idle,
        4 => UnitOrder::HoldPosition,
        5 => UnitOrder::Stop,
        6 => UnitOrder::UseStim,
        9 => UnitOrder::ReturnCargo,
        14 => UnitOrder::CancelConstruction,
        18 => UnitOrder::UnloadAll,
        20 => UnitOrder::LoadAll,
        23 => UnitOrder::HangarBuild,
        24 => UnitOrder::HangarCancelLast,
        29 => UnitOrder::CancelMorph,
        32 => UnitOrder::CancelChannel,
        34 => UnitOrder::Surrender,
        _ => return None,
    })
}

fn write_option<T>(writer: &mut Writer, value: Option<T>, write: impl Fn(&mut Writer, T)) {
    writer.flag(value.is_some());
    if let Some(value) = value {
        write(writer, value);
    }
}

fn read_option<'a, T>(
    reader: &mut Reader<'a>,
    read: impl Fn(&mut Reader<'a>) -> Result<T, WireError>,
) -> Result<Option<T>, WireError> {
    reader.flag()?.then(|| read(reader)).transpose()
}

fn write_entity(writer: &mut Writer, id: EntityId) {
    writer.unsigned(u64::from(id.0));
}

fn read_entity(reader: &mut Reader<'_>) -> Result<EntityId, WireError> {
    reader.narrow("a unit").map(EntityId)
}

fn write_type(writer: &mut Writer, id: UnitTypeId) {
    writer.unsigned(u64::from(id.0));
}

fn read_type(reader: &mut Reader<'_>) -> Result<UnitTypeId, WireError> {
    reader.narrow("a unit type").map(UnitTypeId)
}

/// Both coordinates as raw fixed-point integers, so the point is exact.
fn write_point(writer: &mut Writer, point: SimVec2) {
    writer.signed(point.x.raw());
    writer.signed(point.y.raw());
}

fn read_point(reader: &mut Reader<'_>) -> Result<SimVec2, WireError> {
    let x = SimScalar::from_raw(reader.signed()?);
    let y = SimScalar::from_raw(reader.signed()?);
    Ok(SimVec2::new(x, y))
}

fn write_rally(writer: &mut Writer, target: RallyTarget) {
    match target {
        RallyTarget::Point(point) => {
            writer.byte(0);
            write_point(writer, point);
        }
        RallyTarget::Unit(unit) => {
            writer.byte(1);
            write_entity(writer, unit);
        }
        RallyTarget::Node(node) => {
            writer.byte(2);
            writer.unsigned(u64::from(node.0));
        }
    }
}

fn read_rally(reader: &mut Reader<'_>) -> Result<RallyTarget, WireError> {
    Ok(match reader.byte()? {
        0 => RallyTarget::Point(read_point(reader)?),
        1 => RallyTarget::Unit(read_entity(reader)?),
        2 => RallyTarget::Node(ResourceNodeId(reader.narrow("a resource node")?)),
        tag => {
            let what = "rally target";
            return Err(WireError::Unknown { what, tag });
        }
    })
}

fn write_autocast(writer: &mut Writer, key: AutocastKey) {
    match key {
        AutocastKey::AttackDash => writer.byte(0),
        AutocastKey::Morph { into } => {
            writer.byte(1);
            write_type(writer, into);
        }
        AutocastKey::AcquireExcluded => writer.byte(2),
        AutocastKey::LeaveMode { mode } => {
            writer.byte(3);
            writer.byte(mode);
        }
        AutocastKey::Ability { holder, index } => {
            writer.byte(4);
            write_type(writer, holder);
            writer.byte(index);
        }
    }
}

fn read_autocast(reader: &mut Reader<'_>) -> Result<AutocastKey, WireError> {
    Ok(match reader.byte()? {
        0 => AutocastKey::AttackDash,
        1 => AutocastKey::Morph {
            into: read_type(reader)?,
        },
        2 => AutocastKey::AcquireExcluded,
        3 => AutocastKey::LeaveMode {
            mode: reader.byte()?,
        },
        4 => AutocastKey::Ability {
            holder: read_type(reader)?,
            index: reader.byte()?,
        },
        tag => {
            let what = "autocast";
            return Err(WireError::Unknown { what, tag });
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn command(entities: Vec<EntityId>, order: UnitOrder) -> PlayerCommand {
        PlayerCommand {
            player_id: PlayerId(1),
            entities,
            order,
            queue: false,
        }
    }

    #[test]
    fn a_whole_army_moves_in_a_third_of_a_datagram() -> Result<(), CommandError> {
        // 400 units of one player among another's: every second identity, late in a long match.
        let army = (0..400).map(|index| EntityId(30_000 + 2 * index)).collect();
        let target = SimVec2::new(SimScalar::from_i32(90), SimScalar::from_i32(17));
        let mut bytes = Vec::new();
        encode_command(&command(army, UnitOrder::Move { target }), &mut bytes)?;
        assert!(bytes.len() < 430, "{} bytes", bytes.len());
        Ok(())
    }

    #[test]
    fn what_no_player_may_send_has_no_encoding() {
        let mut bytes = Vec::new();
        let acquired = UnitOrder::AttackTarget {
            target: EntityId(4),
            origin: AttackOrigin::Acquired,
        };
        assert_eq!(
            encode_command(&command(vec![EntityId(1)], acquired), &mut bytes),
            Err(CommandError::AcquiredAttack)
        );
        let crowd = vec![EntityId(1); MAX_ENTITIES_PER_COMMAND + 1];
        assert_eq!(
            encode_command(&command(crowd, UnitOrder::Stop), &mut bytes),
            Err(CommandError::TooManyEntities(MAX_ENTITIES_PER_COMMAND + 1))
        );
        assert_eq!(bytes, Vec::<u8>::new());
    }

    #[test]
    fn a_unit_outside_the_identities_is_refused() {
        // Not queued, one unit, with the identity -1.
        let what = "a command's unit";
        assert_eq!(
            decode_command(&[0, 1, 1, 5], PlayerId(0)).map(|(command, _)| command),
            Err(WireError::OutOfRange(what))
        );
    }
}
