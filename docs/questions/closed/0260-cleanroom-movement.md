# Q0260: Adopt the clean-room movement design, its prototype, a prototyping rule and its rule changes?

- **Asked:** 2026-12-20 (owner, in chat; filed by the planning agent so the decision lives in the questions system)
- **Blocking:** no
- **Default until answered:** none; the owner decided in the chat

## Question

A separate agent, not shown the existing implementation, designed ground-unit movement from scratch and measured
every claim on a Node.js prototype: [`docs/research/movement-cleanroom/DESIGN.md`](../../research/movement-cleanroom/DESIGN.md)
(problem statement `PROBLEM.md`, sources `SURVEY-NOTES.md` beside it; prototype in `tools/prototypes/movement/`).
Should the project implement it, keep the prototype, make prototyping a rule, and accept the product-rule changes
its §4 proposes?

## Answer (owner, 2026-12-20, chat)

1. "Another agent has improved the pathing algorithm. See /scratch/spacescuffle/movement-cleanroom/DESIGN.md.
   Implement it. Please also add the javascript prototype code into the repository."
2. "The agent was successful because it prototyped in a scripting language (making it fast to try different
   algorithms). We should add this as a rule: whenever a new algorithm is to be implemented consider testing it with
   a prototype in a scripting language first."
3. "I accept the proposed differences to the standing rules (for instance more overlap...)": DESIGN.md §4 in full.

## Resolution

2026-12-20, branch `plan-cleanroom-movement`:

1. The prototype is in `tools/prototypes/movement/` (with a `README.md`), the design documents in
   `docs/research/movement-cleanroom/`. The implementation plan is
   [`docs/plans/2026-12-20-cleanroom-movement.md`](../../plans/2026-12-20-cleanroom-movement.md).
2. Charter §6 carries a **[Procedure]** bullet "Prototype new algorithms first", with the guide
   [`docs/guides/prototyping.md`](../../guides/prototyping.md).
3. DESIGN.md §4 is sanctioned as deviations **D-ε1 … D-ε6**, recorded in the addendum of
   [Q0052](0052-sanctioned-sc2-deviations.md) dated 2026-12-20. They take effect with the clean-room pipeline (plan
   WP-C8, when it becomes the default); until then the existing pipeline keeps D-α … D-δ. Unchanged and firm: Hold
   Position never moves; enemies never push.

## Addendum (owner, 2026-12-20, chat): the acceptance bars are loosened

After the port's feedback (`docs/research/movement-cleanroom/FEEDBACK-FROM-SPACE-SCUFFLE.md`) the design's author
showed that the plan's §9.4 bars fail the unchanged design against itself once start positions move by 1/2048 of a
unit, and proposed new bars ([`REPLY-TO-SPACE-SCUFFLE.md`](../../research/movement-cleanroom/REPLY-TO-SPACE-SCUFFLE.md),
"Proposal for the bars"). Owner: "please read REPLY-TO-SPACE-SCUFFLE.md from the other agent. loosening the checks as
specified is accepted by me."

**Resolution.** Plan `docs/plans/2026-12-20-cleanroom-movement.md` Amendment 6 (a) replaces the §9.4 bars by the
reply's table, with its two principles (ratios against the prototype only for quantities with a small noise floor;
worst-unit and maximum values only as loose absolute caps) and its rule that the Rust build is judged as one more
perturbed run. The firm rules are unchanged: attackers pushed out of range 0 and Hold Position displacement 0, exactly.
The same answer settles Q0262 as (b).
