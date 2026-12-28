//! Checks ordinary status wording independently of typed simulation evidence.

use super::*;
use sim_core::{
    economy::{GameCommandOutcome, SiteKeeper},
    movement::{MovementOutcome, MovementReceipt},
    production::{ProductionInvariant, ProductionJob, ProductionOutcome, ProductionReceipt},
    world::merge::MergeAdmissionError,
};
use sim_types::{
    EntityId, PlacementFlag, PlayerId, ResourceKind, ResourceNodeId, SiteRefusal, Supply, Tick,
    UnitTypeId,
};

/// An identity whose digits would stand out in any message that leaked it.
const ID: EntityId = EntityId(987_654);
const INVARIANT: ProductionInvariant = ProductionInvariant::IdExhausted;

fn assert_presentable(text: &str, case: &str) {
    assert!(!text.is_empty(), "{case} has no message");
    assert!(!text.contains("987654"), "{case} leaks an id: {text}");
    assert!(!text.contains("EntityId"), "{case} leaks a type: {text}");
    assert!(!text.contains("UnitTypeId"), "{case} leaks a type: {text}");
}

#[test]
fn queued_and_submitted_counts_are_pluralized_without_internal_ticks() {
    for (count, action, expected) in [
        (1, "queued", "1 order queued"),
        (2, "queued", "2 orders queued"),
        (1, "submitted", "1 order submitted"),
        (12, "submitted", "12 orders submitted"),
    ] {
        let mut text = String::new();
        write_order_count(&mut text, count, action);
        assert_eq!(text, expected);
    }
}

#[test]
fn movement_admission_reports_recipients_without_claiming_arrival() {
    for (recipient_count, expected) in [
        (1, "Movement order accepted for 1 unit"),
        (12, "Movement order accepted for 12 units"),
    ] {
        let outcome = AdmissionOutcome::Movement(MovementOutcome {
            tick: Tick(37),
            command_index: 5,
            player: PlayerId(0),
            result: Ok(MovementReceipt { recipient_count }),
        });
        let mut text = String::new();
        write_outcome(&mut text, &outcome);
        assert_eq!(text, expected);
    }
    let rejected = AdmissionOutcome::Movement(MovementOutcome {
        tick: Tick(37),
        command_index: 5,
        player: PlayerId(0),
        result: Err(MovementAdmissionError::OutsideDomain(EntityId(123))),
    });
    let mut text = String::new();
    write_outcome(&mut text, &rejected);
    assert_eq!(
        text,
        "Movement order rejected: the destination is outside the map"
    );
}

#[test]
fn production_admission_distinguishes_acceptance_and_resource_shortage() {
    let results = [
        (
            Ok(ProductionReceipt {
                producer: EntityId(123),
                job: ProductionJob {
                    item: sim_core::production::ProductionItem::Unit(UnitTypeId(60000)),
                    remaining_ticks: 45,
                    total_ticks: 45,
                    reserved_supply: Supply::whole(2),
                    in_production: true,
                    paid_minerals: 0,
                    paid_gas: 0,
                },
            }),
            "Production order accepted",
        ),
        (
            Err(ProductionAdmissionError::Minerals {
                required: 100,
                available: 50,
            }),
            "Order rejected: not enough minerals (need 100, have 50)",
        ),
        (
            Err(ProductionAdmissionError::Gas {
                required: 40,
                available: 10,
            }),
            "Order rejected: not enough gas (need 40, have 10)",
        ),
        (
            Err(ProductionAdmissionError::Supply {
                used: Supply::whole(20),
                required: Supply::whole(2),
                capacity: Supply::whole(20),
            }),
            "Order rejected: not enough supply (20 used, 2 needed, 20 capacity)",
        ),
        (
            // Plan `2026-12-05-half-unit-supply` D-9: halves are shown exactly.
            Err(ProductionAdmissionError::Supply {
                used: Supply::from_halves(399),
                required: Supply::HALF,
                capacity: Supply::whole(200),
            }),
            "Order rejected: not enough supply (199.5 used, 0.5 needed, 200 capacity)",
        ),
    ];
    for (result, expected) in results {
        let mut text = String::new();
        write_outcome(
            &mut text,
            &AdmissionOutcome::Production(ProductionOutcome {
                tick: Tick(37),
                command_index: 5,
                player: PlayerId(0),
                result,
            }),
        );
        assert_eq!(text, expected);
    }
}

