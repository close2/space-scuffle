//! Maps retained typed command evidence into cached player-facing status. Command
//! messages describe admission only; they never imply arrival or completion. Task
//! event messages describe how a unit's work ended. Exact identities and invariant
//! details remain in the original typed notices, so no message names an entity by its
//! number; a unit that gave its task up is named by its catalog name.
//!
//! Every mapping is an exhaustive match, so a new refusal needs a sentence to compile.
//! The `write_*` functions append; callers clear cached output before replacement.

use std::fmt::Write;

use sim_core::{
    creep::CreepGenerationRejection,
    economy::{GameCommandError, GameCommandReceipt, SiteKeeper, TaskEventKind, TaskPlace},
    hangar::HangarRejection,
    movement::{DisplacementAdmissionError, MovementAdmissionError},
    production::{
        construction::BuildRejection, MorphAdmissionError, ProductionAdmissionError,
        WarpInAdmissionError,
    },
    transport::TransportAdmissionError,
    world::autocast::AutocastRejection,
    world::channels::ChannelEnd,
    world::mode_switch::ModeRejection,
};
use sim_map::PlacementFailureReason;
use sim_types::{PlacementFlag, ResourceKind, SiteRefusal};

use super::{commands::SubmissionError, driver::AdmissionOutcome};

/// Why a warp-in or a gate's morph changes nothing while the gate's charge is not ready: the
/// simulation's refusal, and that of the card's locked entry, so that the feed holds one line.
pub const GATE_RECHARGING_REASON: &str = "the gate is still recharging";

/// Why nothing hatches while no larva stands: the simulation's refusal, and that of the card's
/// locked entry, so that the feed holds one line.
pub const NO_LARVA_REASON: &str = "no larva is left";

/// Appends a pluralized queued/submitted count; callers clear cached output first.
pub(super) fn write_order_count(output: &mut String, count: usize, action: &str) {
    let suffix = if count == 1 { "" } else { "s" };
    let _ = write!(output, "{count} order{suffix} {action}");
}

/// Appends the sentence for an order the client refused, whether at once or on its tick.
pub fn write_submission_rejection(output: &mut String, error: &SubmissionError) {
    let _ = match error {
        SubmissionError::CardLocked(reason) => write!(output, "Order rejected: {reason}"),
        // Their own words, which name the two numbers as a refused training does.
        SubmissionError::CastMinerals { .. } | SubmissionError::CastGas { .. } => {
            write!(output, "Order rejected: {error}")
        }
        other => write!(output, "Order rejected: {}", submission_reason(other)),
    };
}

/// Returns a player-facing cause without exposing retained diagnostic identities.
pub(super) fn submission_reason(error: &SubmissionError) -> &'static str {
    match error {
        SubmissionError::NotReady => "the battle is not ready",
        SubmissionError::GenerationExhausted | SubmissionError::SequenceExhausted => {
            "the battle cannot process another order"
        }
        SubmissionError::StaleGeneration => "the battle was replaced",
        SubmissionError::UnsupportedOrder | SubmissionError::CardLocked(_) => {
            "this order is unavailable"
        }
        SubmissionError::InvalidPlayer(_) => "this player is unavailable",
        SubmissionError::EmptySelection => "select units that can perform this order",
        SubmissionError::MissingRecipient(_) => "a selected unit no longer exists",
        SubmissionError::ForeignRecipient(_) => "a selected unit belongs to another player",
        SubmissionError::UnavailableRecipient(_) => "a selected unit is unavailable",
        SubmissionError::Capability(_) => "a selected unit cannot perform this order",
        SubmissionError::MissingArchetype(_) => "the battle cannot process this order",
        SubmissionError::InvalidTarget(_) => "the target is unavailable or friendly",
        SubmissionError::NoDestination => "there is no walkable ground there",
        SubmissionError::MatchOver => "the match is over",
        SubmissionError::OrderQueueFull => "a selected unit's order queue is full",
        SubmissionError::PlayerDefeated(_) => "you have been defeated",
        SubmissionError::InvalidStructure(_) => "this structure is unavailable",
        SubmissionError::SiteRefused(refusal) => site_reason(*refusal),
        SubmissionError::NoCastTarget => "there is no unit there to cast on",
        SubmissionError::NoCastStructure => "there is no building there to cast on",
        SubmissionError::CastRefused => "no selected unit can cast that there",
        SubmissionError::Undeliverable(_) => "it could not be sent to the other player",
        SubmissionError::AlreadyWhole => "already at full health",
        SubmissionError::ShieldsFull => "its shields are already full",
        SubmissionError::NoShields => "it has no shields",
        SubmissionError::NotLiving => "it heals only living crews, not vehicles or ships",
        SubmissionError::NotMachine => "it repairs only machines and buildings",
        SubmissionError::CastTooFar => "too far away",
        SubmissionError::CastUnpowered => "no power",
        SubmissionError::CastEnergy => "not enough energy",
        SubmissionError::CastMinerals { .. } => "not enough minerals",
        SubmissionError::CastGas { .. } => "not enough gas",
        SubmissionError::CastNotOwn => "that works on your own units and buildings only",
        SubmissionError::CastUnfinished => "that is not finished yet",
        SubmissionError::CastOnIdleKind => "that trains and researches nothing",
        SubmissionError::WarpInRefused(rejection) => warp_in_reason(*rejection),
    }
}

