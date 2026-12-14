//! # Integration Test: a Push Is Not a Heading (B-189's `cross` part, rule `D-H21`)
//!
//! Plan `docs/plans/2026-11-28-unified-crowd-horizon.md` Amendment 45 (§49), tests 13 to 15 of
//! §49.9. Under `Horizon`, the `T1` heading continuity of `horizon_step` keeps a walker's heading
//! across ticks. Before `D-H21` it read the walker's achieved displacement
//! ([`Entity::velocity`](sim_core::Entity::velocity)), which includes the contact pass's pushes, so a
//! walker pushed back by a crossing friendly stream adopted the push as its own heading, stepped
//! with the push, and was carried back for 100 ticks or more (§49.1, §49.2). `D-H21` reads the
//! walker's own step of the last movement phase
//! ([`Entity::own_velocity`](sim_core::Entity::own_velocity)) instead.
//!
//! - Test 13 replays harness `cross` scene 63 from tick 98, the tick its walker #6 first takes
//!   the back edge (§49.2), as literals: the walker and every body within 8 world units of it.
//! - Test 14 plays the whole scene 63, where #6 was given up at tick 341.
//! - Test 15 pins a lone walker rounding a convex wall corner: with nothing pushing it, its own
//!   step and its achieved displacement agree every tick, so `D-H21` cannot move it.
//!
//! # Invariants
//! - The scratch archetype is written here (C5); no shipped archetype is named.
//! - Positions and velocities are raw Q32.32 values (`SimScalar::from_raw`), world units; grid
//!   positions of the scene description are sixty-fourths of a cell (`LATTICE`).
//! - Floats appear only to measure and print.

#![allow(clippy::expect_used, clippy::panic, clippy::cast_precision_loss)]

use sim_core::catalog::MovementPipeline;
use sim_core::movement::RouteOutcomeKind;
use sim_fixtures::harness::corpus::{
    self, Answer, MapSpec, Role, Scenario, ScratchArchetype, Spawn, LATTICE,
};
use sim_fixtures::harness::metrics::ScenarioMeter;
use sim_fixtures::harness::{Family, RunOptions, ScenePlay};
use sim_types::{SimAngle, SimScalar, SimVec2};

/// The harness's push priority of its scratch archetypes (`corpus.rs`'s `PRIORITY`).
const SCRATCH_PRIORITY: u8 = 10;

/// `cross` scene 63's archetype (its `params`: `r=1;v=0.125`): radius one cell, speed 0.125
/// world units per tick, no weapon.
const CROSSER: ScratchArchetype = ScratchArchetype {
    radius: LATTICE,
    speed: "0.125",
    range: None,
    priority: SCRATCH_PRIORITY,
};

/// The scene 63 walker of test 13: entity #6 of the harness scene.
const WALKER: u32 = 6;

/// One body of test 13's snapshot, as the print arm of `WP96` dumped it at the start of tick 98
/// of harness `cross` scene 63 on `main` `3c29b29d` (env `A45S=98:6:8`).
struct Body {
    /// The entity id in the harness scene (spawn order, from 1).
    id: u32,
    /// Position, raw Q32.32 world units.
    pos: (i64, i64),
    /// Position at the start of the tick before, raw.
    start: (i64, i64),
    /// Achieved displacement of the tick before (pushes included), raw world units per tick.
    velocity: (i64, i64),
    /// Own step of the tick before (pushes excluded), raw world units per tick.
    own_velocity: (i64, i64),
    /// Hull heading, binary angle.
    heading: u16,
    /// The walker's side preference (`MovementMemory::side_pref`).
    side_pref: i16,
    /// `MovementMemory::flank_left`.
    flank_left: bool,
    /// The `Move` order's goal, sixty-fourths of a cell.
    goal: (i64, i64),
}

