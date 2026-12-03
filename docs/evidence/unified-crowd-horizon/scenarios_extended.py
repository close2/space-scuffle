"""Comprehensive 24-Scenario RTS Crowd, Combat, Push-Priority & Torture Benchmark Suite.

Combines:
- Core StarCraft II combat formations (Melee Surround, Spillover, Ranged Concave, Mixed Army, Live Battle)
- Narrow Choke & Blind Wide-Wall Funnel tests (testing outer-unit lateral push vs wall corners)
- SC1/SC2 Push Priority Hierarchy tests (Equal-tier block vs High-priority pushing through attacking/moving low-tier)
- Classic SC1/SC2 Micro & Exploit tests (Zealot HoldPosition Wall-Off Plug, Focus-Fire Rear Snipe, Stutter-Step Kiting, Moving-Target Surround, Spawn/Drop Dispersion, 360 Ambush)
- SteerBench & Pathological Geometry tests (U-Shaped Pocket Trap, S-Bend Dogleg Choke, 4-Way Shibuya Crossing, SimCity Mixed-Radius Size Filter, Diagonal 37-deg Rotated Choke)
"""

from __future__ import annotations
import math
from typing import Callable, List, Tuple
import numpy as np

from sim_env import (
    DT,
    OrderKind,
    Unit,
    WallSegment,
    World,
    make_s1_melee_surround_single,
    make_s2_melee_spillover_retarget,
    make_s3_ranged_concave_bloom,
    make_s4_narrow_choke_wall_march,
    make_s4b_blind_wide_choke,
    make_s5a_friendly_idle_stream,
    make_s5b_hold_position_wall,
    make_s6_counterflow_corridor,
    make_s7_mixed_melee_ranged_clash,
    make_s9_live_battle_line,
)


def make_s11_heavy_pushes_attacking_line() -> Tuple[World, int]:
    """S11 (Push Priority #1): 14 low-priority Marines (prio=10) are ALREADY locked in an attacking
    firing line against 4 enemies. 3 high-priority Heavy Melee Ultralisks (prio=20, r=0.82) start
    behind the Marines and AttackMove! They must push straight through the attacking Marines (who
    part sideways and resume firing) instead of walking 12u around the ends!
    """
    units: List[Unit] = []
    uid = 1
    # 4 Enemies at x = 2.0
    for ey in (-1.8, -0.6, 0.6, 1.8):
        units.append(
            Unit(
                uid=uid,
                team=1,
                x=2.0,
                y=ey,
                radius=0.55,
                max_speed=3.0,
                weapon_range=5.0,
                dps=0.0,
                hp=8000.0,
                max_hp=8000.0,
                order=OrderKind.HOLD_POSITION,
                push_priority=10,
            )
        )
        uid += 1

    # 14 Marines (prio=10) already standing in weapon range (x = -3.2, dist = 5.2 <= 0.375+0.55+5.0)
    for i in range(14):
        my = -4.875 + i * 0.75
        hx = -3.2 + 0.06 * (my * my)  # gentle arc in range of enemies
        units.append(
            Unit(
                uid=uid,
                team=0,
                x=hx,
                y=my,
                radius=0.375,
                max_speed=3.15,
                weapon_range=5.0,
                dps=8.0,
                order=OrderKind.ATTACK_MOVE,
                goal_x=2.0,
                goal_y=0.0,
                push_priority=10,
            )
        )
        uid += 1

    # 3 Massive Ultralisks (prio=20, r=0.82) behind the center of the Marine line!
    for uy in (-1.2, 0.0, 1.2):
        units.append(
            Unit(
                uid=uid,
                team=0,
                x=-5.4,
                y=uy,
                radius=0.82,
                max_speed=4.13,
                weapon_range=0.20,
                dps=35.0,
                order=OrderKind.ATTACK_MOVE,
                goal_x=2.0,
                goal_y=uy,
                push_priority=20,
            )
        )
        uid += 1

    return World(units=units, combat_damage_enabled=False), 130