/// The reason for a site within reach of resources (plan `2026-11-19-footprint-flags` D-9).
const NEAR_RESOURCES_REASON: &str = "too close to resources";
/// The reason for a site a structure must see and the player does not (D-9).
const NOT_VISIBLE_REASON: &str = "the site must be in sight";
/// The reason for a site with creep that a structure refuses (5.0.14's "Can't build on creep";
/// plan `2026-12-02-creep` D-6).
const ON_CREEP_REASON: &str = "can't build on creep";
/// The reason for a site without creep that a structure requires (5.0.14's "Must build on
/// creep"; plan `2026-12-02-creep` D-6).
const NEEDS_CREEP_REASON: &str = "must be built on creep";

/// The reason for a site no power field of the player reaches (5.0.14's "Must be placed in a
/// power field"; plan `2026-12-02-morphs-larva-warpin-power` D-12).
const UNPOWERED_SITE_REASON: &str = "must be placed in a power field";

/// The reason for a module's site that touches no structure it could serve.
const NOTHING_TO_SERVE_REASON: &str = "it must touch a free building it works for";

/// Says why a site cannot be ordered, in the words of the matching [`BuildRejection`].
#[must_use]
pub const fn site_reason(refusal: SiteRefusal) -> &'static str {
    match refusal {
        SiteRefusal::InvalidRequest => "this structure is unavailable",
        SiteRefusal::OutOfBounds => placement_reason(PlacementFailureReason::OutOfBounds),
        SiteRefusal::UnbuildableTerrain => {
            placement_reason(PlacementFailureReason::UnbuildableTerrain)
        }
        SiteRefusal::CliffLevelMismatch => {
            placement_reason(PlacementFailureReason::CliffLevelMismatch)
        }
        SiteRefusal::OverlapsRamp => placement_reason(PlacementFailureReason::OverlapsRamp),
        SiteRefusal::KnownStructure => "a structure is in the way",
        SiteRefusal::CoversResource => "the site covers a resource node",
        SiteRefusal::ExtractorNeedsGas => "it must be built on a gas node",
        SiteRefusal::NearResources => NEAR_RESOURCES_REASON,
        SiteRefusal::NotVisible => NOT_VISIBLE_REASON,
        SiteRefusal::OnCreep => ON_CREEP_REASON,
        SiteRefusal::NeedsCreep => NEEDS_CREEP_REASON,
        SiteRefusal::Unpowered => UNPOWERED_SITE_REASON,
        SiteRefusal::NothingToServe => NOTHING_TO_SERVE_REASON,
    }
}

