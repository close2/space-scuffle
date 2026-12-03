"""Clean-Sheet Crowd & Combat Algorithms — Round 3 Hardened Edition (24-Scenario Suite).

Compares four distinct paradigms:
1. 1_BaselineJacobi      : Nearest-enemy center + straight-to-goal + Jacobi PBD.
2. 2_AsymmetricORCA      : Open-arc targeting + van den Berg ORCA LP + safety clamp.
3. 3_ContinuumEikonal    : Local Eikonal/Dijkstra flow fields on 0.4u cost grid + push pass.
4. 4_UnifiedSC2Horizon   : SC1/SC2 Hierarchical Push Priority + Occlusion/Lead-Aware Open-Arc
                           Engagement Frontier + Rotation-Invariant Multi-Hop Wall-Corner Unwrap
                           + Exact Analytical 1D Polar Horizon + Hard-Clamped Lateral-Parting Solver.
"""

from __future__ import annotations
import heapq
import math
from typing import Dict, List, Optional, Tuple
import numpy as np

from sim_env import DT, OrderKind, Unit, WallSegment, World, segment_intersects_wall

TWO_PI = 2.0 * math.pi


def wrap_angle(a: float) -> float:
    return (a + math.pi) % TWO_PI - math.pi


def angular_diff(a: float, b: float) -> float:
    return (a - b + math.pi) % TWO_PI - math.pi


class SetTargetsResult:
    def __init__(self, hit_targets_team0: set[int]):
        self.hit_targets_team0 = hit_targets_team0


# ============================================================================
# Shared Combat State & Exact Wall Settlement
# ============================================================================

def update_combat_engagement(world: World) -> SetTargetsResult:
    """Updates `is_attacking` at tick start when a valid target is inside weapon range."""
    units = world.units
    world.grid.build(units)
    attacking_flags: List[bool] = [False] * len(units)
    hit_targets_team0: set[int] = set()

    for i, u in enumerate(units):
        if not u.alive:
            continue
        if u.order in (OrderKind.MOVE, OrderKind.IDLE):
            u.is_attacking = False
            continue

        best_in_range: int = -1
        best_key: Tuple[float, int] = (1e9, 10**9)
        max_r = u.radius + 1.2 + u.weapon_range + 0.05
        for j in world.grid.query(u.x, u.y, max_r):
            other = units[j]
            if not other.alive or other.team == u.team:
                continue
            if u.order == OrderKind.ATTACK_TARGET and other.uid != u.target_id:
                continue
            d = math.hypot(other.x - u.x, other.y - u.y)
            reach = u.engagement_center_dist(other) + 0.02
            if d <= reach:
                score = round(d - (0.25 if other.uid == u.target_id else 0.0), 9)
                cand_key = (score, other.uid)
                if cand_key < best_key:
                    best_key = cand_key
                    best_in_range = j

        if best_in_range >= 0:
            attacking_flags[i] = True
            target_u = units[best_in_range]
            if u.order != OrderKind.ATTACK_TARGET:
                u.target_id = target_u.uid
            if u.engaged_Initial_x is None:
                u.engaged_Initial_x = u.x
                u.engaged_Initial_y = u.y
            if u.team == 0:
                hit_targets_team0.add(target_u.uid)
            dmg = u.dps * DT
            world.total_damage_by_team[u.team] = world.total_damage_by_team.get(u.team, 0.0) + dmg
            if world.combat_damage_enabled:
                target_u.hp -= dmg
        else:
            attacking_flags[i] = False

    for i, flag in enumerate(attacking_flags):
        units[i].is_attacking = flag

    return SetTargetsResult(hit_targets_team0=hit_targets_team0)


def settle_walls(
    x: float,
    y: float,
    ref_x: float,
    ref_y: float,
    radius: float,
    walls: List[WallSegment],
) -> Tuple[float, float]:
    """Projects disc (x, y, radius) outside walls, using tick-start (ref_x, ref_y) side
    if a strong push pressed the center almost onto a thin wall segment (prevents wall tunneling!).
    """
    for _ in range(4):
        moved = False
        for w in walls:
            cx, cy, dist = w.closest_point(x, y)
            if dist < radius:
                # Check reference side so a unit never flips across a 0-thickness wall!
                rcx, rcy, rdist = w.closest_point(ref_x, ref_y)
                wx, wy = w.bx - w.ax, w.by - w.ay
                wlen = max(1e-9, math.hypot(wx, wy))
                wnx, wny = -wy / wlen, wx / wlen
                ref_side = (ref_x - rcx) * wnx + (ref_y - rcy) * wny

                if dist > 1e-6 and ((x - cx) * wnx + (y - cy) * wny) * ref_side >= -1e-6:
                    nx, ny = (x - cx) / dist, (y - cy) / dist
                    pen = radius - dist + 1e-4
                else:
                    # Crossed or hit exact wall line: restore onto tick-start side!
                    sign = 1.0 if ref_side >= 0.0 else -1.0
                    nx, ny = wnx * sign, wny * sign
                    signed_cur = (x - cx) * nx + (y - cy) * ny
                    pen = radius - signed_cur + 1e-4

                x += nx * pen
                y += ny * pen
                moved = True
        if not moved:
            break
    return x, y


# ============================================================================
# Rotation-Invariant, Radius-Exact Local Wall-Corner Visibility Graph (Cached)
# ============================================================================

_VIS_GRAPH_CACHE: Dict[
    Tuple[int, Tuple[Tuple[float, float, float, float], ...]],
    Tuple[List[Tuple[float, float]], List[List[Tuple[int, float]]]],
] = {}


def get_wall_vis_graph(
    radius: float, walls: List[WallSegment]
) -> Tuple[List[Tuple[float, float]], List[List[Tuple[int, float]]]]:
    """Builds (and caches per unit radius & wall layout) the exact radius-inflated corner
    visibility graph using rotation-invariant wall tangent/normal offsets + gap midpoints!
    """
    r_key = int(round(radius * 1000))
    w_sig = tuple((round(w.ax, 3), round(w.ay, 3), round(w.bx, 3), round(w.by, 3)) for w in walls)
    cache_key = (r_key, w_sig)
    cached = _VIS_GRAPH_CACHE.get(cache_key)
    if cached is not None:
        return cached

    nodes: List[Tuple[float, float]] = []
    off = radius + 0.14
    min_clear = radius + 0.025

    def try_add(px: float, py: float) -> None:
        if any(w.closest_point(px, py)[2] < min_clear for w in walls):
            return
        for ex_x, ex_y in nodes:
            if math.hypot(px - ex_x, py - ex_y) < 0.22:
                return
        nodes.append((px, py))

    # 1. Rotation-invariant offsets around every wall endpoint along wall tangent & normals!
    endpoints: List[Tuple[float, float]] = []
    for w in walls:
        wx, wy = w.bx - w.ax, w.by - w.ay
        wlen = max(1e-9, math.hypot(wx, wy))
        tx, ty = wx / wlen, wy / wlen
        nx, ny = -ty, tx
        local_dirs = [
            (tx, ty),
            (-tx, -ty),
            (nx, ny),
            (-nx, -ny),
            (0.7071 * (tx + nx), 0.7071 * (ty + ny)),
            (0.7071 * (tx - nx), 0.7071 * (ty - ny)),
            (0.7071 * (-tx + nx), 0.7071 * (-ty + ny)),
            (0.7071 * (-tx - nx), 0.7071 * (-ty - ny)),
        ]
        for ex, ey in ((w.ax, w.ay), (w.bx, w.by)):
            endpoints.append((ex, ey))
            for dx, dy in local_dirs:
                try_add(ex + dx * off, ey + dy * off)

    # 2. Midpoints of narrow SimCity apertures between nearby wall endpoints!
    for idx_a in range(len(endpoints)):
        ax, ay = endpoints[idx_a]
        for idx_b in range(idx_a + 1, len(endpoints)):
            bx, by = endpoints[idx_b]
            gap_d = math.hypot(bx - ax, by - ay)
            if 2.0 * radius + 0.05 <= gap_d <= 4.5:
                mx, my = 0.5 * (ax + bx), 0.5 * (ay + by)
                try_add(mx, my)
                # Also slightly before & after aperture along perpendicular to gap
                gx, gy = (bx - ax) / gap_d, (by - ay) / gap_d
                px, py = -gy, gx
                try_add(mx + px * (radius + 0.2), my + py * (radius + 0.2))
                try_add(mx - px * (radius + 0.2), my - py * (radius + 0.2))

    # 3. Precompute passable visibility edges for this exact unit radius!
    pad = radius * 0.96
    adj: List[List[Tuple[int, float]]] = [[] for _ in range(len(nodes))]
    for i_n in range(len(nodes)):
        x1, y1 = nodes[i_n]
        for j_n in range(i_n + 1, len(nodes)):
            x2, y2 = nodes[j_n]
            if not any(segment_intersects_wall(x1, y1, x2, y2, w, pad) for w in walls):
                d = math.hypot(x2 - x1, y2 - y1)
                adj[i_n].append((j_n, d))
                adj[j_n].append((i_n, d))

    res = (nodes, adj)
    _VIS_GRAPH_CACHE[cache_key] = res
    return res


