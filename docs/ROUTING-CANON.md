# Routing canon: what a good route is, in numbers

A router can only be judged against rules that carry a number or a condition a
program can test. This file is that list, and next to it the honest account of
which rules this project already enforces, which ones nothing enforces, and
which ones cannot be enforced at all until the data model carries a field it
does not carry today.

It is not a style guide and it is not a tutorial. Every rule here is either a
threshold or a predicate over a finished route.

## How sources are tagged

Every number carries a tag, because a number quoted from a blog looks exactly
like a number read out of the standard, and the difference only surfaces when a
fabricator disputes it.

- `[R]` A reproduction of a standard's table or formula in somebody else's
  text. Not the text of the standard.

**Six citations here carry a read date and name nothing openable**, always as a
plural with a topic in front of it - *high-speed routing guides*,
*via-stitching guides*, *fabricator articles on acid traps*. The session that
read those pages on 2026-09-11 wrote down the conclusions and the figures and
not the addresses, and when it was asked for the titles on 2026-09-16 it had
none of the six. **The figure survived and the source did not**, so a reader who
wants to check one of those claims has to read the topic again rather than
follow a link. No check counts them: the names that do survive here are as often
lowercase - `kingsunpcb`, `nwengineeringllc` - as capitalised, and every cheap
test for "does this name something" called three of those a miss. A number that
counts wrong hits is not a measurement, so this is written down instead.
- `[P]` Board house or vendor material.
- `[O]` The original article by the author of the rule. **In practice this file
  names the publication and not the person**: both rules that carry `[O]` and a
  source - R-04 and R-05 - cite a title and a site and no human being, which was
  noticed on 2026-09-16 and written into both. The third, R-12, cites nothing
  because its content moved out. So a reader meeting this tag should expect an
  article rather than an author, and the tag overpromises by exactly that much.
- `[S]` This project's own reasoning or measurement. Carries the commit it
  landed in rather than a read date, because it is this project's own reasoning
  rather than a reading of somebody else's page.
- `[D]` Practice reported in discussion, with no number attached.

Dates are the day the source was read, not the day it was published. An `[S]`
entry carries a commit instead: our own reasoning is dated by when it landed,
and a reader with the repository can see what it looked like then.

**What `Verified:` under a heading means, and what it does not.** It records the
day somebody read that section's claims against the working tree - opening the
file rather than grepping for a name - and nothing else. It is not the day the
words were written: a commit date says somebody typed, and this line says
somebody checked. A section nobody has re-read says `never`, which sorts oldest
and so surfaces first, and `every_section_says_when_it_was_last_read` prints the
oldest one on every run. The dates web sources carry live in the sections
themselves and are a different claim: those are days somebody read a vendor's
page, and a page read is not a tree read.

**What the verification block under each section buys, and what it cannot.**
Every command in those blocks is run by
`every_command_in_a_verification_block_still_runs`, so a path that moves stops
the block rather than letting it read as a way to check the section. What the
commands reach is what the tree names - a file, a symbol, a registry entry - and
not what a figure is worth. Six figures this document states - 7.5 mm, 0.0248,
1.27 mm, 9.7 s, 0.05 mm and 1500 - appear nowhere in the 532 lines those
commands printed on 2026-09-16, because each of them comes from a standard, a
vendor's page or one run of the router rather than from a name in the tree. So a
`Verified:` date says somebody read both kinds, and the block below the section
holds up only the first.

**Three shapes of sentence this file is not allowed to carry**, each held by a
check beside the dating one. `a_superlative_about_the_other_rules_cites_the_check_that_holds_it`
stops a sentence claiming something about the rules a writer is not looking at,
unless it names the instrument holding the claim - a check, or R-16's tally.
`nothing_here_quantifies_over_the_document_itself` stops a sentence quantified
over the whole of this text at once, which nothing in the repository can
confirm. `a_measured_figure_says_when_it_was_measured` requires an ISO date or a
check name beside a figure the prose calls measured. All three read paragraphs
with the wrapping flattened and quoted text dropped, so a line break cannot hide
a match and a corrected sentence quoted in place is not punished for being
recorded.

## The rules

### R-01 Trace width against current and temperature rise `[R]`

*Verified: 2026-09-13*

*Applies when:* [copper] a net declares a `current`. Silent on every net that does not, which today is every net on every fixture.

A trace must have enough cross section for the current its net carries at the
temperature rise the design accepts.

    I = k * dT^0.44 * A^0.725          A in square mils, dT in degrees C
    k = 0.048 external, 0.024 internal
    A = (I / (k * dT^0.44))^(1/0.725)
    1 oz copper = 1.378 mil

Internal layers get half the constant because they dissipate into laminate
rather than into air. Condition: for every trace on a net that declares a
current, `width * thickness >= A_required` on each layer the net occupies.

Source: reproduction of the IPC-2221 formula, schemalyzer.com trace width
guide, read 2026-09-11. The same page puts the simplified form within 10% for
0.5 A to 10 A.

In this repo: enforced. `TraceCurrentRule` (`crates/cypcb-drc/src/rules/trace_current.rs`),
registered in `run_drc`, computed through `cypcb-calc`. Silent unless the net
declares `current`.

### R-02 Conductor spacing against working voltage `[R]`

*Verified: 2026-09-13*

*Applies when:* [copper] a net declares a working voltage. **Nothing can declare one**, so this rule is silent on every board - see "Blocked on the model".

Spacing between conductors of different nets must grow with the peak voltage
between them.

IPC-2221B table 6-1, millimetres, by peak voltage:

| V peak | B1 internal | B2 external, uncoated | B4 external, polymer coated |
|---|---|---|---|
| 15 | 0.05 | 0.1 | 0.05 |
| 30 | 0.05 | 0.1 | 0.05 |
| 50 | 0.1 | 0.6 | 0.13 |
| 100 | 0.1 | 0.6 | 0.13 |
| 150 | 0.2 | 0.6 | 0.4 |
| 170 | 0.2 | 1.25 | 0.4 |
| 250 | 0.2 | 1.25 | 0.4 |
| 300 | 0.2 | 1.25 | 0.4 |
| 500 | 0.25 | 2.5 | 0.8 |

Above 500 V the table becomes per-volt: B2 is `2.5 + 0.005 * (V - 500)` mm and
B1 is `0.25 + 0.0025 * (V - 500)` mm.

Source: reproduction of table 6-1, smpspowersupply.com IPC-2221 clearance page,
read 2026-09-11; the per-volt forms also appear in the protoexpress IPC-2221
article, read 2026-09-11. Columns B3 (above 3050 m) and A5 to A7 were not in
the reproduction and are a gap in this canon.

In this repo: the table exists and nothing calls it. See "Blocked on the model".

### R-03 Acute angles in copper `[P]`

*Verified: 2026-09-13*

*Applies when:* [copper] always. Two trace segments meet at a junction; no declaration needed.

No two runs of copper on one net and one layer meet at an internal angle below
90 degrees. The angle is the one between the two arms of the junction, so a
straight run is 180 degrees and a 45 degree turn leaves 135. Where copper
meets a land the wedge is measured the other way round - between the edge of
the trace and the edge of the land, where square-on is 90 - and that case is
R-08. The same wedge therefore carries two different numbers in the two
rules, and both are right.

**Two cases sit between this rule and R-08 and neither owns them.** A trace
that crosses its own land and carries on has no junction here and no entry
there - R-08 defines an entry as a segment *ending* inside the land's copper
- yet its edges cut the land's edge twice and each crossing is the same
wedge. Unowned, and named here so it is not mistaken for covered. And a
junction whose vertex lies inside a land's copper is reported by this rule
today although the copper there is merged and has no wedge: `AcuteAngleRule`
queries `(Entity, &Trace, Option<&Curve>)` and has no pad geometry at all, so
that is a known false positive rather than a finding.

Etchant sits in the wedge of an acute corner longer than it sits on open
copper, and undercuts the trace from inside the corner. The accepted fix is two
45 degree corners, or a radius, in place of one acute corner.

Condition: on one net and one layer, the count of junctions with an internal
angle below 90 degrees is 0.

Source: nextpcb and pcbsync acid trap articles, read 2026-09-11. The threshold
is an angle, not a dimension; no source gives a length.

In this repo: **enforced.** `AcuteAngleRule` is in the registry and reports
`ViolationKind::AcidTrap`.

**It used to add "every wedge count in this document came out of running it",
and that is deleted rather than corrected, in `127ea2c`.** There are three ways to read it and
the only true one is empty. Read as every figure this file calls a wedge, it is
false twice over: the 50 100, 40 000 and 42 500 millidegrees beside a corner
come from `entry_angle` in `crates/cypcb-drc/src/rules/pad_entry.rs`, which is
R-08's geometry, and
R-10's wedge count comes from
`crates/cypcb-autoroute/tests/can_a_wedge_be_cut_where_it_stands.rs`, which
mentions neither this rule nor `acid_trap` nor `is_acute` and computes the
geometry itself. **This sentence carried "53 wedges of 58 scanned" until
2026-09-13, which is the shape R-10 records two hundred lines below as a defect
it had already repaired** - the scan has one counter, 53 was its answer on
2026-09-11 and 58 is the count today. The figure is gone rather than corrected,
because what this paragraph needs is where the number comes from and not what it
is: **a fact copied into a second section is a fact that has to be repaired
twice, and the copy is always the one that still reads as current.** Read as every count of acute junctions on the benchmark boards,
it is narrower and unsupported: nothing in this file or its verification block
ties those figures to a run of this rule. Read as the wedge counts in this
section, it is true and says nothing, because this section states none.

What has no reader is the constant: `min_acid_trap` in
`crates/cypcb-rules/src/constraints.rs` is named nowhere outside its own crate.
**And it could not be read here even if somebody wired it up**, which is a
better reason than nobody having done so: `is_acute` compares directions, an
integer dot product of the two arms greater than zero, so the rule tests whether
the internal angle is under 90 degrees and never asks how long anything is. The
fab table's figure is a length. The `degrees()` beside it carries its own note -
for the message only. This paragraph read "not enforced" until 2026-09-11, which made
the one rule this project has been measuring with deny its own existence.

The cut that removes such a junction, and the floor below which cutting is
cosmetic, are R-10.

### R-04 Stub length `[O]`

*Verified: 2026-09-13*

*Applies when:* [copper] a net declares a signal speed **and** the copper has a connectivity graph. Neither exists, so this rule is silent on every board.

An unterminated branch resonates at a quarter wavelength and notches the
signal's own band out of it.

    length [in] < 0.3 / bit rate [Gbps]
    length [cm] < 0.762 / bit rate [Gbps]

At 1 Gbps in FR4 that is 0.3 in. Quarter-wave resonance in FR4 runs about
1.5 GHz per inch of stub, or 3.81 GHz per cm. A residual stub of 10 mil pushes
resonance near 150 GHz and 5 mil puts it near 300, both out of the way of
digital signalling - **the figure belongs to the long end of that range**, and
the sentence used to hand it to the whole of it.

Condition: on a net that declares a bit rate, the longest path from a branch
point to an end that is neither a pad nor a via is shorter than `0.3 / BR`
inches **in FR4**. The constants the figure comes from are FR4's, and the
condition said nothing about the material until 2026-09-16, which made it
broader than the ground it stands on.

Source: EDN, "How long a stub is too long?: Rule of Thumb #18", read
2026-09-11. **The author is not named there or here**, which is worth saying
because `[O]` means the original article by the author of the rule: a title and
a number in a series read like a magazine's column rather than one person's
argument, and a reader cannot tell from this line which it is.

In this repo: not enforceable yet, the model has no connectivity graph and no
declared signal speed. `max_stub_length`
(`crates/cypcb-rules/src/constraints.rs:91`) has no reader either. See "Blocked
on the model".

### R-05 Return path under a signal trace `[O]`

*Verified: 2026-09-13*

*Applies when:* [copper] the board has a pour on a copper layer adjacent to the trace. A board with no pour has no reference copper and this rule says nothing. R-13 adds the impedance gate; this rule states none, and the two are kept apart on purpose.

Return current takes the path of least impedance: least resistance at low
frequency, least inductance above the crossover, which is a band directly under
the trace.

The crossover, where plane resistance and inductive reactance are equal, is
given as roughly 5 kHz; above it most of the return flows in a band a few trace
heights wide beneath the signal trace. **That figure motivates this rule and is
used by neither of its conditions**, which ask for full coverage and no
crossings whatever the frequency. It is also quoted without the plane thickness
and geometry it depends on, so it is a reason to have the rule rather than a
threshold anything is held to - said here because a number sitting in a rule
reads like one that is.

Two separate conditions, both measurable on a finished route:

1. Coverage: the share of trace length with continuous reference copper on the
   adjacent copper layer beneath it is 100%.
2. Splits: the number of intersections between the trace's footprint and the
   edge of the reference pour is 0.

Source: learnemc.com, "Tracing Electric Current Paths", read 2026-09-11. **The
author is not named there or here**, the same gap R-04 carries: `[O]` means the
original article by the author of the rule, and a site with a title is not a
person.

Gap: no public source found with a closed form for return current density
against lateral distance, so this canon states no number for the width of the
band. `sigcon.com/Pubs/news/3_7.htm` was checked on 2026-09-11 and does not
carry one.

In this repo: nothing measures either condition. See R-13 for why the search
on 2026-09-11 found no source stating a permitted fraction, what bridges a
crossing that cannot be avoided, and what a two-layer board changes.

### R-06 Violations are reported per rule, not as one total `[S]`

*Verified: 2026-09-23*

*Applies when:* [output row] always, because it is about the shape of the output rather than the board.

A ranking that adds every rule together at the same price cannot tell a trace
that will overheat from a trace 10 um under the fab's minimum.

Condition: the score carries a count per violation kind, not a single
`drc_violations` total.

Source: this project's own measurement, and no outside page will ever confirm
it - see `shorts` and `clearance_contacts` in
`crates/cypcb-autoroute/src/scoring.rs`, which are exactly this split done twice
by hand, landed in `779f1fd` on 2026-08-23.
`crates/cypcb-autoroute/tests/a_crossing_is_charged_twice.rs` runs the case that
makes the total misleading - one contact, two terms, 1500 points, the 1000 on
the violation row and the 500 on the crossing - and landed in
`cc1aaeb` on 2026-08-08. `cargo test -p cypcb-autoroute --test a_crossing_is_charged_twice`
re-runs it against whatever the reader has.

In this repo: the split is on one output and not on the other. `DrcViolation`
carries `kind: ViolationKind`, an enum running from `Clearance` to `AcidTrap`
in `crates/cypcb-drc/src/violation.rs`, plus `actual` and `required` as numbers
rather than prose. How many kinds it holds is counted by the command in the
verification block rather than written here, and the reason is its own history:
35 on 2026-08-29, 36 on 2026-09-11, 37 on 2026-09-12, 38 on 2026-09-23. **That said "inside one
week" until 2026-09-13 and the span is a fortnight** - a figure loose enough
that nobody would check it, attached to an argument about figures nobody
checks.

**Two outputs answer this rule differently, and naming only one of them is how
this paragraph was wrong until today.** `cypcb check` already prints a count per
kind: it keys a map by the violation's own kind, adds one per row and writes a
`Summary:` block with a line for each kind present, and it has done so since
`703e2cd` on 2026-08-05. The score does not. `RoutingScore` carries
`drc_violations` as one total beside two splits done by hand - `shorts` and
`clearance_contacts` - and `compute_composite` names `kind` zero times, so every
kind is priced at the same 1000. The condition above says the score, the subject
line above says the output row, and a reader who takes either as the whole
answer gets a false one. What nothing anywhere does is act on the split: no
ranking, no gate and no registry entry reads a per-kind count, so the report
that carries the shape this rule asks for is the one output that cannot fail a
board on it.

**A line number is not a reference, and that is a rule rather than a style.** A
symbol name is found by grep and breaks loudly when somebody renames it; a line
number is found by nothing and breaks silently on every insertion above it. Four
rotted in the score section in a matter of days, and R-03's rule text carried
`:196` while its own registry row two hundred lines away carried the correct
`:197`. Where a number is worth seeing, it comes out of a command quoted beside
it - `grep -n` prints one - not out of this document's memory of the file.

**The rule is stated ahead of the file, and the file says by how much.** Forty
two of them remain in the prose here, none inside the command blocks, and
`line_numbers_in_this_file_only_fall` holds that count as a ceiling: it may drop
and it may not rise, and it has three times - forty eight when it was written,
then forty six and forty three as sections were read. Writing the rule without the count would have been the
defect the rule is about - a claim about this repository that nothing checks and
that was false in forty eight places the day it was written.

This rule gives the vector; R-11 says how to read it. Split apart they invite
the defect they were written against - a count per kind that is then added up
again is the single total under another name.

### R-07 Annular ring and hole-to-hole spacing `[R]`

*Verified: 2026-09-13*

*Applies when:* [copper] the board has holes - a via, a through-hole pad, a mounting hole.

A land must exceed its hole by two annular rings plus the fabrication
allowance, and laminate must remain between holes.

    land = hole + 2 * min_annular_ring + fabrication_allowance

IPC-6012E minimum annular ring: 0.001969 in (0.050 mm) external, 0.000975 in
(0.0248 mm) internal, measured from the drilled diameter. Class 2 permits up to
90 degrees of breakout with a teardrop at the junction. Fabrication allowance:
0.0045 in at tangency for a single lamination, 0.006 in for class 3; multiple
laminations take 0.006 in on the first cycle and 0.007 in after.

Hole to hole, edge to edge: not below 6 mil (0.1524 mm), preferably 8 mil.
IPC-2221 section 9.2.4, section 9.2.7 in revision B.

Conditions: `outer_diameter >= drill + 2 * min_annular_ring` for every via, and
edge-to-edge distance between any two holes at least 0.1524 mm. **Both figures
above said 0.15 mm until 2026-09-16**, which is 6 mil rounded down and therefore
a condition weaker than the source it cites - the same rounding the rules crate
had already been caught with and repaired, where `crates/cypcb-rules/src/presets/oshpark.rs` now carries
`min_clearance: Nm::from_mm(0.1524)` under a comment saying the earlier 0.15
disagreed with the source beside it. **The minima above are quoted without a
class**, and the standard is classed: the class enters this project through a
preset rather than through this rule, so a reader of the condition alone does
not know which of the three it is.

Sources: summitinterconnect land size article; allpcb via-to-via spacing guide;
Altium "Vias 101". All read 2026-09-11.

In this repo: enforced by six registry entries - `AnnularRingRule`,
`HoleToHoleRule`, `ViaDiameterRule`, `ViaDrillRule`, `PadLandRule` and
`DrillAspectRatioRule` - and the router reads `min_via_annular_ring` in
`crates/cypcb-autoroute/src/pathfinder_v2.rs`, in three places, so the constraint
shapes the search as well
as judging the result.

**This paragraph used to end "and the only rule of this group that is", and that
clause went in `06195e8` because nothing in the section says what the group
was.** Read as
the canon's rules it is false - bucket 1 under R-16 names five that are
enforced. Read as the six entries above it is a tautology. Neither reading can
be checked, which is the defect this file describes two sections down under a
rule with no subject, arriving here as a sentence rather than as a rule.

### R-08 Trace entry into a land `[P]` figure, `[S]` measurement

*Verified: 2026-09-25*

*Applies when:* [copper] a trace ends on a pad. Every routed board.

A trace enters a land square on or at 45 degrees; an acute angle between trace
and land edge is not allowed.

Two failure modes, not one. The wedge traps etchant the way any acute corner
does, and a drill that wanders breaks the trace off the land. A teardrop
removes the internal angle and adds copper at the transition.

Conditions: the count of trace-to-land junctions whose angle between the trace
edge and the land boundary, where that edge leaves the land, is below 45
degrees is 0; a teardrop is present wherever trace width is below land
diameter.

The threshold was 90 and no board could have satisfied it. 90 is R-03's
number, where the angle is between the two arms of a junction and a straight
run reads 180. Here the angle is between an edge and a boundary, and on a
round land of radius R a trace of width w crosses at `90 - arcsin(w / 2R)`,
which is below 90 for every width above zero - a 0.25 mm trace into a 1.6 mm
land reads 81.0 degrees. The rule would have fired on every trace into every
round pad on a board with nothing wrong with it. 45 is what this rule's own
first sentence says and what the sources above support.

What the reading depends on, because the two land shapes do not behave alike.
The rule measures where a trace *edge* leaves the land, not where its axis does.
On a round land of radius R the edges sit `w / 2` off the axis, so a trace of
width w whose axis passes through the centre reads `90 - arcsin(w / 2R)` - 81.0
degrees for 0.25 mm into a 1.6 mm land, and never 90 for any width above zero.
On a rectangle there is no such offset: both edges are parallel to the axis and
the sides are straight, so each edge crosses at exactly the angle the axis makes
with the side it leaves by, `theta` against a side parallel to x and
`90 - theta` against one parallel to y, and the rule takes the smaller of the
two readings. **On a rectangle the reading does not depend on trace width at
all.** Width decides only which side an edge leaves by - which is the whole of
the discontinuity recorded in "What nothing measures", because the two
candidates differ by `|90 - 2 theta|` and a flip therefore jumps by that
quantity and nothing smaller. At the 39.9 degree arm the corner test pins,
`|90 - 2 theta|` is 10.2 and the test reads 50 100 then 40 000, a step of
10 100: the formula and the fixture agree to the sample spacing.