fn movement_reason(error: &MovementAdmissionError) -> &'static str {
    match error {
        MovementAdmissionError::InvalidPlayer(_) => "this player is unavailable",
        MovementAdmissionError::EmptySelection => "select units to move",
        MovementAdmissionError::MissingRecipient(_) => "a selected unit no longer exists",
        MovementAdmissionError::ForeignRecipient(_) => "a selected unit belongs to another player",
        MovementAdmissionError::DeadRecipient(_) => "a selected unit was destroyed",
        MovementAdmissionError::LoadedRecipient(_) => "a selected unit is being transported",
        MovementAdmissionError::OutsideDomain(_) => "the destination is outside the map",
        MovementAdmissionError::UnsupportedOrder => "this movement order is unavailable",
        MovementAdmissionError::FollowTargetMissing(_) => "the unit to follow no longer exists",
        MovementAdmissionError::FollowTargetDead(_) => "the unit to follow was destroyed",
        MovementAdmissionError::FollowTargetAway(_) => "the unit to follow is inside another",
        MovementAdmissionError::FollowTargetImmobile(_) => "a structure cannot be followed",
        MovementAdmissionError::Invariant(_) => "the battle cannot process this order",
    }
}

fn write_production_reason(output: &mut String, error: &ProductionAdmissionError) {
    let reason = match error {
        ProductionAdmissionError::InvalidPlayer(_) => "this player is unavailable",
        ProductionAdmissionError::UnknownProduct(_) => "the requested product is unavailable",
        ProductionAdmissionError::EmptySelection => "select a producer",
        ProductionAdmissionError::MissingRecipient(_) => "a selected producer no longer exists",
        ProductionAdmissionError::ForeignRecipient(_) => {
            "a selected producer belongs to another player"
        }
        ProductionAdmissionError::DeadRecipient(_) => "a selected producer was destroyed",
        ProductionAdmissionError::LoadedRecipient(_) => "a selected producer is being transported",
        ProductionAdmissionError::NoEligibleProducer => {
            "no selected completed producer can make this product"
        }
        ProductionAdmissionError::UnsupportedProductionWorkflow(_) => {
            "this product requires a different production method"
        }
        ProductionAdmissionError::MissingPrerequisite(_) => "a required structure is missing",
        ProductionAdmissionError::Unpowered(_) => "the structure is unpowered",
        ProductionAdmissionError::Minerals {
            required,
            available,
        } => {
            let _ = write!(
                output,
                "not enough minerals (need {required}, have {available})"
            );
            return;
        }
        ProductionAdmissionError::Gas {
            required,
            available,
        } => {
            let _ = write!(output, "not enough gas (need {required}, have {available})");
            return;
        }
        ProductionAdmissionError::Supply {
            used,
            required,
            capacity,
        } => {
            let _ = write!(
                output,
                "not enough supply ({used} used, {required} needed, {capacity} capacity)"
            );
            return;
        }
        ProductionAdmissionError::UnknownUpgrade(_) => "this research does not exist",
        ProductionAdmissionError::NoEligibleResearcher(_) => {
            "no selected completed structure can research this"
        }
        ProductionAdmissionError::UpgradeAlreadyResearched(_) => {
            "this research is already complete"
        }
        ProductionAdmissionError::UpgradeAlreadyQueued(_) => "this research is already in progress",
        ProductionAdmissionError::UpgradeTierLocked(_) => {
            "the previous tier must be researched first"
        }
        ProductionAdmissionError::NoLarva(_) => NO_LARVA_REASON,
        ProductionAdmissionError::Larva(refusal) => morph_reason(*refusal),
        ProductionAdmissionError::Invariant(_) => "the battle cannot process this order",
    };
    output.push_str(reason);
}

/// Whether `outcome` is the refusal of an order for want of supply.
#[must_use]
pub const fn lacks_supply(outcome: &AdmissionOutcome) -> bool {
    match outcome {
        AdmissionOutcome::Production(outcome) => {
            matches!(outcome.result, Err(ProductionAdmissionError::Supply { .. }))
        }
        AdmissionOutcome::Game(outcome) => matches!(
            outcome.result,
            Err(
                GameCommandError::Production(ProductionAdmissionError::Supply { .. })
                    | GameCommandError::Morph(MorphAdmissionError::Supply { .. })
                    | GameCommandError::WarpIn(WarpInAdmissionError::Supply { .. })
            )
        ),
        AdmissionOutcome::Movement(_) => false,
    }
}