def unwrap_wall_corner_aim(
    ux: float, uy: float, gx: float, gy: float, radius: float, walls: List[WallSegment]
) -> Tuple[float, float]:
    """Multi-hop, rotation-invariant, radius-exact wall corner unwrapping!
    - Fast O(walls) exit when straight line U->G is passable for `radius`.
    - Otherwise runs a tiny Dijkstra over the <=30 cached corner nodes to route cleanly out of
      U-pockets (S15), S-bend doglegs (S16), SimCity size filters (S19), and angled chokes (S24)!
    """
    if not walls:
        return gx, gy
    pad = radius * 0.95
    if not any(segment_intersects_wall(ux, uy, gx, gy, w, pad) for w in walls):
        return gx, gy

    nodes, adj = get_wall_vis_graph(radius, walls)
    if not nodes:
        return gx, gy

    m = len(nodes)
    # Node indices: 0..m-1 = corners, m = goal
    INF = 1e18
    dist = [INF] * (m + 1)
    first_hop = [-1] * (m + 1)
    pq: List[Tuple[float, int]] = []

    for k, (cx, cy) in enumerate(nodes):
        d_uc = math.hypot(cx - ux, cy - uy)
        if d_uc < 0.16:
            # Already standing on corner k: allow stepping to its neighbors!
            dist[k] = 0.0
            first_hop[k] = -2  # expand neighbors as first hop
            heapq.heappush(pq, (0.0, k))
        elif not any(segment_intersects_wall(ux, uy, cx, cy, w, pad) for w in walls):
            dist[k] = d_uc
            first_hop[k] = k
            heapq.heappush(pq, (d_uc, k))

    # Pre-check which corners can see Goal directly
    can_see_goal = [
        not any(segment_intersects_wall(cx, cy, gx, gy, w, pad) for w in walls)
        for (cx, cy) in nodes
    ]

    while pq:
        d_cur, u_idx = heapq.heappop(pq)
        if u_idx == m:
            hop = first_hop[m]
            if 0 <= hop < m:
                return nodes[hop]
            break
        if d_cur > dist[u_idx] + 1e-9:
            continue

        if can_see_goal[u_idx]:
            cx, cy = nodes[u_idx]
            nd_g = d_cur + math.hypot(gx - cx, gy - cy)
            if nd_g < dist[m] - 1e-9 and first_hop[u_idx] >= 0:
                dist[m] = nd_g
                first_hop[m] = first_hop[u_idx]
                heapq.heappush(pq, (nd_g, m))

        for v_idx, w_uv in adj[u_idx]:
            nd = d_cur + w_uv
            if nd < dist[v_idx] - 1e-9:
                dist[v_idx] = nd
                first_hop[v_idx] = v_idx if first_hop[u_idx] == -2 else first_hop[u_idx]
                heapq.heappush(pq, (nd, v_idx))

    # If goal itself is completely sealed behind a wall-off (e.g. S13 Zealot Wall-Off!),
    # aim straight toward goal so units press up to the barrier cleanly.
    return gx, gy


# ============================================================================
# Shared Circle Interval Algebra
# ============================================================================

def subtract_intervals_on_circle(blocked: List[Tuple[float, float]]) -> List[Tuple[float, float]]:
    segs: List[Tuple[float, float]] = []
    for c, hw in blocked:
        if hw <= 1e-6:
            continue
        if hw >= math.pi - 1e-6:
            return []
        a = wrap_angle(c - hw)
        b = wrap_angle(c + hw)
        if a <= b:
            segs.append((a, b))
        else:
            segs.append((-math.pi, b))
            segs.append((a, math.pi))
    if not segs:
        return [(-math.pi, math.pi)]
    segs.sort(key=lambda s: s[0])
    merged: List[Tuple[float, float]] = [segs[0]]
    for a, b in segs[1:]:
        la, lb = merged[-1]
        if a <= lb + 1e-5:
            merged[-1] = (la, max(lb, b))
        else:
            merged.append((a, b))
    free: List[Tuple[float, float]] = []
    cur = -math.pi
    for a, b in merged:
        if a > cur + 1e-4:
            free.append((cur, a))
        cur = max(cur, b)
    if cur < math.pi - 1e-4:
        free.append((cur, math.pi))
    return free


# ============================================================================
# SC1 / SC2 Hierarchical Push-Priority Contact Solver + Hard Non-Tunneling Clamp
# ============================================================================

def is_unpushable_by(target: Unit, target_attacking: bool, pusher: Unit) -> bool:
    """SC1/SC2 Push Rule:
    - Dead units: ignored elsewhere.
    - Enemies: NEVER pushable!
    - Friendly HoldPosition: NEVER pushable (even by higher push_priority — classic SC1/SC2 Hold block!).
    - Friendly higher push_priority (`target.push_priority > pusher.push_priority`): unpushable by lower tier!
    - Friendly equal push_priority (`target.push_priority == pusher.push_priority`):
      unpushable when `target` is actively attacking (preserves crisp concaves & surrounds!).
    - Friendly strictly LOWER push_priority (`target.push_priority < pusher.push_priority`):
      PUSHABLE even if `target` is attacking or moving! (Allows Ultralisks/Thors to part Marines!)
    """
    if target.team != pusher.team:
        return True
    if target.order == OrderKind.HOLD_POSITION:
        return True
    if target.push_priority > pusher.push_priority:
        return True
    if target.push_priority == pusher.push_priority and target_attacking:
        return True
    return False