def make_s12_heavy_pushes_moving_choke() -> Tuple[World, int]:
    """S12 (Push Priority #2): 2 Heavy Juggernauts (prio=25, r=0.72) march left->right through a
    narrow walled bridge while 12 low-priority Infantry (prio=10, r=0.375) march right->left!
    """
    units: List[Unit] = []
    uid = 1
    # 2 Heavy movers (prio=25, total diam 2.88 in 4.2u bridge -> leaves 1.32u bypass lanes!)
    for hy in (-0.65, 0.65):
        units.append(
            Unit(
                uid=uid,
                team=0,
                x=-5.5,
                y=hy,
                radius=0.72,
                max_speed=3.6,
                order=OrderKind.MOVE,
                goal_x=6.2,
                goal_y=hy,
                push_priority=25,
            )
        )
        uid += 1
    # 12 Low-priority movers (prio=10) marching opposite direction right -> left!
    for col in range(3):
        for row in range(4):
            iy = -1.2 + row * 0.8
            units.append(
                Unit(
                    uid=uid,
                    team=0,
                    x=3.5 + col * 0.85,
                    y=iy,
                    radius=0.375,
                    max_speed=3.15,
                    order=OrderKind.MOVE,
                    goal_x=-6.0,
                    goal_y=iy,
                    push_priority=10,
                )
            )
            uid += 1
    walls = [
        WallSegment(-9.0, 2.3, 9.0, 2.3),
        WallSegment(-9.0, -2.3, 9.0, -2.3),
    ]
    return World(units=units, walls=walls), 180


def make_s13_zealot_hold_wall_plug() -> Tuple[World, int]:
    """S13 (SC1/SC2 PvZ HoldPosition Wall-Off Plug): Two walls leave a 1.10u gap plugged by 1 Enemy
    Zealot (r=0.55, HoldPosition). 24 Zerglings ordered to Move to (+6, 0) press with maximum crowd
    force against the gap! Must verify ZERO Zerglings tunnel/pop past x=0.3 and 0.000 Zealot drift!
    """
    units: List[Unit] = []
    uid = 1
    for row in range(6):
        for col in range(4):
            units.append(
                Unit(
                    uid=uid,
                    team=0,
                    x=-5.5 + col * 0.80,
                    y=-2.0 + row * 0.80,
                    radius=0.375,
                    max_speed=4.13,
                    order=OrderKind.MOVE,
                    goal_x=6.0,
                    goal_y=0.0,
                    push_priority=10,
                )
            )
            uid += 1
    # Enemy Zealot plugging the exact gap at (0.0, 0.0)
    units.append(
        Unit(
            uid=uid,
            team=1,
            x=0.0,
            y=0.0,
            radius=0.55,
            max_speed=3.15,
            hp=9000.0,
            max_hp=9000.0,
            order=OrderKind.HOLD_POSITION,
            push_priority=10,
        )
    )
    # Sealed side walls from y = +/-0.55 out to +/-15.0 (no way around!)
    walls = [
        WallSegment(0.0, 0.55, 0.0, 15.0),
        WallSegment(0.0, -0.55, 0.0, -15.0),
    ]
    return World(units=units, walls=walls), 160