const fn placement_reason(reason: PlacementFailureReason) -> &'static str {
    match reason {
        PlacementFailureReason::UnbuildableTerrain => "the ground there cannot be built on",
        PlacementFailureReason::UnpathableTerrain => "the ground there cannot be walked on",
        PlacementFailureReason::CliffLevelMismatch => "the site spans different cliff levels",
        PlacementFailureReason::OverlapsRamp => "the site overlaps a ramp",
        PlacementFailureReason::OccupiedByStructure(_) => "a structure is in the way",
        PlacementFailureReason::OccupiedByResource(_) => "a resource node is in the way",
        PlacementFailureReason::OutOfBounds => "the site lies outside the map",
        PlacementFailureReason::DiagonalCliff => "the site lies on a cliff edge",
    }
}

/// Appends why a structure could not be started, at admission or on its builder's arrival.
pub fn write_build_rejection(output: &mut String, rejection: &BuildRejection) {
    let reason = match rejection {
        BuildRejection::UnknownStructure(_) => "this structure is unavailable",
        BuildRejection::NotAStructure(_) => "this is not a structure",
        BuildRejection::MorphOnly(_) => "this structure is made only by morphing another",
        BuildRejection::MissingPrerequisite(_) => "a required structure is missing",
        BuildRejection::Minerals {
            required,
            available,
        } => {
            let _ = write!(
                output,
                "not enough minerals (need {required}, have {available})"
            );
            return;
        }
        BuildRejection::Gas {
            required,
            available,
        } => {
            let _ = write!(output, "not enough gas (need {required}, have {available})");
            return;
        }
        BuildRejection::OutOfBounds => "the site lies outside the map",
        BuildRejection::Blocked(reason) => placement_reason(*reason),
        BuildRejection::RememberedStructure => "a structure was last seen on this site",
        BuildRejection::CoversResource => "the site covers a resource node",
        BuildRejection::ExtractorNeedsGas => "it must be built on a gas node",
        BuildRejection::Obstructed => "a unit stands on the site",
        BuildRejection::Unpowered => UNPOWERED_SITE_REASON,
        BuildRejection::NothingToServe => NOTHING_TO_SERVE_REASON,
        BuildRejection::FlaggedSite { flag, .. } => match flag {
            PlacementFlag::NearResources => NEAR_RESOURCES_REASON,
            PlacementFlag::Fogged => NOT_VISIBLE_REASON,
            PlacementFlag::Creep => ON_CREEP_REASON,
        },
        BuildRejection::MissingFlag { flag, .. } => match flag {
            PlacementFlag::Creep => NEEDS_CREEP_REASON,
            // A loaded catalog requires no other flag, so only an archetype edited in memory
            // gets here; it reads as the preview's `InvalidRequest`.
            PlacementFlag::NearResources | PlacementFlag::Fogged => "this structure is unavailable",
        },
        BuildRejection::Invariant(_) => "the battle cannot process this order",
    };
    output.push_str(reason);
}

const fn displacement_reason(error: &DisplacementAdmissionError) -> &'static str {
    match error {
        DisplacementAdmissionError::RegisteredFoundation(_) => "a foundation cannot be moved",
        DisplacementAdmissionError::MissingEntity(_) => "a selected unit no longer exists",
        DisplacementAdmissionError::DeadEntity(_) => "a selected unit was destroyed",
        DisplacementAdmissionError::OutsideDomain(_) => "the destination is outside the map",
        DisplacementAdmissionError::Terrain(_) => "the ground there is blocked",
        DisplacementAdmissionError::Occupied(_) => "something is in the way",
        DisplacementAdmissionError::Invariant(_) => "the battle cannot process this order",
    }
}

const fn transport_reason(error: &TransportAdmissionError) -> &'static str {
    match error {
        TransportAdmissionError::MissingEntity(_) => "a selected unit no longer exists",
        TransportAdmissionError::SameEntity(_) => "a carrier cannot board itself",
        TransportAdmissionError::DeadEntity(_) => "a selected unit was destroyed",
        TransportAdmissionError::IncompleteEntity(_) => "the carrier is not finished",
        TransportAdmissionError::DifferentOwners { .. } => "the carrier belongs to another player",
        TransportAdmissionError::AlreadyLoaded(_) => "a selected unit is already being transported",
        TransportAdmissionError::HasPassengers(_) => "a carrier with passengers cannot board",
        TransportAdmissionError::Foundation(_) => "a foundation cannot board",
        TransportAdmissionError::Busy(_) => "a selected unit is busy",
        TransportAdmissionError::NotLoaded(_) => "the unit is not being transported",
        TransportAdmissionError::InCliffJump(_) => "a selected unit is jumping a cliff",
        TransportAdmissionError::Destination(error) => displacement_reason(error),
        TransportAdmissionError::Invariant(_) => "the battle cannot process this order",
    }
}

