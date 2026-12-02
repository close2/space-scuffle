"""Visualizes the New Tricky Constellations & Push-Priority Scenarios Across All 4 Algorithms."""

from __future__ import annotations
from pathlib import Path
import matplotlib
matplotlib.use("Agg")
import matplotlib.pyplot as plt
from matplotlib.patches import Circle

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
    make_s24_diagonal_funnel_and_combat,
)
from algos import ALGORITHMS
from run_benchmarks import evaluate_scenario


def render_extended_grid(out_path: str) -> None:
    scenarios = [
        ("S11: Heavy Pushes Attacking Line", make_s11_heavy_pushes_attacking_line, (-6.5, 4.0), (-6.0, 6.0)),
        ("S12: Heavy Pushes Moving Choke", make_s12_heavy_pushes_moving_choke, (-8.0, 8.0), (-3.0, 3.0)),
        ("S13: Zealot Hold Wall-Off Plug", make_s13_zealot_hold_wall_plug, (-5.5, 3.5), (-4.5, 4.5)),
        ("S14: Focus-Fire Rear Boss Snipe", make_s14_focus_fire_rear_snipe, (-5.5, 5.5), (-4.5, 4.5)),
        ("S15: U-Shape Box-Canyon Trap", make_s15_ushape_pocket_trap, (-6.5, 7.5), (-5.0, 5.0)),
        ("S16: Dogleg S-Bend Corridor", make_s16_dogleg_sbend_corridor, (-8.0, 8.5), (-4.2, 4.2)),
        ("S17: 4-Way Shibuya Crossing", make_s17_four_way_shibuya_cross, (-7.5, 7.5), (-7.5, 7.5)),
        ("S18: Moving-Target Surround", make_s18_surround_moving_target, (-4.0, 14.0), (-4.5, 4.5)),
        ("S19: SimCity Size Filter (Small+Large)", make_s19_size_filter_simcity, (-6.5, 8.0), (-5.5, 5.5)),
        ("S24: 37-Deg Rotated Choke+Fight", make_s24_diagonal_funnel_and_combat, (-7.0, 6.5), (-6.5, 7.0)),
    ]
    algo_items = list(ALGORITHMS.items())
    nrows = len(scenarios)
    ncols = len(algo_items)

    fig, axes = plt.subplots(nrows, ncols, figsize=(4.2 * ncols, 3.1 * nrows), dpi=125)
    for r_idx, (s_title, builder, xlim, ylim) in enumerate(scenarios):
        w_ref, _ = builder()
        for c_idx, (a_name, step_fn) in enumerate(algo_items):
            ax = axes[r_idx, c_idx]
            m, hist, ex = evaluate_scenario(s_title, builder, a_name, step_fn, record_history=True)
            if len(hist) > 2:
                for frame in hist[::2]:
                    for (ux, uy, tm, _, _, prio) in frame:
                        if tm == 0:
                            col = "#fd8d3c" if prio > 10 else "#6baed6"
                            ms = 2.2 if prio > 10 else 1.2
                            ax.plot(ux, uy, ".", color=col, markersize=ms, alpha=0.28)

            for w in w_ref.walls:
                ax.plot([w.ax, w.bx], [w.ay, w.by], color="#1a1a1a", linewidth=2.8)

            if hist:
                for (ux, uy, tm, att, rad, prio) in hist[-1]:
                    if tm == 1:
                        fc, ec = "#e34a33", "#7f0000"
                    elif prio > 10:
                        # High-priority Heavy pusher highlighted in gold/amber (bright lime border when attacking)!
                        fc = "#fe9929"
                        ec = "#006837" if att else "#8c2d04"
                    elif att:
                        fc, ec = "#31a354", "#005a32"
                    else:
                        fc, ec = "#3182bd", "#08519c"
                    lw = 1.6 if prio > 10 else 0.85
                    ax.add_patch(Circle((ux, uy), rad, facecolor=fc, edgecolor=ec, linewidth=lw, alpha=0.92))

            ax.set_xlim(*xlim)
            ax.set_ylim(*ylim)
            ax.set_aspect("equal")
            ax.grid(True, alpha=0.2, linewidth=0.5)
            if r_idx == 0:
                ax.set_title(a_name, fontsize=10, fontweight="bold")
            if c_idx == 0:
                ax.set_ylabel(s_title, fontsize=8.5, fontweight="bold")
            info = (
                f"Eng:{m.peak_engaged_frac*100:.0f}% Comp:{m.completion_frac*100:.0f}% "
                f"HvyT:{ex['heavy_done_s']:.1f}s Br:{int(ex['plug_breaches'])} Rev:{m.reversals_per_unit:.1f}"
            )
            ax.set_xlabel(info, fontsize=7.2)
            ax.tick_params(labelsize=6)

    plt.tight_layout()
    plt.savefig(out_path)
    plt.close(fig)
    print(f"Saved extended constellation plot to {out_path}")


if __name__ == "__main__":
    render_extended_grid(str(Path(__file__).resolve().parent / "crowd_tricky_constellations.png"))