#[test]
fn ordinary_rejections_do_not_expose_debug_id_wrappers() {
    let id = EntityId(123);
    let cases = [
        (
            SubmissionError::MissingRecipient(id),
            "a selected unit no longer exists",
        ),
        (
            SubmissionError::ForeignRecipient(id),
            "a selected unit belongs to another player",
        ),
        (
            SubmissionError::InvalidTarget(id),
            "the target is unavailable or friendly",
        ),
        (
            SubmissionError::MissingArchetype(id),
            "the battle cannot process this order",
        ),
    ];
    for (error, expected) in cases {
        assert_eq!(submission_reason(&error), expected);
    }
}

/// Position of `error` in [`game_errors`]. No wildcard: a new variant stops this compiling,
/// and the table test then fails until the new case is in the table.
#[expect(
    clippy::too_many_lines,
    reason = "one match arm per game command refusal, in the slot order of `game_errors`"
)]
const fn game_error_slot(error: &GameCommandError) -> usize {
    match error {
        GameCommandError::MatchOver => 0,
        GameCommandError::PlayerDefeated(_) => 1,
        GameCommandError::UnsupportedOrder => 2,
        GameCommandError::InvalidPlayer(_) => 3,
        GameCommandError::EmptySelection => 4,
        GameCommandError::MissingRecipient(_) => 5,
        GameCommandError::ForeignRecipient(_) => 6,
        GameCommandError::DeadRecipient(_) => 7,
        GameCommandError::LoadedRecipient(_) => 8,
        GameCommandError::Build(_) => 9,
        GameCommandError::NoCapableBuilder => 10,
        GameCommandError::NotAFoundation(_) => 11,
        GameCommandError::NoCapableHarvester => 12,
        GameCommandError::UnknownResourceNode(_) => 13,
        GameCommandError::ResourceExhausted(_) => 14,
        GameCommandError::ExtractorRequired(_) => 15,
        GameCommandError::NoCargo => 16,
        GameCommandError::SingleRecipientRequired => 17,
        GameCommandError::NoSuchJob { .. } => 18,
        GameCommandError::NotACarrier(_) => 19,
        GameCommandError::CarrierFull { .. } => 20,
        GameCommandError::NothingToUnload => 21,
        GameCommandError::NoCapableProducer => 22,
        GameCommandError::RallyOutsideMap(_) => 23,
        GameCommandError::InvalidRallyTarget(_) => 24,
        GameCommandError::Transport(_) => 25,
        GameCommandError::Production(_) => 26,
        GameCommandError::Invariant(_) => 27,
        GameCommandError::HousedRecipient(_) => 28,
        GameCommandError::NoRallySlotTakes => 29,
        GameCommandError::RallyWaypointsFull => 30,
        GameCommandError::UnselectableRecipient(_) => 31,
        GameCommandError::UntargetableTarget(_) => 32,
        GameCommandError::Hangar(rejection) => match rejection {
            HangarRejection::NoHangar => 33,
            HangarRejection::Full => 34,
            HangarRejection::QueueFull => 35,
            HangarRejection::Minerals => 36,
            HangarRejection::Gas => 37,
            HangarRejection::NothingQueued => 38,
            HangarRejection::NoAutoBuildSwitch => 39,
        },
        GameCommandError::CreepGeneration(rejection) => match rejection {
            CreepGenerationRejection::NoSwitch => 40,
            CreepGenerationRejection::MissingStructure(_) => 41,
        },
        GameCommandError::MorphingRecipient(_) => 42,
        GameCommandError::Morph(rejection) => match rejection {
            MorphAdmissionError::UnknownTarget(_) => 43,
            MorphAdmissionError::NoEligibleSource => 44,
            MorphAdmissionError::AlreadyMorphing(_) => 45,
            MorphAdmissionError::CarriesPassengers(_) => 46,
            MorphAdmissionError::InMode(_) => 47,
            MorphAdmissionError::ActionLocked(_) => 48,
            MorphAdmissionError::MissingPrerequisite(_) => 49,
            MorphAdmissionError::Minerals { .. } => 50,
            MorphAdmissionError::Gas { .. } => 51,
            MorphAdmissionError::Supply { .. } => 52,
            MorphAdmissionError::NothingToCancel => 53,
            MorphAdmissionError::MissingUpgrade(_) => 54,
            MorphAdmissionError::Unpowered(_) => 55,
            MorphAdmissionError::Recharging(_) => 56,
        },
        GameCommandError::WarpingRecipient(_) => 57,
        GameCommandError::WarpIn(rejection) => match rejection {
            WarpInAdmissionError::UnknownProduct(_) => 58,
            WarpInAdmissionError::NoEligibleGate => 59,
            WarpInAdmissionError::Unpowered(_) => 60,
            WarpInAdmissionError::Morphing(_) => 61,
            WarpInAdmissionError::Recharging(_) => 62,
            WarpInAdmissionError::MissingPrerequisite(_) => 63,
            WarpInAdmissionError::NoPower => 64,
            WarpInAdmissionError::NotVisible => 65,
            WarpInAdmissionError::Occupied => 66,
            WarpInAdmissionError::Minerals { .. } => 67,
            WarpInAdmissionError::Gas { .. } => 68,
            WarpInAdmissionError::Supply { .. } => 69,
        },
        GameCommandError::MorphOrdersOnlyRecipient(_) => 70,
        GameCommandError::Autocast(rejection) => match rejection {
            AutocastRejection::NoAutocast => 71,
        },
        GameCommandError::PassengerTooLarge { .. } => 72,
        GameCommandError::PassengerNotAccepted { .. } => 73,
        GameCommandError::ModeSwitch(rejection) => match rejection {
            ModeRejection::UseSwitchMode => 74,
            ModeRejection::NotAModeSwitch => 75,
            ModeRejection::StanceRefuses => 76,
            ModeRejection::PointRequired => 77,
            ModeRejection::PointNotTaken => 78,
            ModeRejection::NoLandingSite => 79,
        },
        GameCommandError::NoCancelableChannel => 80,
        GameCommandError::Uncommandable(_) => 81,
        GameCommandError::SuppressedOrder(_) => 82,
        GameCommandError::NotCargo { .. } => 83,
        GameCommandError::NoCapablePassenger(_) => 84,
        GameCommandError::NotCancelable(_) => 85,
        GameCommandError::RaisesItself(_) => 86,
        GameCommandError::Salvaging(_) => 87,
        GameCommandError::CarrierOccupied(_) => 88,
        GameCommandError::FormingRecipient(_) => 89,
        GameCommandError::Merge(rejection) => match rejection {
            MergeAdmissionError::NoEligiblePair => 90,
            MergeAdmissionError::IneligiblePartner(_) => 91,
        },
    }
}