/// Why the simulation refused a hangar command (plan
/// `2026-12-01-death-spawns-and-hangar-commands` D-9), in the feed's style.
const fn hangar_reason(rejection: HangarRejection) -> &'static str {
    match rejection {
        HangarRejection::NoHangar => "no selected unit has a hangar",
        HangarRejection::Full => "the hangar holds its most members",
        HangarRejection::QueueFull => "the hangar's build queue is full",
        HangarRejection::Minerals => "not enough minerals",
        HangarRejection::Gas => "not enough gas",
        HangarRejection::NothingQueued => "no build is queued to cancel",
        HangarRejection::NoAutoBuildSwitch => "its automatic builds cannot be switched",
    }
}

/// Why the simulation refused a creep generation switch (plan `2026-12-02-creep` WP6), in the
/// feed's style. The feed names no structure; the card's lock names the one missing.
const fn creep_generation_reason(rejection: CreepGenerationRejection) -> &'static str {
    match rejection {
        CreepGenerationRejection::NoSwitch => "no selected unit can generate creep",
        CreepGenerationRejection::MissingStructure(_) => {
            "generating creep needs a structure you do not have"
        }
    }
}

/// Why the simulation refused an autocast switch (plan `2026-12-07-autocast-toggle` D-6), in
/// the feed's style.
const fn autocast_reason(rejection: AutocastRejection) -> &'static str {
    match rejection {
        AutocastRejection::NoAutocast => "no selected unit has that automatic ability",
    }
}

/// Why the simulation refused a mode switch, or a cast naming a mode toggle (plan
/// `2026-12-08-liberator-defender-viking-landing` D-1), in the feed's style. A landing and a
/// burrow or unburrow (plan `2026-12-08-zerg-burrow` A3.2) share the placement refusal, so its
/// text names neither.
const fn mode_reason(rejection: ModeRejection) -> &'static str {
    match rejection {
        ModeRejection::UseSwitchMode => "that stance change needs its own command",
        ModeRejection::NotAModeSwitch => "no selected unit can change to that stance",
        ModeRejection::StanceRefuses => "the selected units are already in that stance",
        ModeRejection::PointRequired => "that stance needs a target point",
        ModeRejection::PointNotTaken => "that stance takes no target point",
        ModeRejection::NoLandingSite => "there is no room here for that stance",
    }
}

/// Why the simulation refused a morph or a morph cancel (plan
/// `2026-12-02-morphs-larva-warpin-power` D-5, D-6), in the feed's style. The feed names no
/// unit or structure.
const fn morph_reason(rejection: MorphAdmissionError) -> &'static str {
    match rejection {
        MorphAdmissionError::UnknownTarget(_) => "the requested morph is unavailable",
        MorphAdmissionError::NoEligibleSource => {
            "no selected unit or structure can morph into that"
        }
        MorphAdmissionError::AlreadyMorphing(_) => "the selection is already morphing",
        MorphAdmissionError::CarriesPassengers(_) => "unload the passengers before morphing",
        MorphAdmissionError::InMode(_) => "leave the current stance before morphing",
        MorphAdmissionError::ActionLocked(_) => "the selection cannot act right now",
        MorphAdmissionError::MissingPrerequisite(_) => "a required structure is missing",
        MorphAdmissionError::Minerals { .. } => "not enough minerals",
        MorphAdmissionError::Gas { .. } => "not enough gas",
        MorphAdmissionError::Supply { .. } => "not enough supply",
        MorphAdmissionError::NothingToCancel => "nothing selected is morphing",
        MorphAdmissionError::MissingUpgrade(_) => "a required upgrade is not researched",
        MorphAdmissionError::Unpowered(_) => "the structure is unpowered",
        MorphAdmissionError::Recharging(_) => GATE_RECHARGING_REASON,
    }
}

