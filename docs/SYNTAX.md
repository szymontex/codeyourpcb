# CodeYourPCB DSL Syntax Reference

This document describes the syntax of the CodeYourPCB domain-specific language (DSL).

## Table of Contents

1. [Version Declaration](#version-declaration)
2. [Board Definition](#board-definition)
3. [Board Outline](#board-outline)
4. [Component Definition](#component-definition)
5. [Net Definition](#net-definition)
6. [Zone Definition](#zone-definition)
7. [Trace Definition](#trace-definition)
8. [Custom Footprint Definition](#custom-footprint-definition)
9. [Modules and Interfaces](#modules-and-interfaces)
10. [Assertions](#assertions)
11. [Accepting a finding](#accepting-a-finding)
12. [Imports](#imports)
13. [Comments](#comments)
14. [Units](#units)

## Version Declaration

Every `.cypcb` file should start with a version declaration:

```
version 1
```

This specifies the DSL version and enables future syntax evolution.

## Board Definition

Define the physical PCB properties:

```
board <name> {
    size <width> x <height>
    layers <count>
    fab <name>
}
```

**Example:**
```
board my_circuit {
    size 50mm x 30mm
    layers 2
    fab oshpark
}
```

**Properties:**
- `size`: Board dimensions (width x height) with units
- `layers`: Number of copper layers (2, 4, 6, etc.)
- `fab`: Which fabricator the board is for (optional)
- `stackup`: What the fabricator presses together, top to bottom (optional)
- `teardrops`: Fillet the joins where tracks meet pads (optional)
- `mask`: How far the solder mask opens past every pad that states none (optional)
- `paste`: How far the solder paste opens past every pad that states none (optional)

### Mask margin

```
board sensor {
    size 24mm x 12mm
    layers 2
    mask 0mm
}
```

`mask` says how far the solder mask opens past the copper of every pad that
does not say its own with `mask` on the pad. A board that says nothing is
opened by the fabricator's table. The export, `check`'s `solder-mask-bridge`
and `to-kicad` all take it. A KiCad board keeps it as `pad_to_mask_clearance`,
and `from-kicad` writes it here. A KiCad part can state one for its own pads,
`(footprint ... (solder_mask_margin ...))`; `from-kicad` writes it as `mask` on
each of those pads that states none, and `to-kicad` writes every pad's own
margin back on the pad.

### Paste margin

```
board sensor {
    size 24mm x 12mm
    layers 2
    paste -0.05mm -10%
}
```

`paste` says how far a stencil opening runs past the copper of every pad
that does not say its own: a distance every edge moves, a share of its own
side each edge moves, or both, as `paste -0.05mm`, `paste -10%` or
`paste -0.05mm -10%`. A pad says its own the same way, after its size and
any `mask` and `clearance`: `pad 1 rect at 0mm, 0mm size 1mm x 2mm paste -20%`.
The distance and the share are taken apart, each from the pad, else the
board. Each side of an opening is that side plus twice the distance plus
twice the share of that side, and an opening that comes to nothing is left
out. A board that says nothing is printed by the fabricator's reduction. A
KiCad board keeps the figures as `pad_to_paste_clearance` and
`pad_to_paste_clearance_ratio`, a pad or a part as `solder_paste_margin` and
`solder_paste_margin_ratio`; `from-kicad` writes a part's on each of its pads
that states none, and `to-kicad` writes them back.

### Teardrops

A track that meets a pad at a right angle is a stress riser: the copper tears
there when the board is drilled, and again when a flex board is bent. The
fillet - a teardrop - is the standard answer, and a fabricator quoting a flex
process asks for it by name.

```
board sensor {
    size 24mm x 12mm
    layers 2
    teardrops
}
```

The bare word asks for the ordinary fillet. A house with its own figures gets a
block, and both ratios are fractions of the pad's size:

```
board sensor {
    size 24mm x 12mm
    layers 2
    teardrops {
        length 0.5
        width 0.9
    }
}
```

`length` is how far the fillet runs along the track, `width` how wide it is
where it leaves the pad. Those two numbers are the defaults, which are KiCad's,
so a board that says the bare word and a board that spells them out ask a
fabricator for the same copper.

A board that says nothing gets nothing: an export writes the copper it has
always written, and `cypcb export --teardrops` is how to try the fillets
without editing the design.

A teardrop is copper in the board, on the layer and net of the track it grows
from, like KiCad's. The checker measures it as it measures a track: a fillet
that comes closer to another net than the fab allows is a clearance row that
names it (`teardrop 'NET'`), and one that touches its own net is a join.
`cypcb export --teardrops` sets the request before the check, so the check reads
the copper the files will carry.

Every writer reads that copper. The Gerber copper files carry each fillet as a
region; the SVG, DXF and PDF plots and the IPC-2581 document draw it; and
`cypcb to-kicad` writes it as the zone KiCad keeps a teardrop as, so the board
opens in KiCad with the fillets in its copper. A KiCad board that carries
teardrop zones arrives with them as teardrop copper (`cypcb from-kicad` says
which it could not write back into a design: the language asks for teardrops, it
does not state a polygon).

### Fab

Every clearance the checker applies and every gap the router plans to comes from
one fabricator's table. `fab` puts the choice in the design, beside the rest of
the board's facts, instead of leaving it to whoever runs the command.

```
board mains_board {
    size 100mm x 80mm
    layers 2
    fab oshpark
}
```

`cypcb check`, `route`, `score` and `watch` read it when `--preset` is absent.
The flag still wins when it is given, so a question about a specific fab is not
overridden by the file. A board that names none is checked against JLCPCB, which
is what this project has always defaulted to.

A house publishes one table per layer count, so a house name follows the board's
`layers`. JLCPCB, standard and advanced, and OSHPark have a four-layer table;
PCBWay, the IPC classes and `prototype` have one table for every layer count. A
name that states its layer count, such as `--preset jlcpcb_standard_2layer`, is
taken as written.

| Board says | Checked against |
|---|---|
| `layers 2` | `jlcpcb_standard_2layer` |
| `layers 4` | `jlcpcb_standard_4layer` |
| `layers 4`, `fab jlcpcb` | `jlcpcb_standard_4layer` |
| `layers 2`, `fab oshpark` | `oshpark_2layer` |
| `layers 4`, `fab oshpark` | `oshpark_4layer` |
| `layers 4`, `fab pcbway` | `pcbway_standard` |
| `layers 4`, `fab jlpcb` | `jlcpcb_standard_4layer`, with a warning in the editors; `cypcb check` refuses the name |

`cypcb export` reads it always. Its own `--house` answers a different question
- what a fabricator wants the files called - so it has no say in which rules the
board is checked against on the way out.

The browser editor and the language server read it too, through the function
the command line calls (`cypcb_drc::table_for`), so the three check a board
against the same table. Neither editor can refuse a name it does not have,
because both still have to show you the board. They fall back to JLCPCB for the
board's layer count and say so: the viewer as a diagnostic on the word, the
server as a warning underlining it. `cypcb check` names the table after
"against"; the viewer's status bar reads `DRC against` and the table.
`crates/cypcb-cli/tests/three_surfaces_check_against_one_table.rs` holds the three
to one table, and `crates/cypcb-lsp/tests/the_manual_matches_the_server.rs` holds
the table above to what the language server does.

Run `cypcb check --preset ?` against any board to see the names, or read them
off a refusal: an unknown fab is reported with the full list, and the message
says whether the name came from the file or the command line, because the two
are fixed in different places.

### Stackup

Most designs say nothing here and take the fab's standard build. State one when
the board needs a particular thickness or a particular dielectric between two
layers - a controlled-impedance design, or one that has to fit a slot.

```
board four_layer {
    size 50mm x 30mm
    layers 4
    stackup {
        copper 0.035mm
        prepreg 0.2mm
        copper 0.035mm
        core 1.2mm
        copper 0.035mm
        prepreg 0.2mm
        copper 0.035mm
    }
}
```

Layer types are `copper`, `prepreg`, `core`, `mask`, `silk` and `paste`. A
thickness is
optional on each, and so are the two names a fabricator needs:

```
board four_layer {
    size 50mm x 30mm
    layers 4
    stackup {
        copper "F.Cu" 0.035mm
        prepreg "dielectric 1" 0.2mm material "FR4"
        copper "In1.Cu" 0.0175mm
        core "dielectric 2" 1.095mm material "Isola 370HR" dk 3.92 df 0.0089
        copper "In2.Cu" 0.0175mm
        prepreg "dielectric 3" 0.2mm material "FR4"
        copper "B.Cu" 0.035mm
    }
}
```

The name is what the fabricator calls that layer. It is quoted because the
canonical names carry a dot - `F.Cu`, `In1.Cu`, `B.Mask` - which no identifier
in this language may. A stackup entry and a copper layer are not the same
thing: the four-layer board above has seven entries.

`dk` is the dielectric constant and `df` the loss tangent - what a laminate
datasheet prints under those two names, what KiCad's board file calls
`epsilon_r` and `loss_tangent`, and what Altium's stack manager calls `Dk` and
`Df`. Neither takes a unit. Both are what a controlled-impedance design is
decided on, so a stack that states them says something the thickness alone
cannot.

### A dielectric slot is not one sheet

A fabricator hits a target thickness with the prepreg they stock - two sheets
of 0.0668mm rather than one of 0.1336mm - and above two layers that is the
ordinary case. Each sheet after the first is a `sheet` clause on the same
entry:

```
stackup {
    copper 1oz
    prepreg 0.0668mm material "FR4" dk 4.5 sheet 0.0668mm material "FR4" dk 4.5
    copper 0.5oz
    core 1.095mm material "FR4" dk 4.5
    copper 0.5oz
    prepreg 0.0668mm material "FR4" dk 4.5 sheet 0.0668mm material "FR4" dk 4.5
    copper 1oz
}
```

The entry's own thickness and numbers are the first sheet; a slot of one sheet
writes no `sheet` clause and reads exactly as it always did. The board's total
thickness counts every sheet, and so does the impedance rule - a slot pressed
from two different laminates has no single dielectric constant, so that layer
reports as not checked rather than checked against whichever sheet came first.

KiCad calls the same thing `addsublayer`, and a board carrying them survives
the trip both ways.

`color` is what the fabricator is asked to make a layer. Mask and silkscreen
take one; copper and prepreg are the colour they are, and KiCad writes it on
those two and no others:

```
stackup {
    silk "F.SilkS" 0.01mm color "White"
    mask "F.Mask" 0.02mm color "Matte Black"
    copper 1oz
    core 1.5mm
    copper 1oz
}
```

A solder mask is green unless somebody says otherwise, and a house charges for
saying otherwise, so this is part of the order rather than part of the physics.
Held as written, like `material`: KiCad's own list is a set of names plus a
`#RRGGBB` custom form, and neither is this language's to spell.

`material` is the laminate or foil the board is quoted on, held as written.
Nothing here has a table of laminates to check it against, and a material this
tool does not recognise is still the one the fabricator is asked for.

### Copper in the unit it is bought in

Copper foil is sold by weight per square foot, and every fab table states it
that way, so a copper layer takes ounces:

```
stackup {
    copper 1oz
    prepreg 100um dk 4.2
    copper 0.5oz
    core 43.1mil dk 4.5
    copper 0.5oz
    prepreg 100um dk 4.2
    copper 2oz
}
```

One ounce of copper spread over a square foot is 1.378 mils, which is 34,998
nanometres - the same number IPC-2221's trace width calculation reads, so the
thickness a trace is priced on cannot drift from the thickness the board is
built with.

`oz` is taken in that one position and nowhere else. It is a weight, not a
length: `size 1oz x 2oz` is not a board, and `core 1oz` is not a dielectric.
Both are refused, and the second says what ounces are.

The units a length may carry are `mm`, `um`, `mil`, `in` and `nm`. A bare
number is millimetres. A thickness comes back written in the unit the design
wrote it in, so a stackup that says `copper 1oz` reads `copper 1oz` after a
save rather than the arithmetic.

### The width a target impedance asks for

A net states what it needs and the checker measures what it got:

```
net CLK [impedance 50ohm] {
    U1.CLK
    U2.CLK
}
```

When the two disagree the report names the width that would have hit the
target on this stack:

```
  impedance: net 'SIG' asks for 50ohm and a 0.200mm trace on Inner1 gives
  22.29ohm - 55.4% off - 0.064mm would give 50ohm on this stack.
```

Those three figures are from one board, so the board is worth naming: the
four-layer stack `cypcb-fixtures` keeps for this - 0.035mm, 0.0175mm, 0.025mm
and 0.07mm of copper with 0.1mm of dk 4.2 prepreg between each pair - carrying
`net SIG [impedance 50ohm]` on `Inner1` at 0.2mm wide. Change the stack and
every number here changes with it.

The stack is what the fabricator presses and the target is what the part
datasheet demands, so the width is the only thing left to choose. Neither
closed form inverts - the width sits inside a logarithm and under a correction
for the foil thickness - so the answer is searched for by bisection, which is
what every field solver does with these same equations.

A target the stack cannot deliver at any width a fabricator would image gets no
suggestion at all: naming a width nobody can etch is worse than saying nothing.
On 0.2mm of FR4 with 1oz copper the ceiling is about 119 ohm; between two
planes 0.4mm apart with half-ounce copper it is about 96.

### A board that bends

A rigid-flex board is one panel with rigid sections and a flexible ribbon
between them. The ribbon needs three words the rest of this language does not
have.

`coverlay` and `stiffener` are stackup layers. Coverlay is what solder mask is
on a rigid board and not the same thing: mask is a liquid cured in place and
cracks when the board bends, so a flexible section gets a polyimide film
laminated over it instead. A stiffener is FR4 or steel bonded under the part of
the flex that must not bend - under a connector, or a mounting hole.

`flex` is a region, written like a `zone` or a `keepout`:

```
board wearable {
    size 60mm x 20mm
    layers 2
    stackup {
        coverlay 0.025mm material "Kapton"
        copper 0.5oz
        core 0.05mm material "Kapton" dk 3.4
        copper 0.5oz
        coverlay 0.025mm material "Kapton"
        stiffener 0.2mm material "FR4"
    }
}

flex bend { bounds 20mm, 0mm to 40mm, 20mm layer all }
```

#### Where a layer stops

A rigid-flex build is not one stack. A stiffener cannot run through the ribbon
it is bonded on to stiffen; a coverlay is often over the ribbon and nowhere
else, because the rigid ends take solder mask like any board and a coverlay
costs more. A stackup layer says so against an area the design already names:

```
stackup {
    coverlay 0.025mm material "Kapton" covers bend
    copper 0.5oz
    core 0.05mm material "Kapton" dk 3.4
    copper 0.5oz
    coverlay 0.025mm material "Kapton" covers bend
    stiffener 0.2mm material "FR4" outside bend
}

flex bend { bounds 22mm, 0mm to 38mm, 16mm layer all }
```

`covers bend` is a layer that is there and nowhere else. `outside bend` is a
layer that is everywhere but there. A layer that says neither is pressed across
the whole panel, which is every layer of a rigid build.

The area is named rather than drawn: a board that bends already names its
ribbon, and a second way to draw the same rectangle would be a second truth. A
name no area answers to is refused rather than stored -
`cypcb::sync::unknown_coverage_region` names the areas the design does declare.

Not every area a layer stops at is a ribbon. A stiffener is bonded under **one**
rigid end, and a build with a second core on one end only is an ordinary
rigid-flex order - so an end needs a name too, and it is not a pour, not a
keepout and does not bend. That is what `region` is:

```
board wearable {
    size 60mm x 16mm
    layers 2
    stackup {
        stiffener 0.2mm material "FR4" covers connector_end
    }
}

region connector_end {
    bounds 0mm, 0mm to 22mm, 16mm
    layer all
}
```

A `region` means nothing on its own. Nothing is filled in it, nothing is kept
out of it, the checker has no rule about it and no Gerber carries it - it is a
rectangle with a name, there so something else can point at it. `covers` and
`outside` take any named area: a `region`, or the `flex` region a board that
bends already has.

The words are `covers` and `outside` rather than `in` and `except`, because
`in` is already this language's word for an inch: `stiffener 0.2 in bend` would
be two readings of one line.

KiCad's board file has a row per stackup layer and no area on it, so
`cypcb to-kicad` names this among the things it cannot carry.

#### A plane that has to bend

A sheet of copper over a fold cracks the way a trace along one does, at the
width of the whole plane, so IPC-2223 asks for a hatched polygon in the flex
area. A pour states the mesh it wants:

```
zone GND {
    bounds 18mm, 0mm to 30mm, 16mm
    layer top
    net GND
    hatch 0.3mm pitch 1mm
}
```

The first figure is the copper - each line is 0.3mm wide - and the second is
centre to centre between lines, which run both ways and cross at right angles.
The filler cuts that mesh out of the plane it would otherwise have laid down,
so the Gerber, the viewer and the checker all get the same copper. A pour that
says nothing is filled solid, as before.

`cypcb check` reports a solid pour that reaches into a flexible region -
`solid-pour-in-bend`, with the copper in the fold measured - and says nothing
about a hatched one, because a hatched one is what the standard asks for.

#### How tightly it is folded

A `flex` region takes one more word, and it is the figure a flex board is
actually refused for:

```
flex bend {
    bounds 22mm, 0mm to 38mm, 16mm
    layer all
    radius 2mm
}
```

`radius` is a fact about the product rather than about the outline - the same
ribbon is folded flat in one case and round a battery in another. The checker
holds it against the ribbon's **own** thickness, which is the layers that are
there: a stiffener bonded under the rigid end does not thicken the bend.

The limit is the fabricator's, published as a multiple rather than a length,
because the copper on the outside of a fold is stretched and a thicker ribbon
stretches it further. JLCPCB states `>= 6x total thickness` for a single copper
layer and `>= 10x` for more than one, so the 0.135mm ribbon above may be folded
to 1.35mm and no tighter. A design that states no radius, a stack that states no
thickness for the ribbon, or a house with no published figure each mean nothing
is checked - a number invented here is one a designer gets turned away for.

A flexible region is not a keepout - copper crosses it, that is what it is for
- and it is not a pour. What it is, is an area the board is bent in during
service, and the checker holds one rule about it: **nothing is drilled there**.
The barrel of a plated hole is a tube of copper on the wall of the hole; the
laminate around it moves every time the board is folded and the barrel does
not, so it work-hardens and splits. A board that declares no flexible region is
never asked.

### Which holes this build drills

A board is drilled and plated once per lamination cycle, and each cycle reaches
only the layers pressed together by then. A through hole is drilled after the
last press; a **blind** via reaches an outer layer and stops inside; a
**buried** one touches neither face. Both of the last two mean the board is
drilled and plated more than once, which is why a house prices them separately
and many refuse them.

`drill` states a span this build makes - what Altium's stack manager calls a
drill pair. KiCad has no word for it:

```
stackup {
    copper 1oz
    prepreg 0.1mm
    copper 0.5oz
    core 1.095mm
    copper 0.5oz
    prepreg 0.1mm
    copper 1oz
    drill Top to Bottom
    drill Top to Inner1
}
```

A via is then asked two questions. Does this house drill blind and buried holes
at all - which is a number in the fab table. And is this span one of the ones
listed - which is the design's own build plan. A board that lists no spans is
asked only the first.

### What the fabricator does to the board

Five things a house does to a board rather than presses into it live in the
same block, because that is where they are bought:

```
board edge_card {
    size 50mm x 30mm
    layers 2
    stackup {
        finish "ENIG"
        edges plated
        pads castellated
        connector bevelled
        impedance controlled
        copper 0.035mm
        core 1.5mm dk 4.5
        copper 0.035mm
    }
}
```

- `finish` is the surface finish, quoted and held as written for the reason
  `material` is: there is no table of finishes here to check one against.
- `edges plated` asks for copper on the routed outline.
- `pads castellated` asks for plated holes cut in half by the outline - the
  half-moons along the edge of a module that solders onto another board.
- `connector plain` or `connector bevelled` states a gold-finger edge
  connector, and whether its edge is chamfered so a card enters a socket.
- `impedance controlled` asks the fabricator to hold the dielectric to this
  stackup rather than pressing to a total thickness. It is what a
  controlled-impedance build is bought with, and what the impedance rule's
  arithmetic assumes.

Each is a statement, and silence is the rest: a board that wants no edge
plating does not say `edges plated`, the same way a trace that is not `locked`
says nothing. KiCad carries all five inside its own stackup as
`copper_finish`, `edge_plating`, `castellated_pads`, `edge_connector` and
`dielectric_constraints`, and a board imported from KiCad keeps them.

The checker reads the stackup against the rest of the design and reports three
contradictions:

- The stackup describes a different number of copper layers than `layers` does.
  The Gerber count comes from `layers`, so the files and the build instructions
  would disagree about what the board is.
- Two copper layers sit against each other with no dielectric between them.
  `mask` and `silk` are surface finishes and do not separate copper.
- The board asks for `pads castellated` and the fab table says the house does
  not make them. A process a house either offers or does not, so the message
  names both sides.

It does not judge the total thickness: what a fab will press is fab data this
tool does not have. The thickness is printed in the report instead, for
somebody who does know.

## Board Outline

A board is the rectangle its `size` describes unless it says otherwise. An
outline is the real edge, as a ring of points - which is how a board gets a
cutout, a slot or a chamfer:

```
outline {
    point 0mm, 0mm
    point 40mm, 0mm
    point 40mm, 15mm
    point 20mm, 15mm
    point 20mm, 30mm
    point 0mm, 30mm
}
```

The ring closes itself: the last point joins the first. The outline is what the
edge-cuts layer is drawn from on export, and what the checker measures edge
clearance against.

## Component Definition

Place components on the board:

```
component <refdes> <type> "<footprint>" {
    value "<value>"
    at <x>, <y>
    rotate <angle>
}
```

**Example:**
```
component R1 resistor "0402" {
    value "330"
    at 15mm, 10mm
    rotate 90
}
```

**Component Types:**
- `resistor`, `capacitor`, `inductor`
- `ic`, `led`, `diode`, `transistor`
- `connector`, `crystal`, `generic`

**Properties:**
- `value`: Component value as string (e.g., "330", "100nF", "ATmega328P")
- `at`: Position in board coordinates (x, y)
- `rotate`: Rotation angle in degrees (optional, defaults to 0)
- `spec`: Facts about the part that only its datasheet knows, as a block of
  free names and quantities:

  ```
  component U1 ic "SOIC-8" {
      at 10mm, 10mm
      spec {
          output 3.3V
          quiescent 25mA
      }
  }
  ```

  The names are not fixed - that is the point. Everywhere else the component
  block refuses a property it does not know, because a misspelt `at` is a
  mistake; a datasheet fact is not something this tool can have a list of.
  Nothing is derived from a spec. It is there so an `assert` has something to
  read: `assert U1.output within 3.3V +/- 0.1V` is a question about the part,
  and without a spec block nothing can answer it.
- `lcsc`: The catalogue part to buy (optional)
- `side`: Which face of the board the part is soldered to, `top` or `bottom`
  (optional, defaults to `top`)

### Putting a part on the back of the board

```
component R1 resistor "0402" {
    value "10k"
    at 10mm, 10mm
    side bottom
}
```

The part is flipped over, not moved. Seen from above - which is how every
coordinate in this language is written - its local x axis reverses, and every
layer it touches moves to the matching layer on the other face: copper, solder
mask, paste and silkscreen together. Its position and its net connections are
unchanged.

Saying nothing means the top, with one exception: a footprint whose pads are
all on the bottom is a bottom-side part whatever the design says, because that
is what the footprint describes.

### Naming the part to buy

A footprint says what the pads look like and a value says what is printed on
the part. Neither says which part to order:

```
component U1 ic "SOIC-8" {
    value "NE555"
    lcsc "C7593"
    at 10mm, 10mm
}
```

The part number goes to the bill of materials, in the `LCSC Part #` column an
assembly house fills in - so two parts with the same value and footprint and
different part numbers are two lines to order, not one. A component that names
none leaves the column empty, which is what the form expects.

The viewer also uses it to fetch the real footprint for that part, so a design
that names its parts draws them with the pads they actually have.

### Naming a component's nets in place

A connection can be written at either end. The `net` block lists the pins it
joins; `pin.<N> = <NET>` says the same thing from the component:

```
component R1 resistor "0402" {
    value "10k"
    at 5mm, 5mm
    pin.1 = VCC
    pin.2 = OUT
}
```

Both forms make one net. A net named by a block and by an assignment is the
same net, and the block's constraints stand - an assignment says who is
connected, never how wide the copper is:

```
net SIG [width 0.5mm] {
    R1.2
}
```

An earlier version of this guide said the parser had never accepted
`pin.<N> = <NET>`. It parsed it all along; what it did not do was put the pin
on the net, so a design written this way came out with no nets and a report
full of unconnected pins. It works now.

**Footprint Examples:**
- SMD resistors/capacitors: "0402", "0603", "0805", "1206"
- ICs: "SOIC8", "SOIC14", "SOT23", "TQFP32"
- Through-hole: "DIP-8", "PIN-HDR-1x2"
- Mounting holes: "MOUNT-M2", "MOUNT-M2.5", "MOUNT-M3", "MOUNT-M4"

See `examples/` directory for more component examples.

### Mounting Holes

A hole the board is screwed down by is a component like any other, placed with
a footprint that has a drill and no copper:

```
component H1 generic "MOUNT-M3" {
    value "M3"
    at 5mm, 5mm
}
```

The four sizes are named for the screw and drilled to its clearance hole -
2.2mm for M2, 2.7 for M2.5, 3.2 for M3, 4.3 for M4. The number is the drill,
not the screw: an M3 screw passes through a 3.2mm hole.

Because the hole carries no copper, the whole chain treats it as what it is:

- it goes in the **NPTH drill file**, so the fabricator does not plate it - a
  plated hole comes back narrower than the screw and connected to any copper
  it passes,
- **no copper layer** flashes a pad there,
- the **router** treats it as solid, on every layer,
- it appears in **neither the bill of materials nor the placement file**.
  Nobody buys a hole and no machine places one.

This is not the same as `keepout mounting_hole` further down, which reserves a
region and drills nothing.

## Net Definition

Define electrical connections between component pins.

### Basic Net Syntax

```
net <name> {
    <component>.<pin>
    <component>.<pin>
    ...
}
```

**Example:**
```
net GND {
    R1.2
    C1.2
    LED1.K
}
```

### Net with Constraints

**IMPORTANT:** Net constraints must be placed in **square brackets BEFORE the braces**.

```
net <name> [<constraint1> <constraint2> ...] {
    <component>.<pin>
    ...
}
```

**CORRECT - Constraints in square brackets before braces:**
```
net VCC [current 100mA width 0.3mm] {
    R1.1
    C1.1
    J1.1
}
```

**INCORRECT - Constraints cannot go inside braces:**
```
net VCC {
    R1.1
    C1.1
    current 100mA  // ERROR: unexpected token
}
```

### Available Constraints

**Current Constraint:**
Specifies the expected current flow through the net.
```
current <value><unit>
```
Units: `mA` (milliamps) or `A` (amps)

Examples:
```
net VCC [current 500mA] { ... }
net MOTOR_POWER [current 2A] { ... }
```

**Width Constraint:**
Specifies the minimum trace width for this net.
```
width <dimension>
```

Example:
```
net VCC [width 0.5mm] { ... }
```

**Clearance Constraint:**
Specifies the minimum clearance to other nets.
```
clearance <dimension>
```

Example:
```
net HIGH_VOLTAGE [clearance 1mm] { ... }
```

**Multiple Constraints:**
You can combine multiple constraints in the same square brackets:
```
net VCC [current 500mA width 0.4mm clearance 0.3mm] {
    R1.1
    C1.1
}
```

**Pin References:**
Pin identifiers can be numbers or names:
- `R1.1`, `R1.2` (numeric pins)
- `LED1.A`, `LED1.K` (named pins: anode, cathode)
- `U1.VCC`, `U1.GND` (IC named pins)

See `examples/power-indicator.cypcb` for net constraint examples.

### Net Classes

A rule stated once for a group of nets, instead of repeated on each:

```
netclass Power [width 0.5mm clearance 0.3mm] {
    VCC
    GND
}
```

Precedence is explicit: a class is applied first, and a net that states
something of its own overwrites **only the field it states**. So with the class
above, `net VCC [width 0.8mm]` is 0.8mm wide and still carries the class's
0.3mm clearance.

A constraint block takes `width`, `clearance`, `current`, `impedance` and
`neck`:

```
netclass USB [width 0.2mm impedance 90ohm] {
    USB_DP
    USB_DM
}
```

`impedance` is what the net should present to the signal on it, and the `ohm`
is compulsory - a bare number after `impedance` reads like a width to anyone
scanning the line. It is a target rather than a measurement: what a stack
actually delivers depends on the dielectric under the trace, which is what the
`dk` in `stackup` states and what `cypcb-calc` computes from it.

### Differential Pairs

Two nets that carry one signal between them:

```
diffpair USB {
    USB_DP
    USB_DM
}
```

The receiver reads the difference between the two, so copper one half runs and
the other does not arrives late. The checker measures that skew against the
fab's length-match tolerance - 0.5mm on JLCPCB's standard process, 0.127mm on
IPC Class 3 - and reports the pair with both lengths when it is exceeded:

```
diff-pair-skew: diffpair 'USB': USB_DP runs 30.000mm and USB_DM runs 40.000mm
```

A pair naming a net the board does not have is reported too, because a typo
there would otherwise turn the check off without a word.

#### Matching the two halves

`match` asks for the difference to be closed rather than only reported:

```
diffpair USB {
    USB_DP
    USB_DM
    match
}
```

The short half's longest straight run is folded into a square meander until the
two agree. The fold is quantised - one tooth adds six trace widths - so the
halves end within a tooth of each other rather than exactly equal, which is how
a fabricator states the tolerance anyway.

Nothing is folded silently into trouble: a meander that will not fit in the run
available, or that would land on other copper, is not drawn, and the run says
which pair it left alone and why.

Not checked yet: the gap between the two halves. That is the other half of a
differential-pair rule and needs the router to place them alongside each other
first.

## Text on the Board

Words a person puts on the legend:

```
text "REV B" {
    at 10mm, 3mm
    layer top
    height 1.5mm
}
```

`at` is the middle of the line and is the only property a text needs. `layer`
is `top` or `bottom` and defaults to the top, which is the side a person looks
at. `height` defaults to the height every part's designator is printed at, so a
board that says nothing about size gets a legend that matches the rest of it.

The letters are strokes from the same font the designators use, and they are
clipped off solderable copper by the same rule: ink over a pad starves the
joint under it, whoever put the letters there.

Every part's designator is already printed without being asked for. This is for
what the design wants to say that is not a designator - a revision, a label
beside a connector, a polarity mark's word.

### Words in copper

```
text "TOP" {
    at 10mm, 3mm
    layer top
    height 2mm
    copper 0.3mm
}
```

`copper` makes the letters copper rather than ink, each stroke as wide as it
says. `layer` then names a copper layer the way a trace does: `top`, `bottom`
or `inner1` to `inner4`, and a name that is not a copper layer is refused. The
letters are etched into that layer's copper file, belong to no net, and every
pour on the layer keeps its clearance from them. `check` measures them against
the pads, tracks and vias of every net on the layer, and a track drawn through
a word is a short. `route` keeps its tracks clear of them as it does of a track
on no net. `at` is the middle of the letters' box.

A KiCad board's `gr_text` on a copper layer comes in as words in copper.
`from-kicad` names the ones it cannot draw where KiCad does: a turned text, a
text on more than one line, a text knocked out of a filled box, and a text with
a variable such as `${REVISION}` that KiCad fills in from the project. The
letters are this project's own font, not KiCad's, so a word keeps its height
and its middle, or the edge its `justify` names, and its width is this font's.

## Dimensions

What the board measures, written down so a fabricator can check it:

```
dimension {
    from 0mm, 0mm
    to 40mm, 0mm
    offset 3mm
}
```

`from` and `to` are the two ends being measured and both are required. `offset`
is how far the dimension line sits beside what it measures, so the line does
not lie on top of the edge it is about; it defaults to 2mm.

The distance itself is never written in the file. It is computed from the two
ends, which is the point: a dimension cannot disagree with the coordinates it
was drawn from.

A dimension is documentation. It is drawn on the SVG plot and nowhere else -
not on copper, not on the legend, not in the Gerbers - so nothing a fabricator
manufactures from ever carries it.

## Zone Definition

Define keepout areas or copper pour zones:

Four words open one of these blocks - `zone`, `keepout`, `flex` and `region` -
and the properties inside are shared: `bounds`, `layer`, `net` for a pour,
`stitch` for a pour that ties its two sides together, `hatch` for a pour filled
as a mesh rather than as a sheet, `priority` for the pour that keeps the ground
two of them are drawn over, and `radius` for a `flex` region that says how
tightly it is folded. The two rigid-flex words have their
own section above: **A board that bends**.

### Keepout Zone

Prevents component placement in a specific area:
```
keepout <name> {
    bounds <x1>, <y1> to <x2>, <y2>
    layer <layer>
}
```

**Example:**
```
keepout mounting_hole {
    bounds 5mm, 5mm to 8mm, 8mm
    layer all
}
```

### Copper Pour Zone

Defines a copper pour area. The zone is filled against the copper already on
its layer - foreign copper is cut out with the fab's clearance, and a pad on
the pour's own net keeps a thermal gap bridged by spokes. The filled copper is
what the Gerber carries and what the viewer draws.
```
zone <name> {
    bounds <x1>, <y1> to <x2>, <y2>
    layer <layer>
    net <netname>
    stitch <pitch>
}
```

### Two pours over the same ground

A supply island inside a ground plane is two pours drawn over the same copper.
`priority` says which of them keeps it, and the number is KiCad's: the higher
pour is filled as if the lower were not there, and the lower one stops the
pour's clearance short of it. A pour that states none has priority 0.

```
zone GND {
    bounds 1mm, 1mm to 39mm, 29mm
    layer bottom
    net GND
}

zone VCC {
    bounds 10mm, 10mm to 20mm, 20mm
    layer bottom
    net VCC
    priority 1
}
```

Two pours of different nets with the same priority are a short nobody has
decided, and `cypcb check` reports it naming both.

### Stitching a pour

A pour on a two-layer board fills the top and the bottom, and until something
joins them they are two planes at the same potential by accident rather than by
construction. `stitch` states the pitch of the via field that makes them one:

```
zone GND {
    bounds 3mm, 3mm to 27mm, 17mm
    layer all
    net GND
    stitch 4mm
}
```

The pour states the rule and the tool places the vias, on a grid starting half
a pitch inside the pour. A via lands only where the copper is and nothing else
is: inside the pour with its ring and clearance to spare, and clear of every
pad and track on either outer layer - its own net included, because a via on a
pad wicks solder down the barrel and starves the joint above it.

The vias are not written back into the design. One line is what the board
states; the holes are what the line produces, and writing them out would stitch
the stitching on the next save.

### How a pour is filled

A pour is filled by the figures of the fab profile unless it states its own.
Each word below states one figure, and a figure the pour leaves out is the one
of the profile:

```
zone GND {
    bounds 1mm, 1mm to 39mm, 29mm
    layer top
    net GND
    clearance 0.5mm
    min_width 0.25mm
    thermal 0.5mm spoke 0.5mm
    pads spokes
    islands removed
}
```

- `clearance`: what the pour keeps from copper of another net.
- `min_width`: copper narrower than this is not poured.
- `thermal <gap> spoke <width>`: the gap round a pad of the pour's own net,
  and the width of each spoke across it. The grammar takes both or neither.
- `pads`: how the pour joins the pads of its own net. `spokes` across the gap,
  `spokes_on_drilled` for drilled pads and solid copper for the others,
  `solid`, or `none`.
- `islands`: what becomes of a piece of the pour that no copper of its net
  reaches. `kept` leaves it, and `cypcb check` reports it as `pour-island`;
  `removed` takes it out; `below 10` takes it out when it is smaller than
  10 square millimetres.

A pour that states any of these lays its spokes along the sides of each pad as
the pad is turned, and at 45 degrees to them from a round pad.

These are the figures a KiCad zone states. `cypcb from-kicad` writes them for
every pour it reads, and `cypcb to-kicad` writes them back into the zone, so a
board read from KiCad and saved is filled the same way after it is read back.

**Layers:**
- `top` or `Top`: Top copper layer
- `bottom` or `Bottom`: Bottom copper layer
- `all` or `All`: All layers

Either spelling is accepted here and in a `trace` block. They used to differ -
a zone took `top` and a trace took `Top` - so one capital letter decided
whether a line was correct or a syntax error depending on which block it sat
in.

## Trace Definition

Manually define routed traces:

```
trace <net> {
    from <component>.<pin>
    to <component>.<pin>
    via <x>, <y>
    layer <layer>
    width <dimension>
    neck <dimension> for <dimension>
    path <x>,<y> -> <x>,<y>
    arc [start <x>,<y>] centre <x>,<y> sweep <degrees> [clockwise]
    locked
}
```

### Copper that turns a corner

A right angle in copper is a stress point in the etch and a discontinuity a
fast signal reflects off. An `arc` curves instead:

```
trace SIG {
    layer top
    width 0.25mm
    path 8mm, 6mm -> 12mm, 6mm
    arc centre 12mm, 10mm sweep 90 clockwise
    path 8mm, 10mm -> 8mm, 14mm
}
```

An arc continues from wherever the copper already is - the end of the path or
arc before it - so it states only the centre it turns about and how far. Two
points and a radius would be shorter to write and would not say which of the
two arcs it means, the short way round or the long way; a centre and a sweep
need no convention. An arc with nothing in front of it is an error rather than
a curve that starts somewhere of its own choosing.

The turn is counter-clockwise, the direction angles grow in, unless the arc
says `clockwise`. `deg` or `degrees` may be written after the sweep and never
has to be.

What the board carries is the chords the curve is flattened into, at 10 microns
of error - finer than any fabricator's registration, and a chord roughly every
seven degrees on a 5mm radius. Everything that measures copper here measures
straight segments, so that is how a curve reaches the checker, the router and
every exporter at once.

A saved design says `arc` again rather than the chords, and states where each
curve begins:

```
    arc start 12.000000mm,6.000000mm centre 12.000000mm,10.000000mm sweep 90 clockwise
```

`start` is for a file a tool wrote. A person leaves it out and the curve
continues the copper in front of it; a writer cannot, because the traces come
out of the board in an order of their own and a curve that relied on what was
written before it would move whenever anything else about the board changed.
Where both are present the stated start wins - a file that says where a curve
begins means it.

**Example:**
```
trace VCC {
    from R1.1
    to C1.1
    via 12mm, 10mm
    layer Top
    width 0.3mm
    locked
}
```

**Properties:**
- `neck`: How narrow the copper may get on a pad approach, and how far it may
  run at that width: `neck 0.8mm for 4mm`. Both halves are compulsory - a width
  with no length is a second width, and a neck is only safe because it is
  short. The checker refuses a neck that is not narrower than its trace, one
  under what the fabricator will etch, and one longer than the trace itself.
- `from`: Starting pin reference
- `to`: Ending pin reference
- `via`: Waypoint coordinates for routing (optional, can repeat). Takes an
  optional drill and an optional layer pair:
  `via 12mm, 10mm drill 0.3mm layers Top to Inner1`. Without the pair a via
  goes through the board. A pair that stops at an inner layer is a blind or
  buried via: it gets its own Excellon file, the checker only measures it
  against holes made in the same drill pass, and the 3D view draws it to that
  depth.
- `path`: The copper itself, as a polyline whose points are joined by `->`:
  `path 10mm,10mm -> 12mm,10mm -> 12mm,14mm`. This is what `cypcb route` writes, one
  `path` per unbroken run of segments - a net that branches gets several, and
  writing such a net as a single path would draw copper between the end of one
  branch and the start of the next.
- `layer`: Copper layer (`Top`, `Bottom`, `Inner1`-`Inner4`, or the same names in lower case)
- `width`: Trace width (optional, defaults to DRC minimum)
- `locked`: Prevents autorouter from modifying this trace

Locked traces are preserved during auto-routing and exported as fixed wires.

## Custom Footprint Definition

Define custom footprints inline:

```
footprint <name> {
    description "<text>"
    courtyard <width> x <height> [at <x>, <y>]
    pad <number> <shape> at <x>, <y> size <w> x <h> [drill <d> [x <d2>]] [corner <n>%] [mask <m>] [clearance <c>] [on copper, mask, paste]
    silk line <x>, <y> to <x>, <y> [width <w>]
    silk circle <x>, <y> radius <r> [width <w>]
    ...
}
```

**Example:**
```
footprint MY_CONNECTOR {
    description "Custom 3-pin connector"
    courtyard 5mm x 3mm

    pad 1 rect at -2mm, 0mm size 1mm x 1.5mm drill 0.8mm
    pad 2 circle at 0mm, 0mm size 1mm x 1mm drill 0.8mm
    pad 3 rect at 2mm, 0mm size 1mm x 1.5mm drill 0.8mm
}
```

**Where the courtyard stands.** A courtyard is centred on the footprint's
origin unless `at` says where its centre is. A KiCad footprint's origin is
often pin 1 rather than the middle of the part, so a pin header whose pins run
down from its origin states the centre it has:

```
footprint HEADER_1X03 {
    courtyard 2.2mm x 7.28mm at 0mm, -2.54mm

    pad 1 rect at 0mm, 0mm size 1.7mm x 1.7mm drill 1mm
    pad 2 oblong at 0mm, -2.54mm size 1.7mm x 1.7mm drill 1mm
    pad 3 oblong at 0mm, -5.08mm size 1.7mm x 1.7mm drill 1mm
}
```

Without `at` the centre is the origin, which is what every file written
before `at` existed means.

**Holes: drilled or milled.** One drill number is a round hole. Two are a
**slot**, milled along its length with a bit the width of its narrow
dimension - which is how a USB receptacle, a barrel jack and any latching
header anchors itself to the board:

```
pad 1 oblong at -4mm, 0mm size 3.2mm x 1.8mm drill 2.4mm x 1.0mm
```

The pair is read in the order written, the same order `size` uses, because
which way the hole runs is what the fabricator mills along. Everything that
asks about a drill - the minimum drill size, how deep the hole is for its
width, how close it comes to another hole or to the routed edge - uses the
narrow dimension, and everything that asks about the hole's extent uses both.
The drill file mills a slot from one end centre to the other, which Excellon
writes as `X..Y..G85X..Y..`; `examples/slotted-connector.cypcb` is a board
with two of them.

**Silkscreen.** A footprint draws its own outline, pin-1 dot and polarity mark
with `silk`, in the part's own coordinates, so they rotate and flip with it.
Two shapes: a line between two points, and a circle around a centre. The
`width` is the pen, and it is optional:

```
footprint POLARISED {
    description "an electrolytic, marked so it goes in one way round"
    courtyard 5mm x 3mm

    pad 1 rect at -1.5mm, 0mm size 1.2mm x 1.6mm
    pad 2 rect at 1.5mm, 0mm size 1.2mm x 1.6mm

    silk line -2.5mm, 1.5mm to 2.5mm, 1.5mm width 0.15mm
    silk circle -1.5mm, -1.8mm radius 0.2mm
}
```

**Pad Shapes:**
- `rect`: Rectangular pad
- `circle`: Circular pad
- `roundrect`: Rounded rectangle
- `oblong`: Oval/stadium shape

**Corner:**
- `corner <n>%` says how round a `roundrect` pad's corners are, as a
  percentage of the pad's short side: `pad 1 roundrect at 0mm, 0mm size 1mm x
  1mm corner 20%`
- A `roundrect` that states none is drawn at 25%, which is this project's
  fallback rather than a figure the design gave
- At most 50%: half the short side is a stadium, and a larger figure is
  refused rather than quietly reduced
- KiCad states this on every rounded pad it writes, so a board imported with
  `from-kicad` carries the corners it was drawn with

**Mask opening:**
- `mask <m>` says how far this pad's solder mask opening runs past its copper:
  `pad 1 rect at 0mm, 0mm size 1mm x 1mm mask 0.1016mm`
- A pad that states none takes the board's expansion, one figure from the
  fabricator's table for every pad on it
- Saying nothing is not saying `mask 0mm`: zero opens the mask to the edge of
  the copper, which is a different board
- KiCad states this per pad, and a through-hole connector asks for 4 mil so the
  mask does not creep onto copper a hand-soldered joint has to wet

**Clearance:**
- `clearance <d>` after the mask says how far other copper keeps from this pad,
  in place of what its net asks:
  `pad 1 rect at 0mm, 0mm size 1mm x 1mm clearance 0.25mm`
- Two pieces of copper keep the larger of what each asks, and no figure goes
  under the board's floor
- KiCad writes it inside a pad, or inside a footprint for each pad that states
  none; `from-kicad` gives each pad the figure it ends up with, and `to-kicad`
  writes it back on the pad

**What a pad is on:**
- `on copper, mask, paste` after the clearance names what the pad is on, when
  it is not what its kind is on: `pad 1 rect at 0mm, 0mm size 1mm x 1mm on copper, mask`
- A surface pad is copper, paste and mask on its face; a drilled pad is copper
  on every layer and mask on both faces, and its `mask` and `paste` are on
  both faces
- `on copper, mask` is a test point without paste, `on paste` a stencil window
  with no copper, `on copper` a drilled pad left under the mask, and a drilled
  pad `on mask` an unplated hole, which goes in the NPTH drill file
- Each word once, in any order
- `from-kicad` writes it for every pad KiCad lists on other layers than its
  kind, and names the pads it cannot say - a mask or paste on one face of a
  drilled pad; `to-kicad` writes each pad's own layers back

**Turn:**
- `rotate <a>` after the pad's position turns the pad inside its footprint,
  the way `rotate` after a part's `at` turns the part on the board:
  `pad 1 oblong at 0mm, 0mm rotate 90 size 1.524mm x 3.048mm drill 1mm`
- The size, the slot and the corner are the pad's own, before the turn; the
  pad above is 3.048mm across the footprint's x axis
- A pad that states none stands square to its footprint
- On the board a pad is turned by its own turn plus its part's
- KiCad writes a pad's angle on the board, part and pad together; `from-kicad`
  takes the part's angle off it, and `to-kicad` adds it back

**Drill:**
- If `drill` is specified, pad is through-hole (THT)
- Without `drill`, pad is surface-mount (SMD)

**Drawn copper:**
- A block after the pad holds copper drawn on it beside the shape it is named
  by, in the pad's own frame - KiCad's custom pad, a solder jumper's half moon
  or a land its maker drew:

```cypcb
footprint JUMPER_HALF {
    courtyard 4mm x 3mm at 1.5mm, 0mm
    pad 1 rect at 0mm, 0mm size 0.3mm x 0.3mm {
        fill 0mm, -0.2mm to 3mm, -0.2mm to 3mm, 0.2mm to 0mm, 0.2mm
        line 0mm, 0mm to 0mm, 1mm width 0.2mm
        dot -0.5mm, 0mm radius 0.25mm
    }
}
```

- `fill` is a filled polygon, its corners in order round it, at least three
- `line` is a line of copper `width` wide along its path, round at its ends and
  corners, the way a pen draws it
- `dot` is a filled disc
- The checker measures every piece, the Gerber files carry it, and a pour of
  another net keeps its distance from it; `from-kicad` writes a custom pad's
  primitives here

## Modules and Interfaces

A module is a circuit block: components, the nets between them, and the pins it
exposes to whoever places it.

```
module <name> {
    [implements <interface>]
    pin <name>
    ...

    component ... { ... }
    net ... { ... }
    use <module> as <name> at <x>, <y> { ... }
    assert <condition>
}
```

**Example:**
```
module Divider {
    pin IN
    pin OUT

    component RTOP resistor "0402" {
        value 10kohm
        at 0mm, 0mm
    }

    component RBOT resistor "0402" {
        value 10kohm
        at 0mm, 2mm
    }

    net IN {
        RTOP.1
    }

    net OUT {
        RTOP.2
        RBOT.1
    }
}
```

Place one with `use`. Its components arrive under the instance name as a
prefix - `SENSE_RTOP`, not a second `RTOP` - and each pin is wired to a net the
design names:

```
use Divider as SENSE at 20mm, 10mm rotate 90 {
    IN = VIN
    OUT = MID
}
```

Every pin the module declares has to be given a net. Leave one out and the
checker names it.

A module holds two more things: a `use` of its own, so a block can be built out
of smaller blocks, and an `assert`, so a condition the block depends on travels
with it rather than being remembered by whoever places it.

### Interfaces

An interface is a contract: a named set of pins. A module signs it with
`implements`, and the checker holds the module to it.

```
interface I2C {
    pin SDA
    pin SCL
}

module TemperatureSensor {
    implements I2C
    pin SDA
    pin SCL

    component U1 ic "SOIC-8" {
        value "TMP102"
        at 0mm, 0mm
    }
}
```

Write `implements` once per interface, the way `pin` is written once per pin.
Two things are errors, both reported with the line that caused them:

- claiming an interface nobody defined
- claiming one and not exposing all of its pins - `implements I2C` without an
  `SDA` gives `module 'X' implements 'I2C' without pin SDA`

An interface nobody implements is fine; it is a definition waiting for a
module.

## Assertions

What a design claims about itself. The checker evaluates these with the design
rules and reports any that do not hold:

```
assert board.width <= 100mm
assert board.layers >= 2
assert VBUS.width >= 0.5mm
assert VBUS.current >= 1A
```

Readable today: `board.width`, `board.height`, `board.layers`, and a net's
`width`, `clearance` and `current`. Operands are typed - a length is refused a
comparison with a resistance rather than being quietly coerced into one.

**An assertion the checker cannot evaluate is reported, not skipped.** Asking
about something it cannot read comes back as "not something the checker can
read yet", because a statement that quietly does nothing leaves the board
looking checked.

## Accepting a finding

A board sometimes breaks a rule on purpose. `accept` says which finding of the
checker is one of those, and why:

```
accept "courtyard-clearance" on J1, J2 because "one shroud covers both"
accept "unconnected-pin" on U1.4 because "NC in the datasheet"
accept "trace-width" on net VREF because "stub at the test point"
```

The kind is quoted and written as `cypcb check` prints it. After `on` comes
**every** part, pin and net the finding is about, in any order: a part by its
name, a pin as `U1.4`, the copper of a net as `net VREF`. A finding about two
parts is accepted by naming both, so a third part pushed against `J1` later is
still reported. A finding about one pin is accepted by naming the pin.

An accepted finding is not a violation: the board passes and is exported. It is
still printed by every `check`, under "Accepted by the design", with the reason.

- **Copper touching copper is never accepted.** No reason makes that board work.
- **A statement that matches nothing is reported**, with what to change: a kind
  or a part that does not exist, or a fault that has since been fixed. One left
  behind would otherwise wait there for the next fault of the same shape.

A finding about something the language has no name for - a keepout, the board's
own edge - cannot be accepted. The statements do not travel to or from KiCad,
which ties an exclusion to one spot on the board; `to-kicad` and `from-kicad`
say how many were left behind.

## Imports

A file can use what another file defines:

```
import "lib/blocks.cypcb"
import Divider, LedDriver from "lib/blocks.cypcb"
```

Plain `import` takes everything reusable; the second form takes only what it
names, and says so if a name is not there.

- **What comes across:** modules, footprints and interfaces. Not a board, not
  components, not nets - importing a file must not place parts on the design.
- **Where the path points:** relative to the file doing the importing. There is
  no project root to configure and no search path to get wrong.
- **What a named import brings with it:** whatever the named definitions need -
  the footprints their components use, the interfaces they implement, the
  modules they instantiate. A library you cannot use without knowing what is
  inside it is not a library.
- A file that imports itself, directly or through others, is reported rather
  than followed.

In the browser there is no filesystem to read, so the page fetches the files
and hands them to the engine: a template's library is served beside it, and a
design opened from the dev server's directory is read from there. A file opened
through the browser's file picker has no directory to fetch from, and the
import is reported as one that could not be followed.

## Comments

**Line comments:**
```
// This is a line comment
```

**Block comments:**
```
/*
 * This is a block comment
 * spanning multiple lines
 */
```

## Units

A dimension carries a unit. A bare number is millimetres - the grammar's rule,
and one the tool will say it applied.

- `mm` - millimetres (most common)
- `um` - micrometres, the unit a laminate datasheet prints a foil in
- `mil` - thousandths of an inch
- `in` - inches
- `nm` - nanometres (internal precision)

**Examples:**
```
size 50mm x 30mm
at 1.5in, 20mil
width 0.254mm
prepreg 100um
```

One more unit exists and is not a length: `oz`, ounces of copper per square
foot. Copper foil is bought by weight and every fab table states it that way,
so a **copper layer in a stackup** takes it:

```
stackup {
    copper 1oz
    core 1.5mm
    copper 1oz
}
```

One ounce is 1.378 mils, which is 34,998 nanometres - the same number
IPC-2221's trace width calculation reads. It is taken in that one position and
refused everywhere else: `size 1oz x 2oz` is not a board and `core 1oz` is not
a dielectric.

Negative dimensions are supported for pad offsets:
```
pad 1 rect at -1mm, 0mm size 0.5mm x 0.8mm
```

## Example Files

Complete working examples can be found in the `examples/` directory:

- `examples/blink.cypcb` - Simple LED blink circuit
- `examples/power-indicator.cypcb` - Power indicator with current constraints
- `examples/drc-test.cypcb` - DRC rule demonstrations
- `examples/routing-test.cypcb` - Manual trace definitions
- `examples/board-dimensions.cypcb` - Measurements a fabricator can check the board against
- `examples/curved-track.cypcb` - Copper that turns a corner instead of cutting it
- `examples/accepted-findings.cypcb` - Rules broken on purpose, with the reasons

## Common Mistakes

### 1. Net Constraints Inside Braces

**Wrong:**
```
net VCC {
    R1.1
    current 500mA  // ERROR!
}
```

**Correct:**
```
net VCC [current 500mA] {
    R1.1
}
```

### 2. Units Left Off

A bare number is millimetres. That is the grammar's rule, so this is read as
15mm, 10mm rather than refused:

```
at 15, 10
```

Write the unit where you mean anything else:

```
at 15mm, 10mm
at 600mil, 400mil
```

One place says so out loud. A board size with no unit is where getting it
wrong resizes the whole design - somebody thinking in mils who writes `size
800 x 600` asks for 800mm - so the checker warns there:

```
board size 800 has no unit, read as 800mm
help: write `800mm` to say so, or `800mil` if that is what you meant
```

### 3. Unquoted Footprint Names

**Wrong:**
```
component R1 resistor 0402 { ... }  // Missing quotes
```

**Correct:**
```
component R1 resistor "0402" { ... }
```

## Validation

Validate your `.cypcb` files with the CLI:

```bash
cypcb check examples/slotted-connector.cypcb
```

This checks for:
- Syntax errors
- Unknown footprints
- Duplicate component references
- Undefined net references
- DRC violations

## Next Steps

- Review example files in `examples/`
- Run `cypcb check` on your designs
- Use `cypcb route --variants` to auto-route traces. It routes the board
  several ways and keeps the one that scores best, because no single setting
  wins on every board - measured across the benchmark suite, the winner
  differs per board every time.
- Export Gerber files with `cypcb export`

For more information, see the main project README.