A census of sharp entries therefore states each pad's outline beside its angle or
it states nothing a reader can compare. A figure from a rectangle is the approach
angle itself; a figure from the rounded end of an oblong is the approach angle
less `arcsin(w / 2R)` at that end's radius; and a figure from the flat side of
the same oblong is a rectangle's again. A cluster read across a mixture of those
is an artefact of the mixture.

Sources, and the number does not all come from one place. The figure: Altium DFM
guidance on trace routing and solder joints; kingsunpcb trace angle guide;
nwengineeringllc on teardrops under class 3, all read 2026-09-11, and the acid
trap articles behind R-03 re-read 2026-09-12 against the question below. What
those sources publish is 90 degrees as the floor for the angle between two runs
of copper, and two 45-degree bends as the fix for a corner below it. **45 is
published as the cure, not as a threshold on the angle this rule measures.** No
source read here measures an angle between a trace edge and a land boundary at
all, so applying 45 to that quantity is this project's - which is why the heading
carries both tags.

Searched again on 2026-09-12 for a threshold stated for a rectangular land
specifically: three query families, on pad entry angle, on the acute angle at a
trace-to-pad junction, and on fabricator DFM checklists. The only
rectangular-specific published rule found is a shape rule with no number, quoted
whole so a later reader can see that we looked and it was not there - PCBCart's
SMT design requirements page, read 2026-09-12: "The traces connected with
rectangular pads should be drawn from the center of the long side of pad with
angle generation avoided." Zuken documents an acute-angle wiring check for
CR-8000 and states neither a threshold nor whether pads are in its subject (read
2026-09-12), which is the third tool-side search to return a rule with no number.

One phrase collision, written down before it costs anything. A flex teardrop and
pad-anchoring guide, read 2026-09-12, says "avoid 90-degree entries without large
fillets" and, a clause later, "Traces enter pads perpendicularly or with large
fillets; no acute angles". Its "90-degree entry" is the step in copper width
where a narrow trace meets a wide land, which is why its cure is a fillet; this
rule's 90 is the trace arriving square on, which the same page recommends. The
previous unremarked change of frame is what put 90 into this rule's condition
where 45 belonged.

In this repo: the angle is enforced everywhere, and the teardrop on a board
that asks for them. `PadEntryRule`
is in the registry
(`crates/cypcb-drc/src/lib.rs:179`) and reports through `entry_angle`
(`crates/cypcb-drc/src/rules/pad_entry.rs:212`) and `entry_angle_placed`
(`:257`), the second of which is the change of frame and nothing else: it
carries the trace's two points into a placed and rotated pad's own frame rather
than carrying the outline out of it. `measure_entries` (`:486`) walks the
board - every segment with one end in a land's copper and the other outside it,
on a layer the pad is on and the net the pad is on - and returns an
`EntryReport` (`:463`) beside the violations, because an empty violation list
cannot say whether anything was looked at. The rows it writes carry
`ViolationKind::PadEntry` (`crates/cypcb-drc/src/violation.rs:104`). What the rule cannot see is the
wedge beside a corner; see "What nothing measures". `grep -c '#\[test\]'
crates/cypcb-drc/src/rules/pad_entry.rs` answers 31: 29 at `4ff318c`, 30 with the pass-through case this measurement added, 31 with the pad turned inside its footprint (2026-09-26).

**The teardrop condition had no check until 2026-10-11, and measuring it on
2026-09-12 found reasons that go deeper than "nobody wrote the rule". The
second is closed; the others stand.**

First, nothing declares one. `git ls-files ':(glob)examples/*.cypcb' | wc -l`
gives 35 and `git grep -l teardrop -- ':(glob)examples/*.cypcb' | wc -l` gives 1,
and that one is
`examples/teardrops.cypcb`, the file that exists to document the property. A
rule reading `world.teardrops()` would find it unset on 32 boards out of 33.