/// Test 13's snapshot: scene 63's walker #6 and every body within 8 world units of it at the
/// start of tick 98, in id order. #6 was pushed back in tick 97 ((-0.034, -0.030)) while its own
/// step was zero (`apply_heading_continuity`'s settle against the push of tick 96).
const SNAPSHOT: [Body; 20] = [
    Body {
        id: 1,
        pos: (122_623_754_644, 96_092_661_713),
        start: (122_594_852_182, 95_730_691_216),
        velocity: (28_902_462, 361_970_497),
        own_velocity: (-81_357_131, 515_395_523),
        heading: 18_017,
        side_pref: -404,
        flank_left: false,
        goal: (1501, 2193),
    },
    Body {
        id: 2,
        pos: (114_578_372_696, 93_046_420_800),
        start: (114_392_959_962, 93_177_128_030),
        velocity: (185_412_734, -130_707_230),
        own_velocity: (203_750_405, 439_263_164),
        heading: 11_854,
        side_pref: -1023,
        flank_left: true,
        goal: (1368, 2139),
    },
    Body {
        id: 3,
        pos: (106_148_417_558, 91_646_378_314),
        start: (106_035_079_110, 91_193_998_190),
        velocity: (113_338_448, 452_380_124),
        own_velocity: (161_239_720, 461_628_015),
        heading: 12_879,
        side_pref: -1023,
        flank_left: false,
        goal: (1236, 2085),
    },
    Body {
        id: 5,
        pos: (123_054_841_658, 104_641_069_450),
        start: (122_880_471_377, 104_315_876_011),
        velocity: (174_370_281, 325_193_439),
        own_velocity: (-239_496_303, 480_491_134),
        heading: 21_207,
        side_pref: -523,
        flank_left: false,
        goal: (1447, 2325),
    },
    Body {
        id: 6,
        pos: (114_057_348_978, 101_565_117_931),
        start: (114_203_783_191, 101_694_329_045),
        velocity: (-146_434_213, -129_211_114),
        own_velocity: (0, 0),
        heading: 16_678,
        side_pref: -1023,
        flank_left: true,
        goal: (1314, 2271),
    },
    Body {
        id: 7,
        pos: (90_927_304_073, 87_183_639_088),
        start: (91_451_272_334, 87_266_731_207),
        velocity: (-523_968_261, -83_092_119),
        own_velocity: (-456_147_934, 48_108_158),
        heading: 31_672,
        side_pref: 1023,
        flank_left: false,
        goal: (1182, 2217),
    },
    Body {
        id: 9,
        pos: (126_724_389_159, 112_370_723_823),
        start: (126_591_700_009, 111_974_369_024),
        velocity: (132_689_150, 396_354_799),
        own_velocity: (-114_308_967, 503_393_908),
        heading: 18_713,
        side_pref: -267,
        flank_left: false,
        goal: (1393, 2457),
    },
    Body {
        id: 10,
        pos: (95_775_533_883, 94_194_501_796),
        start: (96_018_017_940, 94_542_156_339),
        velocity: (-242_484_057, -347_654_543),
        own_velocity: (-444_740_885, -33_835_140),
        heading: 33_560,
        side_pref: 1023,
        flank_left: true,
        goal: (1260, 2403),
    },
    Body {
        id: 11,
        pos: (85_598_167_413, 95_994_062_910),
        start: (85_956_707_851, 96_094_599_276),
        velocity: (-358_540_438, -100_536_366),
        own_velocity: (-449_530_466, -6_034_110),
        heading: 32_908,
        side_pref: 1023,
        flank_left: false,
        goal: (1128, 2349),
    },
    Body {
        id: 12,
        pos: (92_525_182_112, 116_966_722_287),
        start: (92_870_328_802, 117_250_571_017),
        velocity: (-345_146_690, -283_848_730),
        own_velocity: (-262_364_549, -458_412_311),
        heading: 43_730,
        side_pref: 0,
        flank_left: true,
        goal: (1103, 1041),
    },
    Body {
        id: 13,
        pos: (100_977_936_277, 115_708_271_386),
        start: (101_327_486_993, 116_084_414_811),
        velocity: (-349_550_716, -376_143_425),
        own_velocity: (-319_051_114, -407_777_322),
        heading: 42_227,
        side_pref: 0,
        flank_left: false,
        goal: (1236, 987),
    },
    Body {
        id: 14,
        pos: (109_546_615_905, 115_104_362_703),
        start: (109_816_602_642, 115_333_329_555),
        velocity: (-269_986_737, -228_966_852),
        own_velocity: (-173_578_411, -508_036_173),
        heading: 45_718,
        side_pref: 0,
        flank_left: true,
        goal: (1368, 933),
    },
    Body {
        id: 15,
        pos: (119_847_545_637, 117_598_791_632),
        start: (120_110_634_818, 117_679_725_734),
        velocity: (-263_089_181, -80_934_102),
        own_velocity: (-168_357_716, -509_790_169),
        heading: 45_825,
        side_pref: -718,
        flank_left: false,
        goal: (1501, 879),
    },
    Body {
        id: 16,
        pos: (88_296_090_880, 109_580_815_206),
        start: (88_607_252_666, 109_887_583_904),
        velocity: (-311_161_786, -306_768_698),
        own_velocity: (-187_393_485, -503_104_255),
        heading: 45_433,
        side_pref: 0,
        flank_left: true,
        goal: (1049, 909),
    },
    Body {
        id: 17,
        pos: (98_065_417_248, 107_714_464_433),
        start: (98_107_583_980, 108_166_992_521),
        velocity: (-42_166_732, -452_528_088),
        own_velocity: (-146_166_975, -511_727_559),
        heading: 46_250,
        side_pref: -7,
        flank_left: false,
        goal: (1182, 855),
    },
    Body {
        id: 18,
        pos: (107_279_691_953, 106_764_641_872),
        start: (107_546_862_797, 107_064_031_921),
        velocity: (-267_170_844, -299_390_049),
        own_velocity: (-330_726_201, -395_357_145),
        heading: 41_886,
        side_pref: 0,
        flank_left: true,
        goal: (1314, 801),
    },
    Body {
        id: 19,
        pos: (116_283_134_343, 109_833_848_317),
        start: (116_454_809_197, 109_974_884_803),
        velocity: (-171_674_854, -141_036_486),
        own_velocity: (-165_177_549, -510_829_404),
        heading: 45_890,
        side_pref: -736,
        flank_left: false,
        goal: (1447, 747),
    },
    Body {
        id: 20,
        pos: (82_029_543_477, 103_755_626_163),
        start: (82_481_005_672, 103_947_554_224),
        velocity: (-451_462_195, -191_928_061),
        own_velocity: (-155_796_133, -513_768_335),
        heading: 46_081,
        side_pref: 0,
        flank_left: true,
        goal: (995, 777),
    },
    Body {
        id: 21,
        pos: (91_867_570_895, 101_776_895_103),
        start: (92_083_630_141, 102_115_213_823),
        velocity: (-216_059_246, -338_318_720),
        own_velocity: (-156_977_851, -513_408_379),
        heading: 46_057,
        side_pref: -26,
        flank_left: false,
        goal: (1128, 723),
    },
    Body {
        id: 22,
        pos: (102_018_011_764, 100_070_971_968),
        start: (102_029_512_791, 100_577_576_445),
        velocity: (-11_501_027, -506_604_477),
        own_velocity: (-65_317_663, -521_756_714),
        heading: 47_853,
        side_pref: -7,
        flank_left: true,
        goal: (1260, 669),
    },
];

