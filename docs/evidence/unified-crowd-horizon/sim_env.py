"""Clean-sheet RTS Crowd & Combat Benchmark Environment (StarCraft II scale).

Physical units match Space Scuffle / SC2 Faster:
- Tick rate: 25 Hz (dt = 0.04 s)
- Zergling / small melee: radius = 0.375, speed = 4.13, range = 0.15
- Marine / ranged infantry: radius = 0.375, speed = 3.15, range = 5.0
- Zealot / medium melee: radius = 0.50, speed = 3.15, range = 0.15
- Heavy / Thor: radius = 0.875, speed = 2.50, range = 6.0
"""

from __future__ import annotations
from dataclasses import dataclass, field
from enum import IntEnum
import math
from typing import Callable, List, Optional, Tuple
import numpy as np

DT = 0.04  # 25 ticks/sec


class OrderKind(IntEnum):
    IDLE = 0
    HOLD_POSITION = 1
    MOVE = 2
    ATTACK_MOVE = 3
    ATTACK_TARGET = 4


@dataclass
class WallSegment:
    ax: float
    ay: float
    bx: float
    by: float

    def closest_point(self, px: float, py: float) -> Tuple[float, float, float]:
        """Returns (cx, cy, dist) on segment [a, b] closest to (px, py)."""
        abx = self.bx - self.ax
        aby = self.by - self.ay
        apx = px - self.ax
        apy = py - self.ay
        ab_len2 = abx * abx + aby * aby
        if ab_len2 <= 1e-12:
            return self.ax, self.ay, math.hypot(apx, apy)
        t = max(0.0, min(1.0, (apx * abx + apy * aby) / ab_len2))
        cx = self.ax + t * abx
        cy = self.ay + t * aby
        return cx, cy, math.hypot(px - cx, py - cy)


def segment_intersects_wall(
    px: float, py: float, qx: float, qy: float, w: WallSegment, clearance: float = 0.0
) -> bool:
    """Checks if segment P->Q comes within `clearance` of wall segment A->B."""
    # Exact segment-to-segment minimum distance < clearance
    ux, uy = qx - px, qy - py
    vx, vy = w.bx - w.ax, w.by - w.ay
    wx, wy = px - w.ax, py - w.ay

    a = ux * ux + uy * uy
    b = ux * vx + uy * vy
    c = vx * vx + vy * vy
    d = ux * wx + uy * wy
    e = vx * wx + vy * wy
    denom = a * c - b * b

    if denom < 1e-12:
        s_n = 0.0
        s_d = 1.0
        t_n = e
        t_d = c
    else:
        s_n = b * e - c * d
        t_n = a * e - b * d
        s_d = denom
        t_d = denom
        if s_n < 0.0:
            s_n = 0.0
            t_n = e
            t_d = c
        elif s_n > s_d:
            s_n = s_d
            t_n = e + b
            t_d = c

    if t_n < 0.0:
        t_n = 0.0
        if -d < 0.0:
            s_n = 0.0
        elif -d > a:
            s_n = s_d
        else:
            s_n = -d
            s_d = a
    elif t_n > t_d:
        t_n = t_d
        if (-d + b) < 0.0:
            s_n = 0.0
        elif (-d + b) > a:
            s_n = s_d
        else:
            s_n = -d + b
            s_d = a

    sc = 0.0 if abs(s_n) < 1e-12 else s_n / s_d
    tc = 0.0 if abs(t_n) < 1e-12 else t_n / t_d
    dx = wx + sc * ux - tc * vx
    dy = wy + sc * uy - tc * vy
    return (dx * dx + dy * dy) < clearance * clearance


@dataclass
class Unit:
    uid: int
    team: int
    x: float
    y: float
    radius: float = 0.375
    max_speed: float = 3.15
    weapon_range: float = 0.15  # surface-to-surface weapon range
    dps: float = 10.0
    hp: float = 100.0
    max_hp: float = 100.0
    order: OrderKind = OrderKind.IDLE
    goal_x: float = 0.0
    goal_y: float = 0.0
    target_id: int = -1
    push_priority: int = 0
    scan_range: float = 9.0

    # Dynamic per-tick state
    vx: float = 0.0
    vy: float = 0.0
    prev_step_x: float = 0.0
    prev_step_y: float = 0.0
    is_attacking: bool = False
    arrived: bool = False
    side_pref: float = 0.0  # optional algorithm scratch state
    engaged_Initial_x: Optional[float] = None
    engaged_Initial_y: Optional[float] = None

    @property
    def alive(self) -> bool:
        return self.hp > 0.0

    def engagement_center_dist(self, other: "Unit") -> float:
        """Max center-to-center distance at which self can fire on other."""
        return self.radius + other.radius + self.weapon_range


