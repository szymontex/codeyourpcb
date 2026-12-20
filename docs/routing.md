# Routing: what the autorouter does, and what has been measured on it

This is the record of a vector that has run about twenty experiments on one
algorithm. Two of them are in the shipped defaults, three are variants a board
can pick, and ten are here with the numbers that killed them, so nobody spends
a week re-discovering them.

Read this before changing anything in `crates/cypcb-autoroute`.

## The router that lays no short

Since 2026-12-19 one run (`route --fast`, `score`, the viewer's `auto_route`)
uses `LegalStrategy` (`legal.rs`), and `route` routes it first, under the name
`Keeps Clear`. `PathFinder`, which the rest of this page is about,
starts from every net laid across every other and bids them apart; what it has
not settled at the end is a short. This one never lays a path that does not keep
its distance:

1. Every cell of a 0.1mm grid (coarser on a large board) knows which net's
   tracks may be centred there, worked out from the exact shape of every pad,
   track, hole, keepout and edge - once for each track width and clearance the
   design uses.
2. A connection is searched for with A*. Where no way is free, it is searched
   for again across other nets' laid tracks at a price. What is in the way is
   taken up and put back in the queue, and the cell remembers the fight, so it
   costs more the next time.
3. A connection with no way even then is sealed off and left open, and so are
   its pins; the rest goes on.
4. The best board seen is kept, its paths are laid again one by one while they
   get shorter, and each path is measured once more against all the copper
   before it leaves. One that fails is left out and counted as open.

The checker's findings after `route --fast`, on 2026-12-19, before and after:

| board | shorts | pins on no copper | nets in pieces |
|---|---|---|---|
| stm32_breakout | 37 to 0 | 11 to 0 | 3 to 0 |
| multi_ic | 23 to 0 | 32 to 0 | 5 to 0 |
| qfp_fanout | 21 to 0 | 15 to 0 | 4 to 0 |
| esp32_starter | 10 to 0 | 24 to 0 | 2 to 0 |
| mains-sequencer | 2 to 0 | 77 to 0 | 2 to 0 |

On the 179 KiCad boards this project keeps to read, all together: 115 shorts
fewer, 50 other clearance rows, 75 pins on no copper, 10 nets in pieces, 31
holes too near each other, 32 rows at the edge. The shorts that remain on them
are in the files.

The checker asks the largest clearance of a part's nets round every pad of the
part, so `mains-sequencer` keeps 57 clearance rows round its relays, with every
track at least its own class away from every pad
(`the_mains_board_keeps_each_class_from_the_pads_of_the_others`).

### Pours

A pour joins the pads its copper reaches, and not every pad inside its outline.
`Keeps Clear` keeps the copper of each pour on its grid (`legal/poured.rs`): a
cell is copper when a disc of the pour's least width keeps the pour's clearance
there. A pad is joined where one of its spokes ends in that copper, or by the
copper itself where the pour joins pads solid, and a via of the file joins the
pours it stands in. The spokes of a KiCad pad run along its sides, or at 45
degrees from a round one, and its own `(zone_connect)` goes before its zone. What is in pieces after that is an open connection,
and a way to it may end anywhere in the copper of the pour.

The tracks laid take their part of the pours, so they are filled again when the
routing is done, and what was cut off is joined, up to six times. The board kept
is the one with the fewest connections open after its own pours are filled.

For a `.kicad_pcb` the clearance, the least width, the gap and the way pads are
joined are the ones the zone states, since KiCad fills it by those. Anything else
is filled by the figures of the house.

The other variants take a pour for its outline. Each board they leave is asked
the same question before the ranking (`open_round_the_pours`), so none of them
wins by not knowing what it cut off.

KiCad 10.0.6, after `route --fast` and with the zones filled again, on the 101
KiCad boards at hand that it opens, on 2026-12-19:

| | before | now |
|---|---|---|
| open connections on nets with a pour | 66 | 30 |
| of these, loose vias of `issue12964`, with no pad | 19 | 19 |
| `issue2904` | 18 | 0 |
| `issue21746` | 8 | 1 |

The time grows where a board has large pours. Five boards, `route --fast`, one
at a time on a free machine, the mean of two runs:

| | before | now |
|---|---|---|
| `issue8909` | 2.2 s | 6.4 s |
| `CM5_MINIMA_3` | 1.3 s | 2.5 s |
| `One-Air-Max` | 1.1 s | 2.2 s |
| `issue21746` | 2.2 s | 2.3 s |
| `multichannel_mixer` | 14.0 s | 14.9 s |

`pour-island` was the one finding that rose with this router, by 38 on 179
boards.

`cypcb check` and the ratsnest of the viewer ask the same of the filled copper:
`net-split` and `unrouted-pin` join two pads by a pour when one sheet of it
reaches both.

### When the search stops

`cypcb route` ends after `Keeps Clear` when two things hold
(`generate_until_clean`): every net is joined, and the checker finds no more on
the board than it finds with the router's copper off it, open pins aside. No
other variant can then leave fewer findings. Otherwise all nineteen are routed
and ranked as before, and `--variants` asks for that whatever the first one did.

Being whole is not enough to stop on. Measured on 2026-12-19 on the 153 boards
that nineteen variants finish inside a minute:

| | boards | all nineteen | now | findings |
|---|---|---|---|---|
| the search stopped | 138 | 320 s | 49 s | the same on every board |
| the search went on | 15 | 177 s | 178 s | the same on every board |

On four of the 15 another variant leaves fewer findings than `Keeps Clear`, 8 in
all: acid traps, a pad entry and islands of a pour.

What is given up is the rest of the composite. On eight of the 138 another
variant scored better with the same findings, by 1 to 43 points, and the larger
part of it is layer balance: a short board laid on one layer is charged for not
using the other.

## Every figure measured before 2026-09-25 was taken on a mirror image

Until 2026-09-25 the KiCad reader kept the file's Y, which grows down the
sheet, as the board's Y, which grows up. Every benchmark `.kicad_pcb` was
therefore routed as its own reflection, and the router - a grid search with
its own tie-breaking order - does not route a reflection the same way. The
experiments below keep the numbers they were decided on, because those are
the record of what was measured; where a sentence quotes a figure from one of
the six boards, that figure belongs to the mirrored board.

The same boards read the right way up, `cypcb route` with and without
`--variants` and `cypcb check` on what it wrote (release build, 2026-09-25).
A short is what `cypcb_drc::shorts` counts: every `clearance` row whose
measured distance is zero, before `check` folds a contact's rows into one.
It is the figure `rank_best_first` ranks the variants on and the one `check`
prints as "copper touching copper at 0.00mm". `esp32_starter` is written in
this language, never went through the KiCad reader, and is the control; its
row is measured on the fixture as merged, with the built-in SOT-23-5:

| board | winner, mirrored | shorts | hole-to-hole | rows | winner, read right | shorts | hole-to-hole | rows |
|---|---|---|---|---|---|---|---|---|
| led_blink | Guarded Pads | 0 | 0 | 1 | Bare Centre Line | 0 | 0 | 0 |
| stm32_breakout | High-Density Near Holes | 13 | 5 | 105 | High-Density Vias Kept Off Traces | 30 | 14 | 141 |
| multi_ic | Clearance Priced Near Holes | 34 | 7 | 489 | Guarded Pads | 33 | 17 | 564 |
| shift_driver | Priced Via Rings Near Holes | 0 | 0 | 9 | Priced Via Rings Near Holes | 0 | 1 | 11 |
| qfp_fanout | Vias Kept Off Traces | 34 | 13 | 166 | Vias Kept Off Traces | 40 | 11 | 153 |
| plane_board | Pad Aware | 0 | 0 | 16 | Eager Pads Priced Ring | 0 | 0 | 8 |
| esp32_starter | - | - | - | - | High-Density Vias Kept Off Traces | 22 | 0 | 115 |

Without `--variants` (the fast route): stm32_breakout 56 to 71 shorts and 139
to 149 rows, multi_ic 46 to 64 and 472 to 499, qfp_fanout 105 to 98 and 269 to
225, shift_driver 0 to 1 and 15 to 16, plane_board 3 to 4 and 20 to 22,
led_blink unchanged; esp32_starter 54 shorts and 154 rows.

The first version of this table counted something else: the rows `check`
lists after that fold, one per contact, read with a pattern that missed every
row carrying a file and line, which is every row of a `.cypcb` board. That is
why it gave esp32_starter no shorts at all.

On esp32_starter `cypcb route` and `cypcb check` disagree by one or two -
52 and 54 fast, 21 and 22 with variants. Both call the same function on the
same rules and agree on every other row. After the fast route, `route` holds
its copper as 386 segments and `check` reads the file back as 85 traces; the
rows that differ are two contacts `check` reports and `route` does not, and
one that `route` places 0.314mm from where `check` places it. Why the cut
changes the count was not traced further. The KiCad boards agree to the row
with variants; `route --fast` on a KiCad file prints no DRC line to compare.

Two corrections made after this table, the same day, move two of its rows.
The router now reaches every pad of a pin a footprint draws more than once,
as `check` always asked, and two pads of one net that touch are one land to
the mask and stencil rules. multi_ic loses six rows, all between ground pads
that overlap, and is otherwise the same; esp32_starter's receptacle and
buttons are routed now, and the winner is the same variant at 16 shorts and
88 rows (46 and 131 fast). The other five boards give the same report.

Of the eighteen variants, six win a board read the right way up: High-Density
Vias Kept Off Traces (stm32_breakout, esp32_starter), Bare Centre Line
(led_blink), Eager Pads Priced Ring (plane_board), Guarded Pads (multi_ic),
Priced Via Rings Near Holes (shift_driver) and Vias Kept Off Traces
(qfp_fanout). The other twelve win nowhere, among them the three chosen on
the mirrored boards and not now - High-Density Near Holes, Clearance Priced
Near Holes and Pad Aware. Nothing was removed on the strength of that; a
variant is dropped by its own measurement, not by a table.

## The algorithm

`PathFinder` (`pathfinder_v2.rs`) is negotiated congestion, the VPR algorithm:

1. Build a grid over the board. A cell is one track pitch - minimum trace width
   plus minimum clearance - unless the board is large enough that the adaptive
   rule doubles it.
2. Route every net with A*, cheapest path first, against an empty congestion
   map.
3. Count cells that more than one net occupies. Charge history cost on them.
4. Re-route only the nets that pass through an overused cell, at the new
   prices. Repeat.
5. Stop when no cell is shared, when the overused set has not shrunk for
   `stagnation_limit` iterations, or at the iteration cap.

Then `repair_routes` gets a pass, `postprocess` turns grid paths into segments
and vias, and `smoother` straightens what it can.

The pieces worth knowing when reading the code:

- `RoutingGrid` (`grid.rs`) holds occupancy per cell per layer, plus which net
  owns it. Pads, zones and locked traces are bloated by `min_clearance +
  min_trace_width / 2` and rounded up to whole cells.
- `CongestionMap` (`congestion.rs`) holds history cost and occupancy. Its
  `congestion_cost` is what makes a crowded cell expensive.
- `AutorouteConfig` (`lib.rs`) is every knob. The two that pay are described
  below; the rest are variants or diagnostics.
- `generate_variants` (`variant.rs`) routes the board several ways and keeps
  the best. Ranking is complete-first, then fewest shorts, then composite -
  never the composite alone, because a variant that abandons connections earns
  no violations for copper it never laid.

## What is measured

Three numbers per board, and mixing them up has cost this project a day
already. Two of them are called "violations" by something that prints them:

- **After**: every violation the DRC reports on the routed board. This is what
  `RoutingScore::drc_violations` holds - `violation_count()`, no subtraction -
  and therefore what the `DRC_RATCHETS` in `benchmark_validation.rs` compare
  against.
- **Introduced**: what the routed board reports that the fixture did not
  already report, matched violation by violation on kind, coordinate and
  message. This is what the sweeps below print, and what a routing experiment
  should be read on: the fixtures are KiCad boards with faults of their own,
  and an unrouted fixture reports every pin as unrouted.
- **Shorts**: the violations measured at exactly 0.00mm. Copper touching
  copper. A board with a short cannot work; a board with a 0.05mm gap where
  0.13mm was required is a yield risk a fab may still build. The scorer counts
  both, `cypcb check` prints the split, and variant ranking puts shorts ahead
  of the composite.

- **Contacts**: how many pairs of features the clearance violations describe.
  The clearance rule reports one row per *place*: one unbroken run of a trace
  too close to one pad, one via or one other net's trace. A pair of features
  is several rows only where it is too close in several separate places.

  Every count in this document is the row count, and that is deliberate:
  decided 2026-08-23, a violation is a *place* - a trace touching a pad at two
  points is two places an etch can fail - and these numbers are regression
  ratchets before they are a report, where the finer count is the sensitive
  one. Until 2026-09-26 the rule counted a place once per pair of segments and
  once per pair of trace entities that met there, so a run along one pad was
  as many rows as it had segments, and the same board counted differently as
  the router held it and as its file read it back. On the shipped benchmarks
  that was 319 rows for 152 contacts; counted per place it is 219 for the same
  152. Tables dated before then were counted the old way.
  `RoutingScore::clearance_contacts` is published beside it, and `cypcb check`
  prints both when they differ, so a reader who wants "how many places on this
  board are in fault" has that number without any table here moving.

Introduced is not after minus before: routing removes faults too. Every
unrouted pin the fixture starts with is a violation that a successful route
retires.

Where the numbers come from (`drc_report`; re-run **2026-08-27** on all six
fixtures, which is when `multi_ic`'s row was corrected - five of the six read
exactly as they had, and that one had been stale since `ViaSpanRule` was
registered). Each board is graded against the fab table its own layer count asks
for, which the harness prints per row, so `multi_ic` is read against
`jlcpcb_standard_4layer` and the rest against `jlcpcb_standard_2layer`:

| board | what it is | table | before | after (the ratchet) | introduced | shorts |
|---|---|---|---|---|---|---|
| `led_blink.kicad_pcb` | small, 21 routes | 2layer | 12 | **2** | 2 | 0 |
| `stm32_breakout.kicad_pcb` | dense, 899 routes | 2layer | 156 | **199** | 175 | 95 |
| `multi_ic.kicad_pcb` | large, four copper layers, 970 routes | 4layer | 263 | **437** | 392 | 169 |
| `shift_driver.kicad_pcb` | DIP and 0805, 2 layers, 671 routes | 2layer | 156 | **65** | 65 | 34 |
| `plane_board.kicad_pcb` | poured GND plane, 181 routes | 2layer | 46 | **28** | 28 | 13 |
| `qfp_fanout.kicad_pcb` | LQFP-64 at 0.5mm on 2 layers, 1478 routes | 2layer | 140 | **318** | 318 | 149 |

**The row above read 381 after and 336 introduced until 2026-08-27**, and the
rise is a rule rather than the router: `ViaSpanRule` was registered on
2026-08-23 and `multi_ic` carries **56 blind and buried vias** this project
laid before anything asked whether the fab drills them. The ratchet was
re-baselined that day - `benchmark_validation` holds 471, the routed 437 plus
this board's own band of 34 - and this table was not, so the two disagreed for
four days. The shorts figure, 169, did not move: a via span is not copper
touching copper.

**Re-baselined again on 2026-08-28, for a change in the router rather than in a
rule.** A pad now blocks its own rectangle with two cells of reach instead of a
disc of its longer half-side, and every board moved: routed values are
`led_blink` **0 / 0**, `stm32_breakout` **187 / 104**, `multi_ic` **449 / 134**,
`shift_driver` **7 / 5**, `qfp_fanout` **271 / 150**, `plane_board` **26 / 13**,
and the ratchets are those plus each board's re-measured band. Four tighten and
two loosen; the arithmetic and the reason for each are in `DRC_RATCHETS`.

**`multi_ic` moved because its yardstick did, and that is separated from
everything else that moved rather than asserted.** The harness graded all six
boards on the two-layer table until 2026-08-21; `multi_ic` has four copper
layers, so `cypcb check` reads it against the four-layer row and the harness did
not. Running the file both ways on the same commit isolates it: on the two-layer
table `multi_ic` gives 945 routes, 263 before, 316 after, 262 introduced, 7
hole-to-hole; on its own table, 970 / 263 / 381 / 336 / 8. **Every other board
is identical between the two runs.** The four-layer row is tighter on trace and
space and larger on the ring, so the router is solving a different problem and
the checker is marking a stricter one. A rule getting stricter is not a router
regression.

**The other four rows had already drifted, and this run does not say why.** The
table above was measured on 2026-08-08 and none of the rows except `led_blink`
reproduced today even on the old two-layer table - `stm32_breakout` read
144 / 239 / 221 and measures 156 / 199 / 175, `shift_driver` read 159 / 81 / 72
and measures 156 / 65 / 65, `qfp_fanout` read 140 / 336 / 336 and measures
140 / 318 / 318. Two weeks of checker and router changes sit between the two
dates and this file does not attribute the difference to any of them. `before`
and `after` move whenever the *checker* changes; `introduced` is the column a
routing experiment should be read on, which is why this file says so above.

`plane_board` was missing from this table entirely: it was added as a fixture
on 2026-08-08 and the table was written the same day.

## The two settings that pay

Both work the same way: **they charge for copper that exists**. Every
instrument that charged for copper somebody might want has lost.

### `reserve_trace_footprint` (default on)

A minimum-width trace is 0.127mm on a 0.254mm cell, so the cell beside the one
the search walked reads as free while the copper in it is touching. The router
marks the cells around each path node as well, and a via marks the cells its
ring covers - drill plus annular, not the keepout.

A reservation that cannot be relaxed is a veto, and vetoes lose here (see
below). This one yields: cells holding only reserved copper are marked
`CELL_HALO`, and a net that finds no path at all gets a second attempt that may
cross them. It never crosses another net's centre line, which is a short.

Measured when it landed: multi_ic 143 introduced violations to 64, copper
unchanged; stm32_breakout reached `Complete` where the strict version left 3
connections unrouted.

Re-measured 2026-08-21 with `drc_report`, whose second row is the *off* case
now - it had been set to `true`, which is the default, so the file ran the same
config twice under two labels and printed two identical halves. On today's
router the setting wins introduced violations on **all six** boards:

| board | on (shipped) | off |
|---|---|---|
| `led_blink` | 2 / 0 shorts | 4 / 2 |
| `stm32_breakout` | 175 / 95 | 265 / 181 |
| `multi_ic` | 336 / 169 | 401 / 272 |
| `shift_driver` | 65 / 34 | 95 / 27 |
| `plane_board` | 28 / 13 | 45 / 17 |
| `qfp_fanout` | 318 / 149 | 523 / 339 |

`shift_driver` is the one board that trades: 30 fewer introduced violations for
7 more shorts. Every other board is better on both columns, and the two that
this file used to say it cost - the small board's two violations - are on the
other side now.

### `via_foreign_copper_penalty` (default 0.25)

A via pays for each foreign cell inside the keepout its ring needs. A price,
not a veto - refusing such a via was measured and reverted.

The value was swept, not chosen
(`via_price_sweep::what_a_via_should_pay_for_crowding`, introduced / shorts,
re-measured 2026-08-07 after the router stopped deleting vias):

| price | led_blink | stm32_breakout | multi_ic | total |
|---|---|---|---|---|
| 0.00 | 4 / 1 | 265 / 129 | 272 / 173 | 541 / 303 |
| **0.25** | 2 / 0 | 221 / 136 | 247 / 166 | **470 / 302** |
| 0.50 | 2 / 0 | 234 / 145 | 250 / 165 | 486 / 310 |
| 1.00 | 2 / 0 | 205 / 125 | 237 / 150 | 444 / 275 |
| 2.00 | 2 / 0 | 195 / 119 | 254 / 179 | 451 / 298 |

The response is still not monotone, and one thing about it changed when the
vias stopped being deleted: **the boards now agree that a via should pay
something.** In the pre-fix sweep multi_ic was happiest at zero and the price
was a compromise; today zero is the worst column on all three fixtures, which
is the expected shape - a price on a via only bites once the via survives to
the output.

What the table does not license is a re-tune. 1.00 reads 16 violations better
than 0.25 on stm32_breakout and 10 on multi_ic, and both of those are inside
the noise band measured below (38 and 30). The shipped value stays at 0.25
until something moves a board further than the router moves it on its own.

## The noise band, and why the ratchets carry it

First, what it is not. **The router is deterministic**: routing each of the six
fixtures three times with the same config gives identical violations, shorts,
segments, vias and total copper down to the nanometre
(`is_the_router_repeatable`, re-checked 2026-08-21 with each board on the fab
table its own layer count asks for). So every number in this file is
reproducible and every comparison in it is between two real settings rather
than two dice rolls.

**One consequence of that table is worth stating here, because it explains
`multi_ic` rows throughout this file.** The grid cell is derived from the rule
set by the adaptive rule, and the four-layer row is tighter on trace and space,
so the cell is finer: `multi_ic` searches at **0.400mm** on its own table and at
**0.508mm** on the two-layer one. Every harness in this crate used the two-layer
table until 2026-08-21, so `multi_ic` rows measured before that date are a
different search and not merely a differently-marked result. Measured by running
`resolution_sweep` both ways on one commit.
The gate runs that check, because Rust randomises `HashMap` iteration order per
process and a single map walked to order work would turn all of it into noise
without anything else noticing.

What the band *is*, then, is the router's sensitivity to a price it ought to be
insensitive to. Prices a hundredth apart ask for the same trade and get
different boards
(`via_price_sweep::how_much_of_the_price_is_noise`):

Re-measured 2026-08-08 across all five sweepable fixtures at once, on boards
that are all fabricable for the first time - no copper outside an outline, no
two parts in the same place, no copper the file invents. Introduced violations
and shorts:

| price | stm32_breakout | multi_ic | shift_driver | qfp_fanout | plane_board |
|---|---|---|---|---|---|
| 0.22 | 220 / 149 | 200 / 133 | 65 / 34 | 331 / 175 | 28 / 13 |
| 0.24 | 231 / 154 | 265 / 189 | 66 / 35 | 366 / 191 | 28 / 13 |
| 0.25 | 172 / 93 | 255 / 187 | 65 / 34 | 309 / 147 | 28 / 13 |
| 0.26 | 188 / 112 | 236 / 171 | 67 / 34 | 312 / 166 | 28 / 13 |
| 0.28 | 182 / 104 | 245 / 176 | 50 / 27 | 311 / 167 | 28 / 13 |
| **spread** | **59 / 61** | **65 / 56** | **17 / 8** | **57 / 44** | **0 / 0** |

**This table was taken before 2026-08-28 and the router has moved since.** A
pad blocks its own rectangle with two cells of reach now, rather than a disc of
its longer half-side, and every board routes differently for it. The sweep was
re-run that day and only the spreads are carried into
`cypcb_autoroute::noise_band`, which is where anything reading a band should
read it; the last re-run is dated there. The per-price cells above are not
re-run here - re-run
`cargo test --release -p cypcb-autoroute --test via_price_sweep how_much_of_the_price_is_noise -- --ignored --nocapture`
before quoting one.

`plane_board` was the exception that sharpened the rule: until 2026-09-26 it
routed identically at every price in the range, to the violation, and it is one
violation apart at one price now. A board with a ground plane has far
fewer nets competing for the same cells, so the rip-up order it produces barely
changes when the price does. Every board that wobbles is a board where the
negotiation has room to go differently.

**The bands moved when the fixtures were repaired, and three of them widened.**
`stm32_breakout` went from 38 to 59 and `qfp_fanout` from 40 to 57. Any ratchet
set from an older band is now set inside its board's noise, which is a test
that fails for reasons unrelated to the change being made - `benchmark_validation`
carries the current numbers and the table it derives them from.

That is the same size as the differences a sweep is choosing between. **A
tuning value picked inside this band is noise with a decimal point** - not
because the router wobbles, but because negotiated congestion amplifies a
hundredth of a price into a different rip-up order and a different board.

The two boards added on 2026-08-08 were measured the same way:

| board | band across 0.22..0.28 | width |
|---|---|---|
| `shift_driver` | 62 to 74 | 12 violations |
| `qfp_fanout` | 296 to 336 | **40 violations** |

`qfp_fanout`'s band is the widest of the five in absolute terms, though not the
third of its value the broken version of the fixture showed - its headers used
to run past the board outline, and the numbers above are the re-measurement
after that was fixed. Negotiated congestion is least stable on a fine-pitch
escape with only two layers, which is worth knowing before any number measured
on that board is read as a result: **a 50-violation difference there is inside
the noise.** Its ratchet catches a collapse, not a
regression, and tightening it would need a repeatable router rather than a
tighter threshold.

`DRC_RATCHETS` in `benchmark_validation.rs` therefore holds each dense
fixture's measured value plus its measured spread. **`multi_ic`'s entry was
re-taken on 2026-08-21 by the same method** - the harness had graded every
board on a fixed two-layer table, and that board has four copper layers, so it
was marked against the wrong row and searched on a 0.508mm grid where the
shipped tool searches 0.400mm. Its routed value goes 316 / 200 to 381 / 175 and
its ratchet 356 / 243 to 415 / 224, loosening 59 on violations and tightening 19
on shorts. The other five are unchanged to the digit across that conversion,
which is the check that it reached nothing it should not. This is not slack: a
threshold set to one run fails on any unrelated change that perturbs rip-up
ordering, and a gate that cries wolf gets ignored. led_blink has no band - it
returned 2/0 at every price above zero.

## What the trajectory looks like

`where_the_band_comes_from` prints the overused count per iteration. The counts
below were measured on 2026-08-06, before the router stopped deleting vias;
what is claimed from them is the shape, and the shape is what bounds the work:

```
stm32_breakout 0.24: 12 iterations, converged false, [695, 514, 340, 361, 377, 336, 297, 284, 289, 319, 304]
stm32_breakout 0.26:  7 iterations, converged false, [673, 495, 320, 348, 346, 365]
```

Three facts follow, and they bound what is worth trying:

1. **The router never converges on either dense board.** It stops on the
   stagnation break with 250-380 cells still shared.
2. **The runs differ from iteration 1.** A price change alters the first
   routing, so everything after is a different trajectory. Nothing that only
   adjusts the late schedule can close the band.
3. **Overuse oscillates**, and in the tail it is inverted against board
   quality. `does_overuse_track_the_violations` routes stm32_breakout once per
   iteration cap: the board with the fewest violations of any iteration, 120,
   is the one the loop saw with its worst reading of 460 overused cells. The
   loop's stagnation test is reading a signal that has stopped meaning anything
   by the time it fires - and it costs about one violation, because the tail is
   flat (125, 145, 140, 125, 120, 121). Measured, and not worth a fix that
   doubles routing time.

Half the violations of a finished board are gone by iteration 4 (286 to 148 on
stm32_breakout). The leverage is in the head, not the tail.

## Where the violations actually are, and where the default sits

Two measurements, re-taken 2026-08-21 on six fixtures and thirteen variants,
each board ranked and graded on the fab table its own layer count asks for.
Neither is a knob.

**The default is nobody's best on five boards of six, and first on the sixth.**
`variant_picks_per_board`, ranked as the router ranks them - complete first,
then fewest shorts, then composite:

| board | winner | the default's place | winner vs default |
|---|---|---|---|
| `led_blink` | `High-Density` | 2nd | 1 / 0 against 2 / 0 |
| `stm32_breakout` | `Eager` | 2nd | 179 / 75 against 199 / 99 |
| `multi_ic` | `Eager Pads` | 4th | 371 / 128 against 381 / 175 |
| `shift_driver` | `Eager Light` | 7th | 62 / 20 against 65 / 34 |
| `plane_board` | `Eager Pads Priced Ring` | 5th | 10 / 4 against 28 / 13 |
| `qfp_fanout` | `Default` | **1st** | - |

**Re-run 2026-08-28 on the rectangular pad obstacle, and the sentence this
table exists to support has weakened:**

| board | winner | the default's place | winner vs default |
|---|---|---|---|
| `led_blink` | `Default` | **1st** | - |
| `stm32_breakout` | `High-Density` | 5th | 198 / 78 against 187 / 104 |
| `multi_ic` | `Low-Via` | 2nd | 402 / 128 against 449 / 134 |
| `shift_driver` | `Default` | **1st** | - |
| `plane_board` | `Eager Pads` | 10th | 9 / 5 against 26 / 13 |
| `qfp_fanout` | `Low-Via` | 2nd | 246 / 148 against 271 / 150 |

**The default is now first on two boards of six and second on two more.** It
was first on one and nobody's best on five. `stm32_breakout` is the row worth
reading twice: the default has **fewer violations** than the winner - 187
against 198 - and loses on shorts, 104 against 78, which is the ranking working
as documented rather than a contradiction. Shorts come first because a short is
the fault a board cannot be built around.

`Low-Via` winning two boards is the other change. It was nobody's winner in
August; with pads blocking their own rectangle there is room to route without
changing layer, and a variant that prices vias highly is the one that finds it.

The August reading follows, kept for its argument.

Five different winners across six boards. This file used to say the default was
"fourth of eight on every board", measured on three fixtures; on six it ranges
from first to seventh, and the sentence it supported - that the default is not a
bad setting so much as nobody's best - now has one board that disagrees with it.
`cypcb route` routes best-of-N and hands over the winner, so the command line
is unaffected; what runs on the default settings is `--fast`, the viewer's
single-shot path, and every ratchet in CI.

**The majority of every introduced clearance violation sits in a cell the grid
had marked as a pad.** `grid_vs_checker`, PathFinder, introduced clearance
violations cross-tabbed by what the grid thought was in the cell:

| board | total | on a pad cell | `part <-> trace` on a pad cell |
|---|---|---|---|
| `led_blink` | 2 | 2 (100%) | 2 (100%) |
| `stm32_breakout` | 171 | **122 (71%)** | 85 (50%) |
| `multi_ic` | 203 | **131 (65%)** | 93 (46%) |
| `shift_driver` | 65 | **39 (60%)** | 19 (29%) |
| `plane_board` | 27 | **19 (70%)** | 15 (56%) |
| `qfp_fanout` | 291 | **161 (55%)** | 106 (36%) |

This file used to claim the stronger form - that more than half of every
introduced violation is specifically a `part <-> trace` fault on a pad cell,
measured at 53% and 52% on two boards. On six it is 50%, 46%, 29%, 56% and 36%,
so **that form is retracted**: what holds on every board is the pad cell, not
the part-to-trace shape within it.

The grid knew. The cell was marked `pad` and the search routed through it
anyway, because a pad zone switches every obstacle off within its radius so
that a route can reach the pad it is heading for - and inside that radius a
*foreign* part's pad is switched off with the rest. That mechanism accounts for
between 55% and 71% of the introduced clearance faults on every dense board
here.

### The fourth board, and what it found on its first run

`shift_driver.kicad_pcb` was added on 2026-08-08 to be a board no setting was
fitted on: three 74HC595 in a chain driving 24 LEDs, 55 parts, 156 pads, 2
layers, 68x48mm. It is generated by
`tests/fixtures/benchmark/make_shift_driver.py`, which declares the circuit as
parts and nets and knows nothing about the router. Through-hole DIP beside 0805
chips is a mix the other three do not have - they are SMD-dominant. It routes
complete: measured 2026-08-21 by `drc_report`, **671 routes, 156 violations
before, 65 after, 65 introduced**, and nothing but the board outline reports
before routing. When the fixture landed on 2026-08-08 the same line read 700
routes and 81 after; the board has not changed and the router has.

It disagreed with the variant ranking immediately, and the table below is that
disagreement **as it read on 2026-08-08**. It is kept because it is what the
section is about; the numbers no longer reproduce. Today `shift_driver` picks
`Eager Light` at 62 / 20 under the shipped rule, and the weighted rules pick a
variant reading 55 / 21 - so the front is still wide and still on this board:

| rank | variant | violations | shorts |
|---|---|---|---|
| **1** | `Bare Centre Line` | **109** | **28** |
| 2 | `Low-Via` | 82 | 31 |
| 3 | `Default` | 81 | 33 |
| 4 | `Pad Aware` | **75** | 35 |
| 8 | `High-Density` | 130 | 59 |

The ranking is lexicographic - complete, then fewest shorts, then composite -
so it hands over `Bare Centre Line` at 109 violations because it carries 28
shorts against `Pad Aware`'s 35. On the three older fixtures every rule picks
the same variant and this never showed.

**It was written up here as a defect, and the sweep below says it is not one.**
`Pad Aware` at 75/35 does not beat `Bare Centre Line` at 109/28: it is better on
one axis and worse on the other. Both sit on the Pareto front, and what the
fourth board actually revealed is that the front is **wide** - 34 violations
across for 7 shorts - where on the older three it is a point. Which end of it to
hand over is a judgement, not a bug.

### Which end of the front to hand over

`ranking_rule_sweep` scores seven rules against one routing pass per board -
the shipped lexicographic order, and `violations + W x shorts` for W in
0, 1, 2, 5, 10, 20. The criterion was written into the test before the numbers
were seen: a rule is out if it ever picks a **dominated** board, meaning another
complete variant has fewer violations *and* no more shorts; among the rest,
prefer the fewest shorts, since that is what this project ranks first.

Re-measured 2026-08-21 on all six fixtures, each ranked under the fab table its
own layer count asks for - which matters here more than anywhere else in this
file, because `multi_ic` searches a **0.400mm** grid on its own table against
0.508mm on the two-layer one, so ranking it under the wrong table ranks a
different set of routings:

| rule | led_blink | stm32_breakout | multi_ic | shift_driver | plane_board | qfp_fanout | shorts | dominated |
|---|---|---|---|---|---|---|---|---|
| **lexicographic (shipped)** | 1/0 | 179/75 | 371/128 | 62/20 | 10/4 | 318/149 | **376** | 0 |
| `+ 0 x shorts` | 1/0 | 179/75 | 366/174 | 55/21 | 10/4 | 288/155 | 429 | 0 |
| `+ 1 x shorts` | 1/0 | 179/75 | 371/128 | 55/21 | 10/4 | 288/155 | 383 | 0 |
| `+ 2 x shorts` | 1/0 | 179/75 | 371/128 | 55/21 | 10/4 | 291/153 | 381 | 0 |
| `+ 5 x shorts` | 1/0 | 179/75 | 371/128 | 55/21 | 10/4 | 291/153 | 381 | 0 |
| `+ 10 x shorts` | 1/0 | 179/75 | 371/128 | 62/20 | 10/4 | 318/149 | 376 | 0 |
| `+ 20 x shorts` | 1/0 | 179/75 | 371/128 | 62/20 | 10/4 | 318/149 | 376 | 0 |

**Re-run 2026-08-28, on the router that blocks a pad as its own rectangle**, and
the table below is what it now says. The conclusion holds and the evidence for
it has narrowed:

| rule | led_blink | stm32_breakout | multi_ic | shift_driver | plane_board | qfp_fanout | shorts | dominated |
|---|---|---|---|---|---|---|---|---|
| **lexicographic (shipped)** | 0/0 | 198/78 | 402/128 | 7/5 | 9/5 | 246/148 | **364** | 0 |
| `+ 0 x shorts` | 0/0 | 163/100 | 402/128 | 7/5 | 9/5 | 246/148 | 386 | 0 |
| `+ 1 x shorts` | 0/0 | 173/87 | 402/128 | 7/5 | 9/5 | 246/148 | 373 | 0 |
| `+ 2 x shorts` | 0/0 | 173/87 | 402/128 | 7/5 | 9/5 | 246/148 | 373 | 0 |
| `+ 5 x shorts` | 0/0 | 198/78 | 402/128 | 7/5 | 9/5 | 246/148 | **364** | 0 |
| `+ 10 x shorts` | 0/0 | 198/78 | 402/128 | 7/5 | 9/5 | 246/148 | **364** | 0 |
| `+ 20 x shorts` | 0/0 | 198/78 | 402/128 | 7/5 | 9/5 | 246/148 | **364** | 0 |

**One fixture separates the seven rules now, not three.** `stm32_breakout` is
the only board whose pick changes; `multi_ic`, `shift_driver`, `plane_board`,
`qfp_fanout` and `led_blink` hand over the same variant whatever the rule. Its
spread is 35 violations and 22 shorts, against that board's own band of 64 / 48
- inside it on both axes, which is the same verdict the August table reached
from three boards. No rule picks a dominated board, and the shipped rule still
ties for fewest shorts at 364.

The August table and its reading follow, kept because the argument is the point
and because a table that says when it was taken is worth more than one that
looks current.

**No rule picked a dominated board, and three of the six fixtures separated them
rather than one.** `shift_driver`, `qfp_fanout` and - at `W = 0` only -
`multi_ic`. This file used to say the whole question rested on one board's
opinion; it rests on three, and the shipped rule still wins the criterion it
was judged against, with the fewest shorts at 376.

**Every difference between the rules is inside the boards' own noise bands,
though, and that is the reading this table did not have before.** `shift_driver`
separates by 7 violations and 1 short against a band of 17 / 8. `qfp_fanout`
separates by 30 and 6 against 60 / 46. `multi_ic` at `W = 0` separates by 5 and
46 against 34 / 49. Not one of those clears its own band. So the shipped rule is
kept because it wins the stated criterion and because nothing measured here can
tell the seven apart - not because the benchmark set prefers it.

The number that should decide it is still not in this table: how much a fab's
yield actually suffers from a 0.05mm gap against a short. Nobody here has that
number, and until somebody does, a rule change would be a preference rather than
a finding.

`variant_picks_per_board` no longer asserts that the winner also wins on
composite - that was asserting the opposite of the documented rule, and it is
what turned red here. It asserts what the feature promises: nothing the ranking
picks may be beaten on shorts *and* violations at once by a variant that routed
everything.

### What that does not license

**Re-measured 2026-08-28 and the tension this section is about has gone.** A
pad blocks its own rectangle with two cells of reach now rather than a disc of
its longer half-side, and on that router **three cells is the best or the
tied-best opening on every board that routes completely**:

| margin | led_blink | stm32_breakout | multi_ic | shift_driver | qfp_fanout | plane_board |
|---|---|---|---|---|---|---|
| 0 cells | 8 / 2, 2 unrouted | 183 / 80, 23 unrouted | 819 / 247 | 108 / 0, 31 unrouted | 162 / 53, 46 unrouted | 45 / 17, 13 unrouted |
| 1 cell | 6 / 0, 2 unrouted | 178 / 70, 14 unrouted | 645 / 161 | 87 / 13, 11 unrouted | 134 / 25, 46 unrouted | 50 / 23, 9 unrouted |
| 2 cells | **0** / **0** | 174 / 81, 3 unrouted | 493 / 159 | 70 / 41 | 299 / 164 | 35 / 16 |
| **3 cells (default)** | **0** / **0** | **187** / 109 | **449** / **141** | **7** / **5** | **271** / **150** | **26** / **13** |
| 5 cells | 2 / 0 | 179 / 118 | 455 / 237 | 34 / 22 | 332 / 196 | 26 / 13 |

`stm32_breakout`'s 174 at two cells is not better than its 187 at three: it
leaves **3 connections unrouted**, and a board with a net missing is not a
board to compare violation counts against. Every other dense board prefers
three outright, and `led_blink` ties at two and three.

**So the two-regime rule this section refused would now be wrong for a second
reason** - not only fitted on three boards, but fitted on a split that no
longer exists. What follows is the argument as it stood in August, kept because
the reasoning is the point: the paragraph below describes the old measurement.

The margin wanted to be 3 on `led_blink` and 2 on the two dense boards, and the
boards separated cleanly by routes per grid cell - 0.0011 against 0.0120 and
0.0322, an order of magnitude. A threshold anywhere between would have
reproduced every board's own best.

It was not implemented, because a two-regime rule fitted on three boards and
tested on the same three boards is not a measurement, it is a restatement.

**Two boards later, the rule that fit would have produced is wrong on both** -
and the table that showed it was measured on two fixtures that were broken at
the time. Re-measured 2026-08-08 on all six, after `multi_ic` stopped reading
two malformed coordinates as zero and `qfp_fanout` stopped collapsing two of
its four headers onto one geometry, and with `plane_board` added:

| margin | led_blink | stm32_breakout | multi_ic | shift_driver | qfp_fanout | plane_board |
|---|---|---|---|---|---|---|
| 0 cells | 1 / 1 | 250 / 91, 1 unrouted | 311 / 168 | 98 / 31 | 386 / 206 | **33** / 14 |
| 1 cell | 2 / 1 | 233 / 82 | 261 / 119 | 92 / 38 | 341 / 172 | 39 / **12** |
| 2 cells | 2 / 1 | **216** / 86 | **229** / **109** | 87 / 38 | 326 / 186 | 42 / 24 |
| **3 cells (default)** | **2** / **0** | 239 / 136 | 318 / 177 | **81** / **33** | **309** / **147** | 40 / 18 |

**The table above is the 2026-08-08 measurement and the router has moved twice
since.** The 2026-08-28 figures are in "What that does not license" below,
taken with the rectangular pad obstacle; re-run
`cargo test --release -p cypcb-autoroute --test pad_zone_margin_sweep what_a_pad_opening_should_cost -- --ignored --nocapture`
before quoting a cell from this one.

**Four of the six boards moved after this table was taken, all of them placement repairs rather than router changes.** `stm32_breakout` routes at 180 / 93 now against the 239 / 136 below, after two headers whose last four pins ran past its top edge were moved onto the board; `shift_driver` at 65 / 34 against 81 / 33, after three capacitors came in off the edge. And  `multi_ic` had twelve real courtyard overlaps repaired - it routes at 291 / 187 on 945 routes now, against the 318 / 177 above - and `plane_board` had one, and routes at 28 / 13 on 181 routes against its 40 / 18. Both are placement repairs rather than router changes: the boards are buildable now and they were not. The shape of the margin comparison is unaffected, since every column moved for the same reason and none of them by a margin change, but re-run the sweep before quoting a cell from it.
| 5 cells | 4 / 1 | 273 / 164 | 342 / 201 | 98 / 60 | 341 / 206 | 40 / 22 |

Two rows of the previous table were wrong and are corrected here: `multi_ic`
and `qfp_fanout` were measured on their broken selves, and `shift_driver` at
margin 5 carried `qfp_fanout`'s numbers copied into its column.

**Read against each board's own noise band, almost none of this is signal.**
The bands are the ones measured by `via_price_sweep::how_much_of_the_price_is_noise`:

| board | best margin | default (3) | difference | band | verdict |
|---|---|---|---|---|---|
| stm32_breakout | 216 at 2 | 239 | 23 | 30 | inside the band |
| multi_ic | 229 at 2 | 318 | **89** | 63 | **outside - wants 2** |
| shift_driver | 81 at 3 | 81 | 0 | 12 | the default is best |
| qfp_fanout | 309 at 3 | 309 | 0 | 40 | the default is best |
| plane_board | 33 at 0 | 40 | 7 | 9 | inside the band |

So the sentence this section used to carry - "only the two boards the rule was
fitted on want 2" - does not survive its own fixtures being repaired. On
today's numbers **one board separates the margins by more than its own noise,
and that board wants 2**; every other board is indifferent or prefers the
default. The `qfp_fanout` case in particular collapsed: it read 493 against 343
when its headers were stacked, and reads 326 against 309 now, which is well
inside its band of 40.

**Shorts tell a different story from violation counts, and it is worth
separating.** At the default the two dense boards short far more than at margin
2 - `stm32_breakout` 136 against 86, `multi_ic` 177 against 109 - while
`qfp_fanout` goes the other way, 147 against 186. A short is a fault a
fabricator will build; a clearance violation at 0.05mm is a fault a fabricator
will usually absorb. Anyone changing this constant should decide which of the
two they are minimising before reading the table, not after.

The constant is unchanged in this commit. Changing it moves five ratchets and
invalidates five measured bands, so it is its own piece of work with its own
before-and-after, not a line edited while writing a table.

### Margin 2 was then adopted, measured on all six, and reverted

The table above says margin 2 costs nothing outside any board's band and gains
`multi_ic` 89 violations. That was read on violation counts alone. The constant
was set to 2, every fixture re-routed, and every band re-measured at the new
value:

| board | violations 3 -> 2 | shorts 3 -> 2 | band 3 -> 2 |
|---|---|---|---|
| led_blink | 2 -> 2 | **0 -> 1** | not measured |
| stm32_breakout | 239 -> 216 | 136 -> 86 | 30 -> **77** |
| multi_ic | 318 -> **229** | 177 -> **109** | 63 -> 17 |
| shift_driver | 81 -> 87 | 33 -> 38 | 12 -> 11 |
| qfp_fanout | 309 -> 326 | 147 -> **186** | 40 -> 27 |
| plane_board | 40 -> 42 | 18 -> 24 | 9 -> 6 |

Totalled, margin 2 wins: 87 fewer violations and 67 fewer shorts across the
set. It was still reverted, for three reasons that only appear once the boards
are read one at a time.

**The gain sits entirely on the two boards the value would have been fitted
on.** `stm32_breakout` and `multi_ic` are the two that wanted 2 in the original
three-board sweep. Every fixture added since - `shift_driver`, `qfp_fanout`,
`plane_board` - is worse on shorts at 2, and so is `led_blink`. Four boards
against two, and the two are the ones that chose the value.

**`led_blink` gains its first short**, and it is not a near miss:

```
D1 <-> via 'GND': Clearance violation: 0.00mm actual, 0.13mm required
```

A via touching a foreign pad on the simplest board this project has. By this
document's own ranking - a short is a fault a fabricator builds, a 0.05mm
clearance miss is one they usually absorb - that outweighs violation counts
elsewhere.

**`stm32_breakout` becomes far less predictable.** Its spread across via prices
0.22..0.28 widens from 30 violations to 77. A board whose result moves by 77
with a setting nobody intends to change is a board whose ratchet measures the
weather.

So the answer is the same as the first time and the reason is sharper: this is
a value that reads well on the boards it was fitted to and badly on every board
added afterwards. It is the second entry in the dropped table below to be
dropped twice.


What the fifth board did not settle is the ranking - see above. Every rule picks
the same variant on `qfp_fanout`, so four of the five boards agree under all
seven rules and the question still rests on `shift_driver` alone.

## What the composite charges, and what it charges twice

`compute_composite` adds six terms with the default weights all at 1.0:

| term | charge |
|---|---|
| length | `total_length / board_diagonal` |
| vias | `via_count` |
| DRC | `drc_violations * 1000` |
| smoothness | `(1 - smoothness) * 100` |
| crossings | `crossings * 500` |
| balance | `(1 - layer_balance) * 50` |

Three of those were read for the first time on 2026-08-08, and two were not
measuring what their names say:

- **smoothness** scored 1.0 on every board ever routed without examining a
  corner - it looked for bends inside a trace entity and `apply_routes` gives
  every entity one segment. It measures real corners now and still reads 1.0,
  because this router lays 45-degree turns and a 45-degree turn costs nothing.
- **layer_balance** counted only the layers that carried copper, so a route
  using one layer of two scored a perfect 1.0 while a route using both scored
  0.200 on `led_blink`. It measures against the layers the board has now.
  It also counted one per `Trace` entity, which the router emits per net and
  layer, so it read nets per layer; since 2026-09-23 it weighs copper length.
- **crossings** was correct, and it is charged twice. Two traces crossing at
  one point measure `crossings` 1, `drc_violations` 1, `shorts` 1: the
  composite pays 500 for the crossing and 1000 for the same contact called a
  short. The same two traces on opposite layers give zero for both.

The double charge is not a defect - both numbers are right about what they
measure - but the terms are not independent, and a weight tuned on one moves
the other. Nothing has been retuned on this: the finding is recorded so the
next person to touch `ScoreWeights` starts from it rather than from the
assumption that six terms mean six independent things.

## The stacked vias, and why the obvious fix is not one

Routing leaves holes on top of each other. Measured after routing, with
`drc_report`:

| fixture | hole-to-hole |
|---|---|
| stm32_breakout | 4 |
| multi_ic | 7 |
| qfp_fanout | 15 |

Most read as a net against itself:

```
hole-to-hole (12.446mm, 29.718mm): via 'VCC_3V3' <-> via 'VCC_3V3': 0.00mm actual, 0.50mm required
hole-to-hole (56.134mm, 41.910mm): via 'USB_DP'  <-> via 'OSC_IN':  0.00mm actual, 0.50mm required
```

which invites an obvious fix: a net's paths are each converted to vias
separately, so two paths that change layer at the same point would each ask for
one. Dropping the exact repeats per net is four lines.

**It is not the cause.** The drill files say so: at (56.134, 41.910) one via is
written into the `Top-In1` pass and the other into the through pass, so the two
have *different layer spans* and are not repeats of anything. Two holes at one
point with different depths is a routing decision, not a bookkeeping slip.

Measured anyway, because four lines is cheap: deduplicating by position and
span changed `qfp_fanout` from 309 violations to 291 and left **every
hole-to-hole count identical** - 4, 7 and 15 before and after. So it removes
something, and that something is not what it was written for. Reverted: a
change whose stated reason does not hold is a change nobody can maintain, and
the 18 violations it happened to remove are not worth carrying an explanation
that is false.

What a real fix has to do is stop the search from putting a via where the board
already has one, at any depth - which is a cost-model question, not a filter on
the output.

**Re-measured 2026-09-25, and on today's router the repeats are most of it.**
Six boards, fast and with variants, 107 hole-to-hole rows. Each row's two vias
traced to the step that placed them: all 107 came from the search's first
pass; the via optimizer, repair and the output conversion placed none. 46 of
the pairs were one net's two vias on one centre - 42 with equal spans, 4 whose
spans overlap or meet on one layer, none with a gap between them.

`merge_stacked_vias`, run at the end of `optimize_vias`, makes such a pair one
via spanning both, which joins exactly the layers the two joined. Spans with a
gap stay two vias, since one hole would join the layers between them, and two
nets are never merged. The earlier attempt removed only equal spans and left
every count as it was; this one takes hole-to-hole from 107 to 55 with no new
row on any board and every variant winner unchanged:

| board | fast | variants |
|---|---|---|
| multi_ic | 13 -> 6 | 11 -> 4 |
| qfp_fanout | 29 -> 9 | 30 -> 13 |
| stm32_breakout | 15 -> 15 | 9 -> 8 |
| led_blink, plane_board, shift_driver | 0 -> 0 | 0 -> 0 |

The other 55 are still the cost-model question above: 54 pairs of vias a
fraction of a millimetre apart, and one pair of two nets on one centre
(`qfp_fanout` fast, VCC and IO18), which the checker also reports as copper
touching at 0.00mm.

**Priced 2026-09-25: a via pays for every hole too close to it, as variants.**
`via_near_hole_penalty` charges a layer change once per hole whose centre is
closer than the two radii plus `min_hole_to_hole`: another route's via, and the
holes on the board before routing - pins and slots from `PadDef::hole()`, and
the designer's vias - measured to the path of the bit, so a slot keeps a via
off its whole length. The price was swept with every variant carrying it at
once. Winner on each board, shorts / total checks:

| price | multi_ic | qfp_fanout | shift_driver | stm32_breakout | plane_board |
|---|---|---|---|---|---|
| 0 | 40 / 526 | 34 / 166 | 0 / 14 | 25 / 142 | 0 / 16 |
| 2 | 34 / 489 | 44 / 241 | 0 / 9 | 23 / 131 | 0 / 18 |
| 5 | 34 / 489 | 35 / 161 | 0 / 10 | 13 / 105 | 0 / 16 |
| 10 | 42 / 526 | 46 / 224 | 0 / 9 | 23 / 145 | 0 / 16 |
| 20 | 40 / 526 | 45 / 206 | 0 / 11 | 19 / 127 | 0 / 16 |
| 50 | 42 / 487 | 58 / 267 | 0 / 11 | 22 / 168 | 0 / 16 |
| 500 | 42 / 487 | 43 / 139 | 0 / 11 | 22 / 119 | 0 / 16 |

`led_blink` is 1 check at every price. No price wins every board, and the
counts do not fall as the price rises, so it is a variant and not a default:
`Clearance Priced` at 5 wins `multi_ic`, `Priced Via Rings` at 2 wins
`shift_driver`, `High-Density` at 5 wins `stm32_breakout`. `qfp_fanout` has no
variant - at price 500 its composite fell from 176228.0 to 146721.7, but with
43 shorts against 34, and the ranking reads shorts first. On the fast path,
which does not rank, price 5 took `multi_ic` from 472 checks to 523.

With the three variants in the list, hole-to-hole on the winners goes
`multi_ic` 4 -> 7, `shift_driver` 0 -> 0, `stm32_breakout` 8 -> 5; the board
comes out with fewer shorts on the two that had them and a lower composite on
all three. `multi_ic` wins with three more hole-to-hole rows and six fewer
shorts.

### The knob for that already exists, and it is the wrong lever

`CongestionMap` tracks which cells each via's ring covers and charges
`ring_penalty` per ring. The default is **0.0**: the search knows exactly where
every hole is and pays nothing to put another on top of it. That looks like the
whole answer.

Swept on all six fixtures, violations and hole-to-hole counts measured together
in one run (`what_a_via_ring_should_cost`, `--ignored`), re-measured 2026-08-21
with each board on the fab table its own layer count asks for:

| ring price | led_blink | stm32_breakout | multi_ic | shift_driver | plane_board | qfp_fanout |
|---|---|---|---|---|---|---|
| 0 (default) | 2 / 0 | 199 / 4 | 381 / 8 | 65 / 0 | **28 / 0** | **318 / 27** |
| 1 | 2 / 0 | 210 / 4 | 390 / 12 | 64 / 0 | **28 / 0** | 385 / 17 |
| 3 | 2 / 0 | 264 / 4 | 393 / **6** | 66 / 0 | 34 / 0 | 374 / 21 |
| 8 | 2 / 0 | **171 / 1** | 396 / 11 | 66 / 0 | 34 / 0 | 384 / 20 |

Violations first, then hole-to-hole. Both columns now have a band:
`cypcb_autoroute::noise_band` gives 0, 59, 34, 17, 0, 60 for the violations and
`stacked_hole_band` gives 0, 3, 5, 0, 0, 24 for the holes.

**No price moves any board outside a band on either count, so the instrument is
still dropped and the reasons are now cleaner than they were.**

- `stm32_breakout` at 8 reads best on both columns - 171 against 199, one
  stacked hole against four - and neither move clears its band: 28 against 59,
  and 3 against 3, which is at it rather than past it.
- `multi_ic` is worse on violations at every price, by 9, 12 and 15 against a
  band of 34. Its stacking goes 12, 6, 11 against 8, all inside a band of 5.
  This file used to record it as *worse at stacking at every price tried*; one
  price improves it, and none of the four movements is distinguishable from
  noise.
- **`qfp_fanout` does not halve its stacked holes.** That reading is retracted:
  27 to 17 is 10, and this board's stacking band is **24** - the widest
  measured anywhere - so the whole movement is inside it. The 67 violations it
  pays at price 1 are real, being outside its band of 60. It is a cost with no
  measured benefit, not a trade.
- `plane_board` has a band of zero on both columns and prefers 0 or 1, which tie
  exactly at 28 / 0; 3 and 8 cost it 6 violations, and on that board 6 is
  signal.
- `shift_driver` and `led_blink` do not move at all outside noise.

The reason is in what the penalty charges for. A ring price makes the search
avoid *crossing* copper around an existing via. It says nothing about *placing*
a via on a cell that already has one, which is the fault being chased - and on
a crowded board, pushing routes away from rings creates the congestion that
makes another layer change attractive somewhere else. Dropped as the
nineteenth instrument.

### And the grid cannot be told, which is why `CELL_VIA` was never set

The obvious next step is to have the grid remember where the holes are, so a
cost term can ask. `CELL_VIA` has been defined in `grid.rs` since it was
written and is set nowhere, which looks like an oversight.

It is not. `is_free` reads

```rust
self.layers[layer][idx] == CELL_FREE
```

an equality against zero, so **any** bit set in a cell's byte is a hard veto.
Marking a via cell for information blocks it. Measured: recording each via on
the layers it spans, with nothing reading the flag, moved every board -
`qfp_fanout` 309 violations to 383 and `plane_board` 28 to 29, both past their
ratchets, while `multi_ic` went 291 to 222 and `shift_driver` 65 to 49. A
change that only writes a note is not supposed to have a before and after at
all.

### The fourth attempt: a hole count in the congestion map

Built where the third attempt said it had to go. `CongestionMap` gained a
`holes` array beside `ring` - how many vias pass through each cell, per layer -
marked when a net's path is committed, unmarked when it is ripped up, and read
by the search as `via_stack_penalty` per hole at the moment it decides to
change layer. Nowhere else: that is the only place a via is *placed*.

At 0.0 it reproduced the router exactly, every fixture byte for byte. Then:

| stack price | stm32_breakout | multi_ic | qfp_fanout |
|---|---|---|---|
| 0 | 180 / 4 | 291 / 7 | 309 / 27 |
| 5 | 180 / 4 | 291 / 7 | 309 / 27 |
| 20 | 180 / 4 | 291 / 7 | 309 / 27 |
| 100 | 180 / 4 | 291 / 7 | 309 / 27 |

Identical at every price, down to the route and via counts. A term that costs
a hundred and changes nothing is a term that is never charged.

**Two candidates for why, one of them now eliminated.** The first was config
plumbing: `variant.rs` builds its `AutorouteConfig` by copying seven fields and
ending `..AutorouteConfig::default()`, so anything else a caller sets is
replaced. It is not the cause. `via_price_sweep` sets
`via_foreign_copper_penalty` - which is not among those seven - calls
`route_board` directly, and gets a spread of 33 to 42 introduced violations, so
`route_board` reads fields outside that list. The sweep above used the same
route. (The seven-field copy is also not a defect in itself: what it drops
falls back to the shipped defaults, which are the measured values.)

The second candidate was that a net's rings are marked only once all of that
net's paths are committed, so the holes marked beside them would be invisible
to the net placing them. **Measured, and it is not the cause either.**
Instrumenting the via-transition branch to count how often it prices a layer
change at a cell already covered by a via ring:

| fixture | layer changes priced | on existing via copper | vias placed |
|---|---|---|---|
| multi_ic | 2,836,140 | 46,181 (1.63%) | 119 |
| qfp_fanout | 1,783,840 | 49,376 (2.77%) | 186 |

Tens of thousands of times per board, the search evaluates putting a via where
one already is, **with that information in front of it**. The congestion map
holds it at the right moment; the marking is not too late.

### The fifth attempt: the bug found, the price measured, and it still does not pay

The fourth attempt's wiring bug was one line. `congestion_map.set_stack_penalty(..)`
was never added beside `set_ring_penalty`, so the map's penalty stayed 0.0 and
`stacking_cost` returned zero however high the knob was turned. That is why a
price of 100 produced byte-identical boards.

Rebuilt with the check first, which is the whole lesson of the fourth attempt:
routing `multi_ic` left **364 holes recorded for 119 vias** when this was
written - about three layers each - so the map is populated before any price is
swept against it. The via count has moved since; the check is that the array is
non-empty, and it is.

Re-measured 2026-08-21, after the harness started grading each board on its own
fab table. `multi_ic` is read against `jlcpcb_standard_4layer` here; the rows
below are all measured that way, so they compare with each other and not with
the numbers this table carried before.

| stack price | stm32_breakout | multi_ic | qfp_fanout |
|---|---|---|---|
| 0 (shipped) | 199 / 4 | 381 / 8 | 318 / 27 |
| 5 | 230 / **0** | 394 / **3** | 385 / 31 |
| 20 | 208 / 2 | 394 / **3** | 389 / 31 |
| 100 | 223 / 1 | 394 / **3** | 391 / 30 |

Violations first, then stacked holes. Both columns now have a band:
`cypcb_autoroute::noise_band` for the violations and
`cypcb_autoroute::stacked_hole_band` for the holes, both measured as the spread
across five via prices a hair apart. **The answer is one per board, not one.**

| board | violation band | stacking band | violations at price 5 | stacking at price 5 | verdict |
|---|---|---|---|---|---|
| `stm32_breakout` | 59 | 3 | +31, noise | 4 to **0**, outside | it pays |
| `multi_ic` | 34 | 5 | +13, noise | 8 to 3, **at the band** | undecided |
| `qfp_fanout` | 60 | 24 | +67, **outside** | 27 to 31, noise | it costs |

`stm32_breakout` clears every stacked hole it has, and the 31 violations it
gives back are well inside its own noise. `qfp_fanout` gets 67 violations worse,
outside its band, and its stacking barely moves against a band of 24 - the
widest here, and the reason nothing about that board's stacking can be concluded
cheaply. `multi_ic` moves 5, which is exactly its band, so it is not evidence in
either direction.

**One board of three is not a default.** That is the shape this vector keeps
arriving at - the same reason `Eager Pads` and `Eager Light` are variants rather
than settings. The knob stays at 0.0 and stays measurable; what it is missing to
become a variant is a board-picks mechanism for `AutorouteConfig` fields that
the variant list does not already carry.

**Kept at 0.0 rather than reverted**, unlike the fourth attempt. The difference
is that this one demonstrably works: every nonzero price changes the boards, so
a future sweep is one command rather than a week of archaeology, and the
shipped default reproduces the router exactly. That is the same basis
`via_ring_penalty` is kept on.

**So the fourth attempt failed on its own wiring, not on the idea.** A price at
this decision point can work, because the data it needs is demonstrably there.
The fifth attempt should confirm the hole array is populated before trusting a
sweep of it - the cheapest check is to assert a nonzero count after routing one
fixture, which the fourth attempt never did.

This also explains why pricing the ring did nothing for stacking while
demonstrably changing the boards: it charges every one of those 46,181
evaluations for *crossing* copper, which moves routes around, and charges
nothing extra for the one thing being chased.

Reverted. A knob that provably does nothing is worse than no knob: it reads
like a lever and moves nothing, and the next person spends their fire finding
that out again.

So the memory a via-price term needs cannot live in the occupancy byte. It
belongs beside `CongestionMap`'s ring array, which already carries per-cell
counts the search reads as cost rather than as permission. Anyone starting
that work should start there, and should know that every veto this router has
been given has lost.

Note on numbers: this file used to record that `qfp_fanout` read 27 stacked
holes here and 15 in `drc_report`, and blamed two rule sets that do not share a
hole-to-hole minimum. **That reason was wrong and the gap is gone.** Both
harnesses ran their DRC through `DesignRules::jlcpcb_2layer`, which is one
constructor, so they could not have differed for the stated reason; and both
report 27 today. The 15 was a stale figure, not a second measurement. The advice
under it still holds for a different reason: rows measured on different fab
tables or on different dates do not compare, so compare within one table and
check the date it carries.

### The over-block is load-bearing, which was not what anybody expected

`docs/router-plan.md` is built on a claim: that the instruments in the table
below failed because a grid of whole cells cannot hold the quantity they were
reaching for. It said **seventeen** when it was written and the table holds
**eighteen** rows now, with a nineteenth dropped in prose above - count it
rather than trusting either number:

```
awk '/^## Instruments that were measured and dropped/{f=1} f&&/^\|---/{t=1;next} \
     t&&/^\| /{n++;next} t&&!/^\| /{print n; exit}' docs/routing.md
```
 The via keepout is the case whose arithmetic was
already written down - `0.15 + 0.127 + 0.127 + 0.0635 = 0.4675mm`, which is
1.84 cells at 0.254mm and becomes 2 after `ceil`, a disc of 0.508mm around a
ring that is 0.277mm across. So the plan made it step 2, the narrowest possible
first consumer, and said that if no board moved outside its own band there, the
premise was weaker than the plan claimed.

The premise did worse than that. Measured in nanometres instead of cells, the
disc drops from 13 cells to 9 and **three boards get worse outside their own
bands while none gets better outside its own**:

| board | shipped | exact disc | band | reading |
|---|---|---|---|---|
| `led_blink` | 2 / 0 | **3 / 1** | 0 / 0 | regression, and a short on the simplest board |
| `stm32_breakout` | 187 / 99 | 213 / 113 | 59 / 61 | inside its band |
| `multi_ic` | 304 / 200 | 251 / 149 | 65 / 56 | inside its band |
| `shift_driver` | 65 / 34 | 67 / 39 | 17 / 8 | inside its band |
| `qfp_fanout` | 318 / 149 | 343 / **199** | 57 / 44 | shorts +50 against a band of 44 |
| `plane_board` | 28 / 13 | **38 / 19** | 0 / 0 | regression on the board that never moves |

`plane_board` is the one that settles it. It routes identically at every via
price in the sweep range - that is why its band is zero - and it moved by ten
violations and six shorts here. This is not the negotiation going differently;
it is the board getting worse.

**The obvious rescue was tried and lost.** The shipped price of 0.25 was tuned
against a 13-cell disc, so a 9-cell disc collects 1.44 times less crowding for
the same geometry, and 0.25 x 13/9 = 0.36 is the price that charges the same
total. At 0.36: `plane_board` 45 / 26, worse than both; `qfp_fanout` 393 / 226,
worse than both; `led_blink` still 3 / 1. Compensating the price does not
recover the boards, so what the extra ring of cells was doing is not
arithmetic that a coefficient can replace.

What it was doing is the interesting part, and it is a hypothesis rather than a
result: the over-block is a **margin**, and the search has been relying on it.
A via priced only where its copper actually reaches will sit one cell closer to
foreign copper, and one cell at this resolution is 0.254mm - more than the
0.127mm the fab requires. The quantisation was buying a safety margin nobody
wrote down, and taking it away leaves the price to do a job it was never
measured doing.

That does not refute the field, which measures what it says it measures. It
refutes the assumption that the grid's roundings are only ever costs. Anything
built on the field from here has to supply its own margin explicitly rather
than inherit one by accident - and the next instrument to try is a barrier term
that is non-zero *before* contact, which is what `docs/router-plan.md` step 4
already describes.

## Instruments that were measured and dropped

Each of these was built, measured and reverted. The fixture set grew from three
boards to six while this table did, so a row names the boards it was measured
on rather than claiming a set. The numbers are introduced violations unless
stated.

| instrument | result |
|---|---|
| Hard-block cells within clearance during expansion (tried twice) | 3 -> 4 violations, 22 -> 20 routes; second attempt 4 and 19 |
| Mark the via ring as owned copper | stm32_breakout 124 -> 154, multi_ic 42 -> 55 |
| One extra cell of obstacle bloat | stm32_breakout 259 -> 285, multi_ic 143 -> 157 |
| Refuse a via whose keepout holds foreign copper | led_blink 3 -> 2, but stm32_breakout 180 -> 215 and multi_ic 128 -> 245, shorts 29 -> 111 |
| Pad opening at 2 cells instead of 3 (tried twice) | Totals better - 87 fewer violations, 67 fewer shorts - but the gain is entirely on the two boards the value was fitted on; led_blink gains a 0.00mm via-to-pad short and stm32_breakout's band widens 30 -> 77 |
| Finer grid, 0.127mm instead of the track pitch | stm32_breakout 15.88 -> 39.46 violations per 100mm of copper, time doubled |
| Grid cell capped at half the finest pad pitch | multi_ic 43 -> 108 shorts, qfp_fanout 34 -> 45, nothing better; see below |
| Best of N net orderings | identical results at 1, 3 and 5 attempts - every rotation of `order_nets` is worse, so the best-of always returns the unrotated one |
| Return the iteration with the fewest overused cells | stm32_breakout 133 -> 152, multi_ic 140 -> 174 |
| Seed the congestion map from ratsnest density | stm32_breakout 121 -> 142, multi_ic 73 -> 112 at the lightest weight; multi_ic segments 706 -> 1188 |
| Route the crowded nets first instead of the short ones | stm32_breakout 259 -> 302, multi_ic 143 -> 150; faster, which is not the objective |
| Refuse a foreign net's pad inside the routing net's own pad zone | stm32_breakout 239 -> 250 after, and **six connections abandoned**; multi_ic 336 -> 451 |
| Weight the pad price by depth into the pad's disc, full on its copper and tapering across the clearance | multi_ic 267 -> 413 after at price 20 and 106 -> 242 shorts; stm32_breakout better at 5 and 50, worse at 20; no price where both improve |
| Open a net's pad zone for the connection's own two pads instead of every pad the net has | stm32_breakout 239 -> 299 after and 136 -> 175 shorts, multi_ic 336 -> 398 and 166 -> 219, nothing left unrouted on either |
| Charge a dearer layer change on a pad, to close the one short the narrower opening adds | the short survives every price to 1000 on led_blink, and stm32_breakout goes 216 -> 263 after at 150 |
| Taper the foreign-pad price by distance to the target, so a route pays full price only far from the pin it is reaching | `Pad Aware` on stm32_breakout 280 -> 332 after, qfp_fanout 558 -> 568 with shorts 330 -> 353; multi_ic 248 -> 244, inside its band; led_blink and shift_driver unchanged |
| Make the pad zone layer-aware, so a surface-mount pad stops opening the layer it has no copper on | stm32_breakout 239 -> 290 after, multi_ic 317 -> 382, qfp_fanout 343 -> 437; led_blink and shift_driver unchanged |
| Let the via keepout price count foreign **pads**, not only foreign routed copper | at the shipped price of 0.25: stm32_breakout 239 -> 259, multi_ic 336 -> 392 with 166 -> 216 shorts. At a price of its own it works and still loses: see below |
| Measure the via keepout in nanometres instead of whole cells, removing the 83% over-block | three boards worse outside their own bands and none better outside its own: `led_blink` 2/0 -> 3/1 and `plane_board` 28/13 -> 38/19, both on a band of zero, and `qfp_fanout` shorts 149 -> 199 against a band of 44. Compensating the price for the smaller disc makes it worse again: see below |

The pattern across all of them: **pricing copper that exists pays, blocking or
pricing space somebody might want does not.** An empty congestion map is not
blindness - it lets the first net take the cheap line and charges the rest for
what it actually took.

The last row is worth reading twice, because it refutes the obvious reading of
the cross-tab. Part-to-trace **on a cell the grid marked as a pad** is the
largest group of introduced faults on both dense boards - 109 of
stm32_breakout's 206 and 112 of multi_ic's 215 - and the obvious cause is that
a net's pad zone opens every pad the net has rather than the two the connection
runs between. Narrowing it to those two makes both boards **worse**, with
nothing abandoned. So the router is not walking through pads it has no business
near: it is inside its own pad's disc, colliding with a **neighbouring part's**
pad that the disc happens to cover. The zone's radius is the suspect, not its
scope.

The row before it is the seventh veto tried in this vector and the seventh to lose,
which is now a strong enough prior to state as a rule: **if the instrument you
are about to write returns a bool, write it as an f64 instead and measure the
price.** The same geometry, priced, is the `PathFinder Pad Aware` variant below.

### When the pad zone is open, which was the last untested dimension

**Which** pads a zone opens and **how wide** it opens them are both measured and
in the table above. **When** was not: the zone is open for the whole search, so
a route can cut through a stranger's pads on the far side of the board as
easily as it can reach its own pin.

Priced rather than forbidden, since eight vetoes have lost and a price
sometimes wins: `foreign_pad_penalty` scaled by how far the node still is from
its target, nothing at the pad and full price twenty cells away. It only moves
`Pad Aware`, because the shipped price is 0.

| board | `Pad Aware` today | with the taper |
|---|---|---|
| `led_blink` | 1 / 1 | 1 / 1 |
| `stm32_breakout` | **280 / 141** | **332 / 153** |
| `multi_ic` | 248 / 106 | **244 / 104** |
| `shift_driver` | 75 / 35 | 75 / 35 |
| `qfp_fanout` | 558 / 330 | 568 / **353** |

One board better by 4 violations, which is inside its measured band of 30. One
worse by 52, which is outside its band of 38. Reverted.

Reading it with the fifteen before it: pricing *where* copper may go has now
lost as a veto, as a flat price on a board that does not want it, as a taper by
depth into a pad, and as a taper by distance to the goal. The lever that keeps
working is the one that changes what the search *sees* - the trace footprint
reservation and the via ring - not what it is charged for crossing.

### The layer the pad zone forgot, and why remembering it lost

`PadZone` is a disc in x and y with no layer: `in_pad_zone(x, y, zones)`. A
pad zone switches obstacles off so a route can reach the pad it is heading
for, and it did that on **every** layer - so a surface-mount pad on the top
made foreign copper invisible on the bottom too, where the pad it exists for
has no copper at all. That reads like a plain modelling error, and it is the
kind of thing this file exists to stop being fixed on faith.

Giving `PadZone` the pad's own `layer_mask` and checking it costs:

| board | after, before the change | after, with it |
|---|---|---|
| `led_blink` | 2 | 2 |
| `stm32_breakout` | **239** | **290** |
| `multi_ic` | **317** | **382** |
| `shift_driver` | 81 | 81 |
| `qfp_fanout` | **343** | **437** |

Three boards worse by 51, 65 and 94 - all far outside their measured bands -
and two unchanged. The route counts moved too (stm32_breakout 908 -> 1031,
multi_ic 1003 -> 964), so the search really did take different paths.

The mechanism is the one this table has recorded eight times before, wearing a
new hat: **a restriction loses.** The blind opening was letting a route escape a
crowded pad area by dropping to the other layer; closing that escape is
correct about the copper and worse about the board. Reverted.

### The pad price, swept (`foreign_pad_penalty`)

A net's pad zone opens every cell near any of its own pins so a route can reach
them, and the pin next door comes free with it: 109 of stm32_breakout's 118
part-to-trace faults are routes taking that opening. The price shipped at 20 on
one measured point, which is the mistake the via price made before it was
swept. `pad_price_sweep::what_a_foreign_pad_should_cost`, after / shorts,
re-measured 2026-08-21 on all six fixtures with each board graded on the fab
table its own layer count asks for:

| price | led_blink | stm32_breakout | multi_ic | shift_driver | plane_board | qfp_fanout |
|---|---|---|---|---|---|---|
| 0 (default) | 2 / 0 | 199 / 99 | 381 / 175 | 65 / 34 | 28 / 13 | 318 / 149 |
| 5 | 1 / 1 | 211 / 111 | 366 / 174 | 59 / 36 | 22 / 14 | 451 / 269 |
| **20 (Pad Aware)** | 1 / 1 | 262 / 152 | **348 / 129** | 59 / 36 | 22 / 14 | 442 / 276 |
| 50 | 1 / 1 | 281 / 157 | 458 / 185 | 59 / 36 | 25 / 16 | 528 / 303 |
| 100 | 1 / 1 | 330 / 174 | 563 / 224 | 59 / 36 | 27 / 17 | 525 / 287 |

Bands from `cypcb_autoroute::noise_band`: `led_blink` 0 / 0, `stm32_breakout`
59 / 61, `multi_ic` 34 / 49, `shift_driver` 17 / 8, `plane_board` 0 / 0,
`qfp_fanout` 60 / 46.

**No board wants this price by a margin outside its own band, and that reverses
what this section used to say.** The old table read `multi_ic` from 336 down to
257 and called it "far outside any noise band measured on this board". Today the
best row is 20, at 348 against 381 - a move of **33 against a band of 34**, and
46 shorts against a band of 49. Both are inside. The reading that made this
section is gone, and it did not survive the two things that changed under it:
that board is graded on its own four-layer table now, and its noise band was
re-measured from 65 / 56 to 34 / 49.

The board-by-board answers, each against its own band:

1. **`multi_ic` is undecided, not a win.** 33 and 46 are inside 34 and 49.
   `how_much_of_the_pad_price_is_noise` says it more directly: routing the same
   board at 4, 5, 6 and 7 gives 323, 366, 360 and 367 after - **44 violations
   of spread, 47 of shorts** on a knob moving by one unit, which is wider than
   anything the price buys.
2. **`stm32_breakout` does not want it.** 199 to 262 at 20 is 63, outside its
   band of 59, and 50 and 100 are worse still. Only price 5 is inside.
3. **`qfp_fanout` does not want it, by the largest margin here** - 318 to 451 at
   price 5, and no row below 442.
4. **`led_blink` and `plane_board` trade the wrong way.** Both have a band of
   zero on both columns, so every movement on them is signal: `led_blink` turns
   two near misses into one short, and `plane_board` gives up six violations to
   gain one short. Under this project's own ranking - complete first, then
   fewest shorts - that is backwards, and it is why `led_blink` keeps
   `High-Density`.
5. **`shift_driver` is noise.** Six fewer violations against a band of 17, two
   more shorts against a band of 8.

**The variant stays at 20 and this file no longer claims a measurement behind
it.** `Pad Aware` is a point in the variant list, and the list is ranked per
board by `variant_picks_per_board`; what is gone is the separate claim that 20
is where the price *should* sit. Nothing here says it should sit anywhere.

### The pad opening, swept (`pad_zone_margin_cells`)

A pad zone switches off every obstacle within its radius so a route can reach
the pad it is heading for. The radius was the pad's own copper plus a flat
three cells, under a comment reading "generous but safe" - 0.762mm on the
0.254mm grid, wider than the gap between the two pads of an 0402.
`pad_zone_margin_sweep`, after / shorts, re-measured 2026-08-21 on all six
fixtures with each board graded on the fab table its own layer count asks for.
The previous version of this table was three boards measured before either
fixture was repaired, and it said in its own text that a six-board table
elsewhere in this file disagreed with it. This run settles that: the six-board
one is current and the three-board one is gone.

| margin | led_blink | stm32_breakout | multi_ic | shift_driver | plane_board | qfp_fanout |
|---|---|---|---|---|---|---|
| 0 cells | 1 / 1 | 158 / 63, **1 unrouted** | 447 / 174 | 79 / 31 | 30 / 20 | 384 / 205 |
| 1 cell | 2 / 1 | 217 / 95 | 405 / 138 | 73 / 36 | 39 / 16 | 348 / 172 |
| 2 cells (`Tight Pads`) | 2 / 1 | 281 / 148 | 397 / 189 | 71 / 34 | 36 / 19 | 324 / 185 |
| **3 cells (default)** | **2 / 0** | **199 / 99** | **381 / 175** | **65 / 34** | **28 / 13** | **318 / 149** |
| 5 cells | 4 / 1 | 297 / 204 | 388 / 155 | 81 / 54 | 44 / 25 | 350 / 210 |

**The shipped three cells is now the best row on every board, which reverses
what this section used to conclude.** The old text said two cells beat three on
both dense boards and both columns, "all outside the noise bands measured
above". Today two cells is worse than three on all six: `stm32_breakout` by 82
violations, which is outside its band of 59; `led_blink` and `plane_board` have
a band of zero on both columns, so their losses are signal too; the rest are
inside their bands and so are not evidence either way. Nothing prefers two.

`PathFinder Tight Pads` is still a point in the variant list, and the list is
ranked per board. What is gone is this section's separate claim that two cells
is the better opening - and with it the claim that `stm32_breakout` picks
`Tight Pads`. Measured 2026-08-21, no board picks it: `led_blink` takes
`High-Density` at 1 / 0, `stm32_breakout` `Eager` at 179 / 75, `multi_ic`
`Eager Pads` at 371 / 128, `shift_driver` `Eager Light` at 62 / 20,
`plane_board` `Eager Pads Priced Ring` at 10 / 4, `qfp_fanout` `Default` at
318 / 149.

Zero is not the floor: with no margin at all stm32_breakout leaves a connection
unrouted, because a route cannot always reach a pad through the clearance the
grid bloated around it. That part held - it is the one row of the old table
that reproduced.

### A pad under a via, priced separately (`via_foreign_pad_penalty`, default 0)

The blind spot named below is real and closing it does exactly what the theory
says. At the narrower opening, `led_blink`'s via-on-a-pad short disappears the
moment a pad in the keepout costs anything at all. Re-measured 2026-08-21 on
all six fixtures at both openings, after / shorts.

At the shipped opening of three cells:

| price | led_blink | stm32_breakout | multi_ic | shift_driver | plane_board | qfp_fanout |
|---|---|---|---|---|---|---|
| 0 (default) | 2 / 0 | 199 / 99 | 381 / 175 | 65 / 34 | 28 / 13 | 318 / 149 |
| **0.02** | 2 / 0 | 179 / 89 | 400 / 150 | **51 / 23** | **25 / 11** | 293 / 147 |
| 0.05 | 2 / 0 | 196 / 107 | 396 / 185 | 51 / 23 | 25 / 11 | 335 / 168 |
| 0.10 | 2 / 0 | 217 / 126 | 386 / 179 | 52 / 24 | 25 / 11 | 334 / 169 |

At two cells:

| price | led_blink | stm32_breakout | multi_ic | shift_driver | plane_board | qfp_fanout |
|---|---|---|---|---|---|---|
| 0 | 2 / 1 | 281 / 148 | 397 / 189 | 71 / 34 | 36 / 19 | 324 / 185 |
| 0.02 | **1 / 0** | 182 / 81 | 377 / 153 | 54 / 29 | 38 / 17 | 280 / 152 |
| 0.05 | **1 / 0** | 199 / 97 | 378 / 190 | 47 / 22 | 36 / 16 | 313 / 177 |
| 0.10 | **1 / 0** | 210 / 120 | 373 / 151 | 46 / 22 | 38 / 17 | 277 / 139 |

**At the shipped opening a price of 0.02 is a real improvement on two boards
and a loss on none.** `plane_board` has a band of zero on both columns and goes
28 / 13 to 25 / 11, so both are signal. `shift_driver` drops 11 shorts against a
band of 8, which is outside it. Every other board's movement is inside its own
band in one direction or the other, and no board gets worse outside its band.

That is a stronger reading than this section carried before, and it was still
not a reason to ship anything. **The variant was built and ranked on 2026-08-21,
and it does not earn its place.**

A fourteenth point, `PathFinder Priced Pad Landing` - the default router with
this price at 0.02 and nothing else changed - was added to
`default_variant_configs` and ranked against the other thirteen on all six
boards. One board picks it: `qfp_fanout`, at **293 / 147 against `Default`'s
318 / 149**. That is 25 violations and **2 shorts**, against a band of 60 / 46.
Inside it, on both columns. Under this file's own rule - a move inside the band
is the negotiation going differently, not a better setting - that is not an
adoption.

The two boards where the price genuinely helped against the default config
already have better variants than it produces. `plane_board` goes 28 / 13 to
25 / 11 with the price, and picks `Eager Pads Priced Ring` at **10 / 4**.
`shift_driver` goes 65 / 34 to 51 / 23, and picks `Eager Light` at 62 / 20 -
fewer shorts, which is what the ranking sorts on before anything else.

So the variant was reverted rather than kept, and the price stays at zero. The
mechanism is still real and still uncosted; what this run establishes is that
pricing it does not beat what any board already has. Anyone returning to it
should start from a price other than 0.02, because 0.02 has now been ranked.

The one fault that keeps two cells out of the defaults has a name:
`D1 <-> via 'GND': 0.00mm` - a via whose ring lands on a part's pad. Two prices
were measured against it and both lost, and the second one found something
worth writing down: **`foreign_cells_in_via_keepout` counts `net_at` only**,
which is routed copper. A pad's net lives in `pad_net`, because a rip-up clears
`net_map` and a pad is not ripped up. So a via pays for landing its ring on
another net's trace and **nothing for landing it on another net's pad**. That
blind spot is real; counting those cells at the shipped price of 0.25 is not
the fix, because the disc around a via covers many pad cells on a dense board -
stm32_breakout 239 -> 259 and multi_ic 336 -> 392 with 50 more shorts.

Settings that help one board and hurt another are kept as variants rather than
defaults, which is what `--variants` is for: `pad_zone_blocks_foreign_copper`
(Guarded Pads), `via_ring_penalty` (Priced Via Rings) and `foreign_pad_penalty`
(Pad Aware) and `pad_zone_margin_cells` (Tight Pads). Neither is picked by any
board as of 2026-08-21 - `variant_picks_per_board` gives `High-Density`,
`Eager`, `Eager Pads`, `Eager Light`, `Eager Pads Priced Ring` and `Default` -
which is what a list of points looks like when the space has been searched
since they were added, not a reason to delete them. `PathFinder Bare Centre Line` is the router
without the copper reservation, kept as a control.

### The weighted heuristic, swept (`heuristic_weight`, default 1.0)

A* explores widely because its estimate of the remaining distance never
overestimates: that is what makes the path it returns the cheapest one.
Multiplying the estimate makes the search believe the goal is further than it
is, so it follows the most promising direction harder and settles for a path
that may cost up to that factor more. It is the standard way to trade
optimality for speed, and `AutorouteConfig::heuristic_weight` has been there
the whole time at 1.0, unmeasured.

All six fixtures at 1.0, 1.1, 1.25 and 1.5. The router is deterministic at a
fixed weight - the sweep run twice gives identical counts on every board, so
what follows is signal or it is nothing.

| board | 1.0 | 1.1 | 1.25 | 1.5 | band |
|---|---|---|---|---|---|
| led_blink | 2 / 0 | 4 / 2 | 3 / 1 | 3 / 1 | 0 / 0 |
| stm32_breakout | 184 / 97 | 218 / 129 | 167 / 74 | 192 / 111 | 59 / 61 |
| multi_ic | 297 / 193 | 252 / 158 | 233 / 121 | 308 / 195 | 65 / 56 |
| shift_driver | 65 / 34 | 66 / 21 | 69 / 29 | 99 / 25 | 17 / 8 |
| plane_board | 28 / 13 | 30 / 15 | 28 / 11 | 29 / 13 | 0 / 0 |
| qfp_fanout | 309 / 147 | 328 / 168 | 289 / 151 | 360 / 187 | 57 / 44 |

**Re-run 2026-08-28, after a pad started blocking its own rectangle instead of
a disc, and the conclusion is the same for different reasons:**

| board | 1.0 | 1.1 | 1.25 | 1.5 | band |
|---|---|---|---|---|---|
| led_blink | **0 / 0** | 1 / 1 | 0 / 0 | 0 / 0 | 0 / 0 |
| stm32_breakout | 187 / 109 | 215 / 136 | 173 / 92 | 176 / 78 | 64 / 48 |
| multi_ic | **449 / 141** | 445 / 132 | 494 / 147 | 550 / 143 | 35 / 15 |
| shift_driver | **7 / 5** | 34 / 27 | 36 / 22 | 32 / 19 | 26 / 15 |
| plane_board | 26 / 13 | 25 / 13 | 25 / 13 | **19 / 6** | 0 / 0 |
| qfp_fanout | 271 / 150 | 327 / 192 | 265 / 152 | 338 / 195 | 61 / 46 |

Read against the re-measured bands, **1.25 is now a regression rather than a
wash**: `multi_ic` gives up 45 violations against a band of 35 and
`shift_driver` gives up 29 against 26 and 17 shorts against 15. `stm32_breakout`
and `qfp_fanout` move inside their own bands either way, and `plane_board`
gains one violation against a band of zero - a real improvement, and one
violation wide.

**The 31% the old paragraph bought no longer exists either.** Summed over the
six boards: **3.70s at 1.0, 4.22s at 1.25** - the weighted search is *slower*
here - and 3.41s at 1.5, which is 8%. A weight buys speed when the search is
exploring a wide open grid; the rectangular pad obstacle opened that grid up,
and the search now spends its time on paths the weight sends it down rather
than on breadth it no longer has.

**1.5 is the one figure worth looking at again**, and only on `plane_board`:
19 / 6 against 26 / 13 at a band of zero. One board is not a rule, and the same
weight costs `multi_ic` 101 violations, so the default stays 1.0. The rest of
this section is the August reading, kept for its reasoning.

Violations / shorts, and each board's own noise band from
`via_price_sweep::how_much_of_the_price_is_noise` - the same bands the
ratchets carry.

**Read against those bands, 1.25 changes almost nothing.** Its totals look
like a win - 885 violations down to 789 and 504 shorts down to 428 - but board
by board every one of those movements is inside the board's own band except
three:

- multi_ic's shorts, 193 -> 121 against a band of 56: a real improvement.
- plane_board's shorts, 13 -> 11 against a band of zero: a real improvement.
- led_blink, 2 -> 3 violations and **0 -> 1 short**, against a band of zero on
  both: a real regression, on the simplest board in the set.

**What is not noise is the time.** Summed over the six boards, 2.44s at 1.0
against 1.68s at 1.25 - 31% faster - and 0.99s at 1.5. That is the trade the
instrument was built to make, and it makes it.

**The default stays 1.0.** A short is the one fault a user notices without
reading anything, and buying 31% off a run that already finishes in under a
second per board by introducing one on the simplest fixture is the wrong way
round. 1.1 is worse than both on almost every board and 1.5 is worse than 1.25
everywhere but the clock.

What this does *not* say is that the weight is worthless. Two of the three
signals were improvements, both on the boards with the most copper, and the
one regression is on the board with the least. A weight that varies with the
board - or one swept per variant, since each of the eleven is a different cost
model - is a different experiment from this one, and this is the measurement
it would start from.

### A grid cut to the pad pitch, measured and dropped (2026-09-25)

The cell is computed from the rules and the board outline, never from the
parts. `AutorouteConfig::resolve_grid_resolution`
(`crates/cypcb-autoroute/src/lib.rs:426`) takes one trace plus one clearance;
`resolve_adaptive_grid_resolution` (`crates/cypcb-autoroute/src/lib.rs:452`)
doubled that on a board over 80mm and tripled it over 200mm, on the stated
assumption that "larger boards have proportionally wider trace spacing". On
`multi_ic` that is 0.1 + 0.1 = 0.2mm from the 4-layer rules, doubled to 0.4mm
because the board is 100 x 80mm - on a board whose finest pad pitch is 0.5mm.
The assumption is false there.

*Since 2026-12-19 the side of the board does not decide alone.* The cell is
widened only where the grid would also have more than 750,000 cells over all its
layers.
`route` with every variant, shorts / unconnected pins / every violation, the
cell from the side and the cell from the pitch:

| board | from the side | from the pitch |
|---|---|---|
| issue7004 | 0 / 0 / 112 | 0 / 0 / 111 |
| issue16182 | 0 / 0 / 17 | 0 / 0 / 14 |
| issue21746 | 0 / 0 / 58 | 0 / 0 / 50 |
| issue2904 | 3 / 0 / 113 | 0 / 0 / 72 |
| multi_ic | 19 / 4 / 528 | 21 / 0 / 515, in 2.3 times the time |

`multi_ic` makes 800,000 cells and keeps its 0.4mm. The measurements below were
taken on that cell and stand.

**When a trace fits between two pads at all.** With `p` the centre distance of
two pads of different nets, `a` the pad's width across that gap, `w` the trace
width and `c` the clearance, the copper gap is `g = p - a`, and a trace passes
between the pads if and only if

    g = p - a >= w + 2c

That condition has nothing to do with the grid. The grid adds one more: the
trace's centre line must fall on a node inside the corridor of width
`L = g - w - 2c`, which is guaranteed only if `L >= r` for a cell of `r`. And a
free node strictly between the two pads, whatever the router does with it, is
guaranteed only if `p >= 2r`.

Per board, the closest pair of pads on different nets, and what the grid does
to every pair of different nets within two pitches of each other:

| board | pitch p | pad a | gap g | w + 2c | trace fits | winner's r | pairs on adjacent nodes at r | at p/2 |
|---|---|---|---|---|---|---|---|---|
| led_blink | 0.96 | 0.56 | 0.40 | 0.381 | yes | 0.254 | 0 of 3 | - |
| stm32_breakout | 0.50 | 0.30 | 0.20 | 0.381 | **no** | 0.169 | 0 of 91 | 0 |
| multi_ic | 0.50 | 0.30 | 0.20 | 0.300 | **no** | 0.400 | **45 of 151** | 0 |
| shift_driver | 1.90 | 1.00 | 0.90 | 0.381 | yes | 0.254 | 0 of 133 | - |
| plane_board | 0.95 | 0.60 | 0.35 | 0.381 | **no** | 0.254 | 0 of 20 | - |
| qfp_fanout | 0.50 | 0.30 | 0.20 | 0.381 | **no** | 0.254 | 0 of 129 | 0 |

All lengths in mm. No pair of different nets snaps to the same node on any
board at any of these cells. On `multi_ic` at 0.4mm the worst snap of a pad
centre is 0.283mm, more than half the pitch; at 0.25mm it is 0.177mm.

**The sentence that matters is the `no` column.** At a 0.5mm pitch a trace does
not physically fit between two neighbouring pads on any of the three
fine-pitch boards, at any grid. Every short at a QFP pad is therefore a
question of how the trace leaves the pad outward, never of passing between
pads - and that is how the fine-pitch short group should be read.

**The variant.** A flag, off by default, set the cell to
`min(r_adaptive, p_min / 2)`, with `p_min` the smallest centre distance between
pads of two different nets. It only moves `multi_ic` (0.4 -> 0.25) and
`qfp_fanout` (0.254 -> 0.25); `stm32_breakout` already routes below 0.25.
Winners on all six boards with every variant, flag off and on - shorts /
unconnected pins / seconds for the whole variant set:

| board | off | on |
|---|---|---|
| led_blink | 0 / 0 / 0.05 | 0 / 0 / 0.05 |
| stm32_breakout | 25 / 0 / 18.61 | 25 / 0 / 17.52 |
| multi_ic | 43 / 0 / 95.09 | **108 / 0 / 203.88** |
| shift_driver | 0 / 0 / 10.66 | 0 / 0 / 10.83 |
| plane_board | 0 / 0 / 1.21 | 0 / 0 / 1.23 |
| qfp_fanout | 34 / 0 / 12.07 | **45 / 0 / 11.97** |

The two boards the flag touches both get worse, and nothing gets better. The
winner on `multi_ic` changes from `PathFinder Clearance Priced` to
`PathFinder Bare Centre Line`.

**The pair it was meant to enable.** The pad wall refuses a foreign pad's
cells to the routing net. On `multi_ic`, with the wall:

| cell | winner | shorts | unconnected pins | seconds |
|---|---|---|---|---|
| 0.4mm, no wall (shipped) | `PathFinder Clearance Priced` | 43 | 0 | 95.09 |
| 0.4mm, wall | `PathFinder High-Density` | 34 | 3 | 484.13 |
| 0.25mm, wall | `PathFinder Eager Pads Priced Ring` | 28 | 26 | 273.04 |

Both cut shorts and both leave pins unconnected on a board that ships with
none, so the pair is dropped with the flag.

**What this does not explain** is why a finer grid is worse at all. More nodes
should be more room, not less. That is the open question this leaves, and the
measurement it would start from.

Measured with a throwaway probe and a flag that were both reverted; neither
is in the tree.

### Constants counted in cells, measured and left alone (2026-09-25)

The section above ends on an open question: at a 0.25mm cell `multi_ic` ends
at 108 shorts against 43 at 0.4mm, although a finer grid is more room. One
candidate is every quantity the router states in cells instead of nm, because
such a quantity shrinks physically with the cell. This is the inventory of
those quantities and the measurement of whether they carry the loss.

**Inventory.** On `multi_ic`, at the shipped 0.4mm cell, at 0.267mm and at the
0.25mm cell of the pitch flag, with paths under `crates/cypcb-autoroute/src/`:

| quantity | source | unit | 0.4 | 0.267 | 0.25 |
|---|---|---|---|---|---|
| pad zone margin, default | `orchestrator.rs:738` | 3 cells | 1.200mm | 0.801mm | 0.750mm |
| pad zone margin, one variant | `variant.rs:377` | 2 cells | 0.800mm | 0.534mm | 0.500mm |
| improved A* zone clearance | `astar_improved.rs:723` | 3 cells | 1.200mm | 0.801mm | 0.750mm |
| step cost | `cost.rs:125` | 1 per cell | 2.50 per mm | 3.75 per mm | 4.00 per mm |
| via cost `V` | `presets/mod.rs:387` | per via | 0.400·V mm of trace | 0.267·V mm | 0.250·V mm |
| `pad_layer_change_penalty` `P` | `pathfinder_v2.rs:1398` | per event | 0.400·P mm of trace | 0.267·P mm | 0.250·P mm |
| `foreign_pad_penalty` | `pathfinder_v2.rs:1324` | per cell entered | same ratio to a step | same | same |
| via crowding | `pathfinder_v2.rs:1409-1414` | per foreign cell in the keepout | x1.00 against trace | x1.50 | x1.60 |

That makes three classes:

1. Fixed cell counts, which shrink with the cell: both pad zone margins and
   the improved A* zone clearance.
2. Event costs without a unit. A step costs 1 per cell, so a via or a layer
   change at a pad buys less trace as the cell shrinks.
3. Via crowding. It counts foreign cells in an area, so it grows with `1/r²`
   while trace cost grows with `1/r`.

Everything else that reads as a length is computed from nm with a ceil and
only rounds: the keepout (`grid.rs:228`), the pad radius
(`orchestrator.rs:744`), the clearance field (`clearance_field.rs:215`, `281`)
and the via radius (`pathfinder_v2.rs:667`). `stagnation_limit` and
`MAX_PATHFINDER_ITERATIONS` count iterations, not lengths.

**The experiment.** The pitch flag from the section above sets the cell on
`multi_ic` to 0.25mm. Each class was then rescaled by `k = r_adaptive / r` to
its physical size or price at 0.4mm, `k = 1.6`:

- A: pad zone margins times `k`, rounded (3 to 5 cells, 2 to 3).
- B: `via_cost_multiplier` and `pad_layer_change_penalty` times `k`.
- C: the three via crowding penalties divided by `k`.

Winners on `multi_ic`:

| run | winner | shorts | DRC | unconnected pins | seconds |
|---|---|---|---|---|---|
| 0.25mm, nothing rescaled | `PathFinder Bare Centre Line` | 108 | 492 | 0 | 204.99 |
| A | `PathFinder Guarded Pads` | 69 | 604 | 0 | 139.85 |
| B | `PathFinder Bare Centre Line` | 118 | 470 | 0 | 173.83 |
| C | `PathFinder Pad Aware` | 142 | 559 | 0 | 184.11 |
| A + B + C | `PathFinder Guarded Pads` | 77 | 597 | 0 | 141.81 |

No run returns to 43. Only A helps on its own; B and C each make the winner
worse. Without rescaling, `PathFinder Clearance Priced` and
`PathFinder Guarded Pads` reach 65 shorts each, but with one unconnected pin
each, so the ranking places both below the 108 of a fully connected variant.

**The fix it suggested, measured and rejected.** A is the only class that
helps, so the margin was measured as a length at the shipped grids: three
cells of 0.254mm, 0.762mm, rounded up to whole cells at each resolution. That
is 2 cells (0.8mm) at 0.4mm and 3 cells at 0.254mm. Winners on all six boards,
shorts with the margin in cells and with the margin in nm:

| board | winner, cells | shorts | winner, nm | shorts |
|---|---|---|---|---|
| led_blink | `PathFinder Guarded Pads` | 0 | `PathFinder Guarded Pads` | 0 |
| stm32_breakout | `PathFinder High-Density Vias Kept Off Traces` | 25 | `PathFinder High-Density` | **49** |
| multi_ic | `PathFinder Clearance Priced` | 43 | `PathFinder Eager` | **53** |
| shift_driver | `PathFinder Clearance Priced` | 0 | `PathFinder High-Density Vias Kept Off Traces` | 0 |
| plane_board | `PathFinder Pad Aware` | 0 | `PathFinder Pad Aware` | 0 |
| qfp_fanout | `PathFinder Vias Kept Off Traces` | 34 | `PathFinder Vias Kept Off Traces` | 34 |

Two winners get worse and none gets better, so the margin stays in cells.

**Reading.** The margin in cells acts as a parameter tuned to the grid it was
tuned on, the 0.254mm grid its doc comment names. It is not a defect at the
shipped grids. Nor do these classes explain the finer-grid loss: with all
three rescaled, `multi_ic` ends at 77 shorts, not 43.

**Not checked.**

- The ring and stack penalties in `congestion.rs` are not in the inventory.
- Two variants on `multi_ic` resolve the adaptive cell to 0.267mm instead of
  0.4mm, so for them `k = 1.067`. Which two was not checked.

Measured with a throwaway probe that was reverted; it is not in the tree.

## Rip-up and reroute, read out of the primary paper

This lived in `docs/ROUTING-CANON.md` as R-12 until 2026-09-12 and does not
belong there. The canon states conditions a **board** has to meet; this states
three places where **this router** departs from the algorithm it is named after.
It fails the canon's own first entry condition, which asks that every quantity a
rule compares be in the world or derivable from it: two of these three compare
our code with a paper.

*And it should not become a check.* Asked which of the checkable rules to write
first, the answer for this one was to write none of it: its three conditions -
a constant net order, the shape of the cost against the paper's equation, the
subset re-routed rather than everything - are three separate measurements on
code, two of them already taken, and not one check on a board. Implementing it
would add a registry entry that can never fire on any board and say nothing the
three measurements do not already say.

A negotiated-congestion router tears at the granularity its data structure can
restore, and every departure from the published algorithm is named as a
departure and measured.

**What PathFinder specifies.** Source: L. McMurchie and C. Ebeling, *PathFinder:
A Negotiation-Based Performance-Driven Router for FPGAs*, ACM/SIGDA FPGA 1995,
read in full 2026-09-11.

*Granularity.* "Only one net is ripped up at a time, but every net is ripped up
and rerouted on every iteration, even if the net does not pass through a
congested area." The reason is negotiation rather than economy: "In this way
nets passing through uncongested areas can be diverted to make room for other
nets currently in congested regions." The paper also fixes the order: "Nets are
ripped up and rerouted in the same order every [iteration]."

*The cost.* `c_n = (b_n + h_n) * p_n` (equation 1): `b_n` the base cost of node
`n`, set in the paper to its intrinsic delay `d_n`; `h_n` "related to the
history of congestion on `n` during previous iterations"; `p_n` "related to the
number of other signals presently using `n`". Update rule, in the paper's
words: "Each iteration that node C is shared, `h_n` is increased slightly", and
"The effect of `h_n` is to permanently increase the cost of using congested
nodes so that routes through other nodes are attempted."

*The loop, as written.* Rip up routing tree `RT_i` [3]; `RT_i <- s_i` [4]; loop
until all sinks are found [5]; "Initialize priority queue PQ to `RT_i` at cost
0" [6]; on finding a sink, backtrace and add every node of the path to `RT_i`
[13]-[16].

*Multi-terminal nets.* "this updated `RT_i` is the source for the search for the
next sink (step 6). In this way, all locations on routes to previously-found
sinks are used as potential sources for routes to subsequent sinks. This is
similar to Prim's algorithm for determining a minimum spanning tree over an
undirected graph. This algorithm for constructing the routing tree is identical
to an algorithm suggested by [Takahashi80]."

*The order sinks are visited is not a requirement.* In the base algorithm the
next sink is whichever the wave reaches first - "A breadth-first search for the
closest sink `t_ij` is performed" - so the order is emergent, not chosen. The
timing variant does choose it: sinks are routed in decreasing slack-ratio order
and the queue is seeded at `A_ij * d_j`, which the paper introduces to hold the
critical path rather than to make routing succeed. A project ordering its pads
by a greedy nearest-neighbour spanning tree on Manhattan distance is therefore
choosing a performance heuristic, not violating the algorithm - but it is also
precomputing an order that the published form derives from the search itself.

*Timing variant, for completeness.* `C_n = A_ij * d_n + (1 - A_ij) * c_n`
(equation 2), slack ratio `A_ij = D_ij / D_max`. Theorem 1: if `h_n <= d_n` for
all nodes, no routed path exceeds `D_max`.

**What VPR does differently.** Source: Verilog-to-Routing documentation,
command-line options page, read 2026-09-11 - the page carries no version
string, which is recorded here because it limits what can be claimed from it.
VPR exposes `--min_incremental_reroute_fanout`, default 16: "Incrementally
re-route nets with fanout above the specified threshold. This attempts to reuse
the legal (i.e. non-congested) parts of the routing tree for high fanout nets,
with the aim of reducing router execution time." Partial tearing therefore
exists in practice and its unit is a pruned branch of the routing tree.

**Re-routing only the congested nets is published, in PathFinder itself.**
`crates/cypcb-autoroute/src/pathfinder_v2.rs` calls it the VPR optimisation.
The base algorithm re-routes every net, but section 3.5 of the same paper,
"Enhancements", names the subset as a speed-up: "Another enhancement is to
route only the signals involved in congested nodes", and reports "To date we
have not seen any cases where routing only congested nodes resulted in a
lower-quality route. In our experience the number of iterations increases, but
the total running time decreases." (read 2026-09-24). The VTR documentation read
here does not state the rule. The comments in `pathfinder_v2.rs` cite section
3.5 of McMurchie and Ebeling.

**Where `pathfinder_v2.rs` departs from the paper.** Read against the text
above on 2026-09-24, at `a38aee22`. The paper gives no numbers for its
schedule: `p_n` is "gradually increased", `h_n` "increased slightly".

| # | The paper | `pathfinder_v2.rs` | Where |
|---|---|---|---|
| 1 | `c_n = (b_n + h_n) * p_n`: history is added to the base cost, and the sum is multiplied by the sharing term. | `base + (1 + h) * (1 + overuse) - 1 + ring_penalty * rings`: history and sharing multiply each other and are added to the base, so a long detour and a shared cell trade at a fixed rate. | `congestion.rs:214-228`, `pathfinder_v2.rs:1256-1257` |
| 2 | `p_n` is "related to the number of other signals presently using n". In iteration 1 it is one, "thus no penalty is imposed for the use of n regardless of how many signals occupy n". | The sharing term is `occupancy - capacity` with the routing net ripped up. A cell one other net holds reads 0, so the first net to share it pays nothing for sharing. | `congestion.rs:222-227` |
| 3 | In later iterations "this penalty is gradually increased, depending on how many signals share n". | No present factor. The sharing term is the same in every iteration; the module comment names a `present_factor` the code does not have. | `congestion.rs:11`, `:227` |
| 4 | "Each iteration that node C is shared, `h_n` is increased slightly." | Each overused cell gains `0.5 + 0.1 * (i - 1)` in iteration `i`, so the step itself grows. | `pathfinder_v2.rs:563-564`, `:891-892` |
| 5 | Any node can be shared; the cost decides who leaves. The paper contrasts this with Nair, "which assigns a cost of infinity to resources whose capacity is exceeded". | Another net's cell is refused outright, as in Nair. It can be shared in three places only: inside a pad zone when `pad_zone_blocks_foreign_copper` is off, on a halo cell when the halo yields, and on a via ring, whose cells are counted in the occupancy. | `pathfinder_v2.rs:1238-1254`, `:1479-1496`, `:794-801` |
| 6 | "While shared resources exist"; "The global router completes when no more shared resources exist." No cap. | Stops at 50 iterations, or after `stagnation_limit` (3) iterations with no new lowest overuse. | `pathfinder_v2.rs:52`, `:574`, `:611-622` |
| 7 | Every net, every iteration; section 3.5 allows only the nets in congested nodes. | Only the nets through an overused cell. This is section 3.5. | `pathfinder_v2.rs:626` |
| 8 | "Nets are ripped up and rerouted in the same order every" iteration. | The same `order` every iteration. Agrees. | `pathfinder_v2.rs:596-599` |

**Moving the schedule towards the paper does not settle the boards.** Measured
2026-09-24 on the variant winners of the six fixtures, flag off and on, one
change at a time. No run converges under any of them.

| change | shorts, flag off: stm32 / multi_ic / qfp | shorts, flag on: stm32 / multi_ic / qfp | unrouted pins, multi_ic off / on | verdict |
|---|---|---|---|---|
| none | 28 / 65 / 91 | 30 / 47 / 46 | 4 / 5 | - |
| no stagnation break, cap 50 (the three winners' configurations) | 29 / 36 / 102 | not run | 4 / - | worse on two; 3.6x to 5.5x the time |
| history step fixed at 0.5 | 27 / 47 / 63 | 38 / 51 / 42 | 4 / 5 | worse on two, flag on |
| history step fixed at 1.0 | 62 / 47 / 53 | 32 / 68 / 76 | 4 / 4 | worse on four |
| history step fixed at 0.25 | 31 / 57 / 67 | 16 / 64 / 67 | 4 / 5 | worse on three; plane_board 0 -> 1 |

The sharing term was measured on the three winners' configurations, flag off,
counting the routing net in the occupancy as the paper does: a constant factor,
and factors from 0.5 rising 1.5x and 2x per iteration. Every setting left
`multi_ic` with 5 unrouted pins against 4, so none went on to the six boards.
In every run the overuse curve stops falling between the fifth and eighth
iteration and oscillates - on `stm32_breakout` 1175, 1015, 914, 978, 846, 860,
720, 642, 645, 615, 624, 712, 702 - so the schedule moves where it stops, not
whether it ends. Row 5 of the table above, another net's cell as a hard
obstacle, leaves little of the board to negotiate over. Measured next.

**Making another net's routed copper a price instead of a wall makes every
board worse.** Measured 2026-09-25 behind a switch that was then removed. Any
cell holding nothing but another net's trace or halo could be taken at the
paper's `(b + h) * p`, with `p = 1 + present * occupancy` so the net that would
make a cell shared pays, `present` 0 in the first iteration and 0.5 rising 1.5x
per iteration after it; pads, keepouts and obstacles stayed walls. Variant
winners, shorts and unrouted pins:

| board | flag off, walls | flag off, priced | flag on, walls | flag on, priced |
|---|---|---|---|---|
| led_blink | 0 / 0 | 0 / 0 | 0 / 0 | 0 / 0 |
| stm32_breakout | 28 / 0 | 78 / 0 | 30 / 0 | 57 / 0 |
| multi_ic | 65 / 4 | 119 / 3 | 47 / 5 | 117 / 5 |
| shift_driver | 0 / 0 | 33 / 0 | 0 / 0 | 32 / 0 |
| plane_board | 0 / 0 | 7 / 0 | 0 / 0 | 9 / 0 |
| qfp_fanout | 91 / 0 | 123 / 0 | 46 / 0 | 117 / 0 |

On the three winners' own configurations, flag off, the overused set falls
faster than with walls - `stm32_breakout` 1321, 424, 305, 271, 264, 241, then
296, 338, 313 and the stagnation break - but never reaches zero, and a shared
trace cell is a short where a shared ring cell was not: shorts 105, 223 and 119
against 28, 91 and 65. A growth of 2x per iteration gives 98, 153 and 103.
Without the stagnation break `stm32_breakout` freezes at 282 overused cells
from the sixteenth iteration and `qfp_fanout` climbs to 4160 before the run was
killed near the fortieth. The walls are not what keeps this loop from
converging, and the next step is the QFP escape, not the cost.

**A fixed straight escape out of every fine-pitch QFP pad moves the shorts
instead of removing them.** Measured 2026-09-25 behind a switch that was then
removed. A footprint was taken as four rows when its surface pads stand on four
sides - pads long along x at the largest |x|, pads long along y at the largest
|y|, at least two per side - which picked out the LQFP-48, LQFP-64, LQFP-100 and
QFN-24 on the six boards and nothing else, with no footprint name read. A pad got
an escape when the bare gap to its row neighbour, 0.2mm on all four, was
narrower than a trace and two clearances (0.381mm, 0.3mm on `multi_ic`): no
trace passes between such pads, so every route leaves straight out. The escape
ran from the pad centre to its outer edge plus one clearance and half a trace,
the first point where a trace can turn along the row clear of the next pad; it
was reserved before the first net routed, and the search started and ended at
its far end. Variant winners, shorts flag off / flag on, unrouted pins where
they moved:

| variant | stm32_breakout | multi_ic | qfp_fanout |
|---|---|---|---|
| no escape | 28 / 30 | 65 / 47, pins 4 / 5 | 91 / 46 |
| 1: straight out | 38 / 44 | 87 / 66 | 85 / 64 |
| 1b: every second escape one via and one clearance longer | 30 / 23 | 89 / 88, pins 4 / 4 | 76 / 47 |
| 1c: 1b, no pad zone round an escaped pad | 58 / 44 | 53 / 32, pins 5 / 5 | 135 / 109 |
| 1d: 1b, another net's escape closed inside a pad zone | 38 / 21 | 50 / 49, pins 5 / 5 | 67 / 51 |

`led_blink`, `shift_driver` and `plane_board` kept zero shorts in every variant.
Variant 1b lengthens an escape only when two pitches less a trace hold a via
and two clearances (0.873mm against 0.808mm). On `stm32_breakout`, flag off,
the shorts are all born in the raw search (30, 30, 28 through raw, smoothed and
final without the escape, 38, 38, 38 with it), and variant 1 trades trace on a
U1 pad 11 to 7 for via involved 16 to 24 and trace on trace 3 to 7: the escape
ends stand in one line at 0.5mm, where neither a via nor a turn fits between
neighbours. On `multi_ic` variant 1b leaves U1's pads at 30 shorts and takes
trace on trace from 22 to 37, and one of them (41.8, 39.4) is PA12 routed along
PA11's escape inside PA12's own pad zone: `pad_zone_open` opens another net's
copper to the net whose pad the zone surrounds. That opening is examined next,
before any escape.

**Walling another net's pad inside a pad zone was measured a second time and
still costs more than it buys.** Measured 2026-09-25 and reverted.
`pad_zone_open` opens every cell of a net's pad zone to that net, whoever owns
the copper there. The zone reaches the pad's larger half size plus three cells,
six cells or 1.52mm round an LQFP pad on the 0.254mm grid, so it covers the
neighbouring pads at 0.5mm pitch. A probe took the final shorts of each flag-off
winner and split them by what met and by whether the short lies inside a pad
zone of the trace's own net:

| short | stm32_breakout | multi_ic | qfp_fanout |
|---|---|---|---|
| pad on trace, in zone | 11 | 32 | 17 |
| trace on trace, in zone | 3 | 21 | 9 |
| trace on via, in zone | 1 | 0 | 2 |
| trace on via, outside | 12 | 0 | 55 |
| other, outside | 1 | 12 | 8 |
| total | 28 | 65 | 91 |

The zones in this split are not the router's. The probe placed them on a
0.254mm grid on every board but `multi_ic`, where it used 0.2mm; the router's
grid is 0.169mm on `stm32_breakout`, 0.254mm on `qfp_fanout` and 0.4mm on
`multi_ic`. The in-zone and outside columns therefore hold only for
`qfp_fanout`. The kind of each short does not depend on the grid. The split
was measured again on the router's own zones, below.

The pad in every in-zone pad-on-trace short belongs to another net, so the rule
tried was the narrow one: inside a net's pad zone, a cell whose `pad_owner` is
another net stays a wall; another net's trace stays open, since a trace can
still move in negotiation and a pad cannot. Variant winners, shorts flag off /
flag on, unrouted pins where they moved, seconds for all variants:

| | stm32_breakout | multi_ic | qfp_fanout |
|---|---|---|---|
| zone open to all copper | 28 / 30, 14.9 / 17.1 s | 65 / 47, pins 4 / 5, 51.2 / 63.8 s | 91 / 46, 8.9 / 10.2 s |
| another net's pad walled | 65 / 63, pins 5 / 0, 39.8 / 39.3 s | 30 / 20, pins 9 / 8, 1 split, 62.1 / 72.7 s | 186 / 144, 10.3 / 9.5 s |

`led_blink`, `shift_driver` and `plane_board` kept zero shorts and zero unrouted
pins either way. `multi_ic` loses more than half its shorts and pays for it
with unrouted pins; `stm32_breakout` and `qfp_fanout` more than double theirs.
This is the wall 72bc62c2
measured on 2026-08-07, 937 commits earlier, when `stm32_breakout` lost
six connections and `multi_ic` went from 336 to 451 violations; the comment on
the foreign-pad price in `pathfinder_v2.rs` records that run. The same rule
measured twice points the same way, and the price stays. What the probe adds is
where the rest of the shorts are: outside any pad zone the largest group is a
trace on a via, 55 of 91 on `qfp_fanout` and 12 of 28 on `stm32_breakout`.

**A via on another net's trace is placed by A\*, on copper the grid already
knows, at a price and not a wall.** Measured 2026-09-25, no change kept. A log
on each connection recorded who placed every via, in which PathFinder iteration
and order, and which other nets owned grid cells around it at that moment. The
winners' final trace-on-via shorts, zone or not, were 13 of 28 on
`stm32_breakout` and 57 of 91 on `qfp_fanout`:

| trace-on-via short | stm32_breakout | qfp_fanout |
|---|---|---|
| via placed by an A\* layer change | 13 | 57 |
| via placed by `optimize_vias` | 0 | 0 |
| short already in the raw route / made by the smoother | 13 / 0 | 56 / 1 |
| trace laid first / via laid first | 8 / 5 | 32 / 25 |
| grid knew the other net within the via's copper radius | 13 | 54 |

No search in either log stepped on a cell another net owned. A layer change
checks that the centre cell is free and that the barrel fits; the rest of the
via's copper disc is only priced, by `foreign_cells_in_via_keepout` at
`via_foreign_copper_penalty`, 0.25 a cell, the same for a cell whose copper
touches the via as for one in the clearance ring round it. That is the cause.
Where the via came first, the ring reservation skipped the cells the other
trace owned, since `mark_route_footprint` never takes another net's cell; the
trace was ripped up and came back to the same place. That is the same cause
seen one iteration later, not a second one. The ring in grid cells is not too
small: the winning High-Density variant routes on a 0.169mm grid, and the via
radius the router models, drill / 2 plus the annular ring, and the radius it places, the drill,
both round up to two cells of copper and three of clearance. A run with the
placed radius gave the same six winners and the same shorts.

A price for the touching cells was then swept: a cell of another net's trace
whose centre lies nearer the via than drill plus half the minimum trace width,
charged on top of the 0.25. Winner shorts, unrouted pins where they moved, and
the trace-on-via shorts left on the two boards:

| touching price | stm32_breakout | multi_ic | qfp_fanout | trace on via, stm32 / qfp |
|---|---|---|---|---|
| none | 28 | 65, pins 4 | 91 | 13 / 57 |
| 2 | 30 | 64, pins 4 | 56 | 2 / 9 |
| 5 | 56 | 71, pins 5 | 58 | 1 / 10 |
| 20 | 42 | 69, pins 5 | 40 | 3 / 12 |
| 1000 | 25 | 86, pins 4 | 34 | 4 / 1 |

`led_blink`, `shift_driver` and `plane_board` kept zero shorts and zero unrouted
pins at every price. Any price clears most of the group it aims at, and the
shorts move to other kinds. No single price is better on every board, so the
default stays; the price of 2 wins `qfp_fanout` and 1000 wins `stm32_breakout`
and `qfp_fanout`, which makes them candidates for variants of their own.

**Two of those prices are now variants, and the board picks them.** Measured
2026-09-25. `via_touching_trace_penalty` carries the touching price as a
setting, zero by default. Three candidates were added to the thirteen variants
and measured on all six fixtures: High-Density priced at 2, High-Density
priced at 1000 and Default priced at 1000. The price of 2 won no board and was
taken out again. Winners, shorts, before and after:

| board | 13 variants | 15 variants |
|---|---|---|
| led_blink | Guarded Pads, 0 | Guarded Pads, 0 |
| stm32_breakout | High-Density, 28 | High-Density Vias Kept Off Traces, 25 |
| multi_ic | Low-Via, 65, pins 4 | Low-Via, 65, pins 4 |
| shift_driver | Clearance Priced, 0 | Clearance Priced, 0 |
| plane_board | Pad Aware, 0 | Pad Aware, 0 |
| qfp_fanout | High-Density, 91 | Vias Kept Off Traces, 34 |

No winner is worse, which the ranking guarantees and the table confirms, and
each new variant wins one board. Choosing a variant took 87.5 s summed over
the six boards with thirteen and 104.7 s with fifteen, one run each on a
release build.

The same probe put three switches measured and refused earlier onto all fifteen
variants, to ask whether any would win a board as a variant of its own. Winner
with the switch on, shorts and unrouted pins, against the fifteen above:

| switch | stm32_breakout | multi_ic | qfp_fanout | the other three |
|---|---|---|---|---|
| another net's pad walled in a pad zone | 85, pins 2 | 30, pins 9, 1 split | 168 | 0 shorts each |
| soft sharing of another net's trace | 78 | 119, pins 3 | 123 | led 0, shift 33, plane 7 |
| fixed escape out of fine-pitch pads | not measured | not measured | not measured | |

The wall wins nothing on shorts; on `led_blink`, `shift_driver` and
`plane_board` it ties at zero shorts and the ranking would decide on the
composite, which the probe did not print. Soft sharing leaves `multi_ic` one
unrouted pin fewer, 3 against 4, and since the ranking counts incomplete
connections before shorts it would win that board with 119 shorts against 65.
That is a trade to decide, not a win, and neither switch was added. The escape
was not measured: it would take restoring an 832-line change across five
files.

**Where the winners' shorts are now: in the trace's own pad zone, on another
net's pad, and already in the raw route.** Measured 2026-09-25 on the fifteen
variants, flag off, no change kept. A probe replayed each winner with a dump
of the grid at the end of the PathFinder loop - every net's trace, ring and
hole cells, its pad zones and the owner of every pad cell - and the replay gave
the same routes on all three boards. Each final short was matched one to one
against the raw route and the smoothed one by kind and net pair within 1mm.
Zones and cells are the router's own, at the resolutions above.

| short | stm32_breakout | multi_ic | qfp_fanout |
|---|---|---|---|
| trace on pad, in the trace net's own pad zone | 14 | 30 | 19 |
| trace on pad, outside | 0 | 0 | 0 |
| trace on trace | 5 | 6 | 8 |
| trace on via | 4 | 1 | 1 |
| pad on via | 1 | 4 | 4 |
| via on via | 1 | 2 | 2 |
| total | 25 | 43 | 34 |

Of the 102 shorts, 100 are already in the raw A\* route, 2 are made by the
smoother, both trace on pad, one on `multi_ic` and one on `qfp_fanout`, and
none by `optimize_vias`. Pad zones cover 8.5% of the cells on `stm32_breakout`,
15.7% on `multi_ic` and 29.2% on `qfp_fanout`, and all 63 trace-on-pad shorts
lie in one. The loop ends with both nets of a short on the same cell or a
neighbour, same layer, for 20 of 25, 39 of 43 and 34 of 34. For trace on pad
that count moves with the distance allowed: 6 / 9 / 12 on `stm32_breakout`,
20 / 26 / 29 on `multi_ic` and 17 / 19 / 19 on `qfp_fanout` at zero, one and
two cells. On `stm32_breakout` two of the pads have no pad owner in the grid.
Kind and stage are the same with a match distance of 0.3mm and of 2mm.

Against the split above, trace on via fell from 13 / 0 / 57 to 4 / 1 / 1,
which is the two variants that keep vias off traces. Trace on pad did not
fall: 14 / 30 / 19 now. On `multi_ic` the THT pad model and the winner changed
in the same step, so what each did cannot be separated. The largest group
left is trace on pad in the trace net's own zone on `multi_ic`, 30 of its 43
shorts: 29 come out of the raw search and 26 lie on a cell where the loop
ends with one net's pad and the other net's trace.


**Decomposition: the multi-sink wave is the standard, and behind
`stop_at_own_copper` it is what this project does.** PathFinder seeds the
frontier with the whole partial tree at cost 0 (step [6]); with the flag on,
`pathfinder_loop` seeds connection `k` with every cell its net already owns and
searches to the one pad the connection adds (`astar_grid_from` in
`crates/cypcb-autoroute/src/astar_grid.rs`). Checkable condition, met on
2026-09-23: the first expansion frontier of connection `k` contains every cell
the net already owns, not one cell. The half-step it replaced ended on the net's
own copper but kept a start pad, and turned the search round to start from the
new one. That swap was blamed for `led_blink` going from zero shorts to one, and
the blame was wrong: the seeded frontier has no swap and `led_blink` still goes
zero to one. The short was a via pair removed after routing. `optimize_vias`
was called with an empty list of other nets' segments, so its check that a
direct segment is clear of foreign copper checked nothing, and a path that
starts on the tree's bottom layer at a via gave it a pair that spans two paths.
Removing the pair also cut the second path off the net, which no rule reports.
Since 2026-09-23 the optimizer reads other nets' segments and vias out of what
it is given, and the board's pads, drawn traces and keepouts through
`BoardObstacles` (`crates/cypcb-autoroute/src/via_optimizer.rs`). It measures
edge to edge and keeps a via that another branch of the net leaves from. The
flag now takes `led_blink` 0 to 0 shorts with the optimizer on.

**Three departures this project has, stated as conditions.**

1. *Net order: met.* `order_nets`
   (`crates/cypcb-autoroute/src/orchestrator.rs:192-216`) sorts net indices with
   a stable `sort_by` on two keys - power nets last, then Manhattan span
   ascending - and `pathfinder_loop` receives that `Vec<usize>` once and reuses
   the same slice every iteration. No map iteration takes part. Condition: the
   order a run starts with is the order every iteration uses.
2. *Every net every iteration: not met, and this is the departure.*
   `nets_needing_reroute` (`crates/cypcb-autoroute/src/pathfinder_v2.rs:1399`,
   called at `:596`) keeps only the nets touching an overused cell, so a subset
   is re-routed each iteration where the paper re-routes all of them and gives
   the reason - a net in clear space can be diverted to make room for one that
   is stuck. Condition: the departure is measured against the paper's form on
   the benchmark set, or it is named in the code as this project's own choice
   rather than as somebody else's optimisation.
3. *Cost shape: multiplicative inside, additive outside.* `congestion_cost`
   (`crates/cypcb-autoroute/src/congestion.rs:214-228`) returns
   `(1.0 + history) * (1.0 + overuse) - 1.0 + ring_penalty * ring`, which is the
   shape of equation (1) with the base normalised to 1: history multiplies
   present overuse. But the value enters the total additively - the successor
   cost in `find_path_congestion_augmented` is base plus congestion plus
   crowding plus pad crossing plus stacking - so the node's own base cost is
   never scaled by present congestion, which equation (1) does scale. Condition:
   a sweep that compares the additive form against `(b + h) * p` on the
   benchmark set, or the difference stands recorded here and unmeasured.

**The dependency question, and why it does not appear in the literature.** In
PathFinder it cannot arise: step [3] erases the entire routing tree of the net
before its sinks are re-routed, so no connection outlives the one it grew from.
In VPR's incremental reroute it is answered structurally rather than by a rule -
a net's routing is a tree rooted at the source, so pruning an illegal branch
leaves every surviving node with its path to the root. Nothing read here states
a rule for the case where connection `k` ends on connection `j`'s copper,
because in both published designs that relation is the tree edge itself.
Searches on 2026-09-11 that returned no such rule: rip-up of a connection
another connection terminates on; partial rip-up semantics for a net routed as
independent two-pin connections.

**In this repo:** tearing is net-wide -
`crates/cypcb-autoroute/src/pathfinder_v2.rs:610-623` clears the net's cells,
rings and holes, drops `routed_paths` for that net and rebuilds its spanning
tree - and that is the only tearing with defined semantics here, because
`routed_paths` is `HashMap<u32, Vec<Vec<GridNode>>>`
(`crates/cypcb-autoroute/src/pathfinder_v2.rs:288`): a flat list of paths with
no parent relation to prune. The prerequisite for partial tearing is not a
dependency field but the rooted tree the published routers keep.

## Verification

Every number above comes from one of these. All are `--ignored` diagnostics
except the gate.

```sh
# The gate: routes all three fixtures, holds both columns. Prints "after".
cargo test --release -p cypcb-autoroute --test benchmark_validation -- --ignored

# Before, after and introduced per fixture, with the kinds behind each
cargo test --release -p cypcb-autoroute --test drc_report -- --ignored --nocapture

# The via price, and how much of it is noise
cargo test --release -p cypcb-autoroute --test via_price_sweep -- --ignored --nocapture

# Trajectory per iteration, and whether overuse tracks violations
cargo test --release -p cypcb-autoroute --test where_the_band_comes_from -- --ignored --nocapture

# What a finer grid costs
cargo test --release -p cypcb-autoroute --test resolution_sweep -- --ignored --nocapture

# What a foreign pad should cost, and how much of that price is noise
cargo test --release -p cypcb-autoroute --test pad_price_sweep -- --ignored --nocapture

# How wide the opening around a pad should be
cargo test --release -p cypcb-autoroute --test pad_zone_margin_sweep -- --ignored --nocapture

# Which variant each board picks
cargo test --release -p cypcb-autoroute --test variant_picks_per_board -- --ignored --nocapture

# What a weighted heuristic buys, and what it costs
cargo test --release -p cypcb-autoroute --test heuristic_weight_sweep -- --ignored --nocapture

# Every violation of every routed fixture, with coordinates
cargo test --release -p cypcb-autoroute --test drc_report -- --ignored --nocapture
```

Last verified: 2026-08-21, for the two tables `drc_report` and
`what_a_stacked_hole_should_cost` feed. The rest of this file carries its own
dates; where a section does not, it has not been re-measured since 2026-08-09.