#[expect(
    clippy::too_many_lines,
    reason = "one table entry per game command refusal, in the slot order of `game_error_slot`"
)]
fn game_errors() -> [GameCommandError; 92] {
    let node = ResourceNodeId(7);
    [
        GameCommandError::MatchOver,
        GameCommandError::PlayerDefeated(PlayerId(1)),
        GameCommandError::UnsupportedOrder,
        GameCommandError::InvalidPlayer(PlayerId(9)),
        GameCommandError::EmptySelection,
        GameCommandError::MissingRecipient(ID),
        GameCommandError::ForeignRecipient(ID),
        GameCommandError::DeadRecipient(ID),
        GameCommandError::LoadedRecipient(ID),
        GameCommandError::Build(BuildRejection::OutOfBounds),
        GameCommandError::NoCapableBuilder,
        GameCommandError::NotAFoundation(ID),
        GameCommandError::NoCapableHarvester,
        GameCommandError::UnknownResourceNode(node),
        GameCommandError::ResourceExhausted(node),
        GameCommandError::ExtractorRequired(node),
        GameCommandError::NoCargo,
        GameCommandError::SingleRecipientRequired,
        GameCommandError::NoSuchJob {
            producer: ID,
            job_index: 3,
        },
        GameCommandError::NotACarrier(ID),
        GameCommandError::CarrierFull {
            carrier: ID,
            free: 2,
            needed: 4,
        },
        GameCommandError::NothingToUnload,
        GameCommandError::NoCapableProducer,
        GameCommandError::RallyOutsideMap(sim_types::SimVec2::ZERO),
        GameCommandError::InvalidRallyTarget(ID),
        GameCommandError::Transport(TransportAdmissionError::MissingEntity(ID)),
        GameCommandError::Production(ProductionAdmissionError::EmptySelection),
        GameCommandError::Invariant(INVARIANT),
        GameCommandError::HousedRecipient(ID),
        GameCommandError::NoRallySlotTakes,
        GameCommandError::RallyWaypointsFull,
        GameCommandError::UnselectableRecipient(ID),
        GameCommandError::UntargetableTarget(ID),
        GameCommandError::Hangar(HangarRejection::NoHangar),
        GameCommandError::Hangar(HangarRejection::Full),
        GameCommandError::Hangar(HangarRejection::QueueFull),
        GameCommandError::Hangar(HangarRejection::Minerals),
        GameCommandError::Hangar(HangarRejection::Gas),
        GameCommandError::Hangar(HangarRejection::NothingQueued),
        GameCommandError::Hangar(HangarRejection::NoAutoBuildSwitch),
        GameCommandError::CreepGeneration(CreepGenerationRejection::NoSwitch),
        GameCommandError::CreepGeneration(CreepGenerationRejection::MissingStructure(UnitTypeId(
            41,
        ))),
        GameCommandError::MorphingRecipient(ID),
        GameCommandError::Morph(MorphAdmissionError::UnknownTarget(UnitTypeId(60_000))),
        GameCommandError::Morph(MorphAdmissionError::NoEligibleSource),
        GameCommandError::Morph(MorphAdmissionError::AlreadyMorphing(ID)),
        GameCommandError::Morph(MorphAdmissionError::CarriesPassengers(ID)),
        GameCommandError::Morph(MorphAdmissionError::InMode(ID)),
        GameCommandError::Morph(MorphAdmissionError::ActionLocked(ID)),
        GameCommandError::Morph(MorphAdmissionError::MissingPrerequisite(UnitTypeId(60_000))),
        GameCommandError::Morph(MorphAdmissionError::Minerals {
            required: 100,
            available: 50,
        }),
        GameCommandError::Morph(MorphAdmissionError::Gas {
            required: 100,
            available: 50,
        }),
        GameCommandError::Morph(MorphAdmissionError::Supply {
            used: Supply::whole(10),
            required: Supply::whole(2),
            capacity: Supply::whole(11),
        }),
        GameCommandError::Morph(MorphAdmissionError::NothingToCancel),
        GameCommandError::Morph(MorphAdmissionError::MissingUpgrade(60_000)),
        GameCommandError::Morph(MorphAdmissionError::Unpowered(ID)),
        GameCommandError::Morph(MorphAdmissionError::Recharging(ID)),
        GameCommandError::WarpingRecipient(ID),
        GameCommandError::WarpIn(WarpInAdmissionError::UnknownProduct(UnitTypeId(60_000))),
        GameCommandError::WarpIn(WarpInAdmissionError::NoEligibleGate),
        GameCommandError::WarpIn(WarpInAdmissionError::Unpowered(ID)),
        GameCommandError::WarpIn(WarpInAdmissionError::Morphing(ID)),
        GameCommandError::WarpIn(WarpInAdmissionError::Recharging(ID)),
        GameCommandError::WarpIn(WarpInAdmissionError::MissingPrerequisite(UnitTypeId(
            60_000,
        ))),
        GameCommandError::WarpIn(WarpInAdmissionError::NoPower),
        GameCommandError::WarpIn(WarpInAdmissionError::NotVisible),
        GameCommandError::WarpIn(WarpInAdmissionError::Occupied),
        GameCommandError::WarpIn(WarpInAdmissionError::Minerals {
            required: 100,
            available: 50,
        }),
        GameCommandError::WarpIn(WarpInAdmissionError::Gas {
            required: 100,
            available: 50,
        }),
        GameCommandError::WarpIn(WarpInAdmissionError::Supply {
            used: Supply::whole(10),
            required: Supply::whole(2),
            capacity: Supply::whole(11),
        }),
        GameCommandError::MorphOrdersOnlyRecipient(ID),
        GameCommandError::Autocast(AutocastRejection::NoAutocast),
        GameCommandError::PassengerTooLarge {
            carrier: ID,
            passenger: ID,
            size: 4,
            max: 2,
        },
        GameCommandError::PassengerNotAccepted {
            carrier: ID,
            passenger: ID,
        },
        GameCommandError::ModeSwitch(ModeRejection::UseSwitchMode),
        GameCommandError::ModeSwitch(ModeRejection::NotAModeSwitch),
        GameCommandError::ModeSwitch(ModeRejection::StanceRefuses),
        GameCommandError::ModeSwitch(ModeRejection::PointRequired),
        GameCommandError::ModeSwitch(ModeRejection::PointNotTaken),
        GameCommandError::ModeSwitch(ModeRejection::NoLandingSite),
        GameCommandError::NoCancelableChannel,
        GameCommandError::Uncommandable(ID),
        GameCommandError::SuppressedOrder(ID),
        GameCommandError::NotCargo {
            carrier: ID,
            passenger: ID,
        },
        GameCommandError::NoCapablePassenger(ID),
        GameCommandError::NotCancelable(ID),
        GameCommandError::RaisesItself(ID),
        GameCommandError::Salvaging(ID),
        GameCommandError::CarrierOccupied(ID),
        GameCommandError::FormingRecipient(ID),
        GameCommandError::Merge(MergeAdmissionError::NoEligiblePair),
        GameCommandError::Merge(MergeAdmissionError::IneligiblePartner(ID)),
    ]
}