class SpatialGrid:
    """Fast O(N) uniform spatial hash grid."""

    def __init__(self, cell_size: float = 2.0):
        self.cell_size = cell_size
        self.inv_cell = 1.0 / cell_size
        self.cells: dict[Tuple[int, int], List[int]] = {}

    def build(self, units: List[Unit]) -> None:
        self.cells.clear()
        inv = self.inv_cell
        for idx, u in enumerate(units):
            if not u.alive:
                continue
            cx = math.floor(u.x * inv)
            cy = math.floor(u.y * inv)
            bucket = self.cells.get((cx, cy))
            if bucket is None:
                self.cells[(cx, cy)] = [idx]
            else:
                bucket.append(idx)

    def query(self, x: float, y: float, radius: float) -> List[int]:
        inv = self.inv_cell
        min_cx = math.floor((x - radius) * inv)
        max_cx = math.floor((x + radius) * inv)
        min_cy = math.floor((y - radius) * inv)
        max_cy = math.floor((y + radius) * inv)
        out: List[int] = []
        cells = self.cells
        for cx in range(min_cx, max_cx + 1):
            for cy in range(min_cy, max_cy + 1):
                b = cells.get((cx, cy))
                if b is not None:
                    out.extend(b)
        return out


@dataclass
class World:
    units: List[Unit]
    walls: List[WallSegment] = field(default_factory=list)
    portals: List[Tuple[Tuple[float, float], Tuple[float, float]]] = field(default_factory=list)
    tick: int = 0
    combat_damage_enabled: bool = False  # False when measuring pure steady-state surround/concave geometry
    total_damage_by_team: dict[int, float] = field(default_factory=lambda: {0: 0.0, 1: 0.0})
    grid: SpatialGrid = field(default_factory=lambda: SpatialGrid(2.0))


@dataclass
class ScenarioMetrics:
    name: str
    algo: str
    ticks_run: int
    ms_per_tick: float
    # Combat metrics
    time_80pct_engaged_s: float = -1.0
    time_95pct_engaged_s: float = -1.0
    peak_engaged_frac: float = 0.0
    mean_engaged_frac: float = 0.0
    distinct_targets_hit: int = 0
    total_damage_team0: float = 0.0
    front_rank_shove_max: float = 0.0
    # Navigation / Choke / Priority metrics
    completion_frac: float = 0.0
    completion_time_s: float = -1.0
    wall_grind_unit_ticks: int = 0
    max_wall_penetration: float = 0.0
    hold_pos_max_disp: float = 0.0
    # Overlap & Smoothness metrics
    max_friend_overlap_pct: float = 0.0
    p99_friend_overlap_pct: float = 0.0
    max_enemy_overlap_pct: float = 0.0
    reversals_per_unit: float = 0.0
    settled_jitter_speed: float = 0.0


# ============================================================================
# Representative Scenario Builders
# ============================================================================

def make_s1_melee_surround_single() -> Tuple[World, int]:
    """S1: 16 Zerglings (r=0.375, speed=4.13) surround 1 stationary Heavy target (r=1.0)."""
    units: List[Unit] = []
    uid = 1
    # 4x4 tight pack of melee units at x in [-8.5, -5.5], y in [-1.5, 1.5]
    for row in range(4):
        for col in range(4):
            units.append(
                Unit(
                    uid=uid,
                    team=0,
                    x=-8.0 + col * 0.85,
                    y=-1.275 + row * 0.85,
                    radius=0.375,
                    max_speed=4.13,
                    weapon_range=0.15,
                    dps=14.0,
                    order=OrderKind.ATTACK_MOVE,
                    goal_x=2.0,
                    goal_y=0.0,
                )
            )
            uid += 1
    # Single large target at (0, 0) on HoldPosition (doesn't chase so we measure pure surround)
    units.append(
        Unit(
            uid=uid,
            team=1,
            x=0.0,
            y=0.0,
            radius=1.0,
            max_speed=2.5,
            weapon_range=0.15,
            dps=0.0,
            hp=5000.0,
            max_hp=5000.0,
            order=OrderKind.HOLD_POSITION,
        )
    )
    return World(units=units, combat_damage_enabled=False), 150  # 6.0s