def resolve_contacts_jacobi(
    world: World,
    pos_x: np.ndarray,
    pos_y: np.ndarray,
    snap_x: np.ndarray,
    snap_y: np.ndarray,
    snap_vx: np.ndarray,
    snap_vy: np.ndarray,
    snap_attacking: np.ndarray,
    iterations: int = 16,
    lateral_parting: bool = False,
) -> None:
    """Order-independent Jacobi solver with:
    1. SC1/SC2 hierarchical `push_priority` (high priority parts low-priority moving/attacking allies!)
    2. Lateral lane-parting perpendicular to mover's heading
    3. Hard unilateral non-tunneling clamp against enemies, HoldPosition, and walls (0 breaches in S13!)
    """
    units = world.units
    n = len(units)
    dx_acc = np.zeros(n, dtype=np.float64)
    dy_acc = np.zeros(n, dtype=np.float64)
    counts = np.zeros(n, dtype=np.float64)

    abs_fixed = np.array(
        [(not u.alive) or u.order == OrderKind.HOLD_POSITION for u in units],
        dtype=bool,
    )

    for it in range(iterations):
        if it % 4 == 0:
            for i, u in enumerate(units):
                u.x = float(pos_x[i])
                u.y = float(pos_y[i])
            world.grid.build(units)

        dx_acc.fill(0.0)
        dy_acc.fill(0.0)
        counts.fill(0.0)

        # Sub-pass A: Pairwise weighted Jacobi impulses + lateral parting
        for i in range(n):
            ui = units[i]
            if not ui.alive:
                continue
            xi, yi = float(pos_x[i]), float(pos_y[i])
            for j in world.grid.query(xi, yi, ui.radius + 1.25):
                if j <= i:
                    continue
                uj = units[j]
                if not uj.alive:
                    continue
                xj, yj = float(pos_x[j]), float(pos_y[j])
                rx = xj - xi
                ry = yj - yi
                dist = math.hypot(rx, ry)
                min_d = ui.radius + uj.radius
                if dist >= min_d - 1e-6:
                    continue

                # Use tick-start relative direction if centers got crushed dangerously close
                if dist > 0.25 * min_d:
                    nx, ny = rx / dist, ry / dist
                else:
                    srx = float(snap_x[j] - snap_x[i])
                    sry = float(snap_y[j] - snap_y[i])
                    sd = math.hypot(srx, sry)
                    if sd > 1e-6:
                        nx, ny = srx / sd, sry / sd
                    else:
                        nx, ny = (1.0 if ui.uid < uj.uid else -1.0), 0.0
                overlap = min_d - dist

                i_fixed_vs_j = is_unpushable_by(ui, bool(snap_attacking[i]), uj)
                j_fixed_vs_i = is_unpushable_by(uj, bool(snap_attacking[j]), ui)

                if ui.team != uj.team:
                    # Enemies never shove stationary enemies; moving enemies split only by own speed
                    si = 0.0 if (abs_fixed[i] or snap_attacking[i]) else math.hypot(float(snap_vx[i]), float(snap_vy[i]))
                    sj = 0.0 if (abs_fixed[j] or snap_attacking[j]) else math.hypot(float(snap_vx[j]), float(snap_vy[j]))
                    if si + sj <= 1e-6:
                        continue
                    wi = si / (si + sj)
                    wj = sj / (si + sj)
                else:
                    if i_fixed_vs_j and j_fixed_vs_i:
                        continue
                    elif i_fixed_vs_j:
                        wi, wj = 0.0, 1.0
                    elif j_fixed_vs_i:
                        wi, wj = 1.0, 0.0
                    elif ui.push_priority > uj.push_priority:
                        wi, wj = 0.08, 0.92
                    elif uj.push_priority > ui.push_priority:
                        wi, wj = 0.92, 0.08
                    else:
                        i_idle = ui.order == OrderKind.IDLE or ui.arrived
                        j_idle = uj.order == OrderKind.IDLE or uj.arrived
                        if i_idle and not j_idle:
                            wi, wj = 0.88, 0.12
                        elif j_idle and not i_idle:
                            wi, wj = 0.12, 0.88
                        else:
                            wi, wj = 0.5, 0.5

                dx_acc[i] -= nx * overlap * wi
                dy_acc[i] -= ny * overlap * wi
                dx_acc[j] += nx * overlap * wj
                dy_acc[j] += ny * overlap * wj
                if wi > 0.0:
                    counts[i] += 1.0
                if wj > 0.0:
                    counts[j] += 1.0

                # Lateral lane-parting when a mover pushes an IDLE ally OR a LOWER-PRIORITY ally!
                if lateral_parting and ui.team == uj.team and it < 6:
                    # Does i part j?
                    i_parts_j = (not j_fixed_vs_i) and (
                        (ui.push_priority > uj.push_priority)
                        or (
                            ui.push_priority == uj.push_priority
                            and (uj.order == OrderKind.IDLE or uj.arrived)
                            and not (ui.order == OrderKind.IDLE or ui.arrived)
                        )
                    )
                    j_parts_i = (not i_fixed_vs_j) and (
                        (uj.push_priority > ui.push_priority)
                        or (
                            uj.push_priority == ui.push_priority
                            and (ui.order == OrderKind.IDLE or ui.arrived)
                            and not (uj.order == OrderKind.IDLE or uj.arrived)
                        )
                    )
                    if i_parts_j and not j_parts_i:
                        mvx, mvy = float(snap_vx[i]), float(snap_vy[i])
                        ms = math.hypot(mvx, mvy)
                        if ms > 0.25:
                            hx, hy = mvx / ms, mvy / ms
                            px, py = -hy, hx
                            side = rx * px + ry * py
                            if side < -1e-5 or (abs(side) <= 1e-5 and ui.uid > uj.uid):
                                px, py = -px, -py
                            lat = min(overlap * 0.95, 0.055)
                            dx_acc[j] += px * lat
                            dy_acc[j] += py * lat
                    elif j_parts_i and not i_parts_j:
                        mvx, mvy = float(snap_vx[j]), float(snap_vy[j])
                        ms = math.hypot(mvx, mvy)
                        if ms > 0.25:
                            hx, hy = mvx / ms, mvy / ms
                            px, py = -hy, hx
                            side = (-rx) * px + (-ry) * py
                            if side < -1e-5 or (abs(side) <= 1e-5 and uj.uid > ui.uid):
                                px, py = -px, -py
                            lat = min(overlap * 0.95, 0.055)
                            dx_acc[i] += px * lat
                            dy_acc[i] += py * lat

        for i in range(n):
            if abs_fixed[i] or not units[i].alive:
                continue
            if counts[i] > 0.0:
                scale = min(1.0, 1.35 / max(1.0, 0.75 * counts[i]))
                pos_x[i] += dx_acc[i] * scale
                pos_y[i] += dy_acc[i] * scale

        # Sub-pass B: Pure-Jacobi Hard Clamp against Walls, HoldPosition, and Stationary Unpushables!
        # Reads strictly from `pre_x, pre_y` so result is 100% independent of unit array order!
        pre_x = pos_x.copy()
        pre_y = pos_y.copy()
        for i in range(n):
            ui = units[i]
            if not ui.alive or abs_fixed[i]:
                continue
            xi, yi = float(pre_x[i]), float(pre_y[i])
            # Sort neighbors by uid for bit-exact order independence!
            nbrs = [j for j in world.grid.query(xi, yi, ui.radius + 1.25) if j != i and units[j].alive]
            nbrs.sort(key=lambda j_idx: units[j_idx].uid)
            for j in nbrs:
                uj = units[j]
                uj_stationary = (
                    uj.order == OrderKind.HOLD_POSITION
                    or bool(snap_attacking[j])
                    or (math.hypot(float(snap_vx[j]), float(snap_vy[j])) <= 1e-5 and uj.team != ui.team)
                )
                if not (uj_stationary and is_unpushable_by(uj, bool(snap_attacking[j]), ui)):
                    continue
                xj, yj = float(pre_x[j]), float(pre_y[j])
                rx = xi - xj
                ry = yi - yj
                d = math.hypot(rx, ry)
                min_d = ui.radius + uj.radius
                if d < min_d:
                    srx = float(snap_x[i] - snap_x[j])
                    sry = float(snap_y[i] - snap_y[j])
                    sd = math.hypot(srx, sry)
                    if d > 0.35 * min_d and (rx * srx + ry * sry) >= 0.0:
                        nx, ny = rx / d, ry / d
                        pen = min_d - d
                    elif sd > 1e-6:
                        nx, ny = srx / sd, sry / sd
                        proj = rx * nx + ry * ny
                        pen = min_d - proj
                    else:
                        nx, ny = (1.0 if ui.uid < uj.uid else -1.0), 0.0
                        pen = min_d - d
                    xi += nx * pen
                    yi += ny * pen

            if world.walls:
                xi, yi = settle_walls(xi, yi, float(snap_x[i]), float(snap_y[i]), ui.radius, world.walls)
            pos_x[i] = xi
            pos_y[i] = yi


# ============================================================================
# ALGORITHM 1: BaselineJacobi (Control)
# ============================================================================