#[test]
fn every_game_command_error_has_a_presentable_message() {
    for (slot, error) in game_errors().iter().enumerate() {
        assert_eq!(game_error_slot(error), slot, "{error:?} is out of place");
        let mut text = String::new();
        write_game_reason(&mut text, error);
        assert_presentable(&text, &format!("{error:?}"));
    }
}

#[test]
fn every_build_rejection_has_a_presentable_message() {
    let unit = UnitTypeId(60_000);
    for rejection in [
        BuildRejection::UnknownStructure(unit),
        BuildRejection::NotAStructure(unit),
        BuildRejection::MorphOnly(unit),
        BuildRejection::MissingPrerequisite(unit),
        BuildRejection::Minerals {
            required: 100,
            available: 50,
        },
        BuildRejection::Gas {
            required: 40,
            available: 10,
        },
        BuildRejection::OutOfBounds,
        BuildRejection::RememberedStructure,
        BuildRejection::Blocked(PlacementFailureReason::UnbuildableTerrain),
        BuildRejection::Blocked(PlacementFailureReason::CliffLevelMismatch),
        BuildRejection::Blocked(PlacementFailureReason::OverlapsRamp),
        BuildRejection::Blocked(PlacementFailureReason::OccupiedByStructure(ID)),
        BuildRejection::Blocked(PlacementFailureReason::OutOfBounds),
        BuildRejection::CoversResource,
        BuildRejection::ExtractorNeedsGas,
        BuildRejection::FlaggedSite {
            flag: PlacementFlag::NearResources,
            cell: (60_000, 1),
        },
        BuildRejection::FlaggedSite {
            flag: PlacementFlag::Fogged,
            cell: (60_000, 1),
        },
        BuildRejection::FlaggedSite {
            flag: PlacementFlag::Creep,
            cell: (60_000, 1),
        },
        BuildRejection::Unpowered,
        BuildRejection::NothingToServe,
        BuildRejection::Invariant(INVARIANT),
    ] {
        let mut text = String::new();
        write_build_rejection(&mut text, &rejection);
        assert_presentable(&text, &format!("{rejection:?}"));
        assert!(
            !text.contains("60000"),
            "{rejection:?} leaks a type: {text}"
        );
    }
}