def make_s14_focus_fire_rear_snipe() -> Tuple[World, int]:
    """S14 (Hard Focus-Fire `AttackTarget`): 5 front enemy blockers screen 1 Rear Boss (uid=99).
    14 Zerglings receive explicit ATTACK_TARGET(99) — must wrap around the front line and surround
    ONLY the Rear Boss without wasting attacks on the front screen!
    """
    units: List[Unit] = []
    uid = 1
    boss_uid = 99
    for row in range(7):
        for col in range(2):
            units.append(
                Unit(
                    uid=uid,
                    team=0,
                    x=-6.0 + col * 0.85,
                    y=-2.4 + row * 0.80,
                    radius=0.375,
                    max_speed=4.13,
                    weapon_range=0.15,
                    dps=15.0,
                    order=OrderKind.ATTACK_TARGET,
                    target_id=boss_uid,
                    goal_x=2.8,
                    goal_y=0.0,
                    push_priority=10,
                )
            )
            uid += 1
    # 5 front enemy blockers at x = 0.0, y in [-2.2, +2.2]
    for ey in (-2.2, -1.1, 0.0, 1.1, 2.2):
        units.append(
            Unit(
                uid=uid,
                team=1,
                x=0.0,
                y=ey,
                radius=0.50,
                max_speed=3.0,
                hp=5000.0,
                max_hp=5000.0,
                order=OrderKind.HOLD_POSITION,
                push_priority=10,
            )
        )
        uid += 1
    # Rear High-Value Boss at (2.8, 0.0)
    units.append(
        Unit(
            uid=boss_uid,
            team=1,
            x=2.8,
            y=0.0,
            radius=0.85,
            max_speed=2.5,
            hp=5000.0,
            max_hp=5000.0,
            order=OrderKind.HOLD_POSITION,
            push_priority=10,
        )
    )
    return World(units=units, combat_damage_enabled=False), 175


def make_s15_ushape_pocket_trap() -> Tuple[World, int]:
    """S15 (SteerBench 'Bug Trap' Concave Wall Pocket): 12 units start INSIDE a deep U-shaped box
    canyon opening LEFT (-x) and are ordered to Move to (+5.5, 0.0) behind the closed back wall!
    Requires temporarily walking AWAY from the goal (-x), exiting the mouth, and wrapping around!
    """
    units: List[Unit] = []
    uid = 1
    for row in range(4):
        for col in range(3):
            units.append(
                Unit(
                    uid=uid,
                    team=0,
                    x=-2.6 + col * 0.80,
                    y=-1.2 + row * 0.80,
                    radius=0.375,
                    max_speed=3.6,
                    order=OrderKind.MOVE,
                    goal_x=5.5,
                    goal_y=0.0,
                )
            )
            uid += 1
    walls = [
        WallSegment(0.0, -2.6, 0.0, 2.6),    # Back wall blocking +x
        WallSegment(-3.8, 2.6, 0.0, 2.6),    # Top arm
        WallSegment(-3.8, -2.6, 0.0, -2.6),  # Bottom arm
    ]
    return World(units=units, walls=walls), 260


def make_s16_dogleg_sbend_corridor() -> Tuple[World, int]:
    """S16 (Tight 90-Degree Dogleg / S-Bend Choke): 14 units navigate two offsetting baffles."""
    units: List[Unit] = []
    uid = 1
    for row in range(7):
        for col in range(2):
            units.append(
                Unit(
                    uid=uid,
                    team=0,
                    x=-6.8 + col * 0.85,
                    y=-2.4 + row * 0.80,
                    radius=0.375,
                    max_speed=3.6,
                    order=OrderKind.MOVE,
                    goal_x=6.8,
                    goal_y=0.0,
                )
            )
            uid += 1
    # Outer corridor walls y = +/-3.5, with two overlapping vertical baffles creating an S-bend!
    walls = [
        WallSegment(-9.0, 3.5, 9.0, 3.5),
        WallSegment(-9.0, -3.5, 9.0, -3.5),
        WallSegment(-1.8, -3.5, -1.8, 1.0),  # Forces crowd through top opening y in [1.0, 3.5]
        WallSegment(1.8, -1.0, 1.8, 3.5),    # Forces crowd down & through bottom opening y in [-3.5, -1.0]
    ]
    return World(units=units, walls=walls), 260


