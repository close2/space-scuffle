"""24-Scenario RTS Crowd, Combat & Push-Priority Benchmark Runner."""

from __future__ import annotations
import copy
import math
import time
from typing import Callable, Dict, List, Tuple
import numpy as np

from sim_env import (
    DT,
    OrderKind,
    ScenarioMetrics,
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
    make_s8_large_clash_200v200,
    make_s9_live_battle_line,
)
from scenarios_extended import (
    make_s11_heavy_pushes_attacking_line,
    make_s12_heavy_pushes_moving_choke,
    make_s13_zealot_hold_wall_plug,
    make_s14_focus_fire_rear_snipe,
    make_s15_ushape_pocket_trap,
    make_s16_dogleg_sbend_corridor,
    make_s17_four_way_shibuya_cross,
    make_s18_surround_moving_target,
    make_s19_size_filter_simcity,
    make_s20_choke_combat_mouth,
    make_s21_stutter_step_kiting,
    make_s22_encircled_360_ambush,
    make_s23_spawn_burst_dispersion,
    make_s24_diagonal_funnel_and_combat,
)
from algos import ALGORITHMS


def evaluate_scenario(
    name: str,
    builder: Callable[[], Tuple[World, int]],
    algo_name: str,
    step_fn: Callable[[World], object],
    record_history: bool = False,
) -> Tuple[ScenarioMetrics, List[List[Tuple[float, float, int, bool, float, int]]], Dict[str, float]]:
    world, n_ticks = builder()
    is_stutter = "S21" in name
    is_plug = "S13" in name

    hold_init: Dict[int, Tuple[float, float]] = {
        u.uid: (u.x, u.y) for u in world.units if u.order == OrderKind.HOLD_POSITION
    }
    team0_attackers = [
        u.uid for u in world.units if u.team == 0 and u.order in (OrderKind.ATTACK_MOVE, OrderKind.ATTACK_TARGET)
    ]
    team0_movers = [u.uid for u in world.units if u.team == 0 and u.order == OrderKind.MOVE]
    high_prio_ids = [u.uid for u in world.units if u.team == 0 and u.push_priority > 10]

    friend_overlaps: List[float] = []
    max_friend_ov = 0.0
    max_enemy_ov = 0.0
    max_wall_pen = 0.0
    wall_grind_ticks = 0
    reversals = 0
    distinct_hit: set[int] = set()
    engaged_fracs: List[float] = []
    time_80 = -1.0
    time_95 = -1.0
    comp_time = -1.0
    heavy_done_time = -1.0
    settled_speeds: List[float] = []
    history: List[List[Tuple[float, float, int, bool, float, int]]] = []

    t0 = time.perf_counter()
    for tick in range(n_ticks):
        world.tick = tick

        # Active player stutter-step micro commands in S21!
        if is_stutter:
            phase = tick % 22
            for u in world.units:
                if u.team == 0 and u.alive:
                    if phase < 9:
                        u.order = OrderKind.ATTACK_MOVE
                        u.goal_x, u.goal_y = 6.0, u.y
                    else:
                        u.order = OrderKind.MOVE
                        u.arrived = False
                        u.goal_x, u.goal_y = u.x - 3.0, u.y

        prev_pos = {u.uid: (u.x, u.y) for u in world.units}
        res = step_fn(world)
        distinct_hit.update(res.hit_targets_team0)

        if record_history and (tick % 3 == 0 or tick == n_ticks - 1):
            history.append(
                [(u.x, u.y, u.team, u.is_attacking, u.radius, u.push_priority) for u in world.units if u.alive]
            )

        # 1. Combat engagement metrics
        if team0_attackers:
            alive_t0 = [u for u in world.units if u.team == 0 and u.alive and u.uid in team0_attackers]
            if alive_t0:
                eng_frac = sum(1 for u in alive_t0 if u.is_attacking) / len(alive_t0)
                engaged_fracs.append(eng_frac)
                if time_80 < 0 and eng_frac >= 0.75:
                    time_80 = (tick + 1) * DT
                if time_95 < 0 and eng_frac >= 0.95:
                    time_95 = (tick + 1) * DT

        # High-priority unit tracking (S11 / S12 / S19)
        if high_prio_ids and heavy_done_time < 0:
            heavies = [u for u in world.units if u.uid in high_prio_ids and u.alive]
            if heavies:
                all_heavy_done = all(
                    u.is_attacking or u.arrived or math.hypot(u.x - u.goal_x, u.y - u.goal_y) <= 2.4
                    for u in heavies
                )
                if all_heavy_done:
                    heavy_done_time = (tick + 1) * DT

        # 2. Move completion check
        if team0_movers and not is_stutter:
            done_cnt = sum(
                1
                for u in world.units
                if u.uid in team0_movers and (u.arrived or math.hypot(u.x - u.goal_x, u.y - u.goal_y) <= 2.9)
            )
            if comp_time < 0 and done_cnt == len(team0_movers):
                comp_time = (tick + 1) * DT

        # 3. Smoothness + wall checks
        for u in world.units:
            if not u.alive:
                continue
            px, py = prev_pos[u.uid]
            sx, sy = u.x - px, u.y - py
            slen = math.hypot(sx, sy)
            min_vis = 0.22 * u.max_speed * DT
            plen = math.hypot(u.prev_step_x, u.prev_step_y)
            if not is_stutter and slen > min_vis and plen > min_vis:
                cos_a = (sx * u.prev_step_x + sy * u.prev_step_y) / (slen * plen)
                if cos_a < -0.35:
                    reversals += 1
            if slen > 0.05 * u.max_speed * DT:
                u.prev_step_x, u.prev_step_y = sx, sy

            for w in world.walls:
                _, _, wd = w.closest_point(u.x, u.y)
                pen = max(0.0, u.radius - wd)
                if pen > max_wall_pen:
                    max_wall_pen = pen
                if (
                    not is_plug
                    and wd <= u.radius + 0.04
                    and u.order == OrderKind.MOVE
                    and not u.arrived
                    and slen < 0.25 * u.max_speed * DT
                    and math.hypot(u.x - u.goal_x, u.y - u.goal_y) > 2.9
                ):
                    wall_grind_ticks += 1

            if tick >= n_ticks - 25 and u.team == 0:
                settled_speeds.append(slen / DT)

        # 4. Pairwise overlap check
        if tick % 2 == 0:
            world.grid.build(world.units)
            for i, ui in enumerate(world.units):
                if not ui.alive:
                    continue
                for j in world.grid.query(ui.x, ui.y, ui.radius + 1.3):
                    if j <= i:
                        continue
                    uj = world.units[j]
                    if not uj.alive:
                        continue
                    d = math.hypot(uj.x - ui.x, uj.y - ui.y)
                    rsum = ui.radius + uj.radius
                    if d < rsum:
                        ov_pct = 100.0 * (rsum - d) / rsum
                        if ui.team == uj.team:
                            # Skip tick 0 intentional spawn compression in S23!
                            if not ("S23" in name and tick < 8):
                                friend_overlaps.append(ov_pct)
                                if ov_pct > max_friend_ov:
                                    max_friend_ov = ov_pct
                        else:
                            if ov_pct > max_enemy_ov:
                                max_enemy_ov = ov_pct

    elapsed_ms = (time.perf_counter() - t0) * 1000.0

    hold_max_disp = 0.0
    front_shove_max = 0.0
    for u in world.units:
        if u.uid in hold_init:
            ix, iy = hold_init[u.uid]
            hold_max_disp = max(hold_max_disp, math.hypot(u.x - ix, u.y - iy))
        if u.team == 0 and u.engaged_Initial_x is not None:
            front_shove_max = max(
                front_shove_max, math.hypot(u.x - u.engaged_Initial_x, u.y - u.engaged_Initial_y)
            )

    comp_frac = 0.0
    if team0_movers and not is_stutter:
        comp_frac = sum(
            1
            for u in world.units
            if u.uid in team0_movers and (u.arrived or math.hypot(u.x - u.goal_x, u.y - u.goal_y) <= 2.9)
        ) / len(team0_movers)

    breaches = sum(1 for u in world.units if u.team == 0 and u.x > 0.30) if is_plug else 0
    alive_t0_cnt = sum(1 for u in world.units if u.team == 0 and u.alive)
    alive_t1_cnt = sum(1 for u in world.units if u.team == 1 and u.alive)
    extra = {
        "heavy_done_s": heavy_done_time,
        "plug_breaches": float(breaches),
        "alive_t0": float(alive_t0_cnt),
        "alive_t1": float(alive_t1_cnt),
    }

    m = ScenarioMetrics(
        name=name,
        algo=algo_name,
        ticks_run=n_ticks,
        ms_per_tick=elapsed_ms / n_ticks,
        time_80pct_engaged_s=time_80,
        time_95pct_engaged_s=time_95,
        peak_engaged_frac=max(engaged_fracs) if engaged_fracs else 0.0,
        mean_engaged_frac=float(np.mean(engaged_fracs)) if engaged_fracs else 0.0,
        distinct_targets_hit=len(distinct_hit),
        total_damage_team0=world.total_damage_by_team.get(0, 0.0),
        front_rank_shove_max=front_shove_max,
        completion_frac=comp_frac,
        completion_time_s=comp_time,
        wall_grind_unit_ticks=wall_grind_ticks,
        max_wall_penetration=max_wall_pen,
        hold_pos_max_disp=hold_max_disp,
        max_friend_overlap_pct=max_friend_ov,
        p99_friend_overlap_pct=float(np.percentile(friend_overlaps, 99)) if friend_overlaps else 0.0,
        max_enemy_overlap_pct=max_enemy_ov,
        reversals_per_unit=reversals / max(1, len(world.units)),
        settled_jitter_speed=float(np.mean(settled_speeds)) if settled_speeds else 0.0,
    )
    return m, history, extra