#[test]
fn every_transport_refusal_has_a_presentable_message() {
    for error in [
        TransportAdmissionError::MissingEntity(ID),
        TransportAdmissionError::SameEntity(ID),
        TransportAdmissionError::DeadEntity(ID),
        TransportAdmissionError::IncompleteEntity(ID),
        TransportAdmissionError::DifferentOwners {
            passenger: ID,
            carrier: ID,
        },
        TransportAdmissionError::AlreadyLoaded(ID),
        TransportAdmissionError::HasPassengers(ID),
        TransportAdmissionError::Foundation(ID),
        TransportAdmissionError::Busy(ID),
        TransportAdmissionError::NotLoaded(ID),
        TransportAdmissionError::Destination(DisplacementAdmissionError::RegisteredFoundation(ID)),
        TransportAdmissionError::Destination(DisplacementAdmissionError::MissingEntity(ID)),
        TransportAdmissionError::Destination(DisplacementAdmissionError::DeadEntity(ID)),
        TransportAdmissionError::Destination(DisplacementAdmissionError::OutsideDomain(ID)),
        TransportAdmissionError::Destination(DisplacementAdmissionError::Terrain(ID)),
        TransportAdmissionError::Destination(DisplacementAdmissionError::Occupied(ID)),
    ] {
        assert_presentable(transport_reason(&error), &format!("{error:?}"));
    }
}