fn raw_vec((x, y): (i64, i64)) -> SimVec2 {
    SimVec2::new(SimScalar::from_raw(x), SimScalar::from_raw(y))
}

fn xy(v: SimVec2) -> (f64, f64) {
    (f64::from(v.x.to_f32()), f64::from(v.y.to_f32()))
}

/// The snapshot's bodies as a scene of one archetype on open 48 × 48 ground, each told to
/// `Move` to its goal; spawned in id order at their positions rounded to the lattice.
fn snapshot_scene() -> Scenario {
    let lattice = |v: i64| (v * LATTICE + (1_i64 << 31)) >> 32;
    let spawns = SNAPSHOT
        .iter()
        .map(|b| Spawn {
            archetype: 0,
            owner: 0,
            at: (lattice(b.pos.0), lattice(b.pos.1)),
            role: Role::OwnMove { goal: b.goal },
        })
        .collect();
    Scenario {
        family: Family::Cross,
        seed: 63,
        relabel: false,
        params: "hand-built: cross seed 63's tick-98 snapshot round walker #6".to_owned(),
        map: MapSpec {
            size: (48, 48),
            blocked: Vec::new(),
            geysers: Vec::new(),
        },
        archetypes: vec![CROSSER],
        spawns,
        ticks: 2,
        expected: 0,
        answer: Answer::Moves,
        script: Vec::new(),
        known: None,
    }
}