def make_s2_melee_spillover_retarget() -> Tuple[World, int]:
    """S2: 28 Zerglings vs 5 Enemies (1 vanguard slightly forward + 4 neighbors).
    Tests fanning out + spillover retargeting when the vanguard enemy gets surrounded!
    """
    units: List[Unit] = []
    uid = 1
    for row in range(7):
        for col in range(4):
            units.append(
                Unit(
                    uid=uid,
                    team=0,
                    x=-8.5 + col * 0.82,
                    y=-2.46 + row * 0.82,
                    radius=0.375,
                    max_speed=4.13,
                    weapon_range=0.15,
                    dps=14.0,
                    order=OrderKind.ATTACK_MOVE,
                    goal_x=4.0,
                    goal_y=0.0,
                )
            )
            uid += 1

    # Enemy formation: Enemy 1 at (-0.8, 0.0) is closest to ALL 28 Zerglings!
    # Enemies 2..5 stand nearby at (0.8, +/-1.6) and (1.4, +/-3.2).
    enemy_coords = [
        (-0.8, 0.0),
        (0.6, 1.6),
        (0.6, -1.6),
        (1.3, 3.2),
        (1.3, -3.2),
    ]
    for ex, ey in enemy_coords:
        units.append(
            Unit(
                uid=uid,
                team=1,
                x=ex,
                y=ey,
                radius=0.55,
                max_speed=3.0,
                weapon_range=0.15,
                dps=0.0,
                hp=5000.0,
                max_hp=5000.0,
                order=OrderKind.HOLD_POSITION,
            )
        )
        uid += 1
    return World(units=units, combat_damage_enabled=False), 160  # 6.4s


def make_s3_ranged_concave_bloom() -> Tuple[World, int]:
    """S3: 24 Marines (range=5.0) in a tight 6x4 box A-moving into 4 stationary enemies.
    Tests ball-to-concave crescent bloom without shoving front rank forward!
    """
    units: List[Unit] = []
    uid = 1
    for row in range(4):
        for col in range(6):
            units.append(
                Unit(
                    uid=uid,
                    team=0,
                    x=-12.0 + col * 0.82,
                    y=-1.23 + row * 0.82,
                    radius=0.375,
                    max_speed=3.15,
                    weapon_range=5.0,
                    dps=9.8,
                    scan_range=10.0,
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
                radius=0.5,
                max_speed=3.0,
                weapon_range=5.0,
                dps=0.0,
                hp=5000.0,
                max_hp=5000.0,
                order=OrderKind.HOLD_POSITION,
            )
        )
        uid += 1
    return World(units=units, combat_damage_enabled=False), 175  # 7.0s


def make_s4_narrow_choke_wall_march() -> Tuple[World, int]:
    """S4: 16 units marching toward a narrow gap in a wall (gap width = 2.4, unit diam = 0.75).
    Specifically reproduces the user's bug: units start within/near gap width, push outer units
    wider than the gap, and we test whether outer units grind against the wall or funnel cleanly!
    """
    units: List[Unit] = []
    uid = 1
    for row in range(4):
        for col in range(4):
            units.append(
                Unit(
                    uid=uid,
                    team=0,
                    x=-6.5 + col * 0.85,
                    y=-1.275 + row * 0.85,
                    radius=0.375,
                    max_speed=3.5,
                    order=OrderKind.MOVE,
                    goal_x=8.0,
                    goal_y=0.0,
                )
            )
            uid += 1

    # Wall at x = 0 with a narrow passage y in [-1.2, +1.2] (plus corridor thickness x in [0, 1.5]!)
    walls = [
        WallSegment(0.0, 1.2, 0.0, 12.0),
        WallSegment(0.0, -1.2, 0.0, -12.0),
        WallSegment(0.0, 1.2, 1.5, 1.2),
        WallSegment(0.0, -1.2, 1.5, -1.2),
        WallSegment(1.5, 1.2, 1.5, 12.0),
        WallSegment(1.5, -1.2, 1.5, -12.0),
    ]
    return World(units=units, walls=walls, portals=[]), 220  # ZERO portal hints!


def make_s4b_blind_wide_choke() -> Tuple[World, int]:
    """S4b: Torture test! 20 units start 3x WIDER than the narrow tunnel gap (y in [-3.2, +3.2] vs [-1.15, +1.15])
    with ZERO portal hints, only raw wall segments and goal=(8.0, 0.0).
    """
    units: List[Unit] = []
    uid = 1
    for row in range(10):
        for col in range(2):
            units.append(
                Unit(
                    uid=uid,
                    team=0,
                    x=-4.8 + col * 0.9,
                    y=-3.15 + row * 0.70,
                    radius=0.375,
                    max_speed=3.5,
                    order=OrderKind.MOVE,
                    goal_x=8.0,
                    goal_y=0.0,
                )
            )
            uid += 1
    walls = [
        WallSegment(0.0, 1.15, 0.0, 12.0),
        WallSegment(0.0, -1.15, 0.0, -12.0),
        WallSegment(0.0, 1.15, 1.6, 1.15),
        WallSegment(0.0, -1.15, 1.6, -1.15),
        WallSegment(1.6, 1.15, 1.6, 12.0),
        WallSegment(1.6, -1.15, 1.6, -12.0),
    ]
    return World(units=units, walls=walls, portals=[]), 250