#[test]
fn every_task_event_has_a_presentable_message() {
    for kind in [
        TaskEventKind::NotCapable,
        TaskEventKind::Unreachable(TaskPlace::Resource(ResourceKind::Mineral)),
        TaskEventKind::Unreachable(TaskPlace::Resource(ResourceKind::Gas)),
        TaskEventKind::Unreachable(TaskPlace::Entity(ID)),
        TaskEventKind::Unreachable(TaskPlace::Site),
        TaskEventKind::Unreachable(TaskPlace::UnloadPoint),
        TaskEventKind::ResourceExhausted,
        TaskEventKind::UnknownResourceNode,
        TaskEventKind::ExtractorLost,
        TaskEventKind::NoDepot,
        TaskEventKind::BuildAbandoned(BuildRejection::Blocked(
            PlacementFailureReason::OccupiedByStructure(ID),
        )),
        TaskEventKind::SiteObstructed,
        TaskEventKind::SiteKept(SiteKeeper::OnHold),
        TaskEventKind::SiteKept(SiteKeeper::Burrowed),
        TaskEventKind::SiteKept(SiteKeeper::Sieged),
        TaskEventKind::FoundationLost,
        TaskEventKind::StructureCompleted { foundation: ID },
        TaskEventKind::CarrierUnavailable,
        TaskEventKind::NoUnloadSpace,
        TaskEventKind::BuilderLost { further: 0 },
        TaskEventKind::BuilderConsumed { further: 0 },
        TaskEventKind::CastEnergy {
            required: 25,
            available: 10,
        },
        TaskEventKind::CastRefused,
    ] {
        let mut text = String::new();
        let place = match kind {
            TaskEventKind::Unreachable(place) => task_place_name(place, None),
            TaskEventKind::ExtractorLost => "building on the gas",
            _ => "",
        };
        write_task_event(&mut text, &kind, ("a unit", place));
        assert_presentable(&text, &format!("{kind:?}"));
    }
}

/// Plan `2026-12-02-morphs-larva-warpin-power` D-12: an unpowered producer and an unpowered site
/// read as the game's reasons.
#[test]
fn unpowered_refusals_say_so() {
    let mut text = String::new();
    write_production_reason(&mut text, &ProductionAdmissionError::Unpowered(ID));
    assert_eq!(text, "the structure is unpowered");
    assert_eq!(
        site_reason(SiteRefusal::Unpowered),
        "must be placed in a power field"
    );
}