/// §49.9 test 13: a walker pushed back by a crossing stream steps on its own heading. The scene's
/// first tick gives every `Move`; the snapshot is then written over every body, so the next
/// tick continues each order from the state of scene 63's tick 98. #6's `own_velocity` after that
/// tick must lie strictly within 90° of the bearing to its goal (positive dot product, exact
/// raw integers). Before `D-H21`, T1 read the push (221.4°) as #6's heading and the free-arc
/// search took the back edge, (-0.0888, -0.0500), 209°, 92° off the goal.
#[test]
fn a_pushed_walker_steps_on_its_own_heading() {
    let scenario = snapshot_scene();
    let options = RunOptions::with_pipeline(MovementPipeline::Horizon).expect("invariant: rules");
    let mut play = ScenePlay::new(&scenario, &options).expect("invariant: the scene builds");
    play.step();
    let walker = SNAPSHOT
        .iter()
        .position(|b| b.id == WALKER)
        .map(|i| play.ids[i])
        .expect("invariant: the walker is in the snapshot");
    for (body, &id) in SNAPSHOT.iter().zip(&play.ids) {
        let e = play
            .world
            .entities
            .get_mut(&id)
            .expect("invariant: every snapshot body lives");
        e.position = raw_vec(body.pos);
        e.pos_at_tick_start = raw_vec(body.start);
        e.velocity = raw_vec(body.velocity);
        e.own_velocity = raw_vec(body.own_velocity);
        e.heading = SimAngle(body.heading);
        e.movement.side_pref = body.side_pref;
        e.movement.flank_left = body.flank_left;
    }
    let before = &play.world.entities[&walker];
    let (vx, vy) = xy(before.velocity);
    assert!(
        (vx + 0.034).abs() < 5e-4 && (vy + 0.030).abs() < 5e-4,
        "premise: #6 was pushed back, velocity ({vx:.4}, {vy:.4})"
    );
    assert_eq!(before.own_velocity, SimVec2::ZERO, "premise: #6 stood");
    let goal = raw_vec(
        SNAPSHOT
            .iter()
            .find(|b| b.id == WALKER)
            .map(|b| (b.goal.0 << 26, b.goal.1 << 26))
            .expect("invariant: the walker is in the snapshot"),
    );
    let from = before.position;
    play.step();
    let step = play.world.entities[&walker].own_velocity;
    let dot = i128::from(step.x.raw()) * i128::from((goal.x - from.x).raw())
        + i128::from(step.y.raw()) * i128::from((goal.y - from.y).raw());
    let (sx, sy) = xy(step);
    assert!(
        dot > 0,
        "#6's own step ({sx:.4}, {sy:.4}), {:.1}°, is not within 90° of its goal's bearing {:.1}°",
        sy.atan2(sx).to_degrees().rem_euclid(360.0),
        {
            let (gx, gy) = xy(goal);
            let (fx, fy) = xy(from);
            (gy - fy).atan2(gx - fx).to_degrees().rem_euclid(360.0)
        }
    );
}

/// §49.9 test 14: no walker of harness `cross` scene 63 is given up, and every unit is done by the
/// scene's bound. Before `D-H21`, #6 was carried back 11.6 world units by the crossing group and
/// given up at tick 341 while it walked home (§49.1).
#[test]
fn a_walker_in_a_crossing_stream_is_not_given_up() {
    let scenario = corpus::generate(Family::Cross, 63, false);
    let options = RunOptions::with_pipeline(MovementPipeline::Horizon).expect("invariant: rules");
    let mut play = ScenePlay::new(&scenario, &options).expect("invariant: the scene builds");
    let mut meter = ScenarioMeter::new(&play.world, &scenario, &play.ids);
    let mut given_up = Vec::new();
    for _ in 0..scenario.ticks {
        play.step();
        meter.observe(&play.world);
        given_up.extend(
            play.world
                .route_outcomes()
                .iter()
                .filter(|o| o.kind == RouteOutcomeKind::NoProgress)
                .map(|o| (o.entity.0, play.world.current_tick)),
        );
    }
    let row = meter.finish();
    assert!(given_up.is_empty(), "given up (entity, tick): {given_up:?}");
    assert_eq!(
        (row.done, row.giveups, row.deadlocked),
        (row.units, 0, 0),
        "every unit done by the bound"
    );
}