def make_s17_four_way_shibuya_cross() -> Tuple[World, int]:
    """S17 (SteerBench 4-Way Orthogonal Crossing): 32 units in 4 groups cross (0, 0) at 90 degrees."""
    units: List[Unit] = []
    uid = 1
    # West->East, East->West, South->North, North->South (8 units each)
    dirs = [
        (-6.0, 0.0, 6.0, 0.0, 0.0, 1.0),
        (6.0, 0.0, -6.0, 0.0, 0.0, -1.0),
        (0.0, -6.0, 0.0, 6.0, 1.0, 0.0),
        (0.0, 6.0, 0.0, -6.0, -1.0, 0.0),
    ]
    for sx, sy, gx, gy, px, py in dirs:
        nx_d = (gx - sx) / 12.0
        ny_d = (gy - sy) / 12.0
        for row in range(4):
            for col in range(2):
                lat = (-1.2 + row * 0.8)
                lon = -col * 0.85
                ux = sx + lon * nx_d + lat * px
                uy = sy + lon * ny_d + lat * py
                tx = gx + lat * px * 0.6
                ty = gy + lat * py * 0.6
                units.append(
                    Unit(
                        uid=uid,
                        team=0,
                        x=ux,
                        y=uy,
                        radius=0.375,
                        max_speed=3.5,
                        order=OrderKind.MOVE,
                        goal_x=tx,
                        goal_y=ty,
                    )
                )
                uid += 1
    return World(units=units), 210


def make_s18_surround_moving_target() -> Tuple[World, int]:
    """S18 (Moving-Target Pursuit & Surround): 14 fast Zerglings (speed=4.13) chase 1 fleeing
    Heavy target (speed=2.15, moving +x). Flankers must overtake and wrap the moving target!
    """
    units: List[Unit] = []
    uid = 1
    for row in range(7):
        for col in range(2):
            units.append(
                Unit(
                    uid=uid,
                    team=0,
                    x=-6.5 + col * 0.82,
                    y=-2.4 + row * 0.80,
                    radius=0.375,
                    max_speed=4.13,
                    weapon_range=0.18,
                    dps=14.0,
                    scan_range=15.0,
                    order=OrderKind.ATTACK_MOVE,
                    goal_x=16.0,
                    goal_y=0.0,
                )
            )
            uid += 1
    # Moving target walking steadily from (-2.0, 0.0) toward (+14.0, 0.0)
    units.append(
        Unit(
            uid=uid,
            team=1,
            x=-2.0,
            y=0.0,
            radius=0.85,
            max_speed=2.15,
            hp=8000.0,
            max_hp=8000.0,
            order=OrderKind.MOVE,
            goal_x=14.0,
            goal_y=0.0,
        )
    )
    return World(units=units, combat_damage_enabled=False), 160


def make_s19_size_filter_simcity() -> Tuple[World, int]:
    """S19 (Mixed-Radius SimCity Gap): Center wall gap is 1.15u wide — fits 8 Small Zerglings
    (diam=0.75) right through the middle, while 4 Large Ultralisks (r=0.80, diam=1.60 > 1.15)
    CANNOT fit and must automatically detour around the outer ends y = +/-3.8!
    """
    units: List[Unit] = []
    uid = 1
    # 8 Small units (r=0.375)
    for row in range(4):
        for col in range(2):
            units.append(
                Unit(
                    uid=uid,
                    team=0,
                    x=-4.5 + col * 0.85,
                    y=-1.2 + row * 0.80,
                    radius=0.375,
                    max_speed=3.8,
                    order=OrderKind.MOVE,
                    goal_x=5.5,
                    goal_y=0.0,
                    push_priority=10,
                )
            )
            uid += 1
    # 4 Large units (r=0.80 -> diam=1.60 > 1.15 center gap!)
    for i, ly in enumerate((-1.8, -0.6, 0.6, 1.8)):
        units.append(
            Unit(
                uid=uid,
                team=0,
                x=-6.4,
                y=ly,
                radius=0.80,
                max_speed=3.5,
                order=OrderKind.MOVE,
                goal_x=5.5,
                goal_y=0.0,
                push_priority=20,
            )
        )
        uid += 1
    # Two SimCity building segments leaving a 1.15u inner gap AND open outer ends beyond |y| = 3.8!
    walls = [
        WallSegment(0.0, 0.575, 0.0, 3.8),
        WallSegment(0.0, -0.575, 0.0, -3.8),
    ]
    return World(units=units, walls=walls), 220