/// Plan `2026-12-02-morphs-larva-warpin-power` D-9: a spawner without larva says so, and a
/// larva's refused morph reads as the morph's own refusal.
#[test]
fn larva_refusals_say_so() {
    let mut text = String::new();
    write_production_reason(&mut text, &ProductionAdmissionError::NoLarva(ID));
    assert_eq!(text, NO_LARVA_REASON);
    text.clear();
    write_production_reason(
        &mut text,
        &ProductionAdmissionError::Larva(MorphAdmissionError::Supply {
            used: Supply::whole(6),
            required: Supply::whole(1),
            capacity: Supply::whole(6),
        }),
    );
    assert_eq!(text, "not enough supply");
}

/// B-298: a command that reached only units taking nothing but their morphs (a larva) says so.
#[test]
fn a_morph_orders_only_refusal_says_so() {
    let mut text = String::new();
    write_game_reason(&mut text, &GameCommandError::MorphOrdersOnlyRecipient(ID));
    assert_eq!(text, "a selected unit takes no order but its morphs");
}

/// Plan `2026-12-08-zerg-burrow` C-5 and A3.2: a burrow, an unburrow and a landing share the
/// placement refusal, so its sentence names the stance and not a landing; a move that reaches
/// only units rule M anchors (no capable recipient) reads as the selection's refusal.
#[test]
fn a_refused_placement_and_an_anchored_move_say_so() {
    let mut text = String::new();
    write_game_reason(
        &mut text,
        &GameCommandError::ModeSwitch(ModeRejection::NoLandingSite),
    );
    assert_eq!(text, "there is no room here for that stance");
    assert!(!text.contains("land"), "a burrow is not a landing: {text}");
    text.clear();
    write_submission_rejection(&mut text, &SubmissionError::EmptySelection);
    assert!(
        text.contains("select units that can perform this order"),
        "{text}"
    );
}

#[test]
fn each_research_refusal_has_its_own_sentence() {
    let refusals = [
        ProductionAdmissionError::UnknownUpgrade(1),
        ProductionAdmissionError::NoEligibleResearcher(1),
        ProductionAdmissionError::UpgradeAlreadyResearched(1),
        ProductionAdmissionError::UpgradeAlreadyQueued(1),
        ProductionAdmissionError::UpgradeTierLocked(1),
    ];
    let mut sentences = refusals.map(|error| {
        let mut text = String::new();
        write_production_reason(&mut text, &error);
        text
    });
    sentences.sort();
    let total = sentences.len();
    let mut distinct = sentences.to_vec();
    distinct.dedup();
    assert_eq!(distinct.len(), total, "{sentences:?}");
}

#[test]
fn invariants_keep_the_one_wording() {
    let expected = "the battle cannot process this order";
    let mut text = String::new();
    write_game_reason(&mut text, &GameCommandError::Invariant(INVARIANT));
    assert_eq!(text, expected);
    text.clear();
    write_build_rejection(&mut text, &BuildRejection::Invariant(INVARIANT));
    assert_eq!(text, expected);
}

/// Plan `2026-12-03-worker-to-unfinished-extractor` D-6 (P-12): a worker may be sent to an
/// extractor under construction, so the refusal asks for an extractor, not a completed one.
#[test]
fn a_gas_node_without_your_extractor_asks_for_an_extractor() {
    let mut text = String::new();
    write_game_reason(
        &mut text,
        &GameCommandError::ExtractorRequired(ResourceNodeId(3)),
    );
    assert_eq!(text, "this gas node needs a building of yours on it");
}

#[test]
fn game_outcomes_report_acceptance_refunds_and_refusals() {
    let cases = [
        (
            Ok(GameCommandReceipt::Accepted { recipients: 1 }),
            "Order accepted for 1 unit",
        ),
        (
            Ok(GameCommandReceipt::Accepted { recipients: 3 }),
            "Order accepted for 3 units",
        ),
        (
            Ok(GameCommandReceipt::Refunded {
                minerals: 75,
                gas: 20,
            }),
            "Cancelled: refunded 75 minerals, 20 gas",
        ),
        (
            Err(GameCommandError::NoCargo),
            "Order rejected: no selected unit carries cargo",
        ),
        (
            Err(GameCommandError::Build(BuildRejection::Gas {
                required: 40,
                available: 10,
            })),
            "Order rejected: not enough gas (need 40, have 10)",
        ),
    ];
    for (result, expected) in cases {
        let mut text = String::new();
        write_outcome(
            &mut text,
            &AdmissionOutcome::Game(GameCommandOutcome {
                tick: Tick(37),
                command_index: 5,
                player: PlayerId(0),
                result,
            }),
        );
        assert_eq!(text, expected);
    }
}