Second, no rule could read the copper even if it were drawn, because the copper
was not in the board: the fillet was synthesised at export time by the Gerber
writer, from the ratios and the pad geometry, and the world the checker walks
held pads, traces and vias, and no teardrop. **Since 2026-10-11 it is in the
board.** A teardrop is a `TeardropCopper` entity - a polygon on the layer and
net of the track it grows from, as KiCad keeps it (`createTeardrop` in
`pcbnew/teardrop/teardrop.cpp` adds a `ZONE` on the track's layer and net) -
made in one place, `BoardWorld::rebuild_teardrops`, which
`rebuild_spatial_index_from_library` runs after every change to a track. The
Gerber writer, `ClearanceRule`, `NetSplitRule`, the edge, slot and hole rules and
the router's grid and clearance field all read that copper like any other -
`git grep -n 'teardrop_copper' -- crates/cypcb-drc/src/` finds the checker's
readers of it - and
the second half of this rule reads it too: `teardrop_findings` in
`crates/cypcb-drc/src/rules/pad_entry.rs`, standing behind the declaration,
reports a board that asks for teardrops and does not hold the ones its tracks
give, or holds one they do not. Its controls are in
`crates/cypcb-drc/tests/a_teardrop_is_copper_the_checker_reads.rs`, and the
fillet that comes too close to another net is a clearance row that names it.

Third, and this is the one that changes what the rule can honestly say: **the
two halves of R-08 are not about the same junctions.** The angle half measures
every segment crossing a land's boundary. The teardrop half can only ever reach
a track's own end landing inside a pad - the exporter says so in its own words,
"a track crossing a pad on its way elsewhere is not an entry and gets nothing".
Counted on the six routed fixtures by `sharp_entry_anatomy` on 2026-09-25:
**321 of the 904 entries are track ends, and 3 of the 16 sharp ones are.** Two
thirds of what the angle half measures could never receive a fillet, and a
teardrop rule would reach three of the sixteen entries this vector has been
chasing.

**Those counts were taken on a mirror image of the boards.** Until 2026-09-25
the KiCad reader kept the file's downward Y as the board's upward one, and the
router does not route a reflection the same way. Read the right way up, the
same walk counts **319 of the 900 entries as track ends, and 0 of the 8 sharp
ones**: on these boards today a teardrop rule would reach none of the sharp
entries at all.

Fourth, and this one settles where such a rule could stand: **the design-side
condition R-08 implies is true of every junction on every board.** Read as a
property of the design rather than of the output, the second condition says a
track end landing in a land wider than the track it carries is where a fillet
belongs. `sharp_entry_anatomy` measures that population: **904 of the 904
entries on the six fixtures enter a land wider than the entering track, and so
do all 321 of the track ends** (2026-09-25). That is what a land is for - a pad narrower
than the track arriving at it is a pad the track covers - so the condition
selects no subset of anything. A rule placed in front of the `teardrops`
declaration would report every junction on six boards that no fabricator
flags, which is the mirror image of the threshold that never fired: one is
silent everywhere, the other speaks everywhere, and neither carries
information. **A teardrop rule stands behind the declaration or it is not a
rule.** What is decidable is a board that states `teardrops`, and that is the
population `teardrop_findings` reads.

The model carries it - `teardrops` is a DSL property carrying length and
width ratios (`crates/cypcb-parser/src/parser.rs`, `convert_teardrops`),
reachable as `world.teardrops()` (`crates/cypcb-world/src/world.rs`), and
the copper it makes is read by the Gerber writer, the SVG, DXF, PDF and
IPC-2581 writers, the viewer's snapshot and `to_kicad`. **Since 2026-10-11 the
KiCad export carries it too**: `write_teardrops` in
`crates/cypcb-kicad/src/board_writer.rs` writes each teardrop as the zone KiCad
keeps it as - `(attr (teardrop (type padvia)))`, no uuid and no name, a zero
clearance, the polygon as outline and as fill - in the form `createTeardrop` and
`PCB_IO_KICAD_SEXPR::format( const ZONE* )` give it, read from the KiCad master
branch that day. The warning that used to say the fillets were not in the board
is gone with the fact it stated, and a board read back from KiCad holds each
teardrop zone as teardrop copper again (`ZoneImport::Teardrop` in
`crates/cypcb-kicad/src/pcb_parser.rs`).

### R-09 Thermal relief at a pad in a pour `[P]`

*Verified: 2026-09-23*

*Applies when:* [copper] a pad sits inside a pour on its own net. A board with no pour says nothing here.

A pad tied into a pour needs spokes, or the pour sinks the soldering heat and
the joint comes out cold.

Spoke width at least 0.2 mm (8 mil); four spokes is both the norm and the
practical maximum. Typical pairs of spoke width and gap: 0.20 to 0.30 mm with
0.25 to 0.40 mm for general SMD, 0.30 to 0.50 mm with 0.40 to 0.60 mm for
through hole, 0.10 to 0.20 mm with 0.20 to 0.30 mm for 0402 and 0603. Below 3 A
continuous a relief is acceptable and costs roughly 1 to 3 milliohms; above 3 A
the connection should be solid. Bottom terminated parts - QFN, DFN, DPAK - take
a solid connection and a via array under IPC-7093.

Conditions: spoke count between 2 and 4, each spoke at least 0.2 mm wide, and
no relief on a net declaring more than 3 A. See R-15 for what the relief
costs in service, what the via array under a bottom-terminated part actually
requires, and the one condition that spans two pads rather than one.

Source: JLCPCB thermal relief design article, read 2026-09-11. Vendor material
citing IPC-2221B and IPC-7093; not the text of either standard.

In this repo: partly enforced. On the export path the geometry takes its
relief numbers from the house preset - `pour_thermal_gap` and `pour_spoke_width`
on `ExportPreset`, handed to the filler by `pour_options`
(`crates/cypcb-export/src/job.rs:120-125`). One thing is still outside that
wiring. The spoke count is not a parameter at all: `thermal_spokes()`
(`crates/cypcb-core/src/pour.rs:281`) cuts a fixed cross of four whatever a house
preset asks for, and `thermal_relief_spokes` has no reader. The pour the viewer
draws fills from the design rules of the fab the board names
(`crates/cypcb-render/src/lib.rs:2173`, `PourOptions`).

What the export preset orders is held to the house's own design rules by
`crates/cypcb-cli/tests/the_kicad_board_carries_the_rules_it_was_checked_with.rs`,
which asserts `pour_thermal_gap` against `thermal_relief_gap` and
`pour_spoke_width` against `thermal_relief_spoke_width` for the same house.

Both shipped export presets publish 0.254 mm for gap and for spoke width, which
is exactly what `PourOptions::default()` uses, so the drawn copper agreed with
the published table by coincidence rather than by wiring, and a house publishing
anything else would have been silently ignored. How long that went unseen is not
recorded anywhere, so the sentence does not say.

**And the thing this section never said, which a reader would take from its
silence: no rule in the registry checks a thermal relief at all.** Everything
above is about the copper the export path draws. Nothing walks a board and asks
whether a pad in a pour has spokes, how wide they are, or how much gap surrounds
them - `grep -ci thermal crates/cypcb-drc/src/lib.rs` answers 0 against
forty entries. "Partly enforced" was true of the drawing and read as
though it covered the checking.

### R-10 Mitring an acute junction `[P]`

*Verified: 2026-09-13*

*Applies when:* [copper] R-03 reported an acute junction. This rule is what to do about one, not how to find it.

An interior angle below 90 degrees is cut away, not left, and the cut is
asymmetric.

**The geometry of the cut.** Two arms leave one point 45 degrees apart. Trim
`a` from one arm and `a * sqrt(2)` from the other; the chord between the two
new points then runs on a multiple of 45 degrees and the two joints it creates
are 90 and 135 degrees. A symmetric cut - equal trim on both arms - puts the
chord at 112.5 degrees, which is not a multiple of 45 and which this project's
own `is_valid_angle` (`crates/cypcb-autoroute/src/smoother.rs:25`) rejects.

**The floor.** `a >= 1.5 * w`, where `w` is trace width. Two bands of width `w`
whose centre lines meet at 45 degrees have already merged into one piece of
copper within `w / (2 * sin 22.5 degrees) = 1.307 * w` of the apex, so a cut
closer than that lands inside solid copper and moves the wedge rather than
removing it. 1.5 is 1.307 rounded to a number that can be written without a
square root beside it.

**When not to cut at all.** An interior angle below 45 degrees is copper
doubling back on itself. That is a path defect, not a corner defect, and the
connection is rerouted rather than mitred; cutting it hides the detour and
keeps it.

**What this project measured.** 58 wedges across the six benchmark boards on
2026-09-13, all 58 clearing the `1.5 * w` floor, with a median shortest arm of
`4.00 * w` and per-board medians of 2.00, 5.66, 11.31, 2.00, 2.00 and 2.83
times the trace width.

**This paragraph used to give two numbers, 53 and 58, side by side with nothing
saying how the populations differed.** They do not differ: the scan has one
counter, and 53 was its answer on 2026-09-11. The reader had three readings
available and no way to choose - one figure stale, two populations never
described, or two dates never given - which is the same defect as a list that
claims to be complete and has been overtaken. What holds the figure is a floor,
`total >= 50`, so the number in this prose is a snapshot and the assertion
beneath it is deliberately looser. This is this project's own measurement, the same status as the split
behind `shorts` and `clearance_contacts` in R-06, and it is a snapshot of the
router's defaults rather than a constant - the command that reproduces it is in
the verification block, and `stop_at_own_copper` moves it.

**In this repo:** the junctions are counted and none are cut. `acute-angle`
(`crates/cypcb-drc/src/rules/acute_angle.rs`) reports them; no pass in
`crates/cypcb-autoroute` rewrites them. `chamfer_corners`
(`crates/cypcb-autoroute/src/smoother.rs:622`) acts only on a 90 degree bend
and cannot reach this case: it classifies both segments and proceeds only when
one is horizontal and the other vertical - `is_90_bend = (dir_a == Horizontal
&& dir_b == Vertical) || (dir_a == Vertical && dir_b == Horizontal)`, and `if
!is_90_bend` pushes the segment through untouched
(`crates/cypcb-autoroute/src/smoother.rs:658-668`).

#### What the sources bound, and what they do not

**1. No published source found that bounds the angle at a junction of two
traces.** What is published is the 90 degree threshold for a corner of one
trace and for a trace meeting a land, stated repeatedly as a fabrication rule:
avoid angles below 90 degrees where a trace changes direction or meets a pad,
use a 45 degree chamfer or a curve instead (fabricator DFM guides, read
2026-09-11). Two things are absent from everything read. First, no clause
number: searching for IPC-2221 or IPC-2222 text on acute conductors returns
vendor articles that assert the rule and no standard text that states it, so
the 90 degree figure is `[P]` and not `[R]`. Second, nothing bounds the angle
where two separately routed runs of one net meet, which is exactly the geometry
this router produces. The searches that returned nothing, on 2026-09-11: IPC
clause text for acute conductors; DRC rules for a trace-to-trace junction
angle; fabricator rule lists for a minimum angle between traces. The same
sources are also explicit that this class of rule sits in DFM rather than in
DRC - a board can pass DRC and fail DFM on an acid trap - which is why no tool
reports it.

**2. No published mitre dimension covers this geometry.** The compensation
literature solves a 90 degree bend in a single trace, and generic fabrication
guidance gives the shape of the fix without a dimension - replace one 90 degree
corner with two 45 degree corners, or round it (fabricator DFM guides, read
2026-09-11). The only number available for a 45 degree junction between two
arms is this project's own `1.307 * w` merge distance.

An arc is the other accepted fix and removes the internal angle entirely. This
project flattens an arc to chords at a default tolerance of 10 microns
(`DEFAULT_TOLERANCE`, `crates/cypcb-world/src/arc.rs:62`), and the step that
follows from a tolerance is documented with it: `step = 2 * acos(1 - tolerance
/ radius)` (`crates/cypcb-world/src/arc.rs:20-23`). The interior angle between
two consecutive chords is `180 degrees - step`, so it stays at or above 90
degrees exactly when `radius >= tolerance * (2 + sqrt 2)`, which is
`3.414 * tolerance`. At the default tolerance that is a radius of 0.0341 mm -
below it the flattening itself draws the wedge this rule forbids.

**3. The 45 degree taboo is a manufacturing rule, not a signal-integrity one,
and the numbers are not close.** The etching mechanism is the documented
reason: etchant sits in an acute wedge longer than on open copper and undercuts
the trace (fabricator articles on acid traps, read 2026-09-11). The
signal-integrity reason does not survive measurement: for an 8 mil wide 50 ohm
microstrip in FR-4, a right-angle bend adds about 0.012 pF of excess
capacitance and about 1 ps of delay, and at a 100 ps rise time the reflection
off that discontinuity is 0.003 of the incoming step - right-angle bends are
fine to 2 Gbps and corners only begin to matter for 10 Gbps serial links
(Howard Johnson, *Who's Afraid of the Big Bad Bend?*, sigcon.com, read
2026-09-11). R-10 therefore belongs with the manufacturing rules and not in a
signal-integrity section.

A widely cited article states that etching is now done with alkaline rather
than acid, so acid traps are no longer a problem (Altium on routing-angle
myths, read 2026-09-11) `[P]`. On this project's boards the reason to cut a 45
degree junction is therefore not that etchant still pools in it - it is that
such a junction is a symptom of the search doubling back.

**4. What documented tools do at a corner.** KiCad 8.0, read 2026-09-11: the
router offers sharp and rounded corner modes, switched with Ctrl+/; Shove and
Walk Around modes always emit horizontal, vertical and 45 degree segments, and
free angles are available only in Highlight Collisions mode. FreeRouting, its
routing-options page, read 2026-09-11: a "45 Grad" setting restricts
interactive angles to multiples of 45 degrees and a "none" setting removes the
restriction; a pull-tight region from 0, which switches the algorithm off, to
999, which leaves it unrestricted; and an optional postroute pass that reduces
via count and cumulative trace length. Both constrain the direction a segment
may run. Neither documents a bound on the angle between two segments, which is
the same finding as part 1 seen from the tool side.

### R-11 Acceptance classes `[R]`

*Verified: 2026-09-25*

*Applies when:* [output row] the board is graded. The full four-tier form needs a declared acceptance class; for a board graded by a house table see part 4 below.

**A board that declares no class.** Found by walking this canon against a real
fixture: a board graded by a house table declares no acceptance class, and tiers
1, 2 and 4 work without one while tier 3 has no ladder to climb. The rule is
therefore: **tier 3 reads the house table's own figures when no class is
declared**, and the report says which of the two it used. It does not report
"not checked" - a board graded against a fabricator's numbers is graded, and the
tier that prices how far under those numbers a feature sits works the same way
either side. Only the three `IpcClass` presets
(`crates/cypcb-rules/src/presets/mod.rs:58`, `:60`, `:62`) declare a class; every
house preset does not.

A violation is weighed against the acceptance class the board declares, and the
score publishes a tuple rather than one price per violation.

**What the classes are.** IPC-6012 states performance requirements for rigid
boards in three classes, with IPC-A-600 as the visual acceptance companion that
says what each condition looks like. The worked example where the classes
visibly differ is the annular ring: Class 2 permits breakout of up to 90
degrees of the land's circumference on internal layers, Class 3 permits none,
and the Class 3 minima are 0.050 mm on external layers measured from the inner
diameter of the finished plated hole, and 0.0248 mm on internal layers measured
from the drill diameter. Sources: vendor reproductions of the standard - a
fabricator's land-size article and a class 2 against class 3 comparison, both
read 2026-09-11. The clause text itself was not accessible, so every figure
here is a reproduction rather than the standard's own words. The second example
usually quoted, conductor width and spacing per class, is not carried here:
searching on 2026-09-11 returned vendor pages asserting that Class 3 requires
larger widths and spacing and none that gives the figure.

**Which class the first eleven rules of this canon belong to.** The table below
covers R-01 to R-11 and the counts under it are out of those eleven. It said
"each rule in this canon" until 2026-09-13, when the canon had nineteen: the
same shape as the registry section naming seven rules where bucket 1 named ten -
a list written when it was complete and left standing after it was not. One of
eleven is graded by
class at all:

| rule | where it lives |
|---|---|
| R-01 width against current | design standard (IPC-2221), class-independent |
| R-02 spacing against voltage | design standard (IPC-2221 table 6-1), class-independent |
| R-03 acute angles | DFM guidance only, no acceptance standard |
| R-04 stub length | a design author's rule of thumb, no standard |
| R-05 return path | EMC practice, no standard |
| R-06 reporting per kind | this project's own rule |
| R-07 annular ring and hole spacing | **graded by class** - Class 2 permits breakout, Class 3 does not |
| R-08 trace entry into a land | DFM guidance; teardrops are discussed against Class 3 and are not themselves an acceptance criterion |
| R-09 thermal relief | design guidance (IPC-2221, IPC-7093 for bottom-terminated parts), not class-graded |
| R-10 mitring | DFM guidance only, like R-03 |
| R-11 this rule | this project's own reading of the standards above |

Five of the eleven exist only in DFM guidance or practice. That is not a defect
in the canon - it is the reason this section exists, because a board can pass
every acceptance criterion and still be refused at DFM review, and the two
facts have to be reported separately rather than added together.

**Nothing published ranks defect kinds against each other.** IPC-A-600 grades
each feature on a three-step ladder - acceptable, process indicator, defect -
where a process indicator does not affect form, fit or function and is not
grounds for rejection, and a defect is nonconforming and requires disposition.
The ladder is per feature and per class: the same condition can be acceptable
in Class 1, a process indicator in Class 2 and a defect in Class 3 (vendor
explainers of IPC-A-600 and IPC-A-610, read 2026-09-11) `[R]`. What no source
read here provides is a rate of exchange between kinds - nothing says what a
spacing under minimum is worth against an angle a fabricator dislikes, because
acceptance is decided feature by feature and not by a total. It follows that
the weighted composite in `crates/cypcb-autoroute/src/scoring.rs` is this
project's own invention and has to be defended as a decision rather than cited.

**The weighting this project adopts `[D]`: an order, not a sum.** Four tiers,
compared one after another, never added:

1. **A connection not made.** No class permits an open circuit, and no quantity
   of anything else offsets one.
2. **Copper touching copper**, measured at 0.00 mm. A board with a short does
   not work; a board with a gap under minimum is a yield risk a fabricator may
   still build.
3. **Class-graded features under minimum** - annular ring, spacing, hole
   spacing. These are what the acceptance ladder is for: report them per kind,
   against the class the board declares, and let the class decide whether each
   is a defect or a process indicator. Counted as **contacts, not rows**: one
   contact along a parallel run produces a dozen clearance rows, so a tier
   ranked on rows outweighs itself by accident. `clearance_contacts`
   (`clearance_contacts` in `crates/cypcb-drc/src/violation.rs`) already computes the contact
   count and the composite does not read it.
4. **Findings with no acceptance standard behind them** - acute angles, trace
   entry, mitring. The searches behind those three ran on 2026-09-11, and the
   trace-entry half was searched again on 2026-09-12; a claim about all three is
   only as fresh as the oldest of them. Real, worth fixing, and never allowed to
   outweigh tier 3.

Condition: of two routed boards, the one with fewer tier-1 findings ranks
better whatever the other tiers say; ties fall to tier 2, then tier 3, then
tier 4. Precedent in this repository for the form, not for the tiers:
`generate_variants` already ranks by unrouted connections ascending, then by
shorts, then
by composite (`generate_variants` in `crates/cypcb-autoroute/src/variant.rs`).

**In this repo:** the score prices every violation at 1000 regardless of kind
(`compute_composite` in `crates/cypcb-autoroute/src/scoring.rs`), so tiers 3
and 4 are indistinguishable inside it, and tier 1 is absent from the score
altogether. The board that made this concrete was `shift_driver` under
`stop_at_own_copper`: its clearance reports went 7 to 18 while its acute-angle
count fell 12 to 2 and its pad-entry count 3 to 2. Under this rule that was a
tier-3 regression of 11 bought with a **tier-4 improvement of 11**, which is a
bad trade stated in one line; under a flat price per violation the same board
read as a level total, 22 to 22, and said nothing about which kind moved. **That
improvement read 7 until 2026-09-13**, counting the acute angles and not the pad
entries - trace entry is in the tier-4 list four lines above, and the second
kind was never added to the sum.

**The regression was not the flag's.** Thirteen of the 18 clearance rows were
shorts, and `optimize_vias` drew them: it checked each segment it laid in place
of a via pair against a list of other nets' copper that every caller passed
empty. With that check real the board went 12 to 2 acute, 5 to 5 clearance and 3
to 2 pad entry - 20 to 9, no kind rising and no short either way. **The 5 went on
2026-09-24**: every one measured a via as the square around it, and as a disc
the nearest copper is 0.145mm or 0.175mm away against 0.127mm. The board now goes
12 to 2, 0 to 0 and 3 to 2 - 15 to 4. The flat price
still cannot say which kind moved; on this board it no longer hides a bad trade.
The direction swap the seeded frontier replaced gave 7 to 27, 12 to 5, 3 to 1
and nineteen shorts, with the old optimizer behind it. Measured 2026-09-23 by
`cargo test --release -p cypcb-autoroute --test which_rule_the_flag_moves`, which
prints every kind on the board and is what holds these figures.

**Every figure in the two paragraphs above was measured on a mirror image of
the board.** Until 2026-09-25 the KiCad reader kept the file's Y, which grows
down the sheet, as the board's Y, which grows up, so all six benchmark boards
were routed as their own reflection - and the router does not route a
reflection the same way. Read the right way up, `shift_driver` under
`stop_at_own_copper` goes **11 to 3 acute, 1 to 0 clearance and 2 to 2 pad
entry - 16 to 10 in all - and two kinds rise: edge clearance 0 to 4 and hole
to edge 0 to 1**, with hole to hole 2 to 0. So the sentence "no kind rising"
no longer holds on this board: the flag is named as paying for its acute
corners in edge reports, which is a trade the flat price still cannot weigh.
Measured 2026-09-25 by the same test, which then held that list of two.

Measured again on 2026-10-30, after the router learned the edge of the board
and kept copper out of the band the fab leaves along it: the same board goes
**12 to 3 acute, 0 to 0 clearance and 3 to 2 pad entry - 16 to 6 in all**, with
hole to hole 1 to 1, and **no kind rises**: the edge clearance and hole to edge
rows the flag cost on 2026-09-25 were copper laid beside an edge the router
could not see, and they are gone with it. The test holds the empty list again.

**Tier 1 has a second form, and the ranking counts only the first.** A
connection the router gave up on is counted by the router and reported by
`unrouted-pin`. A connection it made and a later pass cut is neither: every pin
still has copper on it, so `unrouted-pin` is satisfied, and the router's count
was taken before the cut. `net-split` (`NetSplitRule` in
`crates/cypcb-drc/src/rules/net_split.rs`) reports it by joining each net's
copper with the same touch `ClearanceRule` measures. The via optimizer cut
nets this way until its check was made real. `generate_variants` ranks by the
router's own count and does not read the rule. Measured 2026-09-23 by
`cargo test -p cypcb-autoroute --test a_net_cut_after_routing_is_reported`,
which replays the old elimination on `led_blink` and holds the rule to
reporting the pin it cut off.

**Two pads of one net whose copper touches are one piece.** KiCad joins them
in its connectivity (`CN_VISITOR`, line 1072 of KiCad's pcbnew/connectivity/connectivity_algo.cpp, master,
read 2026-09-27), and so does `copper_pieces`, which `net-split`,
`unrouted-pin`, the router and the viewer's ratsnest read. KiCad's contact test
is strict for circle against circle and circle against rectangle and inclusive
for rectangle against rectangle (KiCad's libs/kimath/src/geometry/shape_collisions.cpp lines 51, 131 and
787-795, and line 333 of KiCad's libs/kimath/include/math/box2.h); ours is
one test, inclusive: a gap of zero, the gap at which `ClearanceRule` reports
two nets shorted and the paste rule takes two openings of one net for one
hole. On multi_ic this takes U5.2/U5.3, J2.4/J2.5 and J2.7/J2.8 out of
`unrouted-pin`. Measured 2026-09-27 by
`cargo test -p cypcb-render --test pads_that_touch_are_one_piece`, which also
holds two pads of two nets edge to edge to a short and to two pieces, and two
pads of one net 0.01mm apart to a ratsnest line.

*The field R-11 would need does not exist:* `DrcViolation` has no severity, so
the tiers below have nowhere to live in a row of output. See R-18.

### R-12 Rip-up and reroute - moved out `[O]`

*Verified: 2026-09-13*

*Applies when:* [the tool] never, to a board.

**This section has moved to `docs/routing.md`.** It read the primary paper on
negotiated-congestion routing and found three places where this router departs
from the algorithm it is named after: the published loop seeds the search
frontier with the whole partial routing tree, so a multi-terminal net is never
decomposed into pad-to-pad searches; it re-routes every net every iteration and
says why; and the congestion term there scales a node's own cost rather than
being added to it. All three are about this router rather than about a board.

Whether they still hold is not a question this file answers, and the date above
does not cover it: the three live in `docs/routing.md` under that document's own
verification line. **A pointer that repeats the claim it points at is two copies
of a fact with one place to correct it**, which is how the registry section came
to name seven rules where bucket 1 named ten.

It leaves because it fails this canon's own first entry condition - every
quantity a rule compares is in the world or derivable from it - and because
asked which rules to implement, the answer for this one was none of it: its
three conditions are three separate measurements on code, two already taken,
and not one check on a board. A registry entry that can never fire on any board
would say nothing the measurements do not.

The number after it is not reused. R-13 is still R-13, so a reference written
before today still lands where its author meant.

### R-13 Return path, the threshold that does not exist `[P]`

*Verified: 2026-09-13*

*Applies when:* [copper] as R-05. A pour on the adjacent layer, and a net that declares a controlled impedance.

R-05 states the rule and its two conditions. This section answers three
questions it leaves open: what fraction of a trace may run without reference
copper, what to do where a gap has to be crossed, and how much of either this
project could measure.

**There is no published fraction, and the reason is that the published
condition is binary.** Searching on 2026-09-11 for a percentage of trace length
permitted without reference copper beneath it - three query families, on plane
coverage thresholds, on percent-of-length rules and on high-speed design-rule
lists - returned no threshold of that shape. What the sources state instead is
continuity over the whole length and an absolute prohibition on crossing a gap:
route a high-speed signal adjacent to a solid reference, never across a split,
because the return current has to detour around the gap and the detour is the
loop that radiates (high-speed design guides from several vendors, read
2026-09-11). R-05's two conditions are therefore counts and not ratios, and
that is not an omission in them. The uncovered share belongs in the report as a
diagnostic - it says how badly a board fails, which a count does not - but it
carries no threshold, because no source read here supplies one.

**Crossing a split, and what to do instead `[P]`.** A signal that must cross a
gap in its reference is bridged by a stitching capacitor at the crossing, so
the return has a path across the gap rather than around it. Published numbers:
values of 10 nF to 100 nF, 0.1 uF being the value used in the measured study
below; placement within 0.1 in (2.54 mm) of the trace; spacing between bridges
no more than a twentieth of a wavelength at the highest frequency of concern
(high-speed routing guides, read 2026-09-11). The measured case: an article on
stitching capacitors across an imperfect reference, dated 2020-02-04 and read
2026-09-11, reports crosstalk alleviation of as much as 10 dB, far-end
crosstalk noise falling from 135 mVpp with no capacitor to 72 mVpp with two,
and - the number that decides part selection - an ESL of 0.5 nH intensifying
far-end crosstalk by 1.1 dB near 500 MHz.

Condition: for each crossing, a component bridging the two pour regions with a
pad on each, within 2.54 mm of the crossing point. A crossing without one is
the fault; a crossing with one is a reported bridge.

**Loop area has no published bound `[R]`.** What is published is a
proportionality: the field radiated by a differential-mode current loop rises
with the loop area and with the square of the frequency, so a larger loop
radiates more at the same current (Henry W. Ott, *Electromagnetic Compatibility
Engineering*, as reproduced in a vendor EMC tutorial, read 2026-09-11 - the
equation's constant was not accessible in what was read, so no figure is
carried here). A proportionality ranks two layouts; it does not pass or fail
one. Loop area therefore enters this canon as a comparative number and never as
a threshold, and any claim about an emission level in volts per metre needs a
field solver and is out of scope for this project.

**What is measurable from what this project already holds.**

1. *Coverage: measurable.* Pours are zones of kind `CopperPour` carrying a net
   and a layer mask, the reference layer for a trace is the one `ImpedanceRule`
   already derives from the stackup through `CopperEnvironment` in
   `crates/cypcb-drc/src/rules/impedance.rs`, and `query_region_on_layers`
   already answers what copper lies in a region - it is what `compute_crossings`
   uses, in `crates/cypcb-autoroute/src/scoring.rs`. Measure the share of each
   segment's footprint that projects onto reference copper on the adjacent
   copper layer.

   The parenthesis here named `compute_layer_balance` until 2026-09-13, which is
   a different function in the same file. It arrived when a line number was
   swapped for a symbol name the day before: **a name is only the more durable
   reference when it is the right name**, and that one was never checked against
   the file.
2. *Split crossings: measurable.* Intersect the segment footprint with the
   boundary of the reference copper and count the crossings. One modelling limit
   belongs here rather than in a surprise later: a zone in this model is a
   rectangle (`bounds: Rect`, `crates/cypcb-world/src/components/zone.rs:64`),
   so a gap here is the absence of pour or a cut made by other copper, not an
   arbitrary slot drawn inside a polygon.
3. *Loop area: an estimate, and mostly not a routing variable at all.* Above the
   crossover the return runs in a band directly beneath the trace, so where the
   reference is continuous the loop area is set by the dielectric separation in
   the stackup and not by where the router put the copper: area is about length
   times layer separation whatever the route. It becomes a routing variable
   exactly where coverage fails, and there the estimate is the uncovered length
   times the separation plus the detour the return takes around the gap. Report
   it for uncovered spans only, labelled an estimate. This is why R-05 gives the
   router two numbers to chase and not three.
4. *Anything that needs a field solver is not a rule this project can carry.*
   That is a finding rather than a gap: coverage and crossings are geometry and
   this project holds the geometry; emission levels are physics this project
   does not model.

**The gate this rule needs is already in the model.** R-05 is stated against
nets that declare controlled impedance, and `impedance_ohms_x100` in the
per-net constraints is exactly that declaration -
`crates/cypcb-drc/src/rules/impedance.rs:92` and `:216` read it. Unlike R-04,
which waits on a signal speed the model does not hold, R-13 needs no new field
and does not belong under "Blocked on the model". For every other net the two
conditions are a report and not a fault.

**On a two-layer board the strict form does not apply, and five of the six
fixtures are two-layer.** The sixth, `multi_ic`, declares `In1.Cu` and `In2.Cu`
and is a four-layer board - the sentence here read "that is every fixture" until
2026-09-13, which was false and would have been caught by anyone counting the
blind and buried vias the CLI reports on it.

**The conclusion survives on a different fact, and it is a sharper one:
`multi_ic` carries no zone at all.** The only pour in the benchmark set is on
two-layer `plane_board`. So R-13 has no subject on any of the six, not because
they are all two-layer, but because the one board with inner layers has no
reference copper to measure against.

Three consequences of the two-layer form, stated so that nobody reads a
four-layer rule onto a two-layer board:

- The reference is not a plane but a pour, and the pour is cut by the traces
  routed on that same layer. Coverage has to be measured against the filled
  geometry - the pieces and spokes `fill_zone` returns
  (`crates/cypcb-world/src/copper.rs:771`) - and never against the zone's
  declared rectangle, which covers copper that is not there.
- Every trace on the opposite layer is itself a gap in the reference of the
  trace above it. A two-layer board with any routing on the reference layer
  therefore has crossings by construction, and a rule that fails the board for
  having them fails every board this project ships.
- In its strict form, zero crossings and zero uncovered length, R-13 is a
  four-layer rule.

**In this repo:** nothing measures either condition - the same finding R-05
records. Three of the pieces are present and none is called for this purpose:
pour geometry, the stackup-derived reference layer, the spatial index. **A
fourth is required and it is not geometry:** this rule is gated on nets that
declare an impedance, and without `impedance_ohms_x100` there is nothing to
measure even with all three. The sentence here counted three and called them
what was needed, two paragraphs after the section itself named the gate.

### R-14 Via stitching `[P]`

*Verified: 2026-09-13*

*Applies when:* [copper] the board has two pours of one net on different layers, or a via that changes which pour is a signal's reference. Where the design declares no frequency the rule screens at a stated stand-in of 1 GHz and says so in every row - see part 5.

Two pours of one net on different layers are tied together by a field of vias,
and a signal via that changes reference has a return via beside it. R-05 states
why the return path matters and R-13 states how coverage and splits are
measured; the conditions here are distances.

**1. Spacing of a stitching field - the sources do not agree, and both forms
are carried.** The published form is a fraction of a wavelength at the highest
frequency of concern, with the wavelength taken inside the board,
`lambda = c / (f * sqrt(effective dielectric constant))`, and the guidance to
assume 1 GHz where the design does not say (via-stitching guides, read
2026-09-11).

- `lambda / 20` is the figure most often given, on the argument that a gap in
  the ground network is then electrically small at the frequency of concern.
- `lambda / 10` is given for high-frequency work as the practical compromise,
  explicitly at the cost of some EMI performance.

Worked from the sources' own formula at an effective dielectric constant of 4:
at 1 GHz `lambda` is 150 mm, so `lambda / 20` is 7.5 mm and `lambda / 10` is
15 mm; at 10 GHz the same arithmetic gives 0.75 mm and 1.5 mm, and the sources
name those two figures themselves.

Condition: a pitch is checked against the frequency the design declares, not
against a house default. Where the design declares no frequency, 1 GHz is the
stated stand-in and the check is a report rather than a failure.

**2. A return via beside a signal via - the published distances differ by an
order of magnitude, so all three are given.** When a signal changes layer its
return has to change reference with it, and the published fix is a via on the
reference net placed next to the signal via (high-speed routing guides, read
2026-09-11).

- Within 50 mil (1.27 mm) of the signal via for designs up to 5 GHz.
- Within 20 mil (0.508 mm) above 10 GHz, and the same figure for critical
  signals generally.
- A device vendor's interface design guide asks for ground stitching vias
  placed symmetrically within 200 mil (5.08 mm) centre to centre of the signal
  transition vias.

The three do not reconcile and this canon does not reconcile them: the ratio
between the loosest and the tightest is ten to one. Condition: the distance
from each signal via to the nearest reference via spanning the same layer pair
is measured and reported per via; a threshold is applied only where the design
declares a frequency, and then it is the figure for that frequency with its
source named.

**3. What this project holds, and the finding that changes the question.** Both
conditions are geometry this project already carries, and the first is further
along than expected.

*What exists.* A pour declares its stitch pitch in the language - `stitch
<pitch>` inside a zone (`crates/cypcb-parser/src/parser.rs:1421`,
`crates/cypcb-parser/src/ast.rs:1139`) - and it is carried on the zone's entity
as `StitchPitch` (`crates/cypcb-world/src/components/zone.rs:170`). A generator
places the field: `stitching_vias` (`crates/cypcb-world/src/stitch.rs:56`)
walks the pour's rectangle on a grid at `StitchSpec::pitch`, starting half a
pitch inside the edge so the field is symmetric, and keeps a point only where
the pour is present on both sides and nothing foreign is in the way on either
outer layer. The via itself is fixed at a 0.3 mm hole in a 0.6 mm pad with
0.3 mm clearance (`StitchSpec::at`, `crates/cypcb-world/src/stitch.rs:32-42`).
Generated vias are marked `Stitched` so the writer does not emit them back as
hand-placed copper (`crates/cypcb-world/src/dsl.rs:492`).

*The finding.* Because the generator drops every grid point that is blocked,
**the declared pitch is not the spacing the board gets.** Where routing is
dense the field thins out, and the number that matters - the largest gap the
return current has to cross - is a property of the placed field and not of the
declaration. Checking the declaration against `lambda / 20` therefore checks
something that is not on the board. Condition: measure the maximum
nearest-neighbour distance over a pour's placed stitching vias and compare
that. Nothing computes it today. See "Declared is not measured".

*The second condition needs nothing new either.* A via carries its net, its
position and the layers it spans - `Via { position, drill, outer_diameter,
start_layer, end_layer, net_id, locked }`
(`crates/cypcb-world/src/components/trace.rs:727-742`) - so the distance from a
signal via to the nearest reference-net via spanning the same layer pair is a
query over data already in the world. Nothing computes it today, and no rule in
`crates/cypcb-drc` asks for it: `git grep -ln stitch -- crates/cypcb-drc/src/`
returns nothing at all.

**4. Unlike R-13, this is not a four-layer rule.** R-13's strict form fails on
two layers because the reference is a pour cut by the traces on its own layer.
R-14 is the opposite case, and this project's own code says why: a plane on a
two-layer board is two planes, one per side, and what ties them into one is a
field of vias through the pour (`crates/cypcb-world/src/stitch.rs:1-12`). The
field condition applies more strongly rather than less, because the two halves
of the reference are only as connected as the vias make them; and the
return-via condition applies unchanged, because a signal going top to bottom
changes which pour is its reference. What two layers change is which number is
trustworthy: on a pour perforated by its own routing the declared pitch says
least and the measured maximum gap says most.

**The stand-in, so this rule can fail a board.** Both thresholds need a
frequency and nothing in this model declares one, which left R-14 as a
measurement with no line to cross. Its own sources supply the stand-in: where a
design does not state a frequency, screen at **1 GHz**. At that frequency, with
an effective dielectric constant of 4, the wavelength inside the board is
`lambda = c / (f * sqrt(eps))` = 150 mm, so the two published fractions give
**7.5 mm at lambda/20 and 15 mm at lambda/10**, and the return-via figure that
applies below 5 GHz is **1.27 mm**.

Conditions under the stand-in: the largest nearest-neighbour gap in a pour's
**placed** stitching field is at most 7.5 mm - the placed field, per "Declared
is not measured", never the declared pitch - and the distance from a signal via
to the nearest reference via spanning the same layer pair is at most 1.27 mm.

Every report from this rule states the frequency it assumed. A board that
declares one is measured against that; a board that declares nothing is measured
against 1 GHz and told so in the row, because a threshold nobody chose is a
number the reader has to be able to argue with. **The stand-in is a screen, not
an acceptance criterion.**

At 1 GHz a 7.5 mm gap passes almost any real pour, so this rule will catch
nothing until a board declares a frequency or until a stitching field is thinned
by routing - which is the second case, and the reason the gap is measured across
the placed field rather than read off the declaration. A first run reporting zero is
the rule working, not the rule missing.

**In this repo:** the declaration and the generator exist; no check exists.

### R-15 One component, one connection style `[R]` figures, `[P]` guidance

*Verified: 2026-09-20*

*Applies when:* [a component] a two-terminal component has both pads inside pours. A board with no pour says nothing here.

R-09 states thermal relief as geometry - spoke width floor, spoke count, the
per-package pairs, the 3 A threshold and the bottom-terminated exception - and
none of that is repeated here. R-15 is the manufacturing consequence: what the
relief costs in service, what the exception actually requires, and the failure
that neither number predicts.

**1. What the relief costs, worked out rather than quoted.** R-09 carries the
1 to 3 milliohms a four-spoke relief adds. At 5 A that is 5 to 15 mV dropped
and 25 to 75 mW dissipated in the joint's own copper - which is what makes
R-09's 3 A threshold a rule rather than a preference, and it is the only
arithmetic needed to see why.

**2. What the bottom-terminated exception requires `[P]`.** R-09 says a QFN,
DFN or DPAK takes a solid connection and a via array under IPC-7093. The
array's own published numbers, read 2026-09-11: holes of 0.25 to 0.33 mm,
because larger ones wick solder away during reflow; spacing 1.0 to 1.2 mm;
typically 9 to 25 vias depending on pad size; voiding held below the IPC-7093
limit of 50 percent. Without those, "a via array" is not a condition anything
can check.

**3. Mixing the two styles on one component is what actually breaks joints
`[P]`.** A pad tied straight into a pour has more thermal mass than a relieved
one beside it, so during reflow the solder on the plane side melts later; the
free end lifts and the part rotates off its pad. That is tombstoning, and the
published guidance is symmetry rather than any particular pattern: apply the
same connection style to both pads of a chip component, and treat it as
mandatory for 0603 and smaller, where the part is light enough for the torque
to win (thermal-relief and tombstoning guides, read 2026-09-11). **Those guides
are not named here and a reader has nothing to open** - the claim resting on
them is the symmetry, which this rule then states as its own condition anyway.

Condition, and it is the one this canon adds of its own: **for a two-terminal
component whose pads both sit in pours, both pads have the same connection
style.** One relieved and one solid is a defect even where each pad
on its own satisfies R-09.

Its condition runs over **a component**, which is why its `*Applies when:*`
opens with that word: R-16's tally says how many rules do, and the answer today
is one. That is a checked number rather than a sentence about the neighbours,
and it replaces two claims this paragraph made until 2026-09-13. The first was
that no other rule states this condition; the second, that this is the only rule
that looks at a component at all. **The second was false twice over** - R-08
measures through `entry_angle_placed(pad, at, rotation)`, which is the part's
position and turn, and R-17 takes pad positions from footprints laid out by the
same two, and both were written after that sentence was. A condition over a
feature, or over a pair of features, is what the 12 rules whose subject is
`copper` run on; the 6 whose subject is `the tool`, `the canon` or `output row`
run on neither. Symmetry is a property of a pair of pads that belong to one
part, so a registry built to walk copper cannot express it without walking
components too.

**4. What this project holds - and three of these are a fire, not a gap.**

- *Spoke width and gap against the house table:* geometry from the filled pour,
  numbers from the design rules. `PourOptions` carries `thermal_gap`
  (`crates/cypcb-core/src/pour.rs:251`) and `spoke_width` (`:253`). Checkable
  today.
- *Surviving spoke count:* the arm mapping R-09 specifies, on the same filled
  pour. `thermal_spokes` (`crates/cypcb-core/src/pour.rs:281`) cuts a fixed
  cross of four whatever any table says, and `thermal_relief_spokes` still has
  zero readers outside its own crate - `git grep -ln thermal_relief_spokes
  -- 'crates/*.rs' | grep -v cypcb-rules | wc -l` returns `0`. So the
  count that matters is the one that survives clipping, not the one declared.
  See "Declared is not measured". Checkable today.
- *Symmetry across a component's pads:* the pads, their nets and their
  component are all in the world already - the same data
  `crates/cypcb-drc/src/rules/unrouted_pin.rs` walks. Checkable today.
- *The 3 A rule:* a net's current is declarable and already read by
  `crates/cypcb-drc/src/rules/trace_current.rs`, so the **violation** is
  detectable today. What is missing is the cure: nothing can ask for a solid
  connection, so a board can be told it is wrong and given no way to be right.
  That gap is R-09's.
- *The bottom-terminated case:* nothing in the model marks a thermal pad as the
  thermal pad of a QFN or DPAK, so this half is not checkable and should not be
  faked with a size heuristic.

**In this repo:** three conditions are enforceable against data already
present, with no new field and no new declaration. Its gap is that
nobody wrote the check, rather than that the model cannot answer - a different
kind from R-04, R-05 and R-13, where the quantity is absent from the model by
construction.

### R-16 What a rule must carry to be enforceable here `[S]`

*Verified: 2026-09-20*

*Applies when:* [the canon] never, to a board. This is the canon reading itself.

Source: none outside this document, which is what `[S]` says. Every count here
is taken from the canon itself or from the registry it names, and the entry
conditions at the end are this project's reasoning about its own rules rather
than anybody's published criteria. The section landed in `643346d` on
2026-09-11; the greps in the verification block re-take its counts against
whatever commit the reader has.

Nineteen headings, eighteen rules and one tombstone: R-12 moved out and kept
its number, so a reference written before it left still lands where its author
meant. Every count here that says rules means the eighteen, and the command in
the verification block takes it as headings minus tombstones. Sixteen of them
are in the three buckets below, whose tables hold seventeen rows because one of
those rows is the tombstone. The two that are in no bucket are R-16 and R-18,
which is not a gap: the three states say what a board is held to, and both of
those rules say in their own opening that they never run over a board.
This section is the canon reading itself: which
rules the board is held to, which wait on somebody writing a check, and which
wait on the data model - and then it counts the missing **fields** rather than
the blocked rules, because a field that unblocks two rules is worth more than
either of them.

**What the nineteen headings are about, counted rather than described.** Each
`*Applies when:*` line opens with the subject its **condition** runs over -
not what the rule reads on the way there, which is why R-08 is `copper` though
it reads a part's position and turn, and R-07 is `copper` though its subject
is holes. **copper 12, output row 3, the tool 2, the canon 1, a component 1.**

Those five words are the whole vocabulary and `every_rule_says_what_its_condition_runs_over`
holds this line to them. It exists because the two sentences in this file that
were false the day they were written - R-15's, corrected in `405b3c4`, and
R-17's, in `34edb07` - were both claims about what every other rule does - the one kind of claim a writer cannot check while writing, because
it is a claim about the eighteen sections they are not looking at. A count on
this page is a counter-example to that sentence on the same page.

**Bucket 1 - enforced today. Five.** R-19 is the loudest, written last because a rule that fires on every board leaves no gap to notice; R-08 is the newest, registered after this census was taken. The registry has 39 entries
(`crates/cypcb-drc/src/lib.rs`) and ten of them serve these five rules:
`ClearanceRule` at `:129`, `AnnularRingRule` at `:135`, `HoleToHoleRule` at
`:136`, `ViaDiameterRule` at `:138`, `ViaDrillRule` at `:139`,
`TraceCurrentRule` at `:143`, `PadLandRule` at `:159`, `PadEntryRule` at
`:160`, `DrillAspectRatioRule` at `:161` and `AcuteAngleRule` at `:197`.

| rule | what enforces it |
|---|---|
| R-01 width against current | `TraceCurrentRule` (`crates/cypcb-drc/src/lib.rs:158`), silent on a net that declares no `current` |
| R-03 acute angles | `AcuteAngleRule` (`crates/cypcb-drc/src/lib.rs:216`), reporting `ViolationKind::AcidTrap` |
| R-07 annular ring and hole spacing | six rules - `AnnularRingRule`, `HoleToHoleRule`, `ViaDiameterRule`, `ViaDrillRule`, `PadLandRule`, `DrillAspectRatioRule` |
| R-08 trace entry into a land | `PadEntryRule` (`crates/cypcb-drc/src/lib.rs:179`), reporting `ViolationKind::PadEntry`: the angle everywhere, and on a board that declares `teardrops` whether the teardrop copper in the board is the copper its tracks give (`teardrop_findings`) |
| R-19 the flat clearance minimum | `ClearanceRule`, first in the registry, firing more than the rest together |

**Bucket 2 - checkable today, nobody wrote the check. Ten.** Checkable is
not the same as testable: see "A rule with no subject cannot be tested" for
which of these have anything to fire on, measured on the six fixtures on
2026-09-11 rather than argued. R-08 was the eleventh and the one this section said to write first,
because its subject exists on all six boards; it was written, and it is in
bucket 1 now. Every quantity these need is in the world already. The table below has ten rows and nine live rules: the tenth row is R-12, which moved out and kept its number.

| rule | why it is checkable, in one clause |
|---|---|
| R-05 return path | pours, stackup-derived reference layer and the spatial index are present, gated on the net's declared impedance |
| R-06 reporting per kind | `DrcViolation` carries its kind and its measured distance; only the aggregation is missing |
| R-09 thermal relief geometry | the filled pour gives the spokes, the design rules give the numbers - but the 3 A case has no cure |
| R-10 mitring | the junction is already reported by R-03 and the cut is geometry on two arms |
| R-11 acceptance classes | `ViolationKind` gives the kinds and `clearance_contacts` the count tier 3 needs; the class gate exists only when the board picks `IpcClass1`, `IpcClass2` or `IpcClass3` (`crates/cypcb-rules/src/presets/mod.rs:58`, `:60`, `:62`) and is absent for a house preset |
| R-12 rip-up and reroute | **moved to `docs/routing.md`** - its three conditions are measurements on code, not a check on a board |
| R-13 return path, measured | same data as R-05; coverage and crossings are geometry, loop area an estimate by design |
| R-14 via stitching | vias carry net, position and layer span, pours carry their pitch; the measurement is available, the thresholds are not |
| R-15 thermal relief in manufacturing | pad symmetry is the whole condition - both pads of a two-terminal component in the same connection style - and a filled pour already says which style each pad got |
| R-17 the search grid | pad positions and a fab table are on every board; the check is a loop over pads with the router's own snap |

**Not about a board at all. Two, since R-12 left.** R-16 is this section and
R-18 is about a row of output; each says so in its own *applies when* line.
R-12 failed entry condition 1 below and has moved to `docs/routing.md`, which
is what that argument was for.

**Bucket 3 - the model cannot answer. Two.**

| rule | what is missing |
|---|---|
| R-02 spacing against voltage | no working voltage on a net; the IPC table is written and has no caller |
| R-04 stub length | two things at once - no copper connectivity graph, and no declared signal speed |

**The fields, counted rather than the rules.** Six, and the first two tie on
count, so the ranking turns on what each one costs to obtain.

1. **A copper connectivity graph.** It gives R-04 half of its blocker and R-05
   and R-13 their per-net restriction. It also fixes two defects in the router's
   own output that have nothing to do with this canon: the flat
   `HashMap<u32, Vec<Vec<GridNode>>>` has no parent relation, which is why
   tearing can only be net-wide (R-12), and why
   `crates/cypcb-autoroute/tests/abandoned_connections.rs` has to switch on a
   log subscriber to name the connections that were dropped. *Derived from data
   already present - segments, vias, pads, nets - and the only field on this
   list nobody has to declare.* That is the ranking argument, not the count.
2. **Signal speed per net, as a bit rate or a rise time.** It gives R-04 its
   divisor and R-14 both of its thresholds, and it sharpens R-13, which leans on
   declared impedance as a stand-in for "this net cares about its reference".
   Two rules and three thresholds - a tie with the graph on hard counting, and
   R-04 needs both, so neither releases it alone. *A declaration the designer
   makes, and a net without one stays unchecked forever; R-01 is the precedent,
   enforced and silent on every net that declares no current.*
3. **Working voltage per net.** One rule, and the cheapest of the six: the table
   R-02 needs is already implemented and unused, so this field turns dead code
   into an enforced rule with no new arithmetic. *A declaration.*
4. **A way to ask for a solid connection.** No new check, two cures: neither
   R-09 nor R-15 can be complied with on a high-current pad today, because the
   violation is detectable and the fix is inexpressible. *A declaration, per pad
   or per net.*
5. **A bottom-terminated marker on a footprint.** Half of one rule - R-15's
   IPC-7093 clause. The honest alternative is a size heuristic, which this canon
   declines. *A marker on a part.*
6. **An acceptance class on the board.** R-11 grades against a class; a board
   picking an IPC preset already declares one, a house preset does not. *A
   declaration, half of which exists.*

**The entry condition a future rule has to meet.** Drawn from what separated
bucket 2 from bucket 3 in practice, not from principle.

1. **Every quantity it compares is in the world or derivable without a solver.**
   Coverage and crossings pass; an emission level in volts per metre does not,
   which is why R-13 carries a proportionality and no threshold.
2. **The threshold has a dated source and an applicability gate the model can
   evaluate from a declaration.** R-01 passes because `current` is declared and
   the rule is silent without it. R-14's thresholds fail because nothing
   declares a frequency, even though the geometry is fully available.
3. **A compliant board can express the cure.** The clause nobody would write
   from principle, and the one that bites: the 3 A rule is checkable and
   incurable, so enforcing it would produce a report no designer can act on.
   R-18 states the same condition for a row of output.
4. **The quantity checked is the measured one, not the declared one.** See
   "Declared is not measured" - four rules in a row had to be rewritten around
   it, and a fifth will unless it is an entry condition.
5. **A rule this project reasoned out for itself records a command.** A rule
   read off a standard can stand on the standard; a `[S]` rule has nothing
   behind it but this tree, so the verification block has to say how to look.
   The asymmetry is already there and is held by
   `a_rule_this_project_derived_itself_records_a_command`: every rule the block
   does not name carries `[R]`, `[P]` or `[O]`, and not one of them is `[S]`.

### R-17 The grid the router actually searches `[S]`

*Verified: 2026-09-13*

*Applies when:* [the tool] always, before routing. It needs pad positions and a fab table, both of which exist on every board.

Source: this project, which is what `[S]` says, with one dated exception. The
grid arithmetic and both function readings are code in this repository. The
measurement in part 1 - 238 violations in 127.8 s at half a clearance against
124 in 9.7 s at track pitch, same board, both fully routed - **is one run and
its times belong to the machine that made it**, which is why nothing asserts
them: a violation count can be reproduced and a duration cannot. It is the
comment
`a0ee08f` left at `crates/cypcb-autoroute/src/lib.rs:381` on 2026-08-05 when it
made the grid a track pitch. The rule in part 4 is this canon's own and landed
with R-16 and R-18 in `643346d` on 2026-09-11. The exception is part 3, a search
that found nothing, which is dated there because it is a fact about the world
rather than about this repository. The pitches in part 2's table are the
houses' own figures, carried from the fab presets and sourced where R-19
sources them; what is this project's there is the arithmetic on them and the
rule it suggests.

This rule is about the tool rather than about copper, and it belongs in the
canon because entry condition 1 puts it there: the grid is derived from the fab
table, which is as much a property of the board as the clearance it comes from.

**It said "every other rule here is about copper" until 2026-09-13, and that
was false the day it was written.** Four other sections say otherwise in their
own *applies when* lines - R-06 is about the shape of the output, R-12 about the
router, R-16 about this canon reading itself, R-18 about a row of a report - and
two of those four, R-16 and R-18, arrived in the very commit that added this
sentence. A board whose pads collide on the grid is a board
fault; the grid is only how it is detected.

**1. What the resolution is a function of.** One cell is one legal track
position. `resolve_grid_resolution` (`crates/cypcb-autoroute/src/lib.rs:439`)
takes the fab table for net 0 and returns `min_trace_width + min_clearance`,
floored at 10 um. The comment records the measurement that settled it: a
half-clearance grid let two nets sit in adjacent cells whose copper overlapped -
238 DRC violations in 127.8 s against 124 in 9.7 s at track pitch, both fully
routed, on `stm32_breakout` - the board the comment names and this paragraph
used not to.

**Neither figure can be re-run, and that is worth saying rather than leaving a
reader to hunt for a command.** Half the measurement is of a half-clearance grid
the code no longer has. It is archaeology, and the honest citation is the commit
and day it was taken: `a0ee08f`, 2026-08-05, which is what the source line below
already gives.

`resolve_adaptive_grid_resolution` (`:452`) then applies three things in order.
An explicit `grid_resolution_nm` **returns immediately**, before anything else
in the function - it is an instruction and not a hint, and the comment says a
caller asking for 0.254 mm on a 100 mm board used to get 0.508 mm in silence.
Otherwise a board wider or taller than 80 mm is coarsened by 2, and above 200 mm
by 3, if its grid would have more than 750,000 cells over all layers - until
2026-12-19 whatever the count. Finally `params.density`, clamped to 0.5 to 2.0,
divides the result, so density above 1 gives a finer grid. The 10 um floor
applies throughout.

So the resolution is a function of the fab table, the size and layers of the
board and one tuning parameter - and of nothing about the parts on the board.
That last clause is the rule.

**2. What the grid costs in accuracy, and it is worse than half a cell.** A pad
centre is snapped by integer division, not by rounding: `nm_to_grid_x`
(`crates/cypcb-autoroute/src/grid.rs:1012`) computes `(nm - origin) / resolution`,
which truncates toward zero. The node therefore sits at or below the pad centre
on each axis, and the error approaches a whole cell per axis rather than half of
one. Worst case radially is `resolution * sqrt(2)`.

| table | pitch = width + clearance | worst-case snap |
|---|---|---|
| JLCPCB standard, 2 layer (0.127 + 0.127) | 0.254 mm | 0.359 mm |
| JLCPCB standard, 4 layer (0.100 + 0.100) | 0.200 mm | 0.283 mm |
| JLCPCB advanced, 4 layer (0.090 + 0.090) | 0.180 mm | 0.255 mm |
| any of the above on a board over 80 mm and 750,000 cells | doubled | doubled |

The comparison is the point: on the two-layer table the worst-case snap of
0.359 mm is 72 percent of the 0.5 mm pad pitch of the LQFP-64 that `qfp_fanout`
is built around. Rounding rather than truncating would halve every number in
that column. Stated as a fact about the grid, not as a proposal.

**3. Nothing published fixes a router grid against the minimum feature size.**
Searched 2026-09-11. The published grid guidance is about the design grid a
designer places parts on, not the search grid a router walks. One line, and no
further looking.

That sentence used to end "and that answer has now been the right one three
times", and it came out in `34edb07`. Nothing in this file or this repository
records those three occasions,
so the tally cannot be checked by anyone reading either - which is the same
objection this canon makes to a count with no denominator, arriving as a
reassurance instead of a measurement.

**4. The rule this suggests, and this project can evaluate it today.**

> A board is not routable on the grid it was given when two pads of different
> nets snap to the same grid node, or when the worst-case snap exceeds half the
> smallest pad pitch on the board.

The first clause is the hard failure: two pads sharing one node cannot be told
apart by the search, so one of them is reachable only through the other. The
second is the warning: above half the pitch the snapped position can land closer
to the neighbouring pad than to its own.

Evaluable with no new field - pad positions come from the footprint library
placed by component position and rotation, the resolution from the two functions
above, and `nm_to_grid_x` is the same snap the router uses. The check is a loop
over pads, and it belongs **before** routing rather than after: a board that
fails it produces violations whose cause is the grid, and every number measured
on such a board describes the grid rather than the router.

### R-18 What a violation report owes its reader `[P]`

*Verified: 2026-09-13*

*Applies when:* [output row] never, to a board. This is about a row of output.

A report says what was measured, where, against what, by which rule, and what to
change - and it names what it did not check. R-06 says the counts must be per
kind and R-16 says a rule must have an expressible cure; R-18 is what a single
row has to carry for either of those to be readable.

**1. No standard specifies the contents of a violation report; the tools
converge.** Searching on 2026-09-11 for an IPC clause on report content returned
nothing - acceptance standards grade features, they do not specify the file a
checker writes. What the most documented tool publishes: a violation type, a
severity of error, warning, exclusion or ignore, a description, the positions of
the items involved, and item ids; severity configurable per rule type,
violations excludable individually, and the same set emitted as JSON from the
command line (KiCad documentation and issue tracker, read 2026-09-11). One thing
is a standing request there rather than a feature, and it is a gap this canon
names elsewhere: a report should state which checks were **not** performed
because their severity was set to ignore, since an ignored rule produces no rows
and therefore looks exactly like a rule that passed.

**2. What this project's violation carries today.** `DrcViolation`
(`crates/cypcb-drc/src/violation.rs:14-45`): `kind` at `:16`, `location` at
`:18`, `entity` at `:20`, `other_entity` at `:22`, `source_span` at `:24`,
`message` at `:26`, `actual` at `:34`, `required` at `:36`, `area` at `:44`.

- *Location:* carried, and better than the tools in one respect - `source_span`
  points at the line of the design file that caused it, which a coordinate
  cannot.
- *Items involved:* carried as `entity` and `other_entity`, stable within a run
  and meaningless across runs.
- *Measured and required values:* carried, optionally. See part 4.
- *Rule identity:* **partial.** `kind` is a category; the rule's own name exists
  only as `DrcRule::name()` and is never stored on the violation it produced, so
  a report cannot say which rule fired when two rules share a kind.
- *Severity:* **absent.** There is no field. Every violation leaves the checker
  equal, and the four tiers R-11 describes have nowhere to live in the row. This
  is the same absence R-11 names from the ranking side, and it is cheaper to fix
  than it looks, because R-11 already defines the tiers - what is missing is one
  mapping from kind to tier, beside `kind`.
- *Exclusion state:* absent, which follows from severity being absent.

**3. A report may not name a fault the model cannot cure.** R-16's third entry
condition, stated for output rather than for rules. Condition: **a kind is
registered as a defect only when some change expressible in the design clears
it; a kind with no such change is emitted as an advisory and labelled so in the
row.** The live instance is relief on a pad above 3 A - detectable today, with
no way to ask for a solid connection, so shipping it as a defect produces a row
a designer can read and cannot answer.

**4. Two violations measured a distance and threw it away, and both now record
it.** Counted again on 2026-09-12 across every constructor in
`crates/cypcb-drc/src/violation.rs`, all of them above the test module at
`:1302`: nineteen set `actual: Some(`, seventeen set `actual: None` because
their fault is not a distance, and **none takes a measurement and discards it**. The
two that did:

- `hole_to_hole`, now at `:625`, passes `Some(actual)` and `Some(required)`.
- `solder_mask_bridge`, now at `:691`, the same.

Both printed the numbers into `message`, which is why no compiler warning ever
flagged the unused parameters, and why the fault was invisible to a reader of
the source but not to a reader of the output. That is the shape of defect this
section exists to catch: the value was present, the field was empty, and the
code compiled.

The consequence was measurable rather than theoretical, which is why it was
worth fixing. `cypcb check` ranks violations worst-first by
`shortfall(violation).unwrap_or(-1.0)`
(`crates/cypcb-cli/src/commands/check.rs:293-310`), and its own comment says
rules that measure no distance keep their order at the end, because a number
invented for them would sort them among the ones that have one. While the field
was `None` those two rows sorted to the end beside the unrouted pins - not
because they measured nothing, but because they measured and did not record it.
A hole 0.05 mm from another where 0.15 mm was required is a two-thirds miss, and
it sorted below a trace that missed by five percent. Both now sort on their own
shortfall.

Condition, narrower than "every violation carries a number", because most of the
fourteen are right to carry none:

> Every violation whose kind measures a distance carries the distance it
> measured and the distance it required. A kind that measures a distance and
> reports `None` is a defect in the rule, not a property of the board.

**One kind escapes that condition and is worth naming rather than forcing.**
`DiffPairSkew` covers two different faults: a measured skew, which passes
`Some` (`crates/cypcb-drc/src/rules/diff_pair.rs:106`), and a pair naming a net
that is not on the board, which passes `None` (`:79`) and is right to. So "does
this kind measure a distance" is a property of the **call site** there, not of
the kind, and any table built on kinds needs this one exception written into it.

**5. Four numbers exist and no field can hold them.** `impedance` (`:1188`)
measures ohms, `acid_trap` (`:964`) measures degrees, `neck_down` (`:1207`)
carries a comment saying the `actual`/`required` pair cannot say which of two
dimensions it means, and `pad_entry` (`:842`) measures an entry angle in
millidegrees. In all four the number exists and lives only inside the `message`
string, where no ranking will ever see it. **Two of the four are angles now**,
which turns this from a list into an argument: `actual` and `required` are
typed `Nm`, and a second `Nm` field would not hold either of them. The threshold
this rule refuses below is named rather than loose - `ENTRY_ANGLE_MIN_MDEG` is
45_000 millidegrees - and writing that number into an `Nm` prints `0.045mm`,
which is not a rounding error but a false statement about the board, so
`pad_entry` sets both fields to `None` on purpose. This is a missing field rather than a discarded measurement, which is
the distinction part 4 draws from the other side. `acid_trap` and `pad_entry`
are the two rules this project wrote itself most recently and both landed here,
which is the argument for deciding rather than leaving it.

**In this repo, two conditions are unmet and countable:** severity has no field,
and rule identity is not carried on the row. Each is a one-field change. The
third, two distance-measuring constructors reporting no distance, was closed on
2026-09-12, and part 4 records what it cost while it stood.

### R-19 The flat clearance minimum `[P]`

*Verified: 2026-09-25*

*Applies when:* [copper] always. Two pieces of copper on one layer belonging to two
different nets. No declaration needed, which is why this is the rule that fires
most.

Copper of two different nets on one layer keeps at least the minimum the
fabricator publishes. The minimum is a property of the **net pair**, not of the
board, and it is the floor R-02 scales above rather than a rule beside it.

**1. What varies the minimum, in what the houses publish.** Layer count, carried
here by having a separate preset per layer count. Copper weight, which at least
one house publishes as a track-and-space table per 1, 2 and 3 oz and which this
project does **not** model - one preset carries one figure whatever the copper.
And the board edge, which is published separately everywhere and modelled
separately here as `min_edge_clearance`.

**2. Every fab preset states where its figure came from, and the three IPC ones
state that they came from nowhere.** That distinction is the point of the row,
so it is written out rather than tabulated: `crates/cypcb-rules/src/presets/`
carries a sourcing comment above each clearance figure - what the house
publishes, and for two of them what the number used to be and why it was
changed. The three `IpcClass` presets carry the opposite note, and it is
accurate: their ladder is *"this project's, not a table anybody can open"*.
IPC-2221's spacing table is voltage-based, which is R-02, and IPC-6012's classes
are acceptance criteria, which is R-11. **Neither reproduction read on 2026-09-11 - IPC-2221's
table in R-02 and the IPC-6012 class material in R-11 - carries a flat spacing
ladder by class**, so the 0.2 / 0.15 / 0.1 mm figures are a house-style default
and the file says so where a reader will meet them. The evidence is the
reproductions rather than the standards' own text, which R-11 already says of
itself.

**This rule is about two traces, and a house publishes a second, wider figure
for poured copper beside a foreign net.** Every preset here states both and
states them differently: on 2026-09-13 the eight in `DesignRules` read
`min_clearance` against `min_copper_pour_clearance` as 0.127 / 0.254,
0.1 / 0.2, 0.1 / 0.2, 0.09 / 0.2, 0.1524 / 0.254, 0.127 / 0.254, 0.1 / 0.254
and 0.2 / 0.3 mm, which is eight of eight. The second figure had reached
`DesignConstraints` and gone no further, so `PourIslandRule` filled its planes
at the trace figure and the viewer at a constant; both read the pour figure
now, and `the_pour_is_filled_at_the_distance_the_house_states_for_a_pour` holds
them to it. **A rule can be right about the number it names and silent about
the number beside it** - that silence is not a stale claim and no check over
this document would have found it, because there was nothing written down to
be wrong.

**A via is copper on every layer it is drilled through, and until 2026-09-24
the checker saw it on two.** The spatial index `ClearanceRule` queries, its copy
in the viewer's engine and `net-split` all gave a via the layers it joins and no
others, so on a four-layer board a through via was invisible on both inner
layers and a `Top`-to-`Inner2` via on `Inner1`. The hole is plated wherever it
is drilled. A land on a layer the via does not connect is the fab's option, not
its requirement: AISLER's staff answer on community.aisler.net, read
2026-09-24, is that inner annular rings may be removed and that other copper
keeps 265 um from the barrel where they are removed. This model has no way to say a via
lacks a land, and the copper files flash the full land on each layer the via
passes, so the checker measures that land - copper to copper, not copper to hole.
`Via::copper_mask` is the one answer all three read, and the Gerber, IPC-2581,
IPC-356 and drill exports read it or `Via::span` beneath it. Until 2026-09-24
each export read the two ends as the router wrote them, and the Gerber of a
routed four-layer board left out about half the vias. The checker was measured 2026-09-24 by
`cargo test --release -p cypcb-autoroute --test benchmark_validation -- --ignored benchmark_all_fixtures_drc`:
`multi_ic`, the only four-layer fixture, goes from 511 to 543 violations and
from 78 to 110 shorts with its routes unchanged, and the other five boards do
not move. Of the 32 new reports, 21 are tracks run through the middle of a
hole, which is a short whether or not the land is kept.

The router made those 21, and it asks the same question now. It reserved a via's
ring on the two layers the via joins, so a later net ran straight through the
hole on the layer between. `RoutingGrid::via_layers` reads `Via::copper_mask`,
and the ring, the reservation, the hole count and the keepout price cover every
layer it names; the search refuses a layer change whose hole lands on another
net's copper on any of them. Measured 2026-09-24 by the same benchmark:
`multi_ic` routes to 513 violations and 73 shorts with no track through a hole,
and the other five boards, all two-layer, route to the same copper.

**A through-hole pad is copper on every layer too, and until 2026-09-25 the
router, the checks and the copper files read it as two.** KiCad writes a plated
pad `(layers "*.Cu" "*.Mask")`, and its file format documents `*.Cu` as "all of
the copper layers" (dev-docs.kicad.org, s-expression introduction, read
2026-09-25). The importer reads a pad before it knows the layer count and
spells that as `TopCopper` and `BottomCopper`. The router's goal already took
any layer for a pad on more than one, so on `multi_ic` it ended traces on an
inner layer at a pin header, and the checks, which saw no inner copper there,
called three pins open that were reached; another net's track through the same
pad on an inner layer was a short nothing reported. `PadDef::copper_mask` is
the one answer now: a plated hole is copper on every layer of the board, an SMD
pad on the layers it lists, a bare hole on none. The grid, `ClearanceRule`,
`net-split`, `unrouted-pin`, R-08's entries, the Gerber copper files and
IPC-2581 read it. Measured 2026-09-25 by the benchmark command above:
`multi_ic` routes to 487 violations and 46 shorts, down from 506 and 63, and
the other five boards route to the same hash.

**Two kinds of change are held to two different criteria.** A change that makes
the model or a measurement match the physics - the via above, this pad - may
raise a count, because copper the checker could not see is still copper; each
report it adds is classified true or false from the geometry, and the ratchet
moves with an entry that says so. A change to the router is held to "no winner
worse", counted on the model after its latest correction.

**The smoother keeps a pad its net's copper touched.** It holds the ends of a
run, and a path ends on a pad, but a path can also turn a corner on a pad it
does not end on: on `multi_ic` the VCC_3V3 trunk turned on R8 pad 2, the
chamfer took the corner 0.514mm off it, and the pin was open. A pad that the
copper of its own net touched before smoothing and not after has the segments
that touched it held whole, and the group is smoothed again; "touched" is
`unrouted-pin`'s measure, through `NetPad`. Holding every segment on a pad
instead gives up chamfers that keep the pad: of the 74 routings of the 37
examples and fixtures, with `stop_at_own_copper` off and on, it changed the
copper of 19, where this changes the 2 of `multi_ic`. `benchmark_all_fixtures_drc` and
`smoothing_never_adds_a_net_piece_on_its_own_copper` read `unrouted-pin`
beside `net-split` on either side of the smoother and fail on a pin more
after it. Measured 2026-09-25 by the benchmark command above: `multi_ic`
routes to 486 violations and 46 shorts, and the other five boards route to
the same hash; the best variant of each of the six fixtures is the one it was.

Source: JLCPCB capabilities page, read 2026-09-12 - minimum track width and
spacing at 1 oz copper is 0.10 / 0.10 mm (4 / 4 mil) for one and two layers and
0.09 / 0.09 mm (3.5 / 3.5 mil) multilayer, with 3 mil accepted only inside BGA
fan-outs. The house figures in this project carry their provenance unevenly, and
the difference is worth stating rather than smoothing: `crates/cypcb-rules/src/presets/pcbway.rs:27` records the
day its page was read, 2026-08-13; the three JLCPCB blocks name the page and no
date; `crates/cypcb-rules/src/presets/oshpark.rs:29-30` says "published" and names nothing; and the three
`IpcClass` presets say outright that their ladder is this project's own. A figure
with a URL and no date is not sourced, it is attributed - the page can change
under it and nothing in the file would notice.

**3. The figure is per pair, not per board.** `clearance_between`
(`crates/cypcb-rules/src/presets/mod.rs:419-427`) takes the stricter of the two
nets' constraints, so a net class can raise the floor for every pair that
touches it. Condition: **the required distance for a pair is the larger of the
two nets' minima, and the board-level figure is only the default neither net
overrode.**

**4. Relation to R-02, stated so neither rule can be read alone.** The flat
minimum applies to every pair of different nets, declared or not. R-02 applies
only where a net declares a working voltage, and it can only raise the figure.
Where both apply the required distance is the larger of the two. Where R-02 is
silent - which today is every board, because nothing declares a voltage - the
required distance is this rule's figure alone. R-19 is the floor; R-02 is the
part of the floor that moves with volts.

**5. What the rule skips before it measures anything.** Opened rather than
grepped: `crates/cypcb-drc/src/rules/clearance.rs`. Four skips, in order - the
same entity against itself, because a trace has several boxes in the spatial
index (`:164-167`); pairs whose layer masks do not overlap (`:169-172`); pairs
already checked, by canonical ordering (`:174-178`); and pairs on the same net
(`:180-222`). The same-net test has three branches and they are the rule rather
than an aside: two sides carrying a `NetId` compare directly; a trace against a
component passes when the trace's net appears in that component's pin
connections; two components pass when they share a net.

One refusal is deliberate and documented at `:197-201`: where pad geometry
exists the exemption is decided **per pad** further down, not for the whole
component, because a part with one GND pin is not a GND part and exempting the
component would hide a trace crossing its VCC pad.

**6. This rule cannot see copper drawn over copper, and that is why it cannot
surface that fault at all.** The rule that did surface it is R-03, which counts
junctions and never asks whose net they belong to. Two runs of one net lying on each other are
same-net by construction and leave at `:222` before any distance is measured.
That is correct for this rule - same-net copper touching is a connection, not a
fault - but it means the rule that fires most in this project was structurally
blind to the defect that produced **142 of 195** acute reports on the benchmark
set. The rule that surfaced it was R-03, which counts junctions and does not ask
whose net they belong to.

Condition, and it generalises beyond this one case: **a fault between two pieces
of copper on one net is outside R-19's scope by definition, and any rule that
needs to see one has to measure geometry rather than clearance.**

**In this repo:** enforced. `ClearanceRule` is the first entry in the registry
(`crates/cypcb-drc/src/lib.rs:144`). Measured on one board rather than claimed
for all six: on `shift_driver` with `stop_at_own_copper` on, **0 of 10 rows**
carry the `Clearance` kind. That figure is held rather than quoted:
`the_board_that_got_worse_was_paying_for_the_via_optimizer` asserts the 0
exactly, printing `shift_driver clearance share 0 of 10`.

**It said 0 of 4 until 2026-09-25, on a mirror image of the board.** The KiCad
reader kept the file's downward Y as the board's upward one, and the router
routed the reflection differently; read the right way up the same run reports
ten rows, none of them clearance.

**It said 5 of 9 until 2026-09-24, and all five were the rule's own error.**
Each measured a via as the square around its disc, so a trace passing the
corner read 0.051mm from copper that is 0.145mm or 0.175mm away. The share
floor that held "most of this board's report" went with them.

**It said 27 of 32 until 2026-09-13, and the denominator is what moved.**
`PadEntryRule` joined the registry the day after this line was written and added
a row to this board's report; the numerator was right and the fraction was not.
So the test holds the share as a floor rather than as that pair - **an exact
denominator fails on the next rule anybody registers, which is the event that
already broke this sentence once**, while a floor fails when the proportion this
rule actually claims stops being true. It said 27 of 33 until the seeded frontier
replaced the direction swap, and 18 of 22 until the via optimizer's check was
made real, both on 2026-09-23. Thirteen of those 18 were shorts the optimizer
drew, and with them gone the floor is a majority rather than three quarters.

## A rule with no subject cannot be tested

Measured on the six benchmark fixtures on 2026-09-11, before any of the rules
below were ranked: **780 pads, one pour, zero `.kicad_pro` files.** Pads per
board are 14, 278, 51, 140, 156 and 141; `plane_board` carries the only zone;
and net constraints reach the model only through a project file, so **no net on
any of these boards declares an impedance, a current or a voltage.**

That measurement sorts the rules this canon says are checkable today into three
states, and the third one is a trap:

1. **A subject on every board.** R-08 is the only one: every routed connection
   ends on two pads, and there are 780 of them.
2. **A subject on one board.** R-09, whose subject is the pads sitting inside
   `plane_board`'s single pour.
3. **No subject at all.** R-05, R-13 and R-14 are gated on declarations no
   fixture makes, or need a second pour that no fixture has. R-12 is not about
   a board.

**The trap is that a rule with no subject has no positive control.** A correct
implementation and one that returns an empty list are indistinguishable, so the
first green run means nothing - the same disease as a gate whose trigger cannot
fire, which is why this project's own checks now say "not applicable" rather
than "clean". For R-05, R-13 and R-14 the remedy is not code but a fixture: a
four-layer board with a pour, and for R-14 one with two pours of one net.
Writing them first would mean writing blind and verifying nothing.

**So every rule this project implements publishes its denominator** - the number
of things it examined beside the number it reported. Without it, "no findings"
cannot be told from "found nothing to look at", and on `qfp_fanout` those two
answers differ by several hundred.

## Declared is not measured

Three rules in a row had to be rewritten around the same mistake, which makes
it a design rule for this canon rather than three coincidences.

- **R-13, loop area.** Under continuous reference the area is length times the
  dielectric separation in the stackup, whatever path the router takes. The
  number is real and the router cannot move it, so checking it checks the
  stackup and calls it routing.
- **R-14, stitch pitch.** The pitch is declared on the pour and the generator
  drops every grid point that is blocked, so a dense board gets a thinner field
  than it asked for. The number that matters is the largest gap in the placed
  field, not the pitch in the source.
- **R-15, spoke count.** `thermal_spokes` cuts a fixed cross of four and the
  filler clips whatever the pour cannot carry, so the count a joint actually
  has is the count that survived, not the count in any table.

- **R-17, the grid position of a pad.** `nm_to_grid_x` snaps by integer
  division, so the node the search uses sits at or below the pad centre on
  each axis. The position the design declares is not the position the router
  works from, and the error always points the same way.

In each case the declared or theoretical quantity is available, cheap and
wrong, and the measured one takes work. A rule that takes the cheap number is
not a weaker rule - it is a rule about something else. R-16 carries this as the
fourth entry condition a new rule has to meet.

### A condition the whole population satisfies `[S]`

*Verified: 2026-09-16*

A condition nothing satisfies and a condition everything satisfies are the same
defect wearing opposite signs. Neither separates anything, so neither can be
evidence about a board, and both look like a working rule from the outside: one
reports on every board and the other on none. Four readings taken between
2026-09-11 and 2026-09-12, each measured before it was believed, are what put
this here rather than an argument:

- **Off the lattice.** None of the 14 sharp entries sits on a grid cell centre,
  and neither do 772 of the 775 netted pads. The property is true of very nearly
  the whole population, so it explains no part of it.
- **Footprint rotation.** No footprint on any of the six fixtures is turned: 174
  placements, two of which carry a rotation field and both read zero. A reader
  that always answered zero would be indistinguishable from a correct one here,
  so the fixtures cannot test the code that reads rotations either.
- **Trace narrower than its land.** Every one of the 897 entries is narrower
  than the land it enters, and so are all 302 that are a track's own end. That is
  not a finding about these boards; it is what a land is for. A teardrop rule
  placed in front of the declaration would have reported every junction on every
  board.
- **The threshold nothing could meet.** R-08 once required 90 degrees, which no
  trace of any width can reach on a round land - 81.0 degrees for a 0.25 mm trace
  into a 1.6 mm one. Same defect, other sign, and it stood in the file until
  the arithmetic was worked in `65c5ccc`.

The test that catches all four is the denominator this section already
requires, read as a ratio rather than as a count: a rule that reports on none
of N, or on all of N, has described its population instead of grading it, and
neither end of that ratio is a pass.

The denominator is also what keeps a check honest when the measurement itself
fails, which is the sharper half of it: **a number without a denominator
beneath it passes most easily exactly when the measurement disappears.** The
worked case is the census under R-08 and it is recorded where that census
lives, in "The router's own output" below, rather than twice.

The repair for a constant clause is to move it rather than to delete it. A
condition true of the whole population is often a definition rather than a
check, and its place is in front of the rule, choosing the population, instead
of inside it, pretending to grade one. R-08's teardrop half is the worked
example: "the trace is narrower than its land" is true of all 897 entries, so it
selects nothing when used as a fault and everything when used as a trigger, and
it belongs behind the design's own declaration, where the population it defines
is the boards that asked for fillets.

### A claim that the world publishes nothing `[S]`

*Verified: 2026-09-13*

A claim that nothing published states something is evidence about a search
rather than about copper or about this repository: it carries the day the
search was made, in its own sentence or in the paragraph around it, and it is
re-run rather than inherited when somebody wants it again.

**One thing makes such a claim checkable by a reader rather than only dated: an
artefact.** R-05 states that no public source was found with a closed form for
return current density and names the address it opened which does not carry one.
A reader can open that page and see the absence for themselves; with a date
alone they can only see that somebody says they looked. The artefact is not
always available - a search for a length that nobody publishes has nothing to
point at - which is why it is written here as the better shape rather than as a
condition.

It cannot be settled the way a claim about the tree is settled.
`every_path_and_name_the_canon_cites_is_in_the_tree` asks the checkout whether
a name is there and the checkout answers; nothing can ask the world whether a
page exists, so the day of the search is the whole of the evidence, and a
search that found nothing then is not a search that would find nothing now.

`a_claim_that_nothing_is_published_says_when_somebody_looked` holds part of
this class rather than all of it, and the gap belongs beside it rather than out
of sight. Its pattern wants all three parts in one sentence - a negation, a
noun for somebody else's publication, and a verb of stating - and its run on
2026-09-13 reads 903 sentences, matches 15 and finds all 15 dated. What it
cannot reach is an absence written as a noun: R-11's fourth tier says
"findings with no acceptance standard behind them", which carries no verb of
stating, matches nothing, and was dated by hand the same day. The count this
check holds and the count a reader would make are two different counts, and
neither one bounds the other.

Six sentences were dated or withdrawn to bring it to zero on 2026-09-13. Five
inherited a date from the search they already pointed at - R-05 from R-13's
search, R-11's fourth tier from the two behind acute angles and mitring, R-19
from the two reproductions it compares, the wedge section from the queries
R-08's source block records, and the `[S]` tag by dropping a claim about
outside pages it had never gone looking for. The sixth lost a clause: nobody
had searched for a published convention on the smallest sample a median means
anything over, so the clause asserted a search that never happened. **An
absence nobody looked for is not a finding, it is a sentence.**

### A check that reads what the system says, not what it wrote `[S]`

*Verified: 2026-09-13*

The same defect has now been found in two layers, and the second one hides
better. A count without a denominator passes most easily exactly when the
measurement disappears. **A message asserted without reading the output passes
most easily exactly when the output stops matching the message.** Both are one
thing: a check whose evidence is the system's own account of itself is the
system checking itself, and it holds whatever the system does, which is the
definition of a check that cannot fail. It is the same temptation as reading an
exported file back with the code that wrote it, entering by a quieter door - the
account is cheaper to read than the artefact, and it is always available.

How large the population is was counted twice, by two implementations of one
stated rule, and the two disagreed - 52, 39 and an interval of 18 to 23 against
53, 46, 27 and 19 - because "asserts on the message stream" and "opens a file"
each admit more than one grep. The interval was then closed the only way it
could be. **Twenty-seven tests, the union of both rules, were read one by one
rather than counted: 17 are message tests by right** - help text, a refusal that
writes nothing, or a command whose whole output is the stream - **4 should open
a file and cheaply can, 2 cannot because the run under test is a dry run that
writes nothing by contract, and 4 were detection errors** where the test reaches
the artefact through a helper neither grep could see.

So the population that needs work is four tests, and the number a gate can hold
is the seventeen: **a new test that drives a writing command and never reaches a
file joins that list by name, or it is a defect.**

Those four were then written, and writing them moved one of them and taught
something with the fourth.

- `the_export_file_count_is_what_export_writes` runs the same board through a
  real export into the same directory and counts the files on disk against the
  lines the dry run printed. **14 listed, 14 written.**
- `export_resolves_imports_the_way_check_does` opens the gerber directory and
  counts the copper: a run that resolved every import and then wrote nothing
  used to pass it, because "did not refuse" is not "produced".
- `route_says_how_many_vias_are_blind_or_buried` opens the board it just wrote
  and reads the vias. Its sentence is that a two-layer board has none blind or
  buried; the board says the same, with **no via naming an inner layer out of
  the four it carries**, and the count is asserted first because that claim is
  free on a board with no vias.
- `the_ranked_line_says_how_many_contacts_the_violations_describe` **cannot open
  anything, and finding out why is the useful part.** A default route ranks its
  candidates and writes one: fifteen lines, one board. Fourteen of the fifteen
  describe copper that never reached a disk. It belongs with the dry runs, and
  its name is already honest - it is about a line.

`the_list_is_the_commands_own` was the one whose name was not. It asserted that
`--no-assembly` keeps the BOM out of a `--dry-run` listing, under a name about
what export writes; it now also runs a real export and reads the directory. The
mutation that proves it is the whole argument of this section in one line: make
`--no-assembly` apply to the listing and not to the write, and **every
pre-existing assertion stays green while only the new one fires.** The command's
account of itself was still perfectly correct. A list of names is what this
can be checked as; a grep count is what it could not, and the reason is written
here so nobody re-derives it - neither rule can see a helper defined in another
file.

One distinction the four detection errors force, before somebody reads this as a
wider prohibition than it is. Three of them open the written artefact with this
project's own reader - the importer reading what the exporter wrote, `check`
reading a board `route` saved. That is two subsystems meeting, not one piece of
code confirming itself, and it is a weaker reading than an outside reader only
because both halves share this project's idea of the format. The defect named
here is a check whose only evidence is the command's own account of what it did.

The worked example is `the_export_file_count_is_what_export_writes` in
`crates/cypcb-cli/tests/the_architecture_counts_what_is_there.rs`. It runs
`export --dry-run`, counts the lines the command prints, and asserts the
architecture document carries that count. Nothing opens the export directory,
and under `--dry-run` nothing is written to open. The test is named after what
export writes and its subject is what export says - a fair check of the document
against the command, and not a check of either against the files. Other rows in
that population are message tests by right: a help text, a refusal that writes
nothing. That is why it is a population to look at rather than a list of faults,
and why nobody should turn the count into a gate before the rows have been read
one by one.

The pattern done right is `what_this_path_carries_is_in_the_board_it_writes`,
which exports one design through both paths and compares the two outputs against
each other rather than against what either command said about itself.

The rule this leaves for a new test is one sentence: **a test named after what a
command writes opens what the command wrote**, and reads it with something that
is not the writer. Where that is impossible, the test says so in its own name.

A third form of the same defect, and the cheapest to commit: **an assertion
nobody has watched fire is an unmeasured assertion.** A mutation that kills the
test proves the test fails; it does not prove that *this* line in it does
anything, because another assertion may have fired first and hidden it. The
proof is the printout - run the mutation, read what the check prints, and see
the number the new line guards actually move. Measured on 2026-09-13: widening
the on-grid tolerance to a millimetre makes an older assertion fire first, while
the printout underneath shows 775 of 775 pads on the lattice, which is the new
line's own evidence that it would have fired too. Write that in the test beside
the assertion, so the next reader asking "does this line bite" is answered
without repeating the mutation.

That rule is a check now rather than a paragraph -
`a_test_that_drives_a_writing_command_opens_what_it_wrote`. It walks every test
of the command-line crate, follows helpers three hops through one map built over
the whole test directory, and reports what it found with its denominator:

| | |
|---|---|
| tests driving a command that writes | 206 |
| reaching the artefact | 186 |
| message-only by right | 19 |
| nothing on disk can carry the claim | 1 |
| owed a reading, named and counted | 0 |

**The set of writing subcommands is read off the binary's own help, not listed
in the check.** A subcommand writes when its output option documents a
destination with a default path; `check -o json` names stdout in the same
breath, and a format selector is not a file. A writing command added next year
joins the set without anybody remembering to - which is this whole section's
defect, one level up, and the one place it would have been easiest to commit
again.

Classifying the debt split it in two, and only one half owed anything. **"The
writer says X was dropped" and "the writer stays quiet when there was nothing to
drop" are not one claim.** The first is two statements with two subjects - the
writer emits a message under a condition, which the stream settles, and the
property really is absent from the file, which only the file settles - and its
name promises the second while asserting the first. The second has no artefact
half at all: the design asked for nothing, so there is no absence that could
mean anything, and a file not carrying a thing nobody requested is true of every
file ever written. Three tests moved to message-only on that reasoning, and the
debt fell from seven to four.

**And a bare absence would not have paid it anyway.** "The file does not contain
X" is satisfied by an empty file, by a truncated write, and by a file that was
never created - it passes most easily exactly when the writer stops writing,
which is this section's own defect one layer further down. What pays the debt is
a difference: the same design down two paths with the property present in one
output and absent in the other, or, where there is only one path, the same
design exported twice - once declaring the property, once not - asserting the
two written files are identical. Both halves of any such difference have to
clear a floor in the same test, because two empty files are also identical.

**The debt is paid in full and the list is empty.** All four were settled
positively rather than by asserting an absence, and the last two changed what
the canon says. The job file a rigid-flex export writes is opened: it
holds **exactly one `MaterialStackup` array, with nine layers in it**, and
neither of the design's two area names appears anywhere in the document - the
count first, because "the job file does not mention an area" is equally true of
an empty file. The design `from-kicad` writes is opened too: it **carries the
pour, the pour names its net, and `check` reads the whole file back** - three
positive readings, because a silent importer and an importer that wrote nothing
look identical from the message stream. A stack emptied in the job-file writer
fails the first at "0 layers in it"; a pour that comes back as a keepout fails
the second at "the design that came back carries the pour".

The last two had no second export path, so they took the other form: **the same
design exported twice, once stating the property and once with the line
removed.** For the drill spans the two written KiCad boards are byte for byte
identical, which is what "dropped" means said positively - and both sides clear
a floor in the same test, because two empty files are also identical. Emptying
the segment writer fails that floor rather than the comparison, which is the
point of having it.

**The stiffener answered differently, and corrected the canon.** Exporting the
same design with and without the line leaves thirteen of the fourteen files
identical and changes one: the job file's `BoardThickness`, by **0.200 mm** -
exactly what the design declared. So the warning is right that the file set
cannot carry a stiffener, and incomplete: its thickness is folded into the
board's, and a fabricator quoting from those files reads the correct total with
no idea why. That is not a fact anybody would have found by asserting an
absence; it came from asking which file differed. Pinning the board thickness to
a constant fails it at "exactly one file carries the stiffener at all: []".

Three lists, each entry a name and its reason in one clause. Two of them are
verdicts and the third is a debt: **`OWED_AN_ARTEFACT_READING` may fall and may
not rise**, and the failure message says in as many words that there is no
fourth door. A name collision between files resolves against the test, because
for a gate holding an allow-list the only safe direction of error is to accuse -
an accusation reaches the author and a pardon disappears. **That caution applies
to the ambiguous name and not to the verdict:** a first version flagged the
whole test whenever any helper it called was ambiguous, and read 50 offenders
where there were 23. Caution belongs to the evidence that is missing, not to
everything standing beside it.

Three mutations kill it: a `reads_artefact` that always answers no leaves 194
offenders; dropping one name from the by-right list makes that test an offender;
and a list entry naming a test that does not exist fails on its own. One further
limit is worth stating because trying to mutate it is what found it: **the check
cannot tell the artefact from any other file.** A test that opens a document
instead of the output it wrote reads as reaching it. It finds tests that read
nothing, not tests that read the wrong thing.

## What this project already measures

### Board score

*Verified: 2026-09-23*

`crates/cypcb-autoroute/src/scoring.rs` returns `RoutingScore` with nine
fields. Six of them enter the composite.

| field | unit | computed in | in composite |
|---|---|---|---|
| `total_length` | nm | `TraceData::total_length` | yes, divided by board diagonal |
| `via_count` | count | `score_board`, counting `Via` entities | yes, weight 1 |
| `drc_violations` | violation rows | `score_board`, from the `DrcResult` | yes, x1000 |
| `clearance_contacts` | distinct feature pairs | `score_board`, through `cypcb_drc::clearance_contacts` | no |
| `shorts` | clearance rows measured at 0.00 mm | `score_board`, through `cypcb_drc::shorts`, which is guarded on the kind | no |
| `smoothness` | 0.0 to 1.0 | `compute_smoothness` | yes, `(1-s) * 100` |
| `crossings` | segment intersections | `compute_crossings` | yes, x500 |
| `layer_balance` | 0.0 to 1.0 | `compute_layer_balance`, over `copper_length_per_layer` | yes, `(1-b) * 50` |
| `composite` | dimensionless, lower is better | `compute_composite` | - |

`cypcb score` prints these fields as JSON led by `preset`, the fab table the
rows were counted against. It is the table `cypcb check` names for the same
board; the choice is described under `fab` in `docs/SYNTAX.md`.

Every term is multiplied by its `ScoreWeights` field before it is summed - the
struct with its defaults, and the sum inside `compute_composite` - and all six
default to 1.0. So the "in composite" column is the term a default
run computes, not the formula: `via_count` enters as `weights.via * via_count`,
and a caller that sets `drc` to 2.0 prices a violation row at 2000 with nothing
in this table changing. The multipliers that are the formula's own, and that no
weight can move, are the 1000 on a violation row, the 500 on a crossing, the 100
on `(1 - smoothness)` and the 50 on `(1 - layer_balance)`. All four are taken
back off the function by `the_composite_charges_each_term_the_multiplier_the_canon_states`,
which moves one input at a time against a baseline it asserts is zero; until
2026-09-16 the first two were held by `a_crossing_is_charged_twice` and the last
two by nothing at all.

The bend penalty is the distance from the nearest multiple of 45 degrees over
22.5 degrees (`angle_penalty`). Length is normalised by the board diagonal,
which falls back to 100 mm when no board is set (`board_diagonal_nm`).

Eleven line numbers stood in the three paragraphs above until 2026-09-13, and
four of them had rotted inside a week. They are gone for the reason stated where
sources are tagged: a function name is found by grep and breaks loudly, a line
number is found by nothing.

Three things about this score are already measured and should not be
re-discovered:

- A crossing is charged twice. Two traces of different nets meeting at a point
  give `crossings` 1 and `shorts` 1, so the composite pays 500 and 1000 for one
  place - `crates/cypcb-autoroute/tests/a_crossing_is_charged_twice.rs`.
- `layer_balance` divides by the board's copper layers, not by the layers the
  route happened to use, so a single-layer route on a two-layer board scores 0 -
  `crates/cypcb-autoroute/tests/layer_balance_means_what_it_says.rs`.
- `smoothness` groups the segments by net and layer itself before it counts a
  corner, so how `apply_routes` happens to shape its entities does not reach the
  measurement - `crates/cypcb-autoroute/tests/smoothness_measures_the_corners.rs`.
  **This paragraph said the opposite until 2026-09-13**, and it was inherited: it
  claimed one entity per segment, which `apply_routes` stopped doing when it
  began collecting segments into one `Trace` per net and layer. The same
  sentence still stood in the function's own comment and in that test's header,
  which is why correcting the canon alone would have left the source in place.

**`layer_balance` weighs copper, not nets.** `copper_length_per_layer` sums
every segment's length under the layer of the `Trace` holding it, and
`compute_layer_balance` divides the least by the most. Until 2026-09-23 it
added one per `Trace` entity instead, and `apply_routes_as` collects the
router's output into one `Trace` per net and layer, so the ratio read how many
nets reached each layer: one net holding 50 mm on top against one net holding
5 mm underneath scored 1.0, and three nets of 2 mm against one of 50 mm scored
0.333 while carrying the smaller share. `layer_balance_weighs_the_copper`
holds both cases in the shape the router emits, at 0.1 and 0.12.

`layer_balance_means_what_it_says` built several `Trace` entities on one net
per layer until the same day, a shape `apply_routes_as` never emits. It builds
one net per trace now. Its traces are all one length, so it holds the rule
about the layers the board has, and a count and a length agree there.

**What `crossings` excludes.** `compute_crossings` skips every candidate that is
not a `Trace` and every candidate on the same net, so a trace crossing a pad or
a via is not a crossing, and a trace crossing its own net is not one either.
Both stay clearance rows if they break the gap. The unit in the table above is
same-layer segment intersections between two traces of different nets.

**The score has a precondition, and the table does not carry it.** `score_board`
requires the caller to have built the spatial index from the real footprints,
and both the DRC count and the crossing count read that index. A caller that
skips it gets a `RoutingScore` with no error and two fields under-reporting.
Every ratchet in the benchmark file is set against numbers taken with the index
built.

### Rule registry

*Verified: 2026-09-13*

`run_drc` in `crates/cypcb-drc/src/lib.rs` runs the whole registry; its size is
counted by the command in the verification block rather than described here.
**Which of those entries back a canon rule is answered in one place and one
place only - bucket 1 under R-16**, which names all ten with the rules they
serve. This section used to answer it too, and named seven until `027faee`: it was
missing
`ClearanceRule` (R-19), `AcuteAngleRule` (R-03) and `PadEntryRule` (R-08), so
one question had two answers in one file and the shorter one read as exhaustive.

What only this section says is what the quiet rules do when they have nothing to
measure, and it was overstated as well. **`ImpedanceRule` reports "not checked",
once per net and layer, and it is the only one of the three that does.**
`DiffPairSkewRule` reports something different in kind - a declared pair naming
a net the board does not have, which is a typo rather than an unmeasured
property. `BendRadiusRule` is documented as silent: a region with no radius, a
stack with no thickness or a table with no multiplier means it has nothing to
measure, and it says nothing at all. That is the behaviour this canon argues
against, standing in the registry unremarked until 2026-09-13.

### Ranking and gate

*Verified: 2026-09-13*

`generate_variants` in `crates/cypcb-autoroute/src/variant.rs` sorts by
unrouted connections ascending, then by `shorts`, then by `composite`. It used
to be described here as sorting complete boards first - corrected in `027faee`
here, and in `f77c4cb` where R-11 carried the same description - which is a
special case of that order rather than the order itself: a board with one connection left
beats a board with three, and neither is complete.

The CI gate in `crates/cypcb-autoroute/tests/benchmark_validation.rs` asserts a
complete solution - 0 unrouted connections and at least 20 routes - then at
least 70.0 mm of copper, composite at most 2100.0, at most 2 `drc_violations`,
and smoothness at least 0.95. **Those five thresholds are not what holds the
line today.** `DRC_RATCHETS` and `ENTRY_CENSUS` in the same file carry per
fixture figures that may fall and not rise, and the census carries a floor under
its examined count as well as a ratchet over its violations - which is the pair
that catches a rule that stopped measuring, and a threshold on a total never
will.

## What nothing measures

*Verified: 2026-09-14*

**A sentence saying nothing measures something is exactly as strong as the name
it used, and that strength has a number now.** Six quantities this project does
measure were searched for on 2026-09-14 by the phrase a reader of this canon
would write, and set beside the name the code uses. One command, one scope -
`git grep -il "<term>" -- 'crates/*.rs'` over the tracked `.rs` files in the
crates, tests included, because the question is whether this project measures
the quantity and a test measures it too. **The count of those files is
deliberately not stated here**: it moved the first time somebody added a test
file, and a figure that changes whenever anybody adds a file is a tripwire on
unrelated work rather than provenance for this sentence:

| the phrase a reader would search | files | the name the code uses | files |
|---|---|---|---|
| "bend penalty" | 1 | `angle_penalty` | 1 |
| "direction symmetry" | 0 | `the_same_pair_routed_from_either_end` | 1 |
| "plane split crossings" | 0 | `pour_island` | 7 |
| "board diagonal" | 1 | `board_diagonal_nm` | 1 |
| "segment intersections" | 1 | `compute_crossings` | 1 |
| "copper touching copper" | 14 | `shorts` | 51 |

**Two of the six phrases return nothing while the measurement is there**, and a
third only just answers: "bend penalty" finds one file, and that file is a test
whose header comment happens to use the words. The phrase reaches that
measurement through prose rather than through code. So an absence recorded below
is an absence of a name, and a reader who needs to know whether the quantity
exists has to go looking for the quantity.

**The scope above is wider than the one the recorded search further down uses,
and the difference is the point rather than an oversight.** That search asks what
the crates' own sources compute and counts 204 files under `crates/*/src`; this
table asks whether anything in the project measures the quantity at all, and a
test does. Reading one of the two numbers into the other is the error this
paragraph exists to prevent - the direction-symmetry row is the case, because
the only thing that measures it lives in a tests directory and the narrower
scope cannot see it.

**There are three kinds of control on a claim like this, and the third cannot
exist.** A control on the instrument - the same command, the same scope, a word
known to be present - says the search works: "clearance" answers 187 of those
563 files. A control on the neighbourhood - the same command over a measurement
of the same kind that does exist - says a measurement of that shape would be
found if it carried this document's name for it. **A control on the quantity
itself is impossible by construction: it would have to be code computing the
quantity whose absence is being claimed, and if that code existed the claim
would be false.** Every item below has the first, five of them have the second,
and none of them can have the third.

**Two claims in this section are free of that limit, and they are checked to the
end.** The first is that the composite is blind to what a violation was: the body
of `compute_composite` names `kind` zero times, and the control is that `shorts`
reads it in the same codebase, so the zero is a zero rather than a missing word.
The second is the list of preset fields nothing reads: those are named
identifiers rather than described quantities, and an identifier has no synonym,
so walking all 44 fields of `DesignConstraints` and asking which are named in no
file outside their own crate answers completely - eight of them, on 2026-09-14,
with `min_annular_ring` at 13 files and `min_hole_to_hole` at 8 under the same
command as the control that the question is answerable.

**The scope of all of this is the source tree, not this document.** A phrase
written here does not become a measurement, and every count above was taken over
the crates' own files.

### Rules that DRC checks and the ranking cannot see

*Verified: 2026-09-13*

Every violation weighs 1000 in the composite regardless of kind - the composite
adds `weights.drc * drc_violations * 1000.0` and asks nothing about what the
violations were - so a trace that will cook ranks level with a trace slightly
under the fab's minimum. The fix is mechanical: `DrcViolation` already carries
its kind, and `shorts` shows the shape, being counted from the same result
inside `score_board` by asking the violations a question the total does not.

### Properties nothing in the workspace computes

*Verified: 2026-09-23*

Checked by grep over `crates/*/src` on 2026-09-14: no hits for "return path",
"return current", "loop area", "split plane", "crosstalk", "parallel run",
"return_path_coverage", "split_crossings", "loop_area", "parallel_run_length",
"vias_per_net" or "cell_set_iou".
"antipad" answers twice, in `crates/cypcb-cli/src/commands/to_kicad.rs` and in
`crates/cypcb-kicad/src/board_writer.rs`, and both are comments about what a
pour keeps from foreign copper: the word arrived in the tree and the
measurement did not. **This sentence listed seven names and no hits until
2026-09-13.** A recorded search result is a claim about the tree on the day it
ran, and this one is not left standing on its date:
`a_recorded_search_of_the_tree_still_returns_what_it_says` runs the names below
again at every gate, so the day any of them answers is the day this section
goes red.

1. Return path coverage - for each segment, ask the spatial index whether
   continuous reference copper lies under its footprint on the adjacent layer,
   and report the share of length that has none. A measurement would be held
   as return_path_coverage, and that name answers no file today. **The stackup
   half of this question is already asked**, which is worth separating from the
   half that is not: `ImpedanceRule` refuses a net whose layer is not centred
   between two planes of the same dielectric, reading `environment_of` off the
   declared stack. What no file does is look at the copper actually under the
   footprint, which is the measurement this item describes.
2. Plane split crossings - intersect the segment footprint with the edges of
   the reference pour and count the crossings, a measurement that would be held
   as split_crossings and that answers no file today. **The quantity is unmeasured and
   the impression this item leaves is wrong**, which is worth separating.
   `PourIslandRule` has been registered since `fae82cb` on 2026-08-07 and runs
   on every board this tool checks; `a_plane_cut_in_two_is_reported` is built
   on exactly this case. It counts the orphaned pieces a cut leaves, not how
   many times a segment crosses the split beneath it - the same situation on
   the copper, a different number. A reader who took this item at face value
   would write a crossing counter to catch a case the checker already reports.
3. Loop area - once coverage exists, take the area between the trace axis and
   the nearest continuous return copper, a measurement that would be held as
   loop_area and that answers no file today. R-13 bounds what this is worth:
   under continuous reference the area is set by the stackup and not by the
   route, so it is a number for uncovered spans only.
4. Stub length - see R-04; needs the connectivity graph described below. A
   measurement would be held as longest_stub rather than under the name of the
   fab's own figure, because that string is already part of the constant R-04
   names and a search for it answers five files.
5. Parallel run length - for segment pairs on one layer, on different nets,
   whose directions differ by less than 10 degrees, sum the projected length
   within a corridor of N times the clearance. A measurement would be held as
   parallel_run_length, and that name answers no file today.
6. Vias per net - `via_count` is a board total; group vias by `net_id` and
   publish the maximum and the distribution. The per-net quantity would be held
   as vias_per_net, and that name answers no file today. **The grouping is not
   what is missing**: `optimize_vias`
   (`crates/cypcb-autoroute/src/via_optimizer.rs`) already groups vias by
   `net_id`, does it to find pairs it can remove, and publishes no count. What
   this item wants is the number and a place for it to live.
7. Direction symmetry - route the same pad pair A to B and B to A and compare
   cost, copper length, via count, and the intersection over union of the two
   cell sets, the last of which would be held as cell_set_iou and answers no
   file today. **Two of those four are measured and this list said none of them
   were until 2026-09-14.** `the_same_pair_routed_from_either_end` builds the
   grid the way `PathFinderStrategy` does and searches each connection both
   ways, comparing the path in cells and the via count - **not** the copper
   length in nanometres and **not** the intersection over union, which are the
   two this item still names correctly. It entered on 2026-09-11 and ran in no
   stage until the same day this line was corrected, so for three days the
   answer existed and nothing asked for it.

### The wedge beside a corner, which R-08 measures and can miss

*Verified: 2026-09-13*

R-08's measurement asks one question - which side of the land does the trace's
edge cross - and beside a corner that question has two answers a hair apart.
Entering the middle of a 2.0 mm square land with a 0.25 mm trace at 39.9
degrees, the upper edge leaves by the right side and the angle reads 50 100
millidegrees; a tenth of a degree later the same edge leaves by the top and it
reads 40 000. Nothing about the copper changed by ten degrees. Swept across
every direction from an end off the land's centre line, in tenth-degree
samples, the largest step between consecutive answers is 42 500 millidegrees,
where a continuous measurement would step by about the sample size.

Both figures are pinned, by test name and not by line number: the flip in
`the_answer_jumps_where_the_leaving_side_changes` and the sweep in
`the_answer_is_not_continuous_as_the_arm_sweeps`, both in
`crates/cypcb-drc/src/rules/pad_entry.rs`, either of which
`cargo test -p cypcb-drc --lib <name>` will run. The sweep also asserts that
not one of its 901 directions was refused - so it cannot pass by measuring
nothing. **The line numbers that used to stand here went stale three times in
one day**: the ceiling in `line_numbers_in_this_file_only_fall` came down in
`127ea2c`, `7d04ee2` and `02b7f4a`, all dated 2026-09-13. What git records is
three removals rather than three rots - the repair is in the history and the
decay is not - and the reason is that a line number is found by nothing and rots
on every insertion above it, while a test name is found by the command that runs
it.
This is a measured property of the rule and not a suspicion about it.

What is not measured is the wedge against the side the edge does not cross. It
is there on both sides of the flip - the copper does not care which boundary
piece the arithmetic picked - and the rule sees it only once the leaving side
changes. The half that matters is the one just before: a real trap, and a
number that reads clean. The two coordinates in the first test sit either side of
the 45 degree threshold, 50 100 passing and 40 000 failing, which is the whole
defect in one assertion.

What would have to exist to measure it is a distance: how near the trace edge
comes to the boundary pieces it never crosses, and how near is near enough to
count. Neither is published, and that was searched for on 2026-09-12 in the
three query families R-08's source block records. Every source read there gives
an angle where copper meets the land and none gives a clearance to the next
side, so closing this means inventing a distance and presenting it as a
standard. This project
does not invent distances - the same refusal keeps R-13 carrying a
proportionality and no threshold, and keeps R-14 screening at a stand-in it
names in every row.

The cost of getting it wrong is one-directional: this rule under-reports beside
a corner and never over-reports. A junction can be a defect and read clean, and
the report will then say nothing rather than say something wrong - which is why
the limit belongs in this section rather than as a caveat inside R-08. A rule
that under-reports silently cannot be told from a board with nothing wrong,
which is the disease "A rule with no subject cannot be tested" describes from
the other end. It follows that every count this rule publishes carries its
denominator - entries examined and entries refused - or a reader cannot tell a
quiet board from a quiet rule.

### The branch a reconstruction missed, and what it does not prove `[S]`

*Verified: 2026-09-16*

Rebuilding R-08's answer from geometry, to check the instrument before using
it, disagreed with the rule on two rows out of 175. The disagreement was in the
reconstruction, and saying so precisely matters more than the number.

`entry_angle` offsets the trace's end half a width to each side, asks each of
the two edges where it leaves the land, and reduces with `f64::min` over the
answers it got - `edges.iter().flatten()` drops an edge for which
`leaving_angle` returned nothing. An end shallow enough that one offset point
falls outside the copper leaves one answer, and one answer is the whole
minimum. The rule has always done this. The reconstruction assumed the further
edge always answers, and that assumption was false on two rows:

| | |
|---|---|
| entries into a circular land | 175 |
| answered by one edge because the other's own end is outside the copper | 2 |
| J2.2, inside end 0.0389 mm past the rim | rule reads 72 154 |
| J1.6, inside end 0.0115 mm past the rim | rule reads 53 193 |

**What is not established here is that those two readings are wrong.** An edge
whose own end lies outside the land may never have been in the copper at all,
and calling the rule's answer an under-report would need an argument about
which edge is physically the entry - an argument this reading does not make and
did not set out to make. What it establishes is narrower and is enough for its
purpose: once the branch is reproduced, **all 175 rows agree to the
millidegree**, so the geometry and the rule measure the same thing and a
reading built on that geometry can be believed.

The two rows are also not explained by depth. The third shallowest entry,
0.0457 mm, agrees exactly. What separates them is whether the point half a
trace width sideways from the end still lies in copper - which means the
threshold for this branch is set by the trace's width against the land's
radius, not by how shallow the entry was, and that a wider trace reaches it at
entries that are not shallow at all.

The check is `a_circular_land_reads_the_same_from_its_own_geometry` in
`crates/cypcb-autoroute/tests/sharp_entry_anatomy.rs`, which reads nothing the
rule computed and requires every row to agree within a tenth of a degree. Two
mutations kill it: dropping the guard that skips an edge starting outside the
land, and taking the nearer edge rather than the further one.

### The router's own output, against the rules this canon states

*Verified: 2026-09-13*

Nothing measured how much of this canon the router satisfies on boards the
router itself produced. R-08 answered it, and
answered it by accident: registering it changed what the benchmark set reports.

Measured on 2026-09-12, the six fixtures routed twice in one sitting with the
registry entry deleted and restored between runs -
`cargo test -p cypcb-autoroute --test benchmark_validation benchmark_all_fixtures_drc -- --ignored --nocapture` -
the violation counts read 1 / 205 / 505 / 19 / 371 / 34 without the rule and
1 / 206 / 507 / 22 / 376 / 37 with it. The short count is unmoved on every
board, which is what says these are wedges and not copper touching copper.

**Fourteen entries out of 897 examined, with 5 refused.** The denominator is
the rule's own `EntryReport`, not a count of routes: a segment is an entry only
when one of its ends lies in a land's copper and the other does not, and 4 349
routes across the six boards produce 897 of those. Seven of the fourteen - half
of them - are between 41 and 45 degrees, within four degrees of the threshold, and two pairs
repeat a figure exactly on the same part - `U1.6` and `U1.18` both at 44.5,
`U1.4` and `U1.45` both at 22.1, on the QFP that `qfp_fanout` exists to fan out.
That is a pattern in how the router approaches a land, not scatter.

Both readings that fitted have now been measured, and both are out.
`cargo test --release -p cypcb-autoroute --test sharp_entry_anatomy -- --ignored --nocapture`
routes the six boards, rebuilds the grid each was routed on at the resolution
the router resolves for it - 0.254 mm on five of them, 0.400 mm on multi_ic -
and asks where every netted pad's centre sits relative to the centre of the cell
it falls in.

**No sharp entry is on a grid cell centre, and neither is almost any other pad:
3 of 775.** The reading was that the router searches a lattice the pads do not
sit on, and that is true - it is true of 772 pads, 761 of which are entered
cleanly. A property the whole population has explains no subset of it, so the
grid does not distinguish the fourteen and no repair aimed at it can be
justified by them.

**2 of 775 since 2026-09-25.** The grid is laid from the board's corner, and a
board read the right way up rather than as the mirror image the KiCad reader
used to make of it has that corner at the other end of the outline, so the
lattice moved under the pads. 773 are off it; the reading does not change.

The second reading is not refuted here but ruled out of court: **not one part on
any of the six boards is turned.** Of the 174 footprints in the fixtures, two
placements carry a rotation field at all and both of them read zero - counted with
`git grep -h "^  (footprint " -- ':(glob)tests/fixtures/benchmark/*.kicad_pcb' | wc -l`
for the 174 and
`git grep -hE "^\s*\(at [-0-9.]+ [-0-9.]+ [-0-9.]+\)" -- ':(glob)tests/fixtures/benchmark/*.kicad_pcb'`
for the two, the second printing the rotations rather than counting them. Both read
`tests/fixtures/benchmark`, which is outside the code under test because the
test's own rotation figure cannot tell a correct reader from one that always
answers zero. Answering the rotation question needs a board with turned parts
on it. These are not those boards.

What the fourteen do share is their outline: **ten rounded rectangles and four
oblongs, and not one plain rectangle** - and the four oblongs are square,
1.000 x 1.000, 1.600 x 1.600 twice and 1.700 x 1.700, so `PadShape::Oblong`
degenerates there to a circle with no straight side anywhere on it. The
fourteen are therefore two populations, not one: ten lands with sides and four
with none. The rectangle arithmetic above therefore
reaches none of them directly - every one of these lands curves somewhere a
trace can cross it, so each figure carries an `arcsin` term whose size depends
on where on the boundary the edge left. The two repeated pairs survive that
test: `U1.6` is a 1.500 x 0.300 mm rounded rectangle and `U1.18` the same land
turned to 0.300 x 1.500, `U1.4` and `U1.45` are identical 1.500 x 0.300 fingers,
so each pair is the same outline twice and the repeated figure is a real
repetition rather than two different measurements landing on one number.

The third reading - that the sharp entries are the final off-lattice segments,
the ones whose direction the grid never constrained - was measured on
2026-09-12 and is out with the other two. **Of the 14 sharp entries 1 is the
last segment of its trace, against 184 of all 897 entries; 3 are a first
segment, against 189.** Sharp entries are if anything rarer at a trace's end
than entries in general, and the entering segment is not a short stub either:
its mean length is 2.743 mm where a clean entry's is 2.343 mm.

**And the question was the wrong instrument, which the same run says: one trace
on these boards enters as many as 95 lands.** A `Trace` here carries a whole
net's copper, not one pad-to-pad route, so a segment's position in it was never
the position of an approach - the first and last segments of a 201-segment net
are two pads out of twenty, and the other eighteen are entered in the middle by
construction. The numbers above are still worth having, because they say the
sharp entries are not concentrated where a final-approach story needs them; but
a test of that story needs a route, and nothing in this model retains one after
`apply_routes`.

So the cause is still not known, and three readings are closed rather than one.
What is now established about the fourteen is negative and specific: not the
grid, not the footprints' rotations, not the final segment - and shared by
outline, which is the only positive thing the anatomy found.

The census is held rather than remembered. `ENTRY_CENSUS` in
`crates/cypcb-autoroute/tests/benchmark_validation.rs` carries all three
figures per fixture, each failing in its own direction: **sharp is a ratchet**
that may fall and not rise, **examined is a floor** that may rise and not fall,
and **refused is a ceiling**. The floor is the load-bearing one - without it a
change that made the rule see no copper at all would turn the ratchet green,
which is the failure `EntryReport` was written to make impossible. This is the
case the section on a condition the whole population satisfies states in
general.

The outline reading was tested on the circular lands and survived, and the two
halves of that sentence rest on very different numbers. Of **175 entries into
the four circular lands, 4 are sharp**; the instrument was checked first, and
after one branch of the measurement was reproduced in the checker - the rule
reports the inner edge when the outer one leaves no crossing to measure - all
175 rows agreed with the recomputation to the millidegree, with two mutations
killing the check. On the **171 clean entries the median `p_far / R` is 0.158**
against a death line of 0.5, so arriving off-centre is not ordinary on these
lands and the four sharp rows are a tail rather than the population: that claim
was falsifiable, was tested against 171 rows, and stands - and it is now tested
per board as well, because a pool of six can sit well under the line while one
board's entries are routinely off the axis, and that board is the one that
would teach something.

| board | entries | clean | median | max | sharp | verdict |
|---|---|---|---|---|---|---|
| led_blink | 1 | 1 | 0.141 | 0.141 | 0 | not applicable |
| stm32_breakout | 28 | 28 | 0.221 | 0.674 | 0 | judged |
| multi_ic | 22 | 21 | 0.224 | 0.608 | 1 | judged |
| shift_driver | 68 | 66 | 0.193 | 0.749 | 2 | judged |
| plane_board | 11 | 11 | 0.076 | 0.189 | 0 | not applicable |
| qfp_fanout | 45 | 44 | 0.090 | 0.675 | 1 | judged |
| all six | 175 | 171 | 0.158 | - | 4 | pooled |

Four boards are judged and none of the four exceeds the line; the highest
median is 0.224. The `max` column is why the median is the statistic and not
the extreme: single clean entries do arrive at 0.6 and 0.7 of the radius on
three of these boards, and a rule read off the worst row would call every board
off-axis. The median is not the gentler statistic, though - it is a different
question. The maximum answers "is there an entry at the edge"; the median
answers "is this what the board looks like". The claim under test is about the
board, so it takes the median, and the maximum stands in the table already for
the day somebody states a claim about existence.

**Twenty clean entries is this project's convention.**
Below that count a board's median is printed with its denominator beside it and
the death line is not applied to it: the verdict for that board is "not
applicable", which is what this file says everywhere else that a number has too
little under it to lean on. The threshold is written here so that a later reader
argues with a choice rather than with an accident. Two of the six boards fall
below it, so it is not decorative. A floor under the count of judged boards is
asserted beside the line itself - without it, a change that pushed every board
under the threshold would turn the check green by judging nothing.

The second claim -
that a sharp entry on a circle clips the rim rather than crossing the land -
is tested as the share of its own chord the segment consumes,
`depth / (2 * sqrt(R^2 - p_axis^2))`, with a death line of 0.5, because a
segment that passes the deepest point of its own crossing is not clipping
anything. **Over the 7 sharp entries among the 182, the seven ratios are 0.241,
0.205, 0.154, 0.134, 0.122, 0.111 and 0.024**, read on 2026-09-25 off the
`depth/chord` column `a_circular_land_reads_the_same_from_its_own_geometry`
prints for each sharp row - the same line also prints the depth against the
radius, where the deepest of them reads 0.312 R, and the two denominators are
why this figure used to be quoted as the wrong one - so the deepest stops at 24
percent of its chord and nothing contradicted the reading. Four of the seven -
J3.4, J3.6, J2.S1 and J3.3 on `multi_ic` - arrived on 2026-09-25, when a
through-hole pad became copper on every layer and pins the router reached on
an inner layer were counted as reached. An earlier one, 0.375 of its chord on
`multi_ic`, was read on 2026-09-16 and left on 2026-09-24, when the router
stopped running tracks through a via's barrel and that board routed to
different copper. The threshold is a ratio rather
than a length because a length does not carry: 0.15 mm is a third of the way
across a 0.5 mm land and a ninth of the way across a 0.85 mm one. On the three
rows read on 2026-09-24 the two forms agreed row for row - the ratio changed no
answer and bought only that the next board can be measured against the same
line; the four added on 2026-09-25 were read as ratios only. Seven rows are
seven rows: that is not a distribution and this canon does not call it one. What can be said is exact -
no sharp circular entry on these six boards passed the middle of the land it
entered - and what cannot be said is that this is how circular lands behave.

**That exact statement no longer holds, and the seven rows above were read on a
mirror image of the boards.** Until 2026-09-25 the KiCad reader kept the file's
downward Y as the board's upward one. Read the right way up there are **6 sharp
entries among 184 into a circular land, at 0.683, 0.241, 0.205, 0.156, 0.123
and 0.116 of their chords** - J2.9, J3.4, J3.6, U2.13, U1.13 and J4.12 - and
J2.9 passes the deepest point of its own crossing: past the line of 0.5, it is
not clipping the rim. Five of six do; the claim that a sharp entry on a circle
clips its rim is now a claim about most of them, not all, and the one that
does not is the case to read first.

Since 2026-09-27, when two pads of one net that touch became one piece and
`multi_ic` routes three GND connections fewer, there are **8 sharp entries
among 180 into a circular land**: J4.2 and J5.2 came in at 0.06 of their
chords each, on copper rerouted around those pairs. Seven of eight clip the
rim; J2.9 is still the one that does not. Measured 2026-09-27 by
`cargo test -p cypcb-autoroute --test sharp_entry_anatomy -- --ignored`.

Since 2026-10-31, when the router began to take back each net that ends its
negotiation on another net's copper and to route it again where it may touch
nothing, there are **7 sharp entries among 174 into a circular land**, at
0.241, 0.205, 0.156, 0.123, 0.116, 0.06 and 0.06 of their chords. J2.9 is no
longer made on the copper `multi_ic` is laid with now, so all seven clip the
rim and the case to read first is not on these boards. Measured 2026-10-31 by
the same command.

Since 2026-12-19, when the router began to drill a layer change as a hole the
build makes, there are **5 sharp entries among 180 into a circular land**, at
0.241, 0.156, 0.123, 0.116 and 0.06 of their chords. J3.6 and J4.2 are no longer
made on the copper `multi_ic` is laid with now. Measured 2026-12-19 by the same
command.

**One statement about these entries is forced and must never be reported as
evidence.** The distance from a pad centre to the line of a segment is at most
the distance to either of its ends, so a sharp entry necessarily has its inside
end at least `R / sqrt(2) - w / 2` from the centre. That is arithmetic, not a
finding, and a run that reports it as confirmation has measured its own
definition - the failure this canon names two sections above.

Both death lines above are tied to this fixture set, the first through the pool
and the second through a length, so both are restated in a form a seventh board
could kill. **Claim two, per board rather than per pool:** it dies if the median
`p_far / R` over the clean circular entries of any single board exceeds 0.5,
because a pool of six hides the one board whose entries are routinely off the
axis, which is the board that would teach something. **Claim three,
dimensionless rather than in millimetres:** the entry's chord is
`2 * sqrt(R^2 - p_axis^2)`, and clipping the rim means the segment stops short
of the deepest point of its own crossing, so it dies if any sharp circular entry
has `depth / chord` above 0.5 - a ratio that carries to a land of another size
and a trace of another width without a threshold being recomputed, which
`depth < R` does not. **And neither can do more than survive.** Turning "not
refuted" into "measured" needs a fixture whose circular land is entered near
its edge on purpose - a board, not more code, and the same prescription already
recorded for R-05, R-13 and R-14.

### A rule about a writer, which is not a rule about a board `[S]`

*Verified: 2026-09-13*

Every rule above grades an artefact: copper that exists, measured where it
lies. The teardrop half of R-08 cannot be written that way, and the reason is
now measured rather than argued - one example declares the property, out of
every example in `examples/`, the
fillet was synthesised by the Gerber writer so the copper was not in the board the
checker walks (it is, since 2026-10-11), and the design-side condition is true of
all 897 entries on all six fixtures. What survives all three is not a statement about copper at all:
**a design that declared `teardrops` and left through `to_kicad` shipped a board
whose copper did not carry what the design asked for**, while the same design
through the Gerber path did. One design, two outputs, two different pieces of
copper, and nothing in this project noticed. That gap closed on 2026-10-11, when
the KiCad path began to write the zone, and the shape below is what stays true of
any property one path carries and another does not.

A rule of that shape has a different subject, a different denominator and a
different failure, and the three are worth separating before any code is
written.

- **Its subject is a pair, not a feature.** Not "this land", but "this design
  through this path". A board rule can be run on any board at any time; a writer
  rule needs an execution - inputs, a command, and the file it produced.
- **Its denominator is that pair set, and it is small enough to publish
  exactly.** How many designs declare the property, and how many paths claim to
  carry it. That pair is counted rather than remembered -
  `git grep -ln teardrops -- ':(glob)examples/*.cypcb' | wc -l` against
  `git ls-files ':(glob)examples/*.cypcb' | wc -l`, which is the pair a reader
  re-runs - and what
  is worth pinning is not either number but that the declaring population is
  not empty, because a design-side check with no design to fire on has quietly
  lost its subject. A run that reports
  no failures over one design is "not applicable", not "clean" - the same verdict
  this canon already requires of a rule with no subject.
- **Its failure has no location.** There is no entity, no coordinate, no
  measured distance against a required one, so it does not fit `DrcViolation` and
  must not be bent into it. R-18 asks every violation whose kind measures a
  distance to carry one; this kind measures no distance at all, and forcing it
  into that row would produce exactly the empty `actual` R-18 was written
  against. It belongs with the export gate that already asserts no number in a
  file this project writes comes from nowhere, not in the registry that walks
  copper.
- **What it asserts.** For each property a design declares, and each path the
  design is exported through: the output carries the property, or the path tells
  the operator it cannot, once per property rather than once per board. Silence
  is not a pass. A board that asked for nothing is not owed a warning, which
  means the absence of one says nothing about whether the property is there:
  the output is what is read.

**And the temptation to refuse, named before somebody takes it.** A check could
read the exported Gerber back and confirm the fillets are present. That measures
the writer against itself: the same code decides both what to draw and what the
reader will find, so the check passes by construction and would keep passing if
both were wrong together. A writer rule compares the **declaration** against the
output, in the output format's own terms, with a reader that is not the writer -
and where no such reader exists, the honest form is the warning, stated once per
declared property, rather than a check that cannot fail.

**Its first instance was checked on 2026-09-13, and writing the check found the
gap the shape predicts.** Both halves existed in two files that did not know
about each other: the Gerber path's fillets in
`a_track_gets_a_fillet_where_it_meets_a_pad`, and the KiCad path's warning in a
test that read stderr and nothing else - **the warning was standing in for the
absence it described**, so a change that began writing fillets into the KiCad
board while leaving the sentence in place would have passed it and shipped a
sentence that was false. The check opened both files: 4 fillet regions in the top
copper Gerber against 0 polygons in the KiCad board.

**It is the same test now, with the sign of its answer turned.**
`what_this_path_carries_is_in_the_board_it_writes`, in
`crates/cypcb-cli/tests/what_a_kicad_board_cannot_carry.rs`, exports one design
through both paths and opens both files: the number of fillet regions in the
copper Gerbers equals the number of teardrop zones in the KiCad board, and both
are above zero. Making `write_teardrops` write none, or `export_teardrops` draw
none, kills it, and it is the only test that reads the two outputs of one design
side by side.

### Constants a fab preset promises and nothing checks

*Verified: 2026-09-13*

**Eight of the 44 fields of `DesignConstraints` have no reader anywhere outside
their own crate.** The denominator is a claim of its own and it was wrong twice
over: this said 45, and it said the count had risen on 2026-09-14 because
`min_copper_pour_clearance` arrived. That field has been in the struct since
`b1e3ce0` on 2026-03-13, and the struct carries its own count -
`grep -oE 'FIELD_COUNT: usize = [0-9]+' crates/cypcb-rules/src/constraints.rs | grep -oE '[0-9]+'`
answers 44, the same figure `b42cb75` put there to stop this number being copied
into prose at all. `min_acid_trap`, `max_stub_length`, `thermal_relief_spokes`,
`max_vias_per_high_speed_net`, `diff_pair_gap`, `diff_pair_tolerance`,
`max_copper_layers` and `max_current_per_width_x100`. Every one of them is set
by four or five preset files: the fab states a number, the preset records it,
and nothing reads it back.

**This section said five until 2026-09-13, and the three it missed had never
had a reader.** The six other stale claims read out of this file that week were
overtaken by new code; this list was incomplete when it was written.
It was found by walking the struct rather than by re-checking the five, which is
the only direction that can test a list of absences for completeness. The
command is in the verification block, and reading a figure out of it into this
prose is what went wrong here the first time.

**`max_copper_layers` is the loudest of the three.** A board declaring more
copper layers than the chosen house can build passes `cypcb check` without a
word.

"No reader" means here that no `.rs` file outside `crates/cypcb-rules` mentions
the field by name. A field read by destructuring, or defaulted past without
being named, would slip through - the rule is stated so the count can be
argued with. Control for the method: `min_annular_ring` answers 13 files and
`min_hole_to_hole` 8 under the same grep, so the silence is real rather than an
artefact of it.

`crates/cypcb-rules/src/clearance_table.rs` implements the R-02 table as
`voltage_clearance(voltage_v, coating)`. Outside its own file the module is
named twice in the whole repository: once in a doc line and once as `pub mod`.

The pattern is one pattern rather than a handful of accidents: a fab preset
states a number, nothing enforces it, and `cypcb check` reports a clean board
that the fab in question will not build.

## Blocked on the model

Two rules cannot be enforced without a change to the data model. The rest are
waiting on code; R-16 sorts every rule and counts the missing fields rather
than the blocked rules.

**R-02, working voltage.** Nets have no voltage field: "voltage" does not
appear in `crates/cypcb-parser/src/ast.rs` or
`crates/cypcb-world/src/components/electrical.rs`. The table is written and
there is nothing to ask it with. `ClearanceRule` holds a flat `min_clearance`
instead.

**R-04, stub length.** Two gaps. First, copper has no connectivity graph. What
exists is geometry: `Trace { segments, width, layer, net_id, locked, source }`
and
`Via { position, drill, outer_diameter, start_layer, end_layer, net_id, locked }`
(`crates/cypcb-world/src/components/trace.rs:727-742`). The ratsnest in the
renderer is a star over pins, not over copper, and `UnroutedPinRule` is a
geometric touch test with no graph behind it. A stub needs connected components
per net: nodes at segment ends, pads and vias; an edge per segment; a via
joining nodes across `start_layer` to `end_layer`; pads joined by the same
touch test the rule already uses. A leaf is then a degree-1 node that is
neither pad nor via, and a stub is the path from a leaf to the nearest node of
degree 3 or more. Second, no net declares a signal speed: searched in
`crates/cypcb-rules/src`, no hits for "bit_rate", "bitrate", "data_rate" or
"rise_time". The DRC crate is equally clean, and the narrow scope is deliberate:
in the wider tree each name answers one file, and that file is the check that
asserts their absence. Nothing declares a speed, so the
divisor in `0.3 / BR` has no source. Until both exist, the useful thing to
publish is the longest branch per net as a bare number, with no threshold.

The same connectivity graph would also give R-05 its per-net restriction and
the per-net via count in one pass.

## Practice without a number

Reported practice, carried here because it names a failure this canon otherwise
has no rule for. Neither statement comes with a measurement, and neither should
be turned into a threshold without one.

**P-01 One bonding point per cable screen `[D]`.** In a console with an
integral patchbay, the screens of all audio cables are bonded only at the
patchbay, where the jack grounds are bussed together and that buss alone
returns to the common 0 V node. Condition, qualitative: one screen bonding
point per path, not two. Source: a private archive of DIY discussions, read
2026-09-11.

**P-02 Pin 1 to chassis, not to signal ground `[D]`.** Connecting connector pin
1 to audio ground rather than to the chassis is described as a period mistake,
found when tracing older equipment. Condition, qualitative: pin 1 lands on the
chassis. Source: a private archive of DIY discussions, read 2026-09-11.

## Verification

```bash
# Which metrics the score carries, and where each is computed
grep -n "pub [a-z_]*:" crates/cypcb-autoroute/src/scoring.rs

# Which rules the registry runs
sed -n '135,207p' crates/cypcb-drc/src/lib.rs

# Constants no code reads: expect matches only under crates/cypcb-rules
for f in min_acid_trap max_stub_length thermal_relief_spokes \
         max_vias_per_high_speed_net diff_pair_gap diff_pair_tolerance \
         max_copper_layers max_current_per_width_x100; do
  printf '%s: ' "$f"
  git grep -ln "$f" -- 'crates/*.rs' | grep -v '^crates/cypcb-rules/' | wc -l
done

# Control for the grep above: these two do have readers
git grep -ln "min_hole_to_hole\|min_annular_ring" -- 'crates/*.rs' \
  | grep -v '^crates/cypcb-rules/'

# The voltage table and its callers
git grep -n "voltage_clearance\|clearance_table" -- 'crates/*.rs'

# Two sources of truth for thermal relief
grep -n "thermal_gap\|spoke_width" crates/cypcb-core/src/pour.rs
git grep -n "thermal_relief" -- crates/cypcb-rules/src/presets/

# The gate these numbers are held to
cargo test -p cypcb-autoroute --test benchmark_validation

# R-10: the wedge count and the room each one has (R-10 is a snapshot of the
# router's defaults, not a constant)
cargo test --release -p cypcb-autoroute \
  --test can_a_wedge_be_cut_where_it_stands -- --nocapture

# R-10: the arc tolerance the mitring alternative is bounded by
sed -n '58,63p' crates/cypcb-world/src/arc.rs

# R-10: chamfer_corners refuses anything that is not a 90 degree bend
sed -n '620,630p' crates/cypcb-autoroute/src/smoother.rs

# R-11: the composite prices violation rows at 1000 and never reads the
# contact count
sed -n '565,598p' crates/cypcb-autoroute/src/scoring.rs

# R-11: the tiered ordering that already exists for variants
sed -n '543,559p' crates/cypcb-autoroute/src/variant.rs

# R-12: net order - two keys, stable sort, no map iteration
sed -n '192,216p' crates/cypcb-autoroute/src/orchestrator.rs

# R-12: the subset that is re-routed each iteration
grep -n "nets_needing_reroute" crates/cypcb-autoroute/src/pathfinder_v2.rs

# R-12: the congestion term, and where it enters the total
sed -n '291,305p' crates/cypcb-autoroute/src/congestion.rs

# R-12: what a net's routing is stored as
grep -n "pub routed_paths" crates/cypcb-autoroute/src/pathfinder_v2.rs

# R-13: the gate the rule keys on, and that the rule already reads it
grep -n "impedance_ohms_x100" crates/cypcb-drc/src/rules/impedance.rs

# R-13: the reference layer comes from the stackup, not from a guess
grep -n "CopperEnvironment" crates/cypcb-drc/src/rules/impedance.rs

# R-13: a zone is a rectangle, so a gap is absent pour and not a slot
sed -n '60,66p' crates/cypcb-world/src/components/zone.rs

# R-13: coverage has to be measured against the filled geometry
grep -n "pub fn fill_zone" crates/cypcb-world/src/copper.rs

# R-13: the spatial query coverage would reuse, and its one caller today
grep -n "query_region_on_layers" crates/cypcb-autoroute/src/scoring.rs

# R-16: the registry's size, against the ten entries bucket 1 names.
# The second grep is anchored on the registry line rather than the rule name:
# an unanchored search for those names answers 15, because each is also
# declared and re-exported, and a check whose output contradicts its own
# comment is worse than no check.
grep -c "Box::new(rules::" crates/cypcb-drc/src/lib.rs   # expect 40
grep -cE "Box::new\(rules::(ClearanceRule|AnnularRingRule|HoleToHoleRule|ViaDiameterRule|ViaDrillRule|TraceCurrentRule|PadLandRule|DrillAspectRatioRule|AcuteAngleRule|PadEntryRule)\)" crates/cypcb-drc/src/lib.rs   # expect 10

# R-06: how many fault kinds the enum carries, with its own control beneath it.
# An awk range that stopped matching would answer 0 to the count and 0 to the
# control, and a check that can only answer zero is not a check.
awk '/pub enum ViolationKind \{/,/^}/' crates/cypcb-drc/src/violation.rs | grep -c '^    [A-Z]'   # expect 38
awk '/pub enum ViolationKind \{/,/^}/' crates/cypcb-drc/src/violation.rs | grep -c '^    AcidTrap,$'   # expect 1

# R-16: the acceptance classes that gate R-11, and the house presets that do not
sed -n '56,63p' crates/cypcb-rules/src/presets/mod.rs

# R-17: an explicit resolution returns before anything else touches it
sed -n '406,420p' crates/cypcb-autoroute/src/lib.rs

# R-17: the snap truncates, which is why the error is a cell and not half of one
sed -n '474,484p' crates/cypcb-autoroute/src/grid.rs

# R-18: the two constructors that used to discard their measurement - expect Some on both
grep -n -A12 "pub fn hole_to_hole\|pub fn solder_mask_bridge" crates/cypcb-drc/src/violation.rs | grep "actual:"

# R-18: the census in part 4, counted rather than recalled
grep -c "actual: Some(" crates/cypcb-drc/src/violation.rs   # expect 19, all above the test module at :1302
grep -c "actual: None" crates/cypcb-drc/src/violation.rs    # expect 17

# R-18: what that costs - both rows sort to the end of the report
sed -n '292,310p' crates/cypcb-cli/src/commands/check.rs

# R-18: the kind that measures a distance at one call site and not the other
grep -n "diff_pair_skew" crates/cypcb-drc/src/rules/diff_pair.rs

# R-14: the pitch is declared on the pour and carried on its entity
grep -n "zone_stitch" crates/cypcb-parser/src/parser.rs
sed -n '85,88p' crates/cypcb-world/src/components/zone.rs

# R-14: the generator drops every blocked point, which is the finding
sed -n '44,60p' crates/cypcb-world/src/stitch.rs

# R-14: the via a stitching field is made of
sed -n '32,42p' crates/cypcb-world/src/stitch.rs

# R-14: nothing in the checker asks about any of it
git grep -ln stitch -- crates/cypcb-drc/src/ | wc -l   # expect 0

# R-15: the two relief numbers the export path carries
sed -n '244,249p' crates/cypcb-core/src/pour.rs

# R-15: the spoke count is a fixed cross, and the constant has no reader
grep -n "fn thermal_spokes" crates/cypcb-core/src/pour.rs
git grep -ln thermal_relief_spokes -- 'crates/*.rs' \
  | grep -v cypcb-rules | wc -l                         # expect 0

# R-15: the data a symmetry check would walk already has a rule walking it
ls crates/cypcb-drc/src/rules/unrouted_pin.rs crates/cypcb-drc/src/rules/trace_current.rs

# R-19: the four skips, and the per-pad refusal with its documented reason
sed -n '162,180p;195,202p' crates/cypcb-drc/src/rules/clearance.rs

# R-19: the required distance is the stricter of the two nets, not the board's
sed -n '419,427p' crates/cypcb-rules/src/presets/mod.rs

# R-19: every fab preset sources its figure; the IPC ones say they cannot
git grep -n "min_clearance" -- ':(glob)crates/cypcb-rules/src/presets/*.rs'

# R-19: the rule that fires most is the first one the registry runs
sed -n '143p' crates/cypcb-drc/src/lib.rs

# A rule with no subject: what the fixtures actually carry
for f in $(git ls-files ':(glob)tests/fixtures/benchmark/*.kicad_pcb'); do
  printf '%-30s pads=%-4s zones=%s\n' "$(basename "$f")" \
    "$(grep -c '(pad ' "$f")" "$(grep -c '^  (zone' "$f")"
done

# and why no net on them declares anything: constraints arrive by project file
git ls-files ':(glob)tests/fixtures/benchmark/*.kicad_pro' | wc -l   # expect 0

# Constants a fab preset promises and nothing checks: every field a preset can
# state, and how many files outside its own crate read it. The zero block is the
# list that section names - read it from here rather than copying the count into
# prose, which is how that list came to be three short.
awk '/pub struct DesignConstraints/,/^}/' crates/cypcb-rules/src/constraints.rs \
  | grep -oE '^    pub [a-z0-9_]+' | awk '{print $2}' \
  | while read -r field; do
      printf '%s %s\n' \
        "$(git grep -ln "$field" -- 'crates/*.rs' | grep -cv '^crates/cypcb-rules/')" \
        "$field"
    done | sort -n

# R-08: the census, and the anatomy of what it counted. The second prints the
# grid offset and the outline of every sharp land, and asserts the three
# statements the section above makes about them.
cargo test --release -p cypcb-autoroute --test benchmark_validation benchmark_all_fixtures_drc -- --ignored --nocapture
cargo test --release -p cypcb-autoroute --test sharp_entry_anatomy -- --ignored --nocapture

# no part on any fixture is turned: two placements carry a rotation, both zero
git grep -hE "^\s*\(at [-0-9.]+ [-0-9.]+ [-0-9.]+\)" -- ':(glob)tests/fixtures/benchmark/*.kicad_pcb'

# How many rules this canon has. A heading whose own title says it moved out is
# a tombstone; the number of rules is headings minus tombstones, and every count
# in R-16 that says rules means that number.
grep -c '^### R-' docs/ROUTING-CANON.md                 # headings
grep -c '^### R-.*moved out' docs/ROUTING-CANON.md      # tombstones
awk '/^### R-/{h++; if($0 ~ /moved out/) t++} END{print h-t}' docs/ROUTING-CANON.md

# Which rules carry a dated source or a commit. Each section is flattened first,
# because a Source line can end before the date it carries and a line-at-a-time
# grep reports the wrap rather than the fact. The second form names the ones
# carrying neither.
awk '/^### R-/{if(id)e();id=$2;b="";next}
     /^## /{if(id){e();id=""};next}
     {if(id)b=b" "$0}
     function e(){ if (b ~ /read 20[0-9][0-9]-[0-9][0-9]-[0-9][0-9]/ || b ~ /`[0-9a-f]{7}`/) n++ }
     END{ if(id)e(); print n }' docs/ROUTING-CANON.md
awk '/^### R-/{if(id)e();id=$2;b="";next}
     /^## /{if(id){e();id=""};next}
     {if(id)b=b" "$0}
     function e(){ if (!(b ~ /read 20[0-9][0-9]-[0-9][0-9]-[0-9][0-9]/ || b ~ /`[0-9a-f]{7}`/)) print id }
     END{ if(id)e() }' docs/ROUTING-CANON.md

# Which rules state a condition clause. The first form counts the one spelling
# `Condition:`; the second counts all five the file uses, because `Conditions:`,
# `Condition,`, `conditions,` and `condition,` are the same thing written
# differently. The gap between the two answers is a count of spellings, not of
# rules, and reading the first as the number of rules with a condition is how
# this line came to be written.
awk '/^### R-/{id=$2} /Condition:/{if(id && !(id in s)){s[id]=1;n++}} END{print n}' docs/ROUTING-CANON.md
awk '/^### R-/{ if(id && f && !tomb) n++; id=$2; f=0; tomb=($0 ~ /moved out/) }
     /[Cc]ondition[s]?[:,]/{ if(id) f=1 }
     END{ if(id && f && !tomb) n++; print n }' docs/ROUTING-CANON.md

# The three buckets under R-16, counted as rows of their own tables
awk '/^\*\*Bucket 1 /{b=1} /^\*\*Bucket 2 /{b=2} /^\*\*Bucket 3 /{b=3} /^## /{b=0}
     /^\| *R-/{ if(b) c[b]++ }
     END{ printf "%d %d %d sum=%d\n", c[1],c[2],c[3],c[1]+c[2]+c[3] }' docs/ROUTING-CANON.md

# Live rules inside those tables, and the rules that have no row at all. The
# two answers together are why the tables hold seventeen rows for eighteen
# rules: one row is the tombstone, and two rules run over no board.
awk '/^\*\*Bucket [0-9] /{b=1} /^## /{b=0}
     /^\| *R-/{ if(b && $0 !~ /moved to/) n++ } END{print n}' docs/ROUTING-CANON.md
awk '/^### R-/{h[$2]=1} /^\*\*Bucket [0-9] /{b=1} /^## /{b=0}
     /^\| *R-/{ if(b){ split($0,a,"[| ]+"); inb[a[2]]=1 } }
     END{ for(r in h) if(!(r in inb)) print r }' docs/ROUTING-CANON.md | sort
```