def make_s20_choke_combat_mouth() -> Tuple[World, int]:
    """S20 (Defended Narrow Choke Fight): 10 Melee + 10 Ranged AttackMove through a 2.6u choke
    whose exit is defended by 5 Enemy Defenders in a crescent!
    """
    units: List[Unit] = []
    uid = 1
    for row in range(5):
        for col in range(2):
            units.append(
                Unit(
                    uid=uid,
                    team=0,
                    x=-4.5 + col * 0.85,
                    y=-1.6 + row * 0.80,
                    radius=0.375,
                    max_speed=4.13,
                    weapon_range=0.15,
                    dps=14.0,
                    scan_range=12.0,
                    order=OrderKind.ATTACK_MOVE,
                    goal_x=5.0,
                    goal_y=0.0,
                )
            )
            uid += 1
    for row in range(5):
        for col in range(2):
            units.append(
                Unit(
                    uid=uid,
                    team=0,
                    x=-6.5 + col * 0.85,
                    y=-1.6 + row * 0.80,
                    radius=0.375,
                    max_speed=3.15,
                    weapon_range=5.5,
                    dps=10.0,
                    scan_range=12.0,
                    order=OrderKind.ATTACK_MOVE,
                    goal_x=5.0,
                    goal_y=0.0,
                )
            )
            uid += 1
    for ex, ey in [(2.3, -1.8), (2.6, -0.9), (2.7, 0.0), (2.6, 0.9), (2.3, 1.8)]:
        units.append(
            Unit(
                uid=uid,
                team=1,
                x=ex,
                y=ey,
                radius=0.50,
                max_speed=3.0,
                weapon_range=4.5,
                dps=0.0,
                hp=6000.0,
                max_hp=6000.0,
                order=OrderKind.HOLD_POSITION,
            )
        )
        uid += 1
    walls = [
        WallSegment(0.0, 1.3, 0.0, 10.0),
        WallSegment(0.0, -1.3, 0.0, -10.0),
    ]
    return World(units=units, walls=walls, combat_damage_enabled=False), 180


def make_s21_stutter_step_kiting() -> Tuple[World, int]:
    """S21 (Stutter-Step Bio Kiting vs Charging Zealots): 12 Marines vs 14 charging melee enemies.
    (In benchmark runner, team 0 alternates 10 ticks ATTACK_MOVE and 12 ticks MOVE-retreat!)
    """
    units: List[Unit] = []
    uid = 1
    for row in range(6):
        for col in range(2):
            units.append(
                Unit(
                    uid=uid,
                    team=0,
                    x=-2.0 - col * 0.85,
                    y=-2.0 + row * 0.80,
                    radius=0.375,
                    max_speed=3.35,
                    weapon_range=5.0,
                    dps=12.0,
                    hp=200.0,
                    max_hp=200.0,
                    order=OrderKind.ATTACK_MOVE,
                    goal_x=5.0,
                    goal_y=0.0,
                )
            )
            uid += 1
    for row in range(7):
        for col in range(2):
            units.append(
                Unit(
                    uid=uid,
                    team=1,
                    x=3.5 + col * 0.90,
                    y=-2.4 + row * 0.80,
                    radius=0.50,
                    max_speed=2.95,
                    weapon_range=0.15,
                    dps=16.0,
                    hp=180.0,
                    max_hp=180.0,
                    order=OrderKind.ATTACK_MOVE,
                    goal_x=-15.0,
                    goal_y=0.0,
                )
            )
            uid += 1
    return World(units=units, combat_damage_enabled=True), 150


