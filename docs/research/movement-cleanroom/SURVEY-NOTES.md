# Survey notes: ground-unit movement (SC2-like deterministic RTS)

Confidence: **High** = primary source opened and the sentence read; **Medium** = secondary retelling of a primary source, or primary data with caveats; **Low** = community inference / forum observation.
"(archive)" = read via web.archive.org because the live site blocked or has been replaced. Items I could not open are listed in §9 and marked *from memory, unverified* where used.

## 0. How StarCraft II does it

### 0.1 The GDC 2011 talk (Anhalt / Kring / Sturtevant)

Primary source: <https://www.gdcvault.com/play/1014514/AI-Navigation-It-s-Not>. The page is tagged "free content" and embeds a video player, but has **no slides, description or transcript**; I could not view the video. Everything below is therefore a retelling. One README says the SC2 part is minutes 3–20.

| Claim | Confidence | Source |
|---|---|---|
| Navmesh is a constrained Delaunay triangulation built from cliffs and buildings ("at load-time") | Medium (three independent retellings agree) | Attendee notes, 1 Mar 2011 (archive): <https://web.archive.org/web/20150401170244/http://third-helix.com/2011/03/01/gdc-2011-ai-summit.html>; <https://tchayen.com/open-problems-of-a-star-for-any-angle-pathfinding> |
| Mesh is rebuilt when a building is added/destroyed, from a cached base mesh of static terrain | Medium-Low (authors say "my understanding" of the talk) | tchayen (above); <https://www.jdxdev.com/blog/2021/07/06/rts-pathfinding-2-dynamic-navmesh-with-constrained-delaunay-triangles/> |
| A* over the triangles, then funnel smoothing | Medium | tchayen; forum quote "A* with a funnel filter … taking into account unit radii; then local steering and collision avoidance layers" in (archive) <https://web.archive.org/web/2020/https://www.gamedev.net/forums/topic/648438-how-to-do-starcraft-2-pathfinding/> |
| Unit radius: path runs in a "tunnel" inside vertices expanded by unit radius | Medium-Low (one retelling; "video was light on implementation details") | <https://www.jdxdev.com/blog/2021/12/07/rts-pathfinding-3-variable-agent-size-smoke-tests-navmesh-fixes/> |
| Mobile units are **not** in the navmesh; they are a steering problem, not a pathfinding problem | Medium | third-helix notes; tchayen |
| Steering is "a variant of Boids steering coupled with a 'sight horizon' analysis: plot out all the obstacles on the horizon from the unit's point of view, then aim for the gaps" | Medium (single attendee's contemporaneous notes; closest thing to a quote) | third-helix notes |
| Units "push and be pushed according to a set of rules, like 'most health wins' or 'idling units always lose'" | Medium (same notes; examples may be illustrative, not the shipped rule set) | third-helix notes |
| The combination lets units "steer around even concave obstacles, deal effectively with crowds, and flock"; cheaper than many A* calls | Medium | third-helix notes |
| Memory: statically allocated, 16 bytes per triangle face, 4 bytes per vertex | Medium-Low | <https://github.com/lucho1/JumpPointSearch/blob/master/docs/README.md> |

**Not found in any source I could open:** which boids terms are used (following/flocking/grouping/separation/arrival), whether same-direction movers ignore each other, how a group stops on arrival, anything on melee surround or chokes, the funnel variant, A* node choice (centroid/edge), any hierarchy. A reader comment on jdxdev mentions the talk describing units "reading minds" of others; unverified.

### 0.2 Editor data (primary data, community-mirrored)

Mirror of Blizzard's game data: <https://github.com/SC2Mapster/SC2GameData> (last data commit "SC2 5.0.16.97364", i.e. **newer than 5.0.14**; the repo says it no longer updates). I read the raw XML: `mods/core.sc2mod/base.sc2data/GameData/GameData.xml` and `UnitData.xml` in core, liberty, swarm, void, voidmulti. Values are High confidence as "what the file says"; my per-unit merge across mods was a simple last-file-wins script, so per-unit rows are **Medium**.

Global (`CGame` defaults, core `GameData.xml`): `AcquireLeashRadius = 21`, `AcquireMovementLimit = 21`, `AcquireLeashResetRadius = 5`, `MixedFormationDiameter = 6`, `AirFormationDiameter = 8`, `FormationSeparationFactor = 3`. (High)

Unit defaults (core `UnitData.xml`): `PushPriority = 10`, `Radius = 0.5`, `SeparationRadius = 0.5`, `Mass = 0.4`, `TurningRate = 720`. (High)

**Push priority is almost uniform.** Across liberty/swarm/void/voidmulti the only overrides are: `Critter` PushPriority 5; `SlaynElemental` (campaign) 11; and `AlliedPushPriority = 1` on SiegeTank, Thor, ThorAP, Ultralisk, Mothership (voidmulti). Every other unit inherits 10. (High for the file; this contradicts the belief that SC2 gives unit classes many different priorities.) What AlliedPushPriority 1 does in practice is **not known**; the wiki's only description is "Push priority when trying to move through stationary ally units".

Per-unit (Radius / InnerRadius / SeparationRadius / Speed at "Normal" speed; blank = not set, inherits default):

| Unit | Radius | Inner | Separation | Speed | Notes |
|---|---|---|---|---|---|
| Marine | 0.375 | 0.375 | 0.375 | 2.25 | Accel 1000 |
| Zergling | 0.375 | – | 0.375 | 2.9531 | creep ×1.3 |
| Zealot | – (0.5) | 0.375 | 0.375 | 2.25 | |
| SCV/Probe/Drone | 0.375 | 0.3125 | 0.375 | 2.8125 | Accel 2.5 |
| Marauder | 0.5625 | 0.375 | – | 2.25 | |
| Stalker | 0.625 | 0.5 | 0.625 | 2.9531 | |
| Roach | – (0.5?) | 0.625 | – | 2.25 | radius unset looks odd; check |
| Hydralisk | 0.625 | 0.375 | – | 2.25 | |
| Siege Tank | 0.875 | 0.875 | 1.0 | 2.25 | TurningRate 360 |
| Immortal | 0.75 | 0.5 | 0.625 | 2.25 | |
| Archon | 1.0 | 0.5625 | 0.75 | 2.8125 | |
| Ultralisk | 1.0 | 0.75 | 1.0 | 2.9531 | TurningRate 360 |
| Thor | 1.0 | 1.0 | 1.0 | 1.875 | TurningRate 360 |

Speeds ×1.4 give "Faster" values (2.9531 × 1.4 ≈ 4.13) — the factor is *from memory, unverified* (Liquipedia returned 429).

Field meanings (community wiki, Medium): Radius = unit–unit collision; Inner Radius = unit–structure/terrain collision (so large units squeeze through gaps narrower than their unit radius); Separation Radius = "separation the unit tries to have in a group when moving" (another reference says air units only — sources disagree); Push Priority = higher pushes lower, "units with equal numbers … are unable to significantly move stationary units"; Unstoppable flag = "push priority even against enemy units"; Acquire Leash Radius = how far an idle unit chases an acquired target before returning; Acquire Movement Limit = maximum *pathing* distance to an acquired target. <https://sc2mapster.wiki.gg/wiki/Data/Units>, <https://mapster.talv.space/data/class_c_unit.html>

Consequences worth noting: Acceleration 1000 on almost all army units means instant velocity change; only workers (2.5) and some vehicles have inertia. Only three large units have a 360°/s turn rate.

### 0.3 Community observations (all Low unless noted)

- Friendly movers push stationary friends instead of repathing: "In SC2, units will push through their buddies rather than repath around"; pushed units "slide aside rather than really walk … like a cheap particle separation simulation" — (archive) <https://web.archive.org/web/2016/https://www.gamedev.net/topic/563819-whats-starcraft2s-pathfinding-tech/>. Consistent with the talk notes (Medium overall).
- "In SCBW and W3, units move while avoiding friendly units, but in SC2, units move while pushing their own friendly units (when on hold position, they avoid each other)"; this is blamed for clumping — (archive) <https://web.archive.org/web/2016/https://tl.net/forum/starcraft-2/223889-dynamic-unit-movements-your-thoughts>.
- Hold position vs push: a forum bug list says "lower priority hold positioned units can still be pushed" (quote via summariser, not read verbatim) — <https://us.forums.blizzard.com/en/sc2/t/editor-bugs-january-2026/16318>.
- Surround is emergent from steering around unit radii, not slot-based (author's inference): SC2 units "hug their way around the small radius of another unit"; "in a worst case scenario the units can ignore the collision radius" — (archive) <https://web.archive.org/web/2019/https://tl.net/forum/starcraft-2/132171-the-mechanics-of-sc2-part-1>. Same thread: "magic box … radius is 6", matching `MixedFormationDiameter = 6`.
- Fog of war: forum reports say pathing uses real map state, not the player's knowledge (a worker heads for a path whose rocks were destroyed unseen; units "know where a wall-off exists before seeing it"). Search-result snippets only; thread not opened — <https://tl.net/forum/starcraft-2/123523-unit-pathing-fog-of-war-destructible-rocks>. If true, SC2 does **not** do partial-knowledge replanning.

**Not known:** amount of overlap allowed between moving friends (no numeric source); any explicit melee slot system (no evidence either way); unreachable-target behaviour (no source found; the "walk to nearest reachable point" claim is unsourced here); attack-move scan range rules; whether enemies are ever pushed in melee (the Unstoppable flag implies normally not).

## 1. Global routing

| Method | How / radius handling | RTS strengths, failures | Source, confidence |
|---|---|---|---|
| CDT navmesh + TA*/TRA* + funnel | A* over triangles; a channel of triangles is turned into a path by a funnel modified for circles ("adding circles of radius r around each interior vertex"). Per-triangle **widths** reject channels too narrow for radius r, so one mesh serves all sizes. | First path found is not guaranteed shortest (triangle distances are estimates); the paper keeps searching as an anytime algorithm. Compact mesh, cheap dynamic insertions. | Demyen & Buro, AAAI 2006 <https://cdn.aaai.org/AAAI/2006/AAAI06-148.pdf> — High |
| Simple Stupid Funnel | String-pulls a path through a portal list. "Assumes that the portals are already adjusted so that they contain the agent radius" (author's comment). | Trivial, integer-friendly (cross products only). Radius must be handled by shrinking portals. | Mononen <https://digestingduck.blogspot.com/2010/03/simple-stupid-funnel-algorithm.html> — High |
| Recast/Detour | Voxelises input, builds polygon mesh; Detour does queries/pathfinding. Mesh baked per agent radius (*from memory, unverified*; jdxdev says "Unity/Detour … multiple navmeshes for each unit size"). | Robust tooling; multi-size agents cost one mesh each. | <https://recastnav.com/> — High for pipeline, Low for radius |
| Grid A* / HPA* / JPS | HPA*: clusters with cached crossing costs, "up to 10 times faster … within 1% of optimal". JPS: prunes symmetric paths on **uniform-cost** grids, "order of magnitude" faster, no memory. Radius via clearance annotation per cell (HAA*). | Grid paths need smoothing; JPS cannot use density costs. | HPA* (archive) <https://web.archive.org/web/2020/https://webdocs.cs.ualberta.ca/~mmueller/ps/hpastar.pdf>; JPS <https://users.cecs.anu.edu.au/~dharabor/data/papers/harabor-grastien-aaai11.pdf>; HAA* <https://harabor.net/data/papers/harabor-botea-cig08.pdf> — High |
| Flow-field tiles (Supreme Commander 2) | 10×10 sectors joined by portals; per-sector cost field (8-bit) → integration field (eikonal wavefront, line-of-sight pass near goal) → flow field of directions. Large units: walls are dilated, "closing off skinny gaps that are too small for large units". Unit–unit contact is left to physics ("agents could push each other around as well as slide along walls"). | One field serves any number of units with the same goal; motivated by the repath-on-collision cascade ("causing the game to grind to a halt"). Cost per distinct goal/size class; units converge into files (jdxdev: "like a line of ants"). | Emerson, Game AI Pro ch. 23 <http://www.gameaipro.com/GameAIPro/GameAIPro_Chapter23_Crowd_Pathfinding_and_Steering_Using_Flow_Field_Tiles.pdf> — High; file-forming observation <https://www.jdxdev.com/blog/2020/05/03/flowfields/> — Low |
| Continuum Crowds | Per-group dynamic potential field on a grid with density-dependent speed; "integrates global navigation with moving obstacles … without the need for explicit collision avoidance"; lanes emerge. | "Designed for large groups with common goals, not for scenarios where each person's intention is distinctly different" — poor fit for many small control groups. | Treuille et al. 2006 <https://grail.cs.washington.edu/projects/crowd-flows/> — High |
| D* Lite | Incremental heuristic search for "goal-directed navigation in unknown terrain"; reuses the previous search when edge costs change. | Right tool for fog-of-war replanning on a graph; per-agent search state is heavy for hundreds of units. | Koenig & Likhachev 2002 <http://idm-lab.org/bib/abstracts/papers/aaai02b.pdf> — High |

## 2. Local avoidance

| Method | How | Failure modes for RTS crowds | Source, confidence |
|---|---|---|---|
| Reynolds steering / boids | Sum or prioritise small behaviours: seek, arrival, obstacle avoidance, separation, cohesion, alignment, unaligned collision avoidance. | Blended terms "may cancel each other out"; no guarantee; units trapped by several neighbours (jdxdev replaced separation with an avoidance force for this). | <https://www.red3d.com/cwr/steer/gdc99/> — High for list, Medium for cancel quote (summariser); <https://www.jdxdev.com/blog/2021/03/19/boids-for-rts/> — Low |
| VO / RVO / ORCA | Each neighbour yields a half-plane of permitted velocities; pick the closest to preferred by a 2-D linear program. Guarantees collision-free for time τ if all cooperate. | "With densely packed robots, the resulting linear program may be infeasible", then a 3-D LP picks the "safest possible" velocity. Plain VO oscillates; "the oscillation that RVO solved for two agents still occurs for three"; perfectly head-on pairs are symmetric; blocking "in general leads to frequent deadlocks". No notion of pushing or priority. | ORCA <https://gamma.cs.unc.edu/ORCA/publications/ORCA.pdf> — High; Game AI Pro 3 ch. 19 <http://www.gameaipro.com/GameAIPro3/GameAIPro3_Chapter19_RVO_and_ORCA_How_They_Really_Work.pdf> — High |
| Social forces | Acceleration to desired velocity plus repulsion from people and borders plus attraction. | Tuning-sensitive; produces arching at exits (§5). | Helbing & Molnár 1995 <https://arxiv.org/abs/cond-mat/9805244> — High (abstract) |
| VFH / VFH+ | Polar obstacle histogram around the robot; obstacles "enlarged by the robot radius"; binary open/blocked per sector with **two-threshold hysteresis** because with one threshold "the robot's heading can alternate several times between this narrow opening and another"; candidate directions are gap centre (narrow) or gap edges/target (wide); cost = target-difference + current-heading-difference + **"difference of a candidate direction and the previously selected direction"**. | Purely local: dead ends need a planner. Very close in spirit to SC2's reported "sight horizon … aim for the gaps". | Ulrich & Borenstein 1998 <https://www2.cs.sfu.ca/~vaughan/teaching/415/papers/VFH+.pdf> — High |
| Context steering | Behaviours write into an interest map and a danger map (arrays of heading slots); danger masks slots, then the best remaining interest wins, so avoidance cannot be averaged away. | Stateless; side-commitment must be added. | Fray, Game AI Pro 2 ch. 18 <http://www.gameaipro.com/GameAIPro2/GameAIPro2_Chapter18_Context_Steering_Behavior-Driven_Steering_at_the_Macro_Scale.pdf> — High |
| Tangent-Bug walk-around | Follow obstacle boundary in a committed direction until a leave condition improves on the best distance so far; complete for static obstacles. | Assumes static obstacles. | *from memory, unverified* (Kamon, Rimon & Rivlin; Choset lecture timed out) |
| Detour Crowd | Path corridor plus sampled velocity-obstacle avoidance. | Sampling artefacts; agent cap. | <https://recastnav.com/classdtCrowd.html> — High that it exposes a "velocity sample count"; method *from memory* |

## 3. Contact / overlap resolution

- **Priority push (Age of Empires):** "immediate collisions have a higher resolution priority than future collisions"; resolution options are "tell the lower-priority unit to move out of our way" or "push the lower-priority unit along our path", else "stop, repath". Pottinger 1999 <https://www.gamedeveloper.com/programming/coordinated-unit-movement> — High.
- **Position-based projection:** move overlapping particles apart along the contact normal; "corrections … weighted according to the inverse masses w_i = 1/m_i"; "unconditionally stable"; result "dependent on the order in which constraints are solved … can lead to oscillations if the order is not kept constant" (so a fixed iteration order is also a determinism requirement). Müller et al. 2006 <https://matthias-research.github.io/pages/publications/posBasedDyn.pdf> — High. Mapping inverse mass to push priority (infinite mass = Hold Position) is my inference.
- **Physics push (SupCom 2):** see §1 — High.
- **Brood War contrast:** pathing on 8×8-pixel cells inherited from Warcraft II; harvesters "ignore collisions with other harvesters in the same state"; no pushing, lots of state-machine hacks. Wyatt <https://www.codeofhonor.com/blog/the-starcraft-path-finding-hack> — High. Blocked BW units stop/give way and repath, which causes choke spinning — forum, Low (gamedev 563819 above).
- **Warcraft III:** avoid rather than push; square collision; body-blocking a hero is possible — search snippets only, Low; <https://us.forums.blizzard.com/en/warcraft3/t/pathing-and-unit-movement/5346> (not opened).
- **SC2:** §0. Movers push idle friends; equal priority (10 for nearly everything) means little pushing of stationary peers per the wiki; Medium.

## 4. Melee slotting / surround

- **Explicit slots (Kingdoms of Amalur):** eight slots on a grid around the target; each attacker has a grid weight, target has grid capacity and attack capacity; a manager "assign[s] the soldier the closest available grid position". Game AI Pro ch. 28 (author name not captured in my extract) <http://www.gameaipro.com/GameAIPro/GameAIPro_Chapter28_Beyond_the_Kung-Fu_Circle_A_Flexible_System_for_Managing_NPC_Attacks.pdf> — High. Designed for one player target, not 100-on-6.
- **Emergent surround via avoidance:** hobby RTS reports "a swarm of melee attackers to spread and surround a defensive block" from avoidance force alone, and needed rules so "targets [don't] simply push enemy units out of the way to escape" — jdxdev boids post, Low.
- **Documented RTS slot system:** none found. SC2 surround is believed emergent (§0.3), Low.

## 5. Crowds through chokes

- **Arching/clogging:** "At exits, arching and clogging are observed"; "irregular succession of arch-like blockings"; "Faster-Is-Slower Effect": pushing harder lowers outflow. Helbing, Farkas & Vicsek 2000 <https://arxiv.org/abs/cond-mat/0009448> (PDF read) — High. Implies hard-contact pushing into a gap is the wrong default; queueing/speed matching is the remedy (my inference).
- **Lane formation / density cost:** Continuum Crowds, "two groups pass, naturally forming lanes" — High (§1).
- **Flow fields** steer every unit toward the gap from where it stands rather than toward a shared corner waypoint — Emerson, High; whether this avoids wall scraping for wide formations is my inference.
- **Repath-on-contact** fails in chokes (units U-turn, "your entire army is just spinning in circles") — forum, Low; Emerson gives the same motivation — High.
- **VFH+ hysteresis** addresses flip-flopping between two openings — High (§2).

## 6. Deterministic fixed-point simulation

- **Lockstep:** every machine must "run the exact same simulation"; "very subtle differences would multiply over time"; causes included differing random-call counts and dependence on local factors. Bettner (& Terrano), 2001 <https://www.gamedeveloper.com/programming/1500-archers-on-a-28-8-network-programming-in-age-of-empires-and-beyond> — High.
- **Float determinism:** "sending only the inputs"; "differences in floating point behavior between compilers, OS's and even instruction sets" — Fiedler <https://gafferongames.com/post/deterministic_lockstep/>, <https://gafferongames.com/post/floating_point_determinism/> — High. Supreme Commander relied on strict IEEE 754 mode; most desyncs are "programmer error" such as uninitialised variables — <https://www.forrestthewoods.com/blog/synchronous_rts_engines_and_a_tale_of_desyncs/> — High. Neither discusses fixed point.
- **Integer trig/sqrt:** CORDIC needs only "addition, subtraction, bitshift and lookup tables" <https://en.wikipedia.org/wiki/CORDIC>; integer square root is exact by Newton or digit-by-digit <https://en.wikipedia.org/wiki/Integer_square_root> — High (tertiary source).
- **Movement-specific pitfalls** (engineering judgement, no source): iteration order of contact pairs (see PBD order-dependence, sourced above); spatial-hash bucket order; tie-breaking between equal-cost directions (left/right symmetry in head-on cases); normalising very short vectors (precision loss / divide by zero); overflow in squared distances; atan2 avoidable by comparing cross/dot products or by sector tables as in VFH.

## 7. Summary of what is and is not established for SC2

Established (Medium or better): CDT navmesh of terrain + buildings; A* + funnel; units excluded from the mesh; boids-variant steering with a horizon/gap analysis; rule-based pushing where idle units lose; leash 21, movement limit 21, reset 5; push priority 10 for almost every unit; separate unit–unit and unit–structure radii.

Community inference only: emergent surround; clumping caused by pushing; pathing ignores fog; hold-position units can still be pushed in some cases.

Unknown: overlap tolerance while moving; same-direction handling; group arrival/stop rule; unreachable-target behaviour; choke handling; the meaning of AlliedPushPriority = 1.

## 9. Not opened / failed (do not cite as verified)

GDC video itself; gamedev.net thread 624135 (403/404); TL "Depth of Micro" (429); TL fog-of-war thread; sc2mapster.com forum threads on push (redirect to CurseForge); hiveworkshop field list (403); Liquipedia Magic Box, Zergling, Game Speed (429); RVO 2008 paper (404 at UNC); Choset Bug-algorithm lecture (timeout); Planetary Annihilation flow-field material (not searched); Warcraft III forum thread (snippet only); Helbing & Molnár full text (abstract only); Pottinger's hard/soft radius definitions (not in the verbatim part read).
