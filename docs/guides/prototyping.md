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