def make_s22_encircled_360_ambush() -> Tuple[World, int]:
    """S22 (360-Degree Surround Ambush): 32 Zerglings rush in from all 4 compass sides onto 10
    center defenders! Tests multi-directional ring saturation and zero center crush-overlap!
    """
    units: List[Unit] = []
    uid = 1
    for ring_i in range(32):
        ang = ring_i * (2.0 * math.pi / 32.0)
        rad = 7.2 + (0.85 if ring_i % 2 == 1 else 0.0)
        units.append(
            Unit(
                uid=uid,
                team=0,
                x=rad * math.cos(ang),
                y=rad * math.sin(ang),
                radius=0.375,
                max_speed=4.13,
                weapon_range=0.15,
                dps=14.0,
                scan_range=12.0,
                order=OrderKind.ATTACK_MOVE,
                goal_x=0.0,
                goal_y=0.0,
            )
        )
        uid += 1
    # 9 outer defenders + 1 center defender
    units.append(
        Unit(uid=uid, team=1, x=0.0, y=0.0, radius=0.55, hp=6000.0, max_hp=6000.0, order=OrderKind.HOLD_POSITION)
    )
    uid += 1
    for k in range(8):
        ang = k * (2.0 * math.pi / 8.0)
        units.append(
            Unit(
                uid=uid,
                team=1,
                x=1.55 * math.cos(ang),
                y=1.55 * math.sin(ang),
                radius=0.50,
                hp=6000.0,
                max_hp=6000.0,
                order=OrderKind.HOLD_POSITION,
            )
        )
        uid += 1
    return World(units=units, combat_damage_enabled=False), 140


def make_s23_spawn_burst_dispersion() -> Tuple[World, int]:
    """S23 (Dropship / Nydus Tight-Pack Unload Dispersion): 20 Marines spawned in a compressed
    cluster (spacing 0.56 < 0.75 diameter!) immediately AttackMove into 4 enemies!
    """
    units: List[Unit] = []
    uid = 1
    for row in range(5):
        for col in range(4):
            units.append(
                Unit(
                    uid=uid,
                    team=0,
                    x=-8.5 + col * 0.56,
                    y=-1.12 + row * 0.56,
                    radius=0.375,
                    max_speed=3.15,
                    weapon_range=5.0,
                    dps=10.0,
                    order=OrderKind.ATTACK_MOVE,
                    goal_x=2.0,
                    goal_y=0.0,
                )
            )
            uid += 1
    for ey in (-1.65, -0.55, 0.55, 1.65):
        units.append(
            Unit(
                uid=uid,
                team=1,
                x=2.0,
                y=ey,
                radius=0.50,
                hp=5000.0,
                max_hp=5000.0,
                order=OrderKind.HOLD_POSITION,
            )
        )
        uid += 1
    return World(units=units, combat_damage_enabled=False), 160


def make_s24_diagonal_funnel_and_combat() -> Tuple[World, int]:
    """S24 (37-Degree Rotated Choke + Angled Battle Line): Ensures zero X/Y axis-alignment bias!"""
    ang = math.radians(37.0)
    ca, sa = math.cos(ang), math.sin(ang)

    def rot(x: float, y: float) -> Tuple[float, float]:
        return x * ca - y * sa, x * sa + y * ca

    units: List[Unit] = []
    uid = 1
    for row in range(4):
        for col in range(4):
            rx, ry = rot(-6.5 + col * 0.85, -1.275 + row * 0.85)
            gx, gy = rot(5.5, 0.0)
            units.append(
                Unit(
                    uid=uid,
                    team=0,
                    x=rx,
                    y=ry,
                    radius=0.375,
                    max_speed=3.8,
                    weapon_range=0.15,
                    dps=14.0,
                    scan_range=14.0,
                    order=OrderKind.ATTACK_MOVE,
                    goal_x=gx,
                    goal_y=gy,
                )
            )
            uid += 1
    for ey in (-1.6, 0.0, 1.6):
        ex_r, ey_r = rot(4.2, ey)
        units.append(
            Unit(
                uid=uid,
                team=1,
                x=ex_r,
                y=ey_r,
                radius=0.55,
                hp=5000.0,
                max_hp=5000.0,
                order=OrderKind.HOLD_POSITION,
            )
        )
        uid += 1

    raw_walls = [
        (0.0, 1.25, 0.0, 10.0),
        (0.0, -1.25, 0.0, -10.0),
    ]
    walls = [WallSegment(*rot(ax, ay), *rot(bx, by)) for (ax, ay, bx, by) in raw_walls]
    return World(units=units, walls=walls, combat_damage_enabled=False), 190