def step_baseline_jacobi(world: World) -> SetTargetsResult:
    res = update_combat_engagement(world)
    units = world.units
    n = len(units)
    snap_x = np.array([u.x for u in units], dtype=np.float64)
    snap_y = np.array([u.y for u in units], dtype=np.float64)
    snap_att = np.array([u.is_attacking for u in units], dtype=bool)
    des_vx = np.zeros(n, dtype=np.float64)
    des_vy = np.zeros(n, dtype=np.float64)

    world.grid.build(units)
    for i, u in enumerate(units):
        if not u.alive or u.order in (OrderKind.IDLE, OrderKind.HOLD_POSITION) or snap_att[i]:
            continue
        gx, gy = u.goal_x, u.goal_y
        if u.order in (OrderKind.ATTACK_MOVE, OrderKind.ATTACK_TARGET):
            best_d = 1e18
            for j in world.grid.query(snap_x[i], snap_y[i], u.scan_range + 2.5):
                other = units[j]
                if not other.alive or other.team == u.team:
                    continue
                if u.order == OrderKind.ATTACK_TARGET and other.uid != u.target_id:
                    continue
                d = math.hypot(snap_x[j] - snap_x[i], snap_y[j] - snap_y[i])
                if d < best_d:
                    best_d = d
                    gx, gy = float(snap_x[j]), float(snap_y[j])
                    if u.order != OrderKind.ATTACK_TARGET:
                        u.target_id = other.uid

        dx = gx - snap_x[i]
        dy = gy - snap_y[i]
        dist = math.hypot(dx, dy)
        if u.order == OrderKind.MOVE and dist < 0.25:
            u.arrived = True
            continue
        u.arrived = False
        if dist > 1e-6:
            spd = min(u.max_speed, dist / DT)
            des_vx[i] = (dx / dist) * spd
            des_vy[i] = (dy / dist) * spd

    pos_x = snap_x + des_vx * DT
    pos_y = snap_y + des_vy * DT
    resolve_contacts_jacobi(
        world, pos_x, pos_y, snap_x, snap_y, des_vx, des_vy, snap_att, iterations=18, lateral_parting=False
    )
    for i, u in enumerate(units):
        u.vx = float(pos_x[i] - snap_x[i]) / DT
        u.vy = float(pos_y[i] - snap_y[i]) / DT
        u.x = float(pos_x[i])
        u.y = float(pos_y[i])
    return res


# ============================================================================
# ALGORITHM 2: AsymmetricORCA
# ============================================================================

def solve_orca_2d(
    lines: List[Tuple[float, float, float, float]],
    max_speed: float,
    pref_vx: float,
    pref_vy: float,
) -> Tuple[float, float]:
    vx, vy = pref_vx, pref_vy
    sp = math.hypot(vx, vy)
    if sp > max_speed:
        vx = vx / sp * max_speed
        vy = vy / sp * max_speed

    for idx, (px, py, dx, dy) in enumerate(lines):
        if dx * (vy - py) - dy * (vx - px) < 0.0:
            dot_p_d = px * dx + py * dy
            disc = dot_p_d * dot_p_d + max_speed * max_speed - (px * px + py * py)
            if disc < 0.0:
                vx *= 0.5
                vy *= 0.5
                continue
            sqrt_disc = math.sqrt(disc)
            t_left = -dot_p_d - sqrt_disc
            t_right = -dot_p_d + sqrt_disc
            feasible = True
            for j in range(idx):
                jpx, jpy, jdx, jdy = lines[j]
                denom = dx * jdy - dy * jdx
                numer = jdx * (py - jpy) - jdy * (px - jpx)
                if abs(denom) <= 1e-9:
                    if numer < 0.0:
                        feasible = False
                        break
                    continue
                t = numer / denom
                if denom > 0.0:
                    t_right = min(t_right, t)
                else:
                    t_left = max(t_left, t)
                if t_left > t_right:
                    feasible = False
                    break
            if not feasible:
                vx *= 0.5
                vy *= 0.5
                continue
            t_opt = dx * (pref_vx - px) + dy * (pref_vy - py)
            t_clamped = max(t_left, min(t_right, t_opt))
            vx = px + t_clamped * dx
            vy = py + t_clamped * dy
    return vx, vy


def step_asymmetric_orca(world: World) -> SetTargetsResult:
    res = update_combat_engagement(world)
    units = world.units
    n = len(units)
    snap_x = np.array([u.x for u in units], dtype=np.float64)
    snap_y = np.array([u.y for u in units], dtype=np.float64)
    snap_vx = np.array([u.vx for u in units], dtype=np.float64)
    snap_vy = np.array([u.vy for u in units], dtype=np.float64)
    snap_att = np.array([u.is_attacking for u in units], dtype=bool)
    out_vx = np.zeros(n, dtype=np.float64)
    out_vy = np.zeros(n, dtype=np.float64)

    world.grid.build(units)
    tau = 0.65
    inv_tau = 1.0 / tau

    for i, u in enumerate(units):
        if not u.alive or u.order in (OrderKind.IDLE, OrderKind.HOLD_POSITION) or snap_att[i]:
            continue
        ux, uy = float(snap_x[i]), float(snap_y[i])
        if u.order in (OrderKind.ATTACK_MOVE, OrderKind.ATTACK_TARGET):
            gx, gy, tid, has_open = select_crowdflow_arc_aim(
                i, snap_x, snap_y, snap_vx, snap_vy, snap_att, units, world.grid, world.walls
            )
            if tid >= 0 and u.order != OrderKind.ATTACK_TARGET:
                u.target_id = tid
            if not has_open and math.hypot(gx - ux, gy - uy) < 0.5:
                continue
        else:
            gx, gy = u.goal_x, u.goal_y

        dx = gx - ux
        dy = gy - uy
        dist = math.hypot(dx, dy)
        if u.order == OrderKind.MOVE and dist < 0.35:
            u.arrived = True
            continue
        u.arrived = False
        if dist <= 1e-6:
            continue

        spd = min(u.max_speed, dist / DT)
        pref_vx = (dx / dist) * spd
        pref_vy = (dy / dist) * spd
        lines: List[Tuple[float, float, float, float]] = []

        for w in world.walls:
            cx, cy, wd = w.closest_point(ux, uy)
            if wd < u.radius + u.max_speed * 0.5:
                nx = (ux - cx) / max(1e-6, wd)
                ny = (uy - cy) / max(1e-6, wd)
                min_v_norm = (u.radius + 0.02 - wd) / 0.25
                lines.append((nx * min_v_norm, ny * min_v_norm, ny, -nx))

        for j in world.grid.query(ux, uy, u.radius + 2.2):
            if j == i:
                continue
            other = units[j]
            if not other.alive:
                continue
            if other.team != u.team and other.uid == u.target_id and u.weapon_range < 0.5:
                continue

            rx = float(snap_x[j]) - ux
            ry = float(snap_y[j]) - uy
            d = math.hypot(rx, ry)
            comb_r = u.radius + other.radius + 0.01
            if d > comb_r + u.max_speed * tau:
                continue

            if is_unpushable_by(other, bool(snap_att[j]), u):
                resp = 1.0
                ovx, ovy = 0.0, 0.0
            elif u.push_priority > other.push_priority or other.order == OrderKind.IDLE or other.arrived:
                resp = 0.12
                ovx, ovy = 0.0, 0.0
            else:
                resp = 0.5
                ovx, ovy = float(snap_vx[j]), float(snap_vy[j])

            rvx = float(snap_vx[i]) - ovx
            rvy = float(snap_vy[i]) - ovy
            if d > comb_r:
                wx = rvx - inv_tau * rx
                wy = rvy - inv_tau * ry
                w_len = math.hypot(wx, wy)
                dot_w_r = wx * rx + wy * ry
                if dot_w_r < 0.0 and dot_w_r * dot_w_r > comb_r * comb_r * (w_len * w_len):
                    unit_wx = wx / max(1e-9, w_len)
                    unit_wy = wy / max(1e-9, w_len)
                    dir_x, dir_y = unit_wy, -unit_wx
                    ux_step = (comb_r * inv_tau - w_len) * unit_wx
                    uy_step = (comb_r * inv_tau - w_len) * unit_wy
                else:
                    leg = math.sqrt(max(0.0, d * d - comb_r * comb_r))
                    cross = rx * wy - ry * wx
                    if cross > -0.02:
                        dir_x = (rx * leg - ry * comb_r) / (d * d)
                        dir_y = (rx * comb_r + ry * leg) / (d * d)
                    else:
                        dir_x = -(rx * leg + ry * comb_r) / (d * d)
                        dir_y = -(-rx * comb_r + ry * leg) / (d * d)
                    dot_v_dir = rvx * dir_x + rvy * dir_y
                    ux_step = dot_v_dir * dir_x - rvx
                    uy_step = dot_v_dir * dir_y - rvy
            else:
                inv_dt = 1.0 / DT
                wx = rvx - inv_dt * rx
                wy = rvy - inv_dt * ry
                w_len = max(1e-6, math.hypot(wx, wy))
                unit_wx, unit_wy = wx / w_len, wy / w_len
                dir_x, dir_y = unit_wy, -unit_wx
                ux_step = (comb_r * inv_dt - w_len) * unit_wx
                uy_step = (comb_r * inv_dt - w_len) * unit_wy

            lines.append((float(snap_vx[i]) + resp * ux_step, float(snap_vy[i]) + resp * uy_step, dir_x, dir_y))

        vx, vy = solve_orca_2d(lines, u.max_speed, pref_vx, pref_vy)
        out_vx[i], out_vy[i] = vx, vy

    pos_x = snap_x + out_vx * DT
    pos_y = snap_y + out_vy * DT
    resolve_contacts_jacobi(
        world, pos_x, pos_y, snap_x, snap_y, out_vx, out_vy, snap_att, iterations=14, lateral_parting=True
    )
    for i, u in enumerate(units):
        u.vx = float(pos_x[i] - snap_x[i]) / DT
        u.vy = float(pos_y[i] - snap_y[i]) / DT
        u.x = float(pos_x[i])
        u.y = float(pos_y[i])
    return res