def test_permutation_invariance(step_fn: Callable[[World], object]) -> float:
    w1, _ = make_s11_heavy_pushes_attacking_line()
    w2 = copy.deepcopy(w1)
    rng = np.random.default_rng(98765)
    perm = rng.permutation(len(w2.units))
    w2.units = [w2.units[idx] for idx in perm]
    for _ in range(80):
        step_fn(w1)
        step_fn(w2)
    pos1 = {u.uid: (u.x, u.y) for u in w1.units}
    pos2 = {u.uid: (u.x, u.y) for u in w2.units}
    return max(math.hypot(pos1[k][0] - pos2[k][0], pos1[k][1] - pos2[k][1]) for k in pos1)


ALL_24_SCENARIOS: List[Tuple[str, Callable[[], Tuple[World, int]]]] = [
    ("S01_MeleeSurround1", make_s1_melee_surround_single),
    ("S02_MeleeSpillover5", make_s2_melee_spillover_retarget),
    ("S03_RangedConcave24", make_s3_ranged_concave_bloom),
    ("S04_NarrowChokeWall", make_s4_narrow_choke_wall_march),
    ("S05_BlindWideChoke", make_s4b_blind_wide_choke),
    ("S06_IdleFriendStream", make_s5a_friendly_idle_stream),
    ("S07_HoldPosBarrier", make_s5b_hold_position_wall),
    ("S08_CounterflowHall", make_s6_counterflow_corridor),
    ("S09_MixedMeleeRanged", make_s7_mixed_melee_ranged_clash),
    ("S10_LiveBattle32v8", make_s9_live_battle_line),
    ("S11_HeavyPushesAttackLine", make_s11_heavy_pushes_attacking_line),
    ("S12_HeavyPushesMoveChoke", make_s12_heavy_pushes_moving_choke),
    ("S13_ZealotHoldWallPlug", make_s13_zealot_hold_wall_plug),
    ("S14_FocusFireRearSnipe", make_s14_focus_fire_rear_snipe),
    ("S15_UShapePocketTrap", make_s15_ushape_pocket_trap),
    ("S16_DoglegSBendCorridor", make_s16_dogleg_sbend_corridor),
    ("S17_FourWayShibuyaCross", make_s17_four_way_shibuya_cross),
    ("S18_SurroundMovingTarget", make_s18_surround_moving_target),
    ("S19_SizeFilterSimCity", make_s19_size_filter_simcity),
    ("S20_ChokeCombatMouth", make_s20_choke_combat_mouth),
    ("S21_StutterStepKiting", make_s21_stutter_step_kiting),
    ("S22_Encircled360Ambush", make_s22_encircled_360_ambush),
    ("S23_SpawnBurstDispersion", make_s23_spawn_burst_dispersion),
    ("S24_Diagonal37ChokeFight", make_s24_diagonal_funnel_and_combat),
]