/// Why the simulation refused a warp-in (plan `2026-12-02-morphs-larva-warpin-power` D-13), in
/// the feed's style. The feed names no unit or structure.
const fn warp_in_reason(rejection: WarpInAdmissionError) -> &'static str {
    match rejection {
        WarpInAdmissionError::UnknownProduct(_) => "the requested unit is unavailable",
        WarpInAdmissionError::NoEligibleGate => "no selected gate can warp that in",
        WarpInAdmissionError::Unpowered(_) => "the gate is unpowered",
        WarpInAdmissionError::Morphing(_) => "the gate is morphing",
        WarpInAdmissionError::Recharging(_) => GATE_RECHARGING_REASON,
        WarpInAdmissionError::MissingPrerequisite(_) => "a required structure is missing",
        WarpInAdmissionError::NoPower => "must be warped into a power field",
        WarpInAdmissionError::NotVisible => "must be warped in where you can see",
        WarpInAdmissionError::Occupied => "there is no room to warp in there",
        WarpInAdmissionError::Minerals { .. } => "not enough minerals",
        WarpInAdmissionError::Gas { .. } => "not enough gas",
        WarpInAdmissionError::Supply { .. } => "not enough supply",
    }
}

/// Appends why the simulation refused an economy, construction, transport, hangar, creep
/// generation or morph command.
pub fn write_game_reason(output: &mut String, error: &GameCommandError) {
    let reason = match error {
        GameCommandError::MatchOver => "the match is over",
        GameCommandError::PlayerDefeated(_) => "you have been defeated",
        GameCommandError::UnsupportedOrder => "this order is unavailable",
        GameCommandError::InvalidPlayer(_) => "this player is unavailable",
        GameCommandError::EmptySelection => "select units that can perform this order",
        GameCommandError::MissingRecipient(_) => "a selected unit no longer exists",
        GameCommandError::ForeignRecipient(_) => "a selected unit belongs to another player",
        GameCommandError::DeadRecipient(_) => "a selected unit was destroyed",
        GameCommandError::LoadedRecipient(_) => "a selected unit is being transported",
        GameCommandError::HousedRecipient(_) => "a selected unit is inside the building on the gas",
        GameCommandError::UnselectableRecipient(_) => "that unit cannot be selected",
        GameCommandError::UntargetableTarget(_) => "that unit cannot be targeted by an order",
        GameCommandError::Build(rejection) => {
            write_build_rejection(output, rejection);
            return;
        }
        GameCommandError::NoCapableBuilder => "no selected unit can build this",
        GameCommandError::NotAFoundation(_) => "that is not one of your foundations",
        GameCommandError::RaisesItself(_) => "that structure builds itself",
        GameCommandError::NoCapableHarvester => "no selected unit can harvest",
        GameCommandError::UnknownResourceNode(_) => "that resource node is unavailable",
        GameCommandError::ResourceExhausted(_) => "that resource node is exhausted",
        GameCommandError::ExtractorRequired(_) => "this gas node needs a building of yours on it",
        GameCommandError::NoCargo => "no selected unit carries cargo",
        GameCommandError::SingleRecipientRequired => {
            "select exactly one structure to cancel a queued job"
        }
        GameCommandError::NoSuchJob { .. } => "that job is no longer queued",
        GameCommandError::NotACarrier(_) => "that unit cannot carry this",
        GameCommandError::CarrierFull { free, needed, .. } => {
            let _ = write!(
                output,
                "not enough room in the carrier ({needed} needed, {free} free)"
            );
            return;
        }
        GameCommandError::PassengerTooLarge { size, max, .. } => {
            let _ = write!(
                output,
                "that unit is too large for the carrier (size {size}, at most {max})"
            );
            return;
        }
        GameCommandError::PassengerNotAccepted { .. } => {
            "that carrier does not take this kind of unit aboard"
        }
        GameCommandError::NotCargo { .. } => "that unit cannot be carried",
        GameCommandError::NoCapablePassenger(_) => "no unit inside can do that",
        GameCommandError::NotCancelable(_) => "that structure cannot be cancelled",
        GameCommandError::NothingToUnload => "no selected carrier holds passengers",
        GameCommandError::NoCapableProducer => "no selected structure can set a rally",
        GameCommandError::RallyOutsideMap(_) => "the rally point lies outside the map",
        GameCommandError::InvalidRallyTarget(_) => "that unit cannot be a rally target",
        GameCommandError::NoRallySlotTakes => {
            "no selected structure has a rally that takes that target"
        }
        GameCommandError::RallyWaypointsFull => "the rally holds its most waypoints",
        GameCommandError::Transport(error) => transport_reason(error),
        GameCommandError::Hangar(rejection) => hangar_reason(*rejection),
        GameCommandError::CreepGeneration(rejection) => creep_generation_reason(*rejection),
        GameCommandError::Autocast(rejection) => autocast_reason(*rejection),
        GameCommandError::ModeSwitch(rejection) => mode_reason(*rejection),
        GameCommandError::NoCancelableChannel => {
            "no selected unit is channelling a spell to cancel"
        }
        GameCommandError::Morph(rejection) => morph_reason(*rejection),
        GameCommandError::MorphingRecipient(_) => "a selected unit is morphing",
        GameCommandError::WarpIn(rejection) => warp_in_reason(*rejection),
        GameCommandError::WarpingRecipient(_) => "a selected unit is warping in",
        GameCommandError::FormingRecipient(_) => "a selected unit is still forming",
        GameCommandError::Merge(_) => "these units cannot merge",
        GameCommandError::MorphOrdersOnlyRecipient(_) => {
            "a selected unit takes no order but its morphs"
        }
        GameCommandError::Uncommandable(_) => "a selected unit cannot be commanded now",
        GameCommandError::SuppressedOrder(_) => "a unit cannot do that while it is controlled",
        GameCommandError::Salvaging(_) => "a selected structure is salvaging",
        GameCommandError::CarrierOccupied(_) => "cannot salvage while occupied",
        GameCommandError::Production(error) => {
            write_production_reason(output, error);
            return;
        }
        GameCommandError::Invariant(_) => "the battle cannot process this order",
    };
    output.push_str(reason);
}