# ============================================================================
# ALGORITHM 3: ContinuumEikonal (Local Geodesic Wavefront Flow Field + Push)
# ============================================================================

def compute_eikonal_field(
    xmin: float, ymin: float, nx: int, ny: int, h: float, cost_grid: np.ndarray, sources: List[Tuple[int, int, float]]
) -> np.ndarray:
    INF = 1e12
    phi = np.full((nx, ny), INF, dtype=np.float64)
    pq: List[Tuple[float, int, int]] = []
    for ix, iy, val in sources:
        if 0 <= ix < nx and 0 <= iy < ny and cost_grid[ix, iy] < 1e8:
            if val < phi[ix, iy]:
                phi[ix, iy] = val
                heapq.heappush(pq, (val, ix, iy))
    nbrs = [
        (1, 0, 1.0), (-1, 0, 1.0), (0, 1, 1.0), (0, -1, 1.0),
        (1, 1, 1.41421356), (1, -1, 1.41421356), (-1, 1, 1.41421356), (-1, -1, 1.41421356),
    ]
    while pq:
        d, x, y = heapq.heappop(pq)
        if d > phi[x, y] + 1e-9:
            continue
        for dx, dy, step_len in nbrs:
            xx, yy = x + dx, y + dy
            if 0 <= xx < nx and 0 <= yy < ny:
                c = float(cost_grid[xx, yy])
                if c >= 1e8:
                    continue
                if dx != 0 and dy != 0:
                    if cost_grid[x + dx, y] >= 1e8 or cost_grid[x, y + dy] >= 1e8:
                        continue
                nd = d + step_len * h * c
                if nd < phi[xx, yy] - 1e-9:
                    phi[xx, yy] = nd
                    heapq.heappush(pq, (nd, xx, yy))
    return phi


def sample_flow_grad(px: float, py: float, xmin: float, ymin: float, h: float, phi: np.ndarray) -> Tuple[float, float]:
    nx, ny = phi.shape
    ix = max(1, min(nx - 2, int(round((px - xmin) / h - 0.5))))
    iy = max(1, min(ny - 2, int(round((py - ymin) / h - 0.5))))
    c0 = phi[ix, iy]
    if c0 >= 1e11:
        best_v = c0
        bx, by = 0.0, 0.0
        for dx in (-1, 0, 1):
            for dy in (-1, 0, 1):
                v = phi[ix + dx, iy + dy]
                if v < best_v:
                    best_v = v
                    bx, by = float(dx), float(dy)
        nrm = math.hypot(bx, by)
        return (bx / nrm, by / nrm) if nrm > 0 else (0.0, 0.0)
    vl = phi[ix - 1, iy] if phi[ix - 1, iy] < 1e11 else c0
    vr = phi[ix + 1, iy] if phi[ix + 1, iy] < 1e11 else c0
    vd = phi[ix, iy - 1] if phi[ix, iy - 1] < 1e11 else c0
    vu = phi[ix, iy + 1] if phi[ix, iy + 1] < 1e11 else c0
    gx, gy = -(vr - vl), -(vu - vd)
    gn = math.hypot(gx, gy)
    return (gx / gn, gy / gn) if gn > 1e-9 else (0.0, 0.0)