def make_s5a_friendly_idle_stream() -> Tuple[World, int]:
    """S5a: 6 movers march straight through a 2-rank block of 10 IDLE friendly units."""
    units: List[Unit] = []
    uid = 1
    # 6 movers on the left ordered to (+6, y)
    for i in range(6):
        y = -2.0 + i * 0.8
        units.append(
            Unit(
                uid=uid,
                team=0,
                x=-5.0,
                y=y,
                radius=0.375,
                max_speed=3.5,
                order=OrderKind.MOVE,
                goal_x=6.0,
                goal_y=y * 0.5,
            )
        )
        uid += 1
    # 10 idle friendly units standing in the middle at x in [-0.5, 0.4]
    for col in range(2):
        for row in range(5):
            units.append(
                Unit(
                    uid=uid,
                    team=0,
                    x=-0.4 + col * 0.85,
                    y=-1.7 + row * 0.85,
                    radius=0.375,
                    max_speed=3.5,
                    order=OrderKind.IDLE,
                )
            )
            uid += 1
    return World(units=units), 140


def make_s5b_hold_position_wall() -> Tuple[World, int]:
    """S5b: 7 HoldPosition friendly units form a tight wall blocking the direct path;
    8 movers must wrap around the ends with ZERO displacement of HoldPosition units!
    """
    units: List[Unit] = []
    uid = 1
    for row in range(4):
        for col in range(2):
            units.append(
                Unit(
                    uid=uid,
                    team=0,
                    x=-5.5 + col * 0.85,
                    y=-1.275 + row * 0.85,
                    radius=0.375,
                    max_speed=3.5,
                    order=OrderKind.MOVE,
                    goal_x=5.5,
                    goal_y=0.0,
                )
            )
            uid += 1
    # Tight HoldPosition line at x = 0, y in [-2.25, +2.25]
    for i in range(7):
        units.append(
            Unit(
                uid=uid,
                team=0,
                x=0.0,
                y=-2.25 + i * 0.75,
                radius=0.375,
                max_speed=3.5,
                order=OrderKind.HOLD_POSITION,
            )
        )
        uid += 1
    return World(units=units), 180


def make_s6_counterflow_corridor() -> Tuple[World, int]:
    """S6: Two groups of 10 friendly units march head-on through each other in a walled corridor."""
    units: List[Unit] = []
    uid = 1
    for row in range(5):
        for col in range(2):
            y = -1.6 + row * 0.8
            units.append(
                Unit(
                    uid=uid,
                    team=0,
                    x=-6.0 + col * 0.85,
                    y=y,
                    radius=0.375,
                    max_speed=3.5,
                    order=OrderKind.MOVE,
                    goal_x=6.0,
                    goal_y=y,
                )
            )
            uid += 1
    for row in range(5):
        for col in range(2):
            y = -1.6 + row * 0.8 + 0.05  # near-exact head-on!
            units.append(
                Unit(
                    uid=uid,
                    team=0,
                    x=6.0 - col * 0.85,
                    y=y,
                    radius=0.375,
                    max_speed=3.5,
                    order=OrderKind.MOVE,
                    goal_x=-6.0,
                    goal_y=y,
                )
            )
            uid += 1
    walls = [
        WallSegment(-10.0, 2.6, 10.0, 2.6),
        WallSegment(-10.0, -2.6, 10.0, -2.6),
    ]
    return World(units=units, walls=walls), 180