/// Appends that the building order for `name` ended without a building, and why `kind` says so.
/// A builder lost or used up with several orders is one sentence with their count in place of
/// `name`.
pub fn write_dropped_build(output: &mut String, name: &str, kind: &TaskEventKind) {
    if let TaskEventKind::BuilderLost {
        further: further @ 1..,
    }
    | TaskEventKind::BuilderConsumed {
        further: further @ 1..,
    } = *kind
    {
        let _ = write!(output, "{} buildings", u32::from(further) + 1);
    } else {
        output.push_str(name);
    }
    output.push_str(" not built: ");
    match kind {
        TaskEventKind::BuildAbandoned(rejection) => write_build_rejection(output, rejection),
        TaskEventKind::SiteObstructed => output.push_str("the site stayed blocked"),
        TaskEventKind::SiteKept(keeper) => output.push_str(site_keeper(*keeper)),
        other => write_task_event(output, other, ("the builder", "site")),
    }
}

/// What stands on the site of a building order by the player's own will.
const fn site_keeper(keeper: SiteKeeper) -> &'static str {
    match keeper {
        SiteKeeper::OnHold => "a unit on Hold Position stands on the site",
        SiteKeeper::Burrowed => "a burrowed unit is on the site",
        SiteKeeper::Sieged => "a sieged unit stands on the site",
    }
}

/// What a report calls `place`, without its article. `name` is the catalog name of the structure or
/// unit it is, where that is still known.
#[must_use]
pub fn task_place_name(place: TaskPlace, name: Option<&str>) -> &str {
    match place {
        TaskPlace::Resource(ResourceKind::Mineral) => "minerals",
        TaskPlace::Resource(ResourceKind::Gas) => "gas",
        TaskPlace::Entity(_) => name.unwrap_or("place it was sent to"),
        TaskPlace::Site => "building site",
        TaskPlace::UnloadPoint => "place to unload",
    }
}