def step_continuum_eikonal(world: World) -> SetTargetsResult:
    res = update_combat_engagement(world)
    units = world.units
    n = len(units)
    snap_x = np.array([u.x for u in units], dtype=np.float64)
    snap_y = np.array([u.y for u in units], dtype=np.float64)
    snap_att = np.array([u.is_attacking for u in units], dtype=bool)
    des_vx = np.zeros(n, dtype=np.float64)
    des_vy = np.zeros(n, dtype=np.float64)

    alive_mask = [u.alive for u in units]
    if not any(alive_mask):
        return res
    xmin = float(np.min(snap_x[alive_mask])) - 3.5
    xmax = float(np.max(snap_x[alive_mask])) + 3.5
    ymin = float(np.min(snap_y[alive_mask])) - 3.5
    ymax = float(np.max(snap_y[alive_mask])) + 3.5
    for u in units:
        if u.alive and u.order in (OrderKind.MOVE, OrderKind.ATTACK_MOVE):
            xmin = min(xmin, u.goal_x - 2.0)
            xmax = max(xmax, u.goal_x + 2.0)
            ymin = min(ymin, u.goal_y - 2.0)
            ymax = max(ymax, u.goal_y + 2.0)

    h = 0.42
    nx = max(8, int(math.ceil((xmax - xmin) / h)) + 1)
    ny = max(8, int(math.ceil((ymax - ymin) / h)) + 1)
    field_cache: Dict[Tuple[int, int, int, int, int, int], np.ndarray] = {}

    def get_field(
        team: int, order: OrderKind, q1: int, q2: int, r_q: int, prio: int, u_rad: float, w_range: float, gx: float, gy: float, focus_tid: int
    ) -> np.ndarray:
        key = (team, int(order), q1, q2, r_q, prio)
        if key in field_cache:
            return field_cache[key]
        cost = np.ones((nx, ny), dtype=np.float64)
        if world.walls:
            for ix in range(nx):
                px = xmin + (ix + 0.5) * h
                for iy in range(ny):
                    py = ymin + (iy + 0.5) * h
                    for w in world.walls:
                        if w.closest_point(px, py)[2] < u_rad + 0.02:
                            cost[ix, iy] = 1e9
                            break

        for j, other in enumerate(units):
            if not other.alive:
                continue
            ox, oy = float(snap_x[j]), float(snap_y[j])
            c_ix, c_iy = int((ox - xmin) / h), int((oy - ymin) / h)
            rad_cells = int(math.ceil((other.radius + u_rad) / h))
            is_enemy = other.team != team
            is_blocking_ally = (
                other.team == team
                and (
                    other.order == OrderKind.HOLD_POSITION
                    or (other.push_priority >= prio and bool(snap_att[j]))
                )
            )
            if is_enemy or is_blocking_ally:
                for dx in range(-rad_cells, rad_cells + 1):
                    for dy in range(-rad_cells, rad_cells + 1):
                        xx, yy = c_ix + dx, c_iy + dy
                        if 0 <= xx < nx and 0 <= yy < ny:
                            px = xmin + (xx + 0.5) * h
                            py = ymin + (yy + 0.5) * h
                            d = math.hypot(px - ox, py - oy)
                            if is_enemy and d < other.radius + u_rad * 0.9:
                                cost[xx, yy] = 1e9
                            elif is_blocking_ally and d < other.radius + u_rad * 0.85:
                                cost[xx, yy] = max(cost[xx, yy], 18.0)

        sources: List[Tuple[int, int, float]] = []
        if order == OrderKind.MOVE:
            sources.append((max(0, min(nx - 1, int((gx - xmin) / h))), max(0, min(ny - 1, int((gy - ymin) / h))), 0.0))
        else:
            for j, other in enumerate(units):
                if not other.alive or other.team == team:
                    continue
                if order == OrderKind.ATTACK_TARGET and other.uid != focus_tid:
                    continue
                ox, oy = float(snap_x[j]), float(snap_y[j])
                r_eng = other.radius + u_rad + w_range - 0.04
                n_s = max(16, int(TWO_PI * r_eng / (0.5 * h)))
                for s in range(n_s):
                    ang = s * (TWO_PI / n_s)
                    six = int((ox + r_eng * math.cos(ang) - xmin) / h)
                    siy = int((oy + r_eng * math.sin(ang) - ymin) / h)
                    if 0 <= six < nx and 0 <= siy < ny and cost[six, siy] < 10.0:
                        sources.append((six, siy, 0.0))
            if not sources:
                sources.append((max(0, min(nx - 1, int((gx - xmin) / h))), max(0, min(ny - 1, int((gy - ymin) / h))), 0.0))

        phi = compute_eikonal_field(xmin, ymin, nx, ny, h, cost, sources)
        field_cache[key] = phi
        return phi

    world.grid.build(units)
    for i, u in enumerate(units):
        if not u.alive or u.order in (OrderKind.IDLE, OrderKind.HOLD_POSITION) or snap_att[i]:
            continue
        ux, uy = float(snap_x[i]), float(snap_y[i])
        if u.order == OrderKind.MOVE and math.hypot(u.goal_x - ux, u.goal_y - uy) < 0.35:
            u.arrived = True
            continue
        u.arrived = False
        r_q = int(round(u.radius * 20))
        if u.order == OrderKind.MOVE:
            phi = get_field(u.team, OrderKind.MOVE, int(round(u.goal_x)), int(round(u.goal_y)), r_q, u.push_priority, u.radius, 0.0, u.goal_x, u.goal_y, -1)
        elif u.order == OrderKind.ATTACK_TARGET:
            phi = get_field(u.team, OrderKind.ATTACK_TARGET, u.target_id, 0, r_q, u.push_priority, u.radius, u.weapon_range, u.goal_x, u.goal_y, u.target_id)
        else:
            phi = get_field(u.team, OrderKind.ATTACK_MOVE, int(round(u.weapon_range * 10)), 0, r_q, u.push_priority, u.radius, u.weapon_range, u.goal_x, u.goal_y, -1)

        fx, fy = sample_flow_grad(ux, uy, xmin, ymin, h, phi)
        fn = math.hypot(fx, fy)
        if fn > 1e-6:
            des_vx[i] = (fx / fn) * u.max_speed
            des_vy[i] = (fy / fn) * u.max_speed

    pos_x = snap_x + des_vx * DT
    pos_y = snap_y + des_vy * DT
    resolve_contacts_jacobi(
        world, pos_x, pos_y, snap_x, snap_y, des_vx, des_vy, snap_att, iterations=14, lateral_parting=True
    )
    for i, u in enumerate(units):
        u.vx = float(pos_x[i] - snap_x[i]) / DT
        u.vy = float(pos_y[i] - snap_y[i]) / DT
        u.x = float(pos_x[i])
        u.y = float(pos_y[i])
    return res


# ============================================================================
# ALGORITHM 4: UnifiedSC2Horizon (Proposed Architecture)
# ============================================================================

def count_chord_blockers(
    ux: float,
    uy: float,
    px: float,
    py: float,
    self_idx: int,
    target_idx: int,
    snap_x: np.ndarray,
    snap_y: np.ndarray,
    snap_att: np.ndarray,
    units: List[Unit],
    grid: "object",
) -> float:
    """Counts effective occlusion cost of bodies that `u` CANNOT push along segment U->P."""
    dx = px - ux
    dy = py - uy
    seg_len = math.hypot(dx, dy)
    if seg_len <= 1e-4:
        return 0.0
    inv_l2 = 1.0 / (seg_len * seg_len)
    mx, my = 0.5 * (ux + px), 0.5 * (uy + py)
    u = units[self_idx]
    cost = 0.0

    for j in grid.query(mx, my, 0.5 * seg_len + 1.25):
        if j == self_idx:
            continue
        other = units[j]
        if not other.alive:
            continue
        # Only count bodies that `u` CANNOT push through!
        if not is_unpushable_by(other, bool(snap_att[j]), u):
            continue
        ox, oy = float(snap_x[j]), float(snap_y[j])
        t = ((ox - ux) * dx + (oy - uy) * dy) * inv_l2
        if t <= 0.02 or t >= 0.98:
            continue
        cx = ux + t * dx
        cy = uy + t * dy
        perp_d = math.hypot(ox - cx, oy - cy)
        thresh = other.radius + u.radius * 0.9
        if perp_d < thresh:
            pen_ratio = 1.0 - (perp_d / thresh)
            mult = 2.6 if j == target_idx else 2.2
            cost += mult * (other.radius + u.radius) * (0.45 + pen_ratio)
    return cost