def make_s7_mixed_melee_ranged_clash() -> Tuple[World, int]:
    """S7: Mixed army! 12 Zerglings (starting BEHIND 12 Marines!) + 12 Marines vs 6 Zealot/Stalker enemies.
    Tests fast melee streaming past allied ranged firing line + wrapping enemies while Marines form concave!
    """
    units: List[Unit] = []
    uid = 1
    # 12 Marines in front at x in [-8.5, -7.7]
    for row in range(6):
        for col in range(2):
            units.append(
                Unit(
                    uid=uid,
                    team=0,
                    x=-8.5 + col * 0.85,
                    y=-2.125 + row * 0.85,
                    radius=0.375,
                    max_speed=3.15,
                    weapon_range=5.0,
                    dps=9.8,
                    order=OrderKind.ATTACK_MOVE,
                    goal_x=3.0,
                    goal_y=0.0,
                )
            )
            uid += 1
    # 12 fast Zerglings starting BEHIND the Marines at x in [-10.8, -10.0]
    for row in range(6):
        for col in range(2):
            units.append(
                Unit(
                    uid=uid,
                    team=0,
                    x=-10.8 + col * 0.85,
                    y=-2.125 + row * 0.85,
                    radius=0.375,
                    max_speed=4.13,
                    weapon_range=0.15,
                    dps=14.0,
                    order=OrderKind.ATTACK_MOVE,
                    goal_x=3.0,
                    goal_y=0.0,
                )
            )
            uid += 1

    # 6 enemies in two ranks
    for ex, ey, rng in [
        (1.5, -1.4, 0.15),
        (1.5, 0.0, 0.15),
        (1.5, 1.4, 0.15),
        (3.2, -1.2, 5.0),
        (3.2, 0.0, 5.0),
        (3.2, 1.2, 5.0),
    ]:
        units.append(
            Unit(
                uid=uid,
                team=1,
                x=ex,
                y=ey,
                radius=0.55,
                max_speed=3.0,
                weapon_range=rng,
                dps=0.0,
                hp=5000.0,
                max_hp=5000.0,
                order=OrderKind.HOLD_POSITION,
            )
        )
        uid += 1
    return World(units=units, combat_damage_enabled=False), 180


def make_s8_large_clash_200v200(seed: int = 42) -> Tuple[World, int]:
    """S8: 120 vs 120 (240 units) active mutual AttackMove battle for scaling & symmetry."""
    rng = np.random.default_rng(seed)
    units: List[Unit] = []
    uid = 1
    for team, sign in [(0, -1.0), (1, 1.0)]:
        for row in range(15):
            for col in range(8):
                is_ranged = col >= 4
                jx = float(rng.uniform(-0.05, 0.05))
                jy = float(rng.uniform(-0.05, 0.05))
                units.append(
                    Unit(
                        uid=uid,
                        team=team,
                        x=sign * (6.0 + col * 0.9) + jx,
                        y=(-6.3 + row * 0.9) + jy,
                        radius=0.375,
                        max_speed=3.15 if is_ranged else 4.13,
                        weapon_range=5.0 if is_ranged else 0.15,
                        dps=10.0,
                        hp=120.0,
                        max_hp=120.0,
                        scan_range=12.0,
                        order=OrderKind.ATTACK_MOVE,
                        goal_x=-sign * 10.0,
                        goal_y=(-6.3 + row * 0.9),
                    )
                )
                uid += 1
    return World(units=units, combat_damage_enabled=True), 100


def make_s9_live_battle_line() -> Tuple[World, int]:
    """S9: Live-damage battle! 32 Zerglings vs 8 Enemy Defenders (4 front Zealots + 4 rear Marines).
    Tests full surround + neighbor retargeting + dynamic target switching as front enemies die!
    """
    units: List[Unit] = []
    uid = 1
    for row in range(8):
        for col in range(4):
            units.append(
                Unit(
                    uid=uid,
                    team=0,
                    x=-8.5 + col * 0.82,
                    y=-2.87 + row * 0.82,
                    radius=0.375,
                    max_speed=4.13,
                    weapon_range=0.15,
                    dps=18.0,
                    hp=65.0,
                    max_hp=65.0,
                    order=OrderKind.ATTACK_MOVE,
                    goal_x=4.0,
                    goal_y=0.0,
                )
            )
            uid += 1
    # 4 front melee defenders + 4 rear ranged defenders
    for i, ey in enumerate((-2.4, -0.8, 0.8, 2.4)):
        units.append(
            Unit(
                uid=uid,
                team=1,
                x=0.5 + (0.4 if i in (0, 3) else -0.3),
                y=ey,
                radius=0.50,
                max_speed=3.15,
                weapon_range=0.15,
                dps=16.0,
                hp=160.0,
                max_hp=160.0,
                order=OrderKind.HOLD_POSITION,
            )
        )
        uid += 1
    for ey in (-2.0, -0.7, 0.7, 2.0):
        units.append(
            Unit(
                uid=uid,
                team=1,
                x=2.3,
                y=ey,
                radius=0.375,
                max_speed=3.15,
                weapon_range=5.0,
                dps=12.0,
                hp=90.0,
                max_hp=90.0,
                order=OrderKind.HOLD_POSITION,
            )
        )
        uid += 1
    return World(units=units, combat_damage_enabled=True), 180

