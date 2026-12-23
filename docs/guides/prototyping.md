# Prototyping a new algorithm first

Charter §6 asks a planner to consider a scripting-language prototype before a new algorithm is ported to Rust
(owner, Q0260 item 2). The model is the clean-room movement design: its agent tried many alternatives in a
few hundred lines of JavaScript, measured each, and handed over a design whose claims were already tested
(`docs/research/movement-cleanroom/DESIGN.md`, prototype in `tools/prototypes/movement/`).

## When

- **Prototype** a new algorithm whose behaviour is not obvious from its description: routing, steering, contact,
  assignment, scheduling, any heuristic with tunables, anything judged by scenario metrics.
- **Skip it**, and say why in the plan, for a direct port of a known formula or data value (a StarCraft II 5.0.14
  number, a checked-arithmetic helper), a refactor, or a fix whose cause and test are already clear.

## How

1. **Place.** `tools/prototypes/<name>/` with a `README.md`: what it models, the interpreter and version, how to
   run it, and that it is not authoritative. Plain scripts with no package installs keep it runnable for years.
2. **Measure, do not judge by eye.** Every claim in the design names the metric and the run that produced it.
   Mark what was *measured*, *estimated* and *not prototyped*.
3. **Three scenario tiers.**
   - *Development*: few, fixed scenes, tuned on.
   - *Validation*: scenes drawn by seed from parameter ranges; failures may be inspected and drive changes.
   - *Test*: new seeds, run once on a frozen build; failures are reported, never fixed in the same round. Rotate
     the seed each round and never promote a test case into development (owner rule Q0162).
   Keep a separate adversarial list written by someone looking for trouble.
4. **Ablate every tunable.** Each constant gets a row showing what removing or changing it does; a constant that
   changes nothing is deleted.
5. **Report the worst case verbatim** (worst unit, incomplete cases) next to the averages.
6. **Mind the target.** Avoid operations that are hard in the target form (for the simulation: floating point,
   `atan2`, hash order, wall clock); snap state to a lattice and break ties by id so repeat runs are identical.

## Handing over to the Rust plan

- The plan ports the chosen design and cites the prototype's numbers as its bars, each with a stated tolerance.
- It ports the scenarios and metrics, keeping the same development / validation / test discipline.
- Parts the prototype did not cover get their own prototype step before their Rust work package when they are
  new algorithms, or a sentence saying why not.
- The prototype stays in the repository, unchanged except for later prototype steps, so a reader can re-run every
  number the plan cites.

## Step back (pathing and movement)

Owner, 2026-12-23: do not add rule after rule when another algorithm might be better. Each rule looks cheap by itself;
together they work against each other, and the next fault is often made by the last fix.

**What counts as a rule:** a special case, exception, timer, threshold or remembered state added to route finding,
steering, contact, giving way, places at a target, or chasing. Removing one counts as minus one. A plain bug fix (the code
did not do what its own design says) does not count.

**In every commit that adds one:** say which fault it cures, why the algorithm itself does not prevent that fault, and how
many rules were added since the last step back.

**When:** after the third rule since the last step back, after one week with any movement change, or at once when a fix
causes a new fault, or when the same scene is repaired for the second time. Until it is done no new rule is started;
finished ones may land.

**How:** one fresh agent that wrote none of the rules.
1. List the rules and states now present, the fault each cures, and which of them exist only because of another.
2. Name the few causes behind them. Ask what the algorithm assumes that is not true in play.
3. Compare at least two different algorithms with the present one, not variants of it. Look at how others solve it.
   Prototype the most promising on the same scenes, including those that the present rules were written for.
4. Decide by behaviour in those scenes (natural movement first), rules and states needed, worst tick and determinism.
   Work already spent on the present algorithm is no argument.
5. Result: **keep** (say why, and which rules can go), **replace a part**, or **replace**. The result and its numbers go in
   the commit message, the prototype in `tools/prototypes/`. A replacement deletes the rules it makes unnecessary.