/// Test 15's walker: radius half a cell, speed 0.125 world units per tick.
const ROUNDER: ScratchArchetype = ScratchArchetype {
    radius: LATTICE / 2,
    speed: "0.125",
    range: None,
    priority: SCRATCH_PRIORITY,
};

/// Ticks test 15 plays: the walk of about 18 world units at 0.125 per tick ends well before.
const CORNER_TICKS: u32 = 200;

/// Test 15's walker positions (raw Q32.32) at ticks 10, 20, …, 200, recorded on `main`
/// `3c29b29d` before `D-H21` (§49.9: the rule must leave a walker nothing pushes unchanged).
const CORNER_PINS: [(i64, i64); 20] = [
    (36_349_407_848, 39_346_143_488),
    (38_339_125_134, 44_332_529_532),
    (40_329_033_644, 49_318_839_272),
    (42_318_942_154, 54_305_149_012),
    (44_308_850_664, 59_291_458_752),
    (46_298_759_174, 64_277_768_492),
    (48_740_251_622, 69_035_167_374),
    (53_178_480_080, 71_608_429_564),
    (58_252_148_560, 73_363_684_054),
    (63_325_817_040, 75_118_938_544),
    (68_399_485_520, 76_874_193_034),
    (73_473_154_000, 78_629_447_524),
    (78_546_822_480, 80_384_702_014),
    (83_620_524_672, 82_139_859_236),
    (88_694_277_432, 83_894_870_556),
    (93_768_030_192, 85_649_881_876),
    (94_489_280_512, 85_899_345_920),
    (94_489_280_512, 85_899_345_920),
    (94_489_280_512, 85_899_345_920),
    (94_489_280_512, 85_899_345_920),
];

/// §49.9 test 15: a lone walker rounding a convex wall corner. Open 32 × 32 ground with a block of
/// cells x 12..16, y 0..16; the walker starts at (8, 8) and is told to `Move` to (22, 20), round
/// the block's corner at (16, 16)'s west side. Nothing pushes it, so its own step equals its
/// achieved displacement every tick, and its positions every 10 ticks equal the pins recorded
/// before `D-H21`.
#[test]
fn a_walker_that_is_not_pushed_steps_as_before() {
    let blocked = (12..16_u32)
        .flat_map(|x| (0..16_u32).map(move |y| (x, y)))
        .collect();
    let scenario = Scenario {
        family: Family::Corner,
        seed: 0,
        relabel: false,
        params: "hand-built: a lone walker rounding a convex wall corner".to_owned(),
        map: MapSpec {
            size: (32, 32),
            blocked,
            geysers: Vec::new(),
        },
        archetypes: vec![ROUNDER],
        spawns: vec![Spawn {
            archetype: 0,
            owner: 0,
            at: (8 * LATTICE, 8 * LATTICE),
            role: Role::OwnMove {
                goal: (22 * LATTICE, 20 * LATTICE),
            },
        }],
        ticks: CORNER_TICKS,
        expected: 1,
        answer: Answer::Moves,
        script: Vec::new(),
        known: None,
    };
    let options = RunOptions::with_pipeline(MovementPipeline::Horizon).expect("invariant: rules");
    let mut play = ScenePlay::new(&scenario, &options).expect("invariant: the scene builds");
    let walker = play.ids[0];
    let mut seen = Vec::new();
    for tick in 1..=CORNER_TICKS {
        play.step();
        let e = &play.world.entities[&walker];
        assert_eq!(
            e.own_velocity, e.velocity,
            "tick {tick}: nothing pushes the walker"
        );
        if tick % 10 == 0 {
            seen.push((e.position.x.raw(), e.position.y.raw()));
        }
    }
    assert_eq!(seen, CORNER_PINS, "positions every 10 ticks");
}