def select_crowdflow_arc_aim(
    i: int,
    snap_x: np.ndarray,
    snap_y: np.ndarray,
    snap_vx: np.ndarray,
    snap_vy: np.ndarray,
    snap_att: np.ndarray,
    units: List[Unit],
    grid: "object",
    walls: List[WallSegment],
) -> Tuple[float, float, int, bool]:
    """Occlusion-Aware & Velocity-Lead-Aware Open-Arc Engagement Frontier."""
    u = units[i]
    ux, uy = float(snap_x[i]), float(snap_y[i])
    enemies = []
    search_span = 50.0 if u.order == OrderKind.ATTACK_TARGET else (u.scan_range + 2.5)
    for j in grid.query(ux, uy, search_span):
        other = units[j]
        if not other.alive or other.team == u.team:
            continue
        if u.order == OrderKind.ATTACK_TARGET and other.uid != u.target_id:
            continue
        d = math.hypot(float(snap_x[j]) - ux, float(snap_y[j]) - uy)
        if d <= u.scan_range + other.radius or u.order == OrderKind.ATTACK_TARGET:
            enemies.append((d, j))

    if not enemies:
        return u.goal_x, u.goal_y, -1, True

    enemies.sort(key=lambda pair: (round(pair[0], 9), units[pair[1]].uid))
    best_cost = 1e18
    best_aim = (u.goal_x, u.goal_y)
    best_uid = -1
    found_reachable_open = False

    for _, ej in enemies[:10]:
        e = units[ej]
        ex, ey = float(snap_x[ej]), float(snap_y[ej])
        evx, evy = float(snap_vx[ej]), float(snap_vy[ej])
        espd = math.hypot(evx, evy)
        r_eng = max(e.radius + u.radius + 0.02, u.engagement_center_dist(e) - 0.04)
        dist_ie = math.hypot(ux - ex, uy - ey)
        slack_i = dist_ie - r_eng

        # Moving-target lead prediction (S18: flankers overtake & cut off moving target!)
        lead_t = min(0.45, max(0.0, slack_i) / max(1.0, u.max_speed)) if espd > 0.35 else 0.0
        lex = ex + evx * lead_t
        ley = ey + evy * lead_t
        if walls and any(w.closest_point(lex, ley)[2] < e.radius + 0.1 for w in walls):
            lex, ley = ex, ey

        approach_angle = math.atan2(uy - ley, ux - lex)
        blocked: List[Tuple[float, float]] = []
        search_r = r_eng + 2.5 * u.radius + 0.7

        for kj in grid.query(ex, ey, search_r):
            if kj == i or kj == ej:
                continue
            ally = units[kj]
            if not ally.alive:
                continue
            kx, ky = float(snap_x[kj]), float(snap_y[kj])
            dist_ke = math.hypot(kx - ex, ky - ey)

            if ally.team != u.team:
                if dist_ke < r_eng + ally.radius + u.radius:
                    ang = math.atan2(ky - ey, kx - ex)
                    cos_hw = (r_eng * r_eng + dist_ke * dist_ke - (ally.radius + u.radius + 0.04) ** 2) / max(
                        1e-4, 2.0 * r_eng * dist_ke
                    )
                    if cos_hw < 1.0:
                        hw = math.pi if cos_hw <= -1.0 else math.acos(cos_hw)
                        blocked.append((ang, hw))
                continue

            # High-priority mover ignores lower-priority allies on the ring — it can push right in!
            if u.push_priority > ally.push_priority and ally.order != OrderKind.HOLD_POSITION:
                continue

            r_eng_k = ally.engagement_center_dist(e) - 0.04
            slack_k = dist_ke - r_eng_k
            ally_fixed = is_unpushable_by(ally, bool(snap_att[kj]), u)
            ally_ahead = slack_k < slack_i - 0.08 or (
                abs(slack_k - slack_i) <= 0.08 and ally.uid < u.uid
            )
            if not (ally_fixed or ally_ahead):
                continue

            # Melee: tight outer cutoff (+0.32) so outer standby rows in 360 ambushes (S22) don't shadow
            # inner slots, while approaching flankers within 0.65u still coordinate smoothly!
            outer_lim = (0.82 * (u.radius + ally.radius)) if u.weapon_range < 1.5 else (u.radius + ally.radius + 0.85)
            if -0.60 <= (dist_ke - r_eng) <= outer_lim:
                ang = math.atan2(ky - ey, kx - ex)
                eff_r = max(0.30, min(r_eng, dist_ke))
                if u.weapon_range < 1.5:
                    half_chord = (u.radius + ally.radius + 0.02) / (2.0 * max(0.30, r_eng))
                    hw = math.pi if half_chord >= 0.998 else 2.0 * math.asin(half_chord)
                else:
                    hw = math.asin(min(0.995, (u.radius + ally.radius + 0.02) / eff_r))
                blocked.append((ang, hw))

        if walls:
            for s_idx in range(20):
                ang = -math.pi + (s_idx + 0.5) * (TWO_PI / 20.0)
                px = lex + r_eng * math.cos(ang)
                py = ley + r_eng * math.sin(ang)
                if any(w.closest_point(px, py)[2] < u.radius for w in walls):
                    blocked.append((ang, TWO_PI / 36.0))

        free_arcs = subtract_intervals_on_circle(blocked)
        hyst_bonus = -0.35 if e.uid == u.target_id else 0.0
        side_bias = u.side_pref * 0.12

        if free_arcs:
            cand_angles: List[float] = []
            for a, b in free_arcs:
                if a - 1e-5 <= approach_angle <= b + 1e-5:
                    cand_angles.append(approach_angle)
                else:
                    cand_angles.append(a)
                    cand_angles.append(b)

            for cand in cand_angles:
                px = lex + r_eng * math.cos(cand)
                py = ley + r_eng * math.sin(cand)
                direct_d = math.hypot(px - ux, py - uy)
                d_ang = angular_diff(cand, approach_angle)
                arc_wrap_d = abs(d_ang) * r_eng
                occ_cost = (
                    count_chord_blockers(ux, uy, px, py, i, ej, snap_x, snap_y, snap_att, units, grid)
                    if u.weapon_range < 1.5
                    else 0.0
                )
                is_pocketed = (
                    (u.weapon_range < 1.5)
                    and (u.order != OrderKind.ATTACK_TARGET)
                    and (occ_cost > 5.2)
                )
                eff_cost = (
                    0.60 * direct_d
                    + 0.50 * arc_wrap_d
                    + occ_cost
                    + hyst_bonus
                    - side_bias * (1.0 if d_ang > 0 else -1.0)
                    + (18.0 if is_pocketed else 0.0)
                )

                if abs(d_ang) > 0.66 and dist_ie < r_eng + 3.2 and u.weapon_range < 1.5:
                    step_ang = approach_angle + (1.0 if d_ang > 0 else -1.0) * min(abs(d_ang), 1.05)
                    skirt_r = max(r_eng + 0.05, min(dist_ie, r_eng + 1.65 * u.radius))
                    aim_pt = (lex + skirt_r * math.cos(step_ang), ley + skirt_r * math.sin(step_ang))
                else:
                    aim_pt = (px, py)

                if not is_pocketed:
                    if (not found_reachable_open) or eff_cost < best_cost:
                        found_reachable_open = True
                        best_cost = eff_cost
                        best_aim = aim_pt
                        best_uid = e.uid
                elif not found_reachable_open and eff_cost < best_cost:
                    best_cost = eff_cost
                    best_aim = aim_pt
                    best_uid = e.uid
        elif not found_reachable_open:
            standby_r = r_eng + 2.0 * u.radius
            px = lex + standby_r * math.cos(approach_angle)
            py = ley + standby_r * math.sin(approach_angle)
            cost = math.hypot(px - ux, py - uy) + 60.0 + hyst_bonus
            if cost < best_cost:
                best_cost = cost
                best_aim = (px, py)
                best_uid = e.uid

    return best_aim[0], best_aim[1], best_uid, found_reachable_open