#[test]
fn closed_match_rejections_read_as_game_over_not_as_a_fault() {
    for (error, expected) in [
        (SubmissionError::MatchOver, "the match is over"),
        (
            SubmissionError::PlayerDefeated(PlayerId(0)),
            "you have been defeated",
        ),
        (
            SubmissionError::InvalidStructure(UnitTypeId(1)),
            "this structure is unavailable",
        ),
    ] {
        assert_eq!(submission_reason(&error), expected);
    }
}

#[test]
fn a_refused_site_reads_like_the_same_rejection_on_arrival() {
    let pairs = [
        (SiteRefusal::OutOfBounds, BuildRejection::OutOfBounds),
        (
            SiteRefusal::UnbuildableTerrain,
            BuildRejection::Blocked(PlacementFailureReason::UnbuildableTerrain),
        ),
        (
            SiteRefusal::CliffLevelMismatch,
            BuildRejection::Blocked(PlacementFailureReason::CliffLevelMismatch),
        ),
        (
            SiteRefusal::OverlapsRamp,
            BuildRejection::Blocked(PlacementFailureReason::OverlapsRamp),
        ),
        (
            SiteRefusal::KnownStructure,
            BuildRejection::Blocked(PlacementFailureReason::OccupiedByStructure(ID)),
        ),
        (SiteRefusal::CoversResource, BuildRejection::CoversResource),
        (
            SiteRefusal::ExtractorNeedsGas,
            BuildRejection::ExtractorNeedsGas,
        ),
        (
            SiteRefusal::NearResources,
            BuildRejection::FlaggedSite {
                flag: PlacementFlag::NearResources,
                cell: (3, 4),
            },
        ),
        (
            SiteRefusal::NotVisible,
            BuildRejection::FlaggedSite {
                flag: PlacementFlag::Fogged,
                cell: (3, 4),
            },
        ),
        (
            SiteRefusal::OnCreep,
            BuildRejection::FlaggedSite {
                flag: PlacementFlag::Creep,
                cell: (3, 4),
            },
        ),
        (
            SiteRefusal::NeedsCreep,
            BuildRejection::MissingFlag {
                flag: PlacementFlag::Creep,
                cell: (3, 4),
            },
        ),
        (SiteRefusal::Unpowered, BuildRejection::Unpowered),
        (SiteRefusal::NothingToServe, BuildRejection::NothingToServe),
        (
            SiteRefusal::InvalidRequest,
            BuildRejection::UnknownStructure(UnitTypeId(1)),
        ),
    ];
    for (refusal, rejection) in pairs {
        let mut arrival = String::new();
        write_build_rejection(&mut arrival, &rejection);
        assert_eq!(
            submission_reason(&SubmissionError::SiteRefused(refusal)),
            arrival
        );
    }
}

/// Plan `2026-11-19-footprint-flags` D-9 and plan `2026-12-02-creep` D-6: the placement flags
/// read as the game's reasons, refused and required.
#[test]
fn a_flagged_site_says_which_rule_refused_it() {
    assert_eq!(
        site_reason(SiteRefusal::NearResources),
        "too close to resources"
    );
    assert_eq!(
        site_reason(SiteRefusal::NotVisible),
        "the site must be in sight"
    );
    assert_eq!(site_reason(SiteRefusal::OnCreep), "can't build on creep");
    assert_eq!(
        site_reason(SiteRefusal::NeedsCreep),
        "must be built on creep"
    );
    let mut text = String::new();
    write_build_rejection(
        &mut text,
        &BuildRejection::FlaggedSite {
            flag: PlacementFlag::NearResources,
            cell: (3, 4),
        },
    );
    assert_eq!(text, "too close to resources");
}