/// Appends how a unit's task ended, or which milestone it reached. `unit` and `place` name the unit
/// and, without its article, where its task was, for the report that it could not get there or
/// that the building it gathered from was lost.
pub fn write_task_event(output: &mut String, kind: &TaskEventKind, (unit, place): (&str, &str)) {
    let text = match kind {
        TaskEventKind::NotCapable => "a unit cannot carry out its order",
        TaskEventKind::Unreachable(_) => {
            let _ = write!(output, "{unit} could not reach the {place}");
            return;
        }
        TaskEventKind::ResourceExhausted => "the resources here have run out",
        TaskEventKind::UnknownResourceNode => "that resource node is unavailable",
        TaskEventKind::ExtractorLost => {
            let _ = write!(output, "the {place} was lost");
            return;
        }
        TaskEventKind::NoDepot => "there is no finished building left to take the load to",
        TaskEventKind::BuildAbandoned(rejection) => {
            output.push_str("construction abandoned: ");
            write_build_rejection(output, rejection);
            return;
        }
        TaskEventKind::SiteObstructed => "construction abandoned: the site stayed blocked",
        TaskEventKind::SiteKept(keeper) => {
            output.push_str("construction abandoned: ");
            site_keeper(*keeper)
        }
        TaskEventKind::BuilderLost { .. } => "the builder was lost",
        TaskEventKind::BuilderConsumed { .. } => "the builder became the building",
        TaskEventKind::CastEnergy {
            required,
            available,
        } => {
            let _ = write!(
                output,
                "not enough energy (need {required}, have {available})"
            );
            return;
        }
        TaskEventKind::CastRefused => "the caster could not cast it",
        TaskEventKind::FoundationLost => "the foundation was lost",
        TaskEventKind::StructureCompleted { .. } => "construction complete",
        TaskEventKind::CarrierUnavailable => "the carrier is unavailable",
        TaskEventKind::NoUnloadSpace => "there is no room to set the passengers down",
    };
    output.push_str(text);
}

/// The sentence for why a spell channel of the viewer's ended (plan `2026-12-08-control-spells`
/// §5), or `None` for an end the player needs no line for: a channel that ran its course
/// (`Finished`) or that the player's own new order ended (`Ordered`).
#[must_use]
pub const fn channel_end_text(reason: ChannelEnd) -> Option<&'static str> {
    Some(match reason {
        ChannelEnd::Finished | ChannelEnd::Ordered => return None,
        ChannelEnd::CasterDied => "channel broken: the caster was lost",
        ChannelEnd::TargetLost => "channel broken: the target was lost",
        ChannelEnd::OutOfReach => "channel broken: out of range",
        ChannelEnd::OutOfSight => "channel broken: the target is out of sight",
        ChannelEnd::Stunned => "channel broken: the caster was stunned",
        ChannelEnd::Cancelled => "channel cancelled",
        ChannelEnd::Stopped => "channel broken: the caster was stopped",
    })
}

/// Appends the admission result; callers clear cached output before replacement.
pub fn write_outcome(output: &mut String, outcome: &AdmissionOutcome) {
    match outcome {
        AdmissionOutcome::Movement(outcome) => match &outcome.result {
            Ok(receipt) => {
                let count = receipt.recipient_count;
                let suffix = if count == 1 { "" } else { "s" };
                let _ = write!(output, "Movement order accepted for {count} unit{suffix}");
            }
            Err(error) => {
                let _ = write!(
                    output,
                    "Movement order rejected: {}",
                    movement_reason(error)
                );
            }
        },
        AdmissionOutcome::Production(outcome) => match &outcome.result {
            Ok(_) => output.push_str("Production order accepted"),
            Err(error) => {
                output.push_str("Order rejected: ");
                write_production_reason(output, error);
            }
        },
        AdmissionOutcome::Game(outcome) => match &outcome.result {
            Ok(GameCommandReceipt::Accepted { recipients }) => {
                let suffix = if *recipients == 1 { "" } else { "s" };
                let _ = write!(output, "Order accepted for {recipients} unit{suffix}");
            }
            Ok(GameCommandReceipt::Refunded { minerals, gas }) => {
                let _ = write!(output, "Cancelled: refunded {minerals} minerals, {gas} gas");
            }
            Ok(GameCommandReceipt::Surrendered) => output.push_str("You give up"),
            Err(error) => {
                output.push_str("Order rejected: ");
                write_game_reason(output, error);
            }
        },
    }
}

#[cfg(test)]
mod tests;