def polar_horizon_heading(
    i: int,
    ux: float,
    uy: float,
    aim_x: float,
    aim_y: float,
    snap_x: np.ndarray,
    snap_y: np.ndarray,
    snap_vx: np.ndarray,
    snap_vy: np.ndarray,
    snap_att: np.ndarray,
    units: List[Unit],
    world: World,
) -> Tuple[float, float]:
    """Exact Analytical 1D Polar Horizon with SC1/SC2 Push-Priority & 4-Way Counterflow Support."""
    u = units[i]
    dx = aim_x - ux
    dy = aim_y - uy
    dist_goal = math.hypot(dx, dy)
    if dist_goal <= 1e-6:
        return 0.0, 0.0

    theta_goal = math.atan2(dy, dx)
    hx_goal, hy_goal = dx / dist_goal, dy / dist_goal
    lookahead = min(dist_goal + 0.25, max(1.7, u.max_speed * 0.68))

    blocked: List[Tuple[float, float]] = []
    right_hand_bias = 0.0
    parting_throttle = 1.0

    # 1. Wall shadows within lookahead
    for w in world.walls:
        _, _, wd = w.closest_point(ux, uy)
        if wd > lookahead + u.radius:
            continue
        seg_len = math.hypot(w.bx - w.ax, w.by - w.ay)
        n_pts = max(3, min(18, int(math.ceil(seg_len / 0.42)) + 1))
        for k in range(n_pts):
            t = k / (n_pts - 1)
            px = w.ax + t * (w.bx - w.ax)
            py = w.ay + t * (w.by - w.ay)
            pd = math.hypot(px - ux, py - uy)
            if 1e-6 < pd <= lookahead + u.radius:
                ang = math.atan2(py - uy, px - ux)
                hw = math.asin(min(0.996, (u.radius + 0.04) / max(u.radius + 0.045, pd)))
                blocked.append((ang, hw))

    # 2. Neighbor shadows governed by Push Priority!
    for j in world.grid.query(ux, uy, lookahead + 1.3):
        if j == i:
            continue
        other = units[j]
        if not other.alive:
            continue
        rx = float(snap_x[j]) - ux
        ry = float(snap_y[j]) - uy
        d = math.hypot(rx, ry)
        if d <= 1e-6 or d > lookahead + other.radius:
            continue

        # Exempt unobstructed close melee target so we step into strike contact!
        if other.team != u.team and other.uid == u.target_id and u.weapon_range < 0.5:
            if d <= u.engagement_center_dist(other) + 0.75:
                continue

        # SC1/SC2 Push Priority Rule:
        # If `u` has STRICTLY HIGHER push_priority than friendly `other` (and `other` != HoldPosition),
        # `u` ignores `other` on the horizon and plows straight through (throttling slightly while
        # lateral parting slides `other` clear so hull overlap stays small)!
        if other.team == u.team and other.order != OrderKind.HOLD_POSITION and u.push_priority > other.push_priority:
            if d < (u.radius + other.radius) * 0.98 and (rx * hx_goal + ry * hy_goal) > 0.0:
                parting_throttle = min(parting_throttle, 0.50)
            continue

        comb_r = u.radius + other.radius + 0.03
        ovx, ovy = float(snap_vx[j]), float(snap_vy[j])
        ospd = math.hypot(ovx, ovy)
        unpushable = is_unpushable_by(other, bool(snap_att[j]), u)
        other_idle = (other.team == u.team) and (other.order == OrderKind.IDLE or other.arrived)

        if unpushable:
            ang = math.atan2(ry, rx)
            # If higher-priority heavy is moving toward us, widen shadow slightly so light unit steps clear!
            extra = 0.12 if (other.team == u.team and other.push_priority > u.push_priority and ospd > 0.3) else 0.0
            hw = math.asin(min(0.992, (comb_r + extra) / max(comb_r + extra + 0.01, d)))
            blocked.append((ang, hw))
        elif other_idle:
            # Equal-priority idle friend: walk through & part laterally!
            continue
        else:
            # Equal-priority moving friend: handle co-moving, orthogonal crossing (S17), and head-on (S08)!
            cos_align = (ovx * hx_goal + ovy * hy_goal) / max(0.1, ospd)
            if cos_align > 0.35:
                continue
            elif cos_align < 0.15 and d < comb_r + 1.5:
                # Head-on OR 90-degree crossing (S17 4-way Shibuya!):
                # Right-hand rotary bias makes both head-on corridors AND 4-way intersections form a clean CCW roundabout!
                ang = math.atan2(ry, rx)
                rel_ang = angular_diff(ang, theta_goal)
                if abs(rel_ang) < 0.95:
                    hw = math.asin(min(0.95, (0.85 * comb_r) / max(comb_r, d)))
                    blocked.append((wrap_angle(ang + 0.35 * hw), 0.75 * hw))
                    right_hand_bias = -0.14
            elif ospd < 0.25 * u.max_speed and d < comb_r + 0.55:
                ang = math.atan2(ry, rx)
                hw = math.asin(min(0.92, (0.76 * comb_r) / max(comb_r, d)))
                blocked.append((ang, hw))

    free_arcs = subtract_intervals_on_circle(blocked)
    chosen_theta = theta_goal

    if free_arcs:
        best_score = 1e9
        prev_speed = math.hypot(float(snap_vx[i]), float(snap_vy[i]))
        prev_theta = math.atan2(float(snap_vy[i]), float(snap_vx[i])) if prev_speed > 0.3 else theta_goal

        for a, b in free_arcs:
            if a - 1e-5 <= theta_goal <= b + 1e-5:
                chosen_theta = theta_goal
                best_score = 0.0
                u.side_pref *= 0.8
                break
            for cand in (a, b):
                dev = angular_diff(cand, theta_goal)
                if abs(dev) > 0.92 * math.pi:
                    continue
                turn = abs(angular_diff(cand, prev_theta))
                side_sign = 1.0 if dev > 0.0 else -1.0
                hyst = -0.18 * u.side_pref * side_sign
                rh = -right_hand_bias * side_sign
                score = abs(dev) + 0.22 * turn + hyst + rh
                if score < best_score:
                    best_score = score
                    chosen_theta = cand

        final_dev = angular_diff(chosen_theta, theta_goal)
        if abs(final_dev) > 0.12:
            u.side_pref = 0.75 * u.side_pref + 0.25 * (1.0 if final_dev > 0.0 else -1.0)
    else:
        # 360-deg boxed against a sealed barrier (e.g. S13 HoldPosition wall-off): damp press speed!
        parting_throttle = min(parting_throttle, 0.18)

    spd = min(u.max_speed * parting_throttle, dist_goal / DT)
    return math.cos(chosen_theta) * spd, math.sin(chosen_theta) * spd


def step_unified_sc2_horizon(world: World) -> SetTargetsResult:
    """Algorithm 4: UnifiedSC2Horizon."""
    res = update_combat_engagement(world)
    units = world.units
    n = len(units)
    snap_x = np.array([u.x for u in units], dtype=np.float64)
    snap_y = np.array([u.y for u in units], dtype=np.float64)
    snap_vx = np.array([u.vx for u in units], dtype=np.float64)
    snap_vy = np.array([u.vy for u in units], dtype=np.float64)
    snap_att = np.array([u.is_attacking for u in units], dtype=bool)
    des_vx = np.zeros(n, dtype=np.float64)
    des_vy = np.zeros(n, dtype=np.float64)

    world.grid.build(units)

    for i, u in enumerate(units):
        if not u.alive or u.order in (OrderKind.IDLE, OrderKind.HOLD_POSITION) or snap_att[i]:
            continue
        ux, uy = float(snap_x[i]), float(snap_y[i])

        if u.order in (OrderKind.ATTACK_MOVE, OrderKind.ATTACK_TARGET):
            aim_x, aim_y, tid, has_open = select_crowdflow_arc_aim(
                i, snap_x, snap_y, snap_vx, snap_vy, snap_att, units, world.grid, world.walls
            )
            if tid >= 0 and u.order != OrderKind.ATTACK_TARGET:
                u.target_id = tid
            if not has_open and math.hypot(aim_x - ux, aim_y - uy) < 0.9:
                continue
            aim_x, aim_y = unwrap_wall_corner_aim(ux, uy, aim_x, aim_y, u.radius, world.walls)
        else:
            d_goal = math.hypot(u.goal_x - ux, u.goal_y - uy)
            if d_goal < 0.35:
                u.arrived = True
                continue
            if d_goal < 2.2:
                settled_touch = False
                for j in world.grid.query(ux, uy, u.radius * 2.5):
                    if j != i and units[j].team == u.team and units[j].arrived:
                        if math.hypot(units[j].goal_x - u.goal_x, units[j].goal_y - u.goal_y) < 1.0:
                            if math.hypot(snap_x[j] - ux, snap_y[j] - uy) <= u.radius + units[j].radius + 0.12:
                                settled_touch = True
                                break
                if settled_touch:
                    u.arrived = True
                    continue
            u.arrived = False
            aim_x, aim_y = unwrap_wall_corner_aim(ux, uy, u.goal_x, u.goal_y, u.radius, world.walls)

        vx, vy = polar_horizon_heading(
            i, ux, uy, aim_x, aim_y, snap_x, snap_y, snap_vx, snap_vy, snap_att, units, world
        )
        des_vx[i], des_vy[i] = vx, vy

    pos_x = snap_x + des_vx * DT
    pos_y = snap_y + des_vy * DT
    resolve_contacts_jacobi(
        world, pos_x, pos_y, snap_x, snap_y, des_vx, des_vy, snap_att, iterations=14, lateral_parting=True
    )

    for i, u in enumerate(units):
        u.vx = float(pos_x[i] - snap_x[i]) / DT
        u.vy = float(pos_y[i] - snap_y[i]) / DT
        u.x = float(pos_x[i])
        u.y = float(pos_y[i])
    return res


ALGORITHMS = {
    "1_BaselineJacobi": step_baseline_jacobi,
    "2_AsymmetricORCA": step_asymmetric_orca,
    "3_ContinuumEikonal": step_continuum_eikonal,
    "4_UnifiedSC2Horizon": step_unified_sc2_horizon,
}