def main() -> None:
    print("=" * 126)
    print("24-SCENARIO RTS CROWD, COMBAT, PUSH-PRIORITY & TORTURE SUITE (25 Hz)")
    print("=" * 126)

    for s_name, builder in ALL_24_SCENARIOS:
        print(f"\n--- {s_name} ---")
        hdr = (
            f"{'Algorithm':<20} | {'PeakEng':>7} {'MeanEng':>7} {'Tgts':>4} {'Dmg':>6} "
            f"| {'Comp%':>5} {'TComp':>6} {'HvyT':>5} {'Breach':>6} {'WGrind':>6} {'HoldMv':>6} "
            f"| {'MaxFOv':>6} {'MaxEOv':>6} {'Rev/U':>5} {'Jit':>5}"
        )
        print(hdr)
        print("-" * len(hdr))
        for a_name, step_fn in ALGORITHMS.items():
            m, _, ex = evaluate_scenario(s_name, builder, a_name, step_fn)
            print(
                f"{a_name:<20} | {m.peak_engaged_frac*100:6.1f}% {m.mean_engaged_frac*100:6.1f}% "
                f"{m.distinct_targets_hit:4d} {m.total_damage_team0:6.0f} "
                f"| {m.completion_frac*100:4.0f}% {m.completion_time_s:6.2f} "
                f"{ex['heavy_done_s']:5.2f} {int(ex['plug_breaches']):6d} {m.wall_grind_unit_ticks:6d} "
                f"{m.hold_pos_max_disp:6.3f} "
                f"| {m.max_friend_overlap_pct:5.1f}% {m.max_enemy_overlap_pct:5.1f}% "
                f"{m.reversals_per_unit:5.2f} {m.settled_jitter_speed:5.2f}"
            )

    print("\n--- S25: Permutation Invariance (with Mixed PushPriority!) & 240-Unit Clash ---")
    for a_name, step_fn in ALGORITHMS.items():
        pdiff = test_permutation_invariance(step_fn)
        m8, _, _ = evaluate_scenario("S25_240Clash", make_s8_large_clash_200v200, a_name, step_fn)
        print(
            f"{a_name:<20} | PermDiff = {pdiff:.2e} | 240-unit Python ms/tick = {m8.ms_per_tick:6.2f} ms "
            f"| MeanEng = {m8.mean_engaged_frac*100:5.1f}% | Rev/U = {m8.reversals_per_unit:4.2f}"
        )


if __name__ == "__main__":
    main()
