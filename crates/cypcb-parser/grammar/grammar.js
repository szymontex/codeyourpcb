/// <reference types="tree-sitter-cli/dsl" />
// @ts-check

/**
 * Tree-sitter grammar for CodeYourPCB DSL
 *
 * Syntax overview:
 *   version 1
 *   board name { size WxH, layers N }
 *   component REFDES type "footprint" { value "V", at X,Y }
 *   net NAME { pin.refs }
 */
module.exports = grammar({
  name: 'cypcb',

  // Whitespace and comments can appear anywhere
  extras: $ => [
    /\s/,
    $.line_comment,
    $.block_comment,
  ],

  // Reserved words for keyword optimization
  word: $ => $.identifier,

  // Resolve ambiguities between overlapping rules
  conflicts: $ => [
    [$.dimension, $.assert_operand],
  ],

  rules: {
    // Entry point: optional version followed by definitions
    source_file: $ => seq(
      optional($.version_statement),
      repeat($._definition),
    ),

    // version 1
    version_statement: $ => seq(
      'version',
      field('number', $.number),
    ),

    // Top-level definitions
    _definition: $ => choice(
      $.board_definition,
      $.outline_definition,
      $.text_definition,
      $.dimension_definition,
      $.component_definition,
      $.net_definition,
      $.netclass_definition,
      $.diffpair_definition,
      $.footprint_definition,
      $.zone_definition,
      $.trace_definition,
      $.module_definition,
      $.module_instance,
      $.interface_definition,
      $.import_statement,
      $.assert_statement,
      $.accept_statement,
    ),

    // text "REV B" { at 5mm, 2mm  layer top  height 1.5mm }
    //
    // Words a person puts on the board: a revision, a warning, a name beside a
    // connector. The legend already carries every part's designator; this is
    // for what the design wants to say that is not a designator.
    // dimension { from 0mm, 0mm  to 30mm, 0mm  offset 2mm }
    //
    // A measurement a person reads off the drawing: the distance between two
    // points, drawn as a line with arrows and the figure it measures. Not on
    // the silkscreen - a dimension is documentation, and a fabricator printing
    // it would put `30.000mm` on the finished board.
    dimension_definition: $ => seq(
      'dimension',
      '{',
      repeat($.dimension_property),
      '}',
    ),

    dimension_property: $ => choice(
      $.dimension_from,
      $.dimension_to,
      $.dimension_offset,
    ),

    dimension_from: $ => seq(
      'from',
      field('x', $.dimension),
      ',',
      field('y', $.dimension),
    ),

    dimension_to: $ => seq(
      'to',
      field('x', $.dimension),
      ',',
      field('y', $.dimension),
    ),

    dimension_offset: $ => seq('offset', field('value', $.dimension)),

    text_definition: $ => seq(
      'text',
      field('content', $.string),
      '{',
      repeat($.text_property),
      '}',
    ),

    text_property: $ => choice(
      $.text_at,
      $.text_layer,
      $.text_height,
      $.text_copper,
    ),

    text_at: $ => seq(
      'at',
      field('x', $.dimension),
      ',',
      field('y', $.dimension),
    ),

    // A legend names its side; copper letters may stand on an inner layer.
    text_layer: $ => seq('layer', field('name', $.text_layer_name)),

    text_layer_name: $ => choice(
      'top', 'bottom', 'all', 'Top', 'Bottom', 'All',
      'inner1', 'inner2', 'inner3', 'inner4',
      'Inner1', 'Inner2', 'Inner3', 'Inner4',
    ),

    text_height: $ => seq('height', field('value', $.dimension)),

    // `copper 0.3mm`: the letters are copper, each stroke this wide.
    text_copper: $ => seq('copper', field('width', $.dimension)),

    // outline { point 0mm, 0mm  point 40mm, 0mm  ... }
    //
    // The board's real edge, as a ring of points. Without one a board is the
    // rectangle its size describes, which cannot say cutout, slot or chamfer.
    outline_definition: $ => seq(
      'outline',
      '{',
      repeat($.outline_point),
      '}',
    ),

    outline_point: $ => seq(
      'point',
      field('x', $.dimension),
      ',',
      field('y', $.dimension),
    ),

    // board name { properties }
    board_definition: $ => seq(
      'board',
      field('name', $.identifier),
      '{',
      repeat($.board_property),
      '}',
    ),

    board_property: $ => choice(
      $.size_property,
      $.layers_property,
      $.stackup_property,
      $.fab_property,
      $.teardrops_property,
      $.board_mask_property,
      $.paste_spec,
    ),

    // mask 0mm
    //
    // How far the solder mask opens past the copper of every pad that does
    // not state its own. KiCad keeps it as `pad_to_mask_clearance`.
    board_mask_property: $ => seq(
      'mask',
      field('margin', $.dimension),
    ),

    // size 30mm x 20mm
    size_property: $ => seq(
      'size',
      field('width', $.dimension),
      'x',
      field('height', $.dimension),
    ),

    // layers 2
    layers_property: $ => seq(
      'layers',
      field('count', $.number),
    ),

    // fab jlcpcb
    //
    // Which fabricator the board is for. Every rule the checker applies and
    // every clearance the router plans to comes from one of these tables, and
    // until this existed the board could not say which - the CLI took it as a
    // flag and the viewer hard-coded jlcpcb.
    fab_property: $ => seq(
      'fab',
      field('name', $.identifier),
    ),

    // teardrops
    // teardrops { length 0.5 width 0.9 }
    //
    // The fillet where a track meets a pad. Bare is the fabricator's ordinary
    // request; the block states the two ratios when a house asks for its own.
    teardrops_property: $ => seq(
      'teardrops',
      optional(seq(
        '{',
        repeat(choice(
          $.teardrop_length,
          $.teardrop_width,
        )),
        '}',
      )),
    ),

    teardrop_length: $ => seq(
      'length',
      field('ratio', $.number),
    ),

    teardrop_width: $ => seq(
      'width',
      field('ratio', $.number),
    ),

    // stackup { ... } (placeholder for future)
    stackup_property: $ => seq(
      'stackup',
      '{',
      repeat(choice(
        $.stackup_layer,
        $.stackup_finish,
        $.stackup_edges,
        $.stackup_pads,
        $.stackup_connector,
        $.stackup_impedance,
        $.stackup_drill,
      )),
      '}',
    ),

    // What the fabricator does to the board rather than what it presses.
    //
    // KiCad keeps these five inside its own `(stackup ...)`, which is where
    // they belong: they are bought with the build, not drawn on a layer. Each
    // starts with a different word, so neither reader has to look ahead.
    //
    //   finish "ENIG"
    //   edges plated
    //   pads castellated
    //   connector bevelled
    //   impedance controlled
    //
    // The finish is quoted for the reason `material` is: a fabricator's word
    // for it is not this language's to spell, and there is no table here to
    // check one against.
    stackup_finish: $ => seq('finish', field('finish', $.string)),

    // The flags are a keyword pair rather than `yes`/`no`, the way `locked`
    // on a trace is: a design states what it wants, and silence is the rest.
    stackup_edges: $ => seq('edges', 'plated'),
    stackup_pads: $ => seq('pads', 'castellated'),
    stackup_connector: $ => seq(
      'connector',
      field('bevel', choice('plain', 'bevelled')),
    ),
    stackup_impedance: $ => seq('impedance', 'controlled'),

    // drill Top to Inner2
    //
    // A drill span this build makes. A board is drilled and plated once per
    // lamination cycle, and each cycle reaches only the layers pressed
    // together by then - so a blind or buried via belongs to a cycle rather
    // than sitting anywhere a designer likes. Altium calls these drill pairs.
    stackup_drill: $ => seq(
      'drill',
      field('start', $.trace_layer_name),
      'to',
      field('end', $.trace_layer_name),
    ),

    // copper "F.Cu" 0.035mm
    // core "dielectric 2" 1.095mm material "FR4" dk 4.5 df 0.02
    //
    // The name is quoted because a fabricator's canonical layer names carry a
    // dot - F.Cu, In1.Cu, B.Mask - which no identifier in this language may.
    stackup_layer: $ => seq(
      field('layer_type', choice(
        'copper', 'prepreg', 'core', 'mask', 'silk', 'paste',
        // Rigid-flex: the film over a bend, and the material bonded under one
        // to stop it bending.
        'coverlay', 'stiffener',
      )),
      optional(field('name', $.string)),
      optional(field('thickness', choice($.dimension, $.copper_weight))),
      optional(seq('material', field('material', $.string))),
      // A solder mask is green unless somebody says otherwise, and a house
      // charges for saying otherwise. Quoted like `material`: KiCad's list is
      // names plus a `#RRGGBB` custom form, and neither is this language's to
      // spell.
      optional(seq('color', field('color', $.string))),
      optional(seq('dk', field('dk', $.number))),
      optional(seq('df', field('df', $.number))),
      // Where the layer stops, when it does not run the whole panel.
      optional(field('coverage', $.stackup_layer_coverage)),
      // The rest of the sheets this slot is pressed from. A fabricator hits a
      // target thickness with the prepreg they stock - two sheets of 0.0668mm
      // rather than one of 0.1336mm - and on six layers and up that is the
      // ordinary case. KiCad writes each one as `addsublayer`.
      repeat($.stackup_sheet),
    ),

    // stiffener 0.2mm material "FR4" outside bend
    // coverlay 0.025mm material "Kapton" covers bend
    //
    // A rigid-flex build is not one stack. A stiffener is bonded on to stop a
    // part of the board flexing, so it cannot run through the ribbon; a
    // coverlay is the film over the ribbon and often stops before the rigid
    // ends; and a build with a second core on one end only is the same shape
    // of fact. Until this clause the language could state the layer and not
    // where it stops, so everything downstream inferred it - the 3D view read
    // "a stiffener is not in the bend", which is true of a stiffener and of
    // nothing else.
    //
    // The area is named rather than drawn: a design that bends already names
    // the ribbon - `flex bend { bounds ... }` - and a second way to draw the
    // same rectangle would be a second truth.
    //
    // `covers` and `outside` rather than `in` and `except`, because `in` is
    // already this language's word for an inch: `0.2 in` is a thickness, so
    // `stiffener 0.2 in bend` would be two readings of one line.
    stackup_layer_coverage: $ => seq(
      field('sense', choice('covers', 'outside')),
      field('region', $.net_name),
    ),

    // sheet 0.0668mm material "FR4" dk 4.5
    stackup_sheet: $ => seq(
      'sheet',
      optional(field('thickness', $.dimension)),
      optional(seq('material', field('material', $.string))),
      optional(seq('dk', field('dk', $.number))),
      optional(seq('df', field('df', $.number))),
    ),

    // component R1 resistor "0402" { ... }
    component_definition: $ => seq(
      'component',
      field('refdes', $.identifier),
      field('type', $.component_type),
      field('footprint', $.string),
      '{',
      repeat($._component_property),
      '}',
    ),

    component_type: $ => choice(
      'resistor',
      'capacitor',
      'inductor',
      'ic',
      'led',
      'connector',
      'diode',
      'transistor',
      'crystal',
      'generic',
    ),

    _component_property: $ => choice(
      $.value_property,
      $.position_property,
      $.rotation_property,
      $.lcsc_property,
      $.side_property,
      $.net_assignment,
      $.spec_property,
    ),

    // spec { output 3.3V  quiescent 25mA }
    //
    // Facts about the part that only its datasheet knows. The component block
    // itself stays strict - a misspelt property there is an error - and this
    // is where a design says something the language has no keyword for, so an
    // `assert` has something to read.
    spec_property: $ => seq(
      'spec',
      '{',
      repeat($.spec_entry),
      '}',
    ),

    spec_entry: $ => seq(
      field('name', $.identifier),
      field('value', $.physical_value),
    ),

    // side bottom
    //
    // Which face of the board the part is soldered to. Saying nothing means
    // the top, unless the footprint itself is bottom-only.
    side_property: $ => seq(
      'side',
      field('face', choice('top', 'bottom')),
    ),

    // lcsc "C7593"
    //
    // The part to buy. A footprint says what the pads look like; this says
    // which part goes on them, and it is what an assembly house is given.
    lcsc_property: $ => seq(
      'lcsc',
      field('part', $.string),
    ),

    // value "330" or value 10kohm
    value_property: $ => seq(
      'value',
      field('value', choice($.string, $.physical_value)),
    ),

    // at 10mm, 8mm
    position_property: $ => seq(
      'at',
      field('x', $.dimension),
      ',',
      field('y', $.dimension),
    ),

    // rotate 90 (or rotate 90deg, rotate 90degrees)
    rotation_property: $ => seq(
      'rotate',
      field('angle', $.number),
      optional(field('unit', choice('deg', 'degrees'))),
    ),

    // pin.1 = NET_NAME (inline net assignment in component)
    net_assignment: $ => seq(
      field('pin', $.pin_identifier),
      '=',
      field('net', $.net_name),
    ),

    // net VCC { J1.1, R1.1 }
    // Anywhere a net is named.
    //
    // A schematic names nets `VBUS+`, `3V3` and `D-`, none of which the
    // identifier rule accepts, so a board carrying any of them could not be
    // written down. Quoting is the way out and it has to be accepted at every
    // site that names a net rather than only at the declaration - a net you
    // can declare and cannot reference is not usable.
    net_name: $ => choice($.identifier, $.string),

    net_definition: $ => seq(
      'net',
      field('name', $.net_name),
      optional($.net_constraint_block),
      '{',
      optional($.pin_ref_list),
      '}',
    ),

    // netclass Power [width 0.5mm] { VCC BUS_5V }
    //
    // States a rule once for a group of nets instead of repeating it on each.
    netclass_definition: $ => seq(
      'netclass',
      field('name', $.identifier),
      optional($.net_constraint_block),
      '{',
      repeat(field('member', $.net_name)),
      '}',
    ),

    // diffpair USB { USB_DP USB_DM }
    //
    // Two nets that carry one signal between them. What makes them a pair is
    // that they have to stay the same length: the receiver reads the
    // difference, and copper one net runs and the other does not is skew.
    diffpair_definition: $ => seq(
      'diffpair',
      field('name', $.identifier),
      '{',
      field('positive', $.net_name),
      field('negative', $.net_name),
      // `match` asks for the two halves to be made the same length rather
      // than merely measured. The checker has reported skew since it was
      // written; this is the word that says "and fix it".
      optional(field('match', $.diffpair_match)),
      '}',
    ),

    diffpair_match: $ => 'match',

    // Optional constraint block: net VCC [width 0.3mm] { ... }
    net_constraint_block: $ => seq(
      '[',
      repeat($.net_constraint),
      ']',
    ),

    net_constraint: $ => choice(
      $.width_constraint,
      $.clearance_constraint,
      $.current_constraint,
      $.impedance_constraint,
      $.neck_constraint,
    ),

    // neck 0.8mm for 4mm, on a net rather than on one trace
    //
    // The case this was asked for is a netclass: `netclass Mains [current
    // 10A]` gives copper millimetres wide and a 2.54mm pad pitch has nowhere
    // to put it. Saying it once on the net is the difference between a rule
    // and a note repeated on every trace of it.
    //
    // Same shape as `trace_neck` and a separate rule on purpose: the two live
    // in different blocks, and one rule reachable from both would let `neck`
    // appear where the reader does not look for it.
    neck_constraint: $ => seq(
      'neck',
      field('width', $.dimension),
      'for',
      field('length', $.dimension),
    ),

    // width 0.3mm
    width_constraint: $ => seq(
      'width',
      field('value', $.dimension),
    ),

    // clearance 0.2mm
    clearance_constraint: $ => seq(
      'clearance',
      field('value', $.dimension),
    ),

    // current 500mA or current 2A
    current_constraint: $ => seq(
      'current',
      field('value', $.current_value),
    ),

    // Current value with unit (mA or A)
    current_value: $ => seq(
      field('amount', $.number),
      field('unit', $.current_unit),
    ),

    current_unit: $ => choice('mA', 'A'),

    // impedance 90ohm
    //
    // What the net is meant to present to the signal on it. The unit is
    // written out because a bare number here would read as a width.
    impedance_constraint: $ => seq(
      'impedance',
      field('value', $.number),
      'ohm',
    ),

    // Comma-separated list of pin references
    pin_ref_list: $ => seq(
      $.pin_ref,
      repeat(seq(
        optional(','),
        $.pin_ref,
      )),
    ),

    // J1.1 or J1.VCC (component.pin)
    pin_ref: $ => seq(
      field('component', $.identifier),
      '.',
      field('pin', $.pin_identifier),
    ),

    // Pin can be a number or identifier (1, VCC, anode, cathode)
    pin_identifier: $ => choice(
      $.number,
      $.identifier,
    ),

    // Dimension: number with optional unit (10mm, 100mil, 1in, 1000nm, -5mm)
    dimension: $ => seq(
      optional(field('sign', '-')),
      field('value', $.number),
      optional(field('unit', $.unit)),
    ),

    // Units
    // `um` is a length like the rest. `oz` is not here on purpose: it is a
    // weight per square foot, a thickness of copper and of nothing else, so it
    // is taken in one position - `stackup_layer`'s thickness - rather than
    // everywhere a number can appear. `size 1oz x 2oz` is not a board.
    unit: $ => choice('mm', 'um', 'mil', 'in', 'nm'),

    // 1oz, 2oz - copper foil as every fab table states it.
    copper_weight: $ => seq(field('value', $.number), 'oz'),

    // Terminals
    identifier: $ => /[a-zA-Z_][a-zA-Z0-9_]*/,

    // Numbers: integers or decimals
    number: $ => /\d+(\.\d+)?/,

    // Strings: double-quoted
    string: $ => seq(
      '"',
      /[^"]*/,
      '"',
    ),

    // Comments
    line_comment: $ => token(seq('//', /.*/)),

    block_comment: $ => token(seq(
      '/*',
      /[^*]*\*+([^/*][^*]*\*+)*/,
      '/',
    )),

    // footprint NAME { ... }
    footprint_definition: $ => seq(
      'footprint',
      // The same rule a net name uses. A KiCad footprint is called
      // `Package_QFP:LQFP-48_7x7mm_P0.5mm` or `0805`, and neither is an
      // identifier - so the writer used to rewrite them, and a part that came
      // in as `0805` went out as `_0805`.
      field('name', $.net_name),
      '{',
      repeat($.footprint_property),
      '}',
    ),

    footprint_property: $ => choice(
      $.description_property,
      $.pad_definition,
      $.courtyard_property,
      $.silk_line,
      $.silk_circle,
    ),

    // silk line 0mm, 0mm to 2mm, 0mm width 0.15mm
    //
    // The legend the fabricator prints. A footprint without any gets the
    // courtyard outline the exporter derives, which is a box rather than
    // artwork.
    silk_line: $ => seq(
      'silk', 'line',
      field('x1', $.dimension), ',', field('y1', $.dimension),
      'to',
      field('x2', $.dimension), ',', field('y2', $.dimension),
      optional(seq('width', field('width', $.dimension))),
    ),

    // silk circle 0mm, 1mm radius 0.3mm width 0.15mm
    silk_circle: $ => seq(
      'silk', 'circle',
      field('cx', $.dimension), ',', field('cy', $.dimension),
      'radius', field('radius', $.dimension),
      optional(seq('width', field('width', $.dimension))),
    ),

    // description "text"
    description_property: $ => seq(
      'description',
      field('text', $.string),
    ),

    // pad N shape at X, Y [rotate A] size W x H [drill D]
    // pad 1 ... / pad A1 ... / pad "S1" ...
    //
    // A pad's name is a name, not a count. A USB-C receptacle names its pads
    // A1 and B4, a BGA names them by row and column, and an edge connector
    // names them whatever the datasheet says - none of which is a number, and
    // all of which this grammar refused. The board model has held a pad name
    // as a string since it was written; only the language insisted otherwise.
    pad_definition: $ => seq(
      'pad',
      field('number', choice($.number, $.identifier, $.string)),
      field('shape', $.pad_shape),
      'at',
      field('x', $.dimension),
      ',',
      field('y', $.dimension),
      // `rotate 90` turns the pad inside its footprint, the way `rotate` turns
      // a part on the board. A connector's pads often stand across the part
      // rather than along it, and without this the only way to write one was
      // to swap its width and height - which is a different pad the moment
      // it has a slot or a corner that is not square.
      optional(field('rotation', $.rotation_property)),
      'size',
      field('width', $.dimension),
      'x',
      field('height', $.dimension),
      optional(field('drill', $.drill_spec)),
      optional(field('corner', $.corner_spec)),
      optional(field('mask', $.mask_spec)),
      optional(field('clearance', $.pad_clearance_spec)),
      optional(field('paste', $.paste_spec)),
      optional(field('on', $.pad_layers)),
      optional(field('drawn', $.pad_drawn_copper)),
    ),

    // `on copper, mask` is what a pad is on when it is not what its kind is:
    // a surface pad without paste, a stencil window with no copper, a drilled
    // pad left under the mask. `from-kicad` wrote every pad as its kind.
    pad_layers: $ => seq(
      'on',
      $.pad_layer,
      repeat(seq(',', $.pad_layer)),
    ),

    pad_layer: $ => choice('copper', 'mask', 'paste'),

    // `{ fill ... line ... dot ... }` after a pad is copper drawn on it beside
    // the shape it is named by, in the pad's own frame: KiCad's custom pad, an
    // anchor with a solder jumper's half moon or a land its maker drew on it.
    // `from-kicad` wrote the anchor alone, and the bar of a jumper was gone
    // from the design without a word.
    pad_drawn_copper: $ => seq(
      '{',
      repeat(choice($.drawn_fill, $.drawn_line, $.drawn_dot)),
      '}',
    ),

    // fill 0mm, -0.2mm to 3mm, -0.2mm to 3mm, 0.2mm to 0mm, 0.2mm
    // At least three corners: two are a line, which has no inside to fill.
    drawn_fill: $ => seq(
      'fill',
      $.drawn_point,
      'to', $.drawn_point,
      repeat1(seq('to', $.drawn_point)),
    ),

    // line 0mm, 0mm to 0mm, 2mm width 0.2mm
    drawn_line: $ => seq(
      'line',
      $.drawn_point,
      repeat(seq('to', $.drawn_point)),
      'width', field('width', $.dimension),
    ),

    // dot -1mm, 0mm radius 0.25mm
    drawn_dot: $ => seq(
      'dot',
      field('centre', $.drawn_point),
      'radius', field('radius', $.dimension),
    ),

    drawn_point: $ => seq(field('x', $.dimension), ',', field('y', $.dimension)),

    // `drill 0.9mm` is a round hole; `drill 2.4mm x 1.0mm` is a slot, milled
    // along its length rather than drilled. Every USB connector, barrel jack
    // and latching header holds itself to the board through one, and until the
    // second dimension existed a design written here could not describe it.
    drill_spec: $ => seq(
      'drill',
      field('width', $.dimension),
      optional(seq('x', field('height', $.dimension))),
    ),

    // `corner 20%` is how round the corners of a `roundrect` pad are, as a
    // percentage of the pad's short side. KiCad states it on every rounded pad
    // - `(roundrect_rratio 0.2)` - and this language could not, so a board
    // imported from KiCad and written back out carried square-cornered
    // arithmetic behind a rounded word: the reader knew 20%, the writer wrote
    // `roundrect`, and reading that back gave 25%.
    corner_spec: $ => seq('corner', field('ratio', $.number), '%'),

    // `mask 0.1016mm` is how far this pad's solder mask opening runs past its
    // copper, when the pad asks for its own instead of the board's. KiCad
    // writes `(solder_mask_margin 0.1016)` inside a pad - 4 mil on a
    // through-hole connector, so the mask does not creep onto copper a
    // hand-soldered joint has to wet - and 124 of the 2623 pads in this
    // repository's KiCad files ask for one.
    mask_spec: $ => seq('mask', field('margin', $.dimension)),

    // `paste -0.05mm`, `paste -10%` or `paste -0.05mm -10%` is how far a solder
    // paste opening runs past a pad's copper: a distance every edge moves, a
    // share of its own side each edge moves, or both. On a pad it is the
    // pad's own; in the board block it is for every pad that states none.
    // KiCad writes `solder_paste_margin` and `solder_paste_margin_ratio` on a
    // pad or footprint, and `pad_to_paste_clearance` on a board.
    paste_spec: $ => seq(
      'paste',
      choice(
        seq(field('margin', $.dimension), optional(field('share', $.paste_share))),
        field('share', $.paste_share),
      ),
    ),

    paste_share: $ => seq(optional(field('sign', '-')), field('value', $.number), '%'),

    // `clearance 0.25mm` is how far other copper keeps from this pad, when the
    // pad asks for its own figure instead of its net's. KiCad writes
    // `(clearance 0.25)` inside a pad, or inside a footprint for each pad that
    // states none, and 12 of the 132 KiCad boards the checker is compared on
    // state one on a footprint, 16 on 69 pads.
    pad_clearance_spec: $ => seq('clearance', field('distance', $.dimension)),

    pad_shape: $ => choice('rect', 'circle', 'roundrect', 'oblong'),

    // courtyard W x H [at X, Y]
    //
    // Centred on the footprint's origin unless `at` says where its centre is.
    // A KiCad footprint's origin is often pin 1, not the middle of the part,
    // and a courtyard written without its place came back centred on pin 1.
    courtyard_property: $ => seq(
      'courtyard',
      field('width', $.dimension),
      'x',
      field('height', $.dimension),
      optional(seq(
        'at',
        field('x', $.dimension),
        ',',
        field('y', $.dimension),
      )),
    ),

    // zone NAME { ... }, keepout NAME { ... }, flex NAME { ... } or
    // region NAME { ... }
    zone_definition: $ => seq(
      // `flex` is the third: the part of a rigid-flex board that bends. Not a
      // keepout - copper crosses it, that is what it is for - and not a pour.
      //
      // `region` is the fourth, and it means nothing on its own: an area with
      // a name, so that something else can point at it. A stackup layer that
      // says `core 1mm covers rigid_left` needs a name for the rigid end, and
      // the three kinds above all carry a meaning the rigid end does not have
      // - it is not poured, nothing is kept out of it, and it does not bend.
      field('kind', choice('zone', 'keepout', 'flex', 'region')),
      // The same rule a net name uses: a pour is usually named after the net
      // it fills, and `VBUS+` is not an identifier. Writing it bare would
      // produce a file this project cannot read back, which is how the
      // importer came to drop such a zone with a comment.
      optional(field('name', $.net_name)),
      '{',
      repeat($.zone_property),
      '}',
    ),

    zone_property: $ => choice(
      $.zone_bounds,
      $.zone_layer,
      $.zone_net,
      $.zone_stitch,
      $.zone_radius,
      $.zone_hatch,
      $.zone_priority,
      $.zone_clearance,
      $.zone_min_width,
      $.zone_thermal,
      $.zone_pads,
      $.zone_islands,
    ),

    // priority 1
    //
    // Which pour keeps the ground two of them are drawn over: the higher
    // number, as in KiCad. A whole number; a pour that states none has 0.
    zone_priority: $ => seq(
      'priority',
      field('value', $.number),
    ),

    // clearance 0.5mm, min_width 0.25mm, thermal 0.5mm spoke 0.5mm,
    // pads spokes, islands removed
    //
    // How the pour is filled, one figure a word: what it keeps from copper of
    // another net, the narrowest copper it pours, the gap round a pad of its
    // own net and the spokes across it, how its own pads are joined, and what
    // becomes of a piece no copper of its net reaches. A figure the pour does
    // not state is the one of the house. They are the figures a KiCad zone
    // states, so a board read from KiCad and saved keeps them.
    zone_clearance: $ => seq(
      'clearance',
      field('value', $.dimension),
    ),

    zone_min_width: $ => seq(
      'min_width',
      field('value', $.dimension),
    ),

    zone_thermal: $ => seq(
      'thermal',
      field('gap', $.dimension),
      'spoke',
      field('spoke', $.dimension),
    ),

    zone_pads: $ => seq(
      'pads',
      field('join', choice('spokes', 'spokes_on_drilled', 'solid', 'none')),
    ),

    // islands kept | islands removed | islands below 10
    //
    // The area after `below` is in square millimetres, as KiCad states it.
    zone_islands: $ => seq(
      'islands',
      choice(
        field('keep', choice('kept', 'removed')),
        seq('below', field('area', $.number)),
      ),
    ),

    // hatch 0.3mm pitch 1mm
    //
    // Fill this pour as a mesh rather than as a sheet: copper lines of the
    // stated width, centre to centre at the stated pitch, crossing at right
    // angles. IPC-2223 asks for one in a flex area - a sheet of copper over a
    // fold takes the strain across an unbroken surface and cracks where the
    // fold begins - and a hatch is also how a plane is kept light on a board
    // that has to flex or lose weight.
    //
    // Two dimensions rather than one: the width is the copper and the pitch is
    // the spacing, and a design that states only one of them has said nothing
    // about the other.
    zone_hatch: $ => seq(
      'hatch',
      field('width', $.dimension),
      'pitch',
      field('pitch', $.dimension),
    ),

    // radius 3mm
    //
    // How tightly the board is folded here. A fact about the product rather
    // than about the outline - the same ribbon is folded flat in one case and
    // round a battery in another - so it is said where the bend is named.
    //
    // Only a `flex` region has one. Nothing is folded along a pour or a
    // keepout, and a named area is a rectangle with a name on it.
    zone_radius: $ => seq(
      'radius',
      field('radius', $.dimension),
    ),

    // stitch 5mm
    //
    // Tie the two sides of a plane together with a field of vias at this
    // pitch. A plane on a two-layer board is two planes until something
    // joins them.
    zone_stitch: $ => seq(
      'stitch',
      field('pitch', $.dimension),
    ),

    // bounds X1, Y1 to X2, Y2
    zone_bounds: $ => seq(
      'bounds',
      field('min_x', $.dimension),
      ',',
      field('min_y', $.dimension),
      'to',
      field('max_x', $.dimension),
      ',',
      field('max_y', $.dimension),
    ),

    // layer top | bottom | all
    zone_layer: $ => seq('layer', field('name', $.layer_name)),

    // Both spellings, in both blocks. A zone took `top` and a trace took
    // `Top`, so the same property name was an error in one place and correct
    // in the other depending on a capital letter - a trap the guide could
    // document but not fix.
    layer_name: $ => choice('top', 'bottom', 'all', 'Top', 'Bottom', 'All'),

    // net NETNAME (for copper pour zones)
    //
    // `net_name`, not `identifier`: a pour is poured to a net, and a net can
    // be called `VBUS+` or `3V3`. `net_definition` and `pad_definition` both
    // grew a quoted form; this was the last name in the language without one,
    // so a ground plane on a net the identifier rule refuses could be held in
    // the model and never written down.
    zone_net: $ => seq('net', field('net', $.net_name)),

    // ========================================================================
    // Manual Trace Definitions
    // ========================================================================

    // trace NET_NAME { from PIN to PIN [via X, Y] [layer L] [width W] [locked] }
    trace_definition: $ => seq(
      'trace',
      field('net', $.net_name),
      '{',
      repeat($._trace_property),
      '}',
    ),

    _trace_property: $ => choice(
      $.trace_from,
      $.trace_to,
      $.trace_via,
      $.trace_path,
      $.trace_arc,
      $.trace_layer,
      $.trace_width,
      $.trace_locked,
      $.trace_neck,
    ),

    // neck 0.8mm for 4mm
    //
    // How narrow the copper may get on the way into a pad, and how far it may
    // run at that width. A short length of thin copper does not have time to
    // heat, which is why a trace carrying amps can still land on a 2.54mm
    // pitch - and the length is stated so the checker can measure the claim
    // rather than trust it.
    trace_neck: $ => seq(
      'neck',
      field('width', $.dimension),
      'for',
      field('length', $.dimension),
    ),

    // from R1.1
    trace_from: $ => seq(
      'from',
      field('pin', $.pin_ref),
    ),

    // to C1.1
    trace_to: $ => seq(
      'to',
      field('pin', $.pin_ref),
    ),

    // via 5mm, 8mm [drill 0.3mm] (waypoint position with optional drill size)
    // via 12mm,10mm [drill 0.3mm] [layers Top to Inner1]
    //
    // Without a layer pair a via goes through the board, which is what every
    // via written in this language was until the pair existed - the viewer,
    // the drill export and the hole rule all read a span the DSL could not
    // state.
    trace_via: $ => seq(
      'via',
      field('x', $.dimension),
      ',',
      field('y', $.dimension),
      optional(seq('drill', field('drill', $.dimension))),
      optional(seq(
        'layers',
        field('start_layer', $.trace_layer_name),
        'to',
        field('end_layer', $.trace_layer_name),
      )),
    ),

    // path 10mm,12mm -> 15mm,12mm -> 15mm,8mm (explicit polyline geometry)
    trace_path: $ => seq(
      'path',
      $.path_point,
      repeat(seq('->', $.path_point)),
    ),

    // arc centre 15mm,10mm sweep 90
    //
    // A curve continues from wherever the copper already is, and states the
    // centre it turns about and how far it turns. Two points and a radius
    // would be shorter to write and would not say which of the two arcs that
    // describes - the short way round or the long way - and every neighbouring
    // format answers that differently. A centre and a sweep need no
    // convention. The turn is counter-clockwise, which is the direction angles
    // grow in, unless the arc says `clockwise`.
    //
    // `start` is for a file a tool wrote rather than a person: the writer
    // states where each curve begins so a saved board does not depend on the
    // order its traces come out of the world in.
    trace_arc: $ => seq(
      'arc',
      optional(seq(
        'start',
        field('sx', $.dimension),
        ',',
        field('sy', $.dimension),
      )),
      'centre',
      field('cx', $.dimension),
      ',',
      field('cy', $.dimension),
      'sweep',
      field('sweep', $.number),
      optional(field('unit', choice('deg', 'degrees'))),
      optional(field('direction', 'clockwise')),
    ),

    path_point: $ => seq(
      field('x', $.dimension),
      ',',
      field('y', $.dimension),
    ),

    // layer Top or layer Bottom
    trace_layer: $ => seq(
      'layer',
      field('name', $.trace_layer_name),
    ),

    trace_layer_name: $ => choice(
      'Top',
      'Bottom',
      'Inner1',
      'Inner2',
      'Inner3',
      'Inner4',
      'top',
      'bottom',
      'inner1',
      'inner2',
      'inner3',
      'inner4',
    ),

    // width 0.3mm
    trace_width: $ => seq(
      'width',
      field('value', $.dimension),
    ),

    // locked (keyword only, no value)
    trace_locked: $ => 'locked',

    // ========================================================================
    // DSL v2: Modules, Interfaces, Imports, Asserts, Physical Units
    // ========================================================================

    // import "path" | import Name from "path" | import Name1, Name2 from "path"
    import_statement: $ => choice(
      seq('import', field('path', $.string)),
      seq('import', field('names', $.import_name_list), 'from', field('path', $.string)),
    ),

    import_name_list: $ => seq(
      $.identifier,
      repeat(seq(',', $.identifier)),
    ),

    // module Name { definitions... pin declarations... }
    module_definition: $ => seq(
      'module',
      field('name', $.identifier),
      '{',
      repeat(choice($._module_body_item)),
      '}',
    ),

    _module_body_item: $ => choice(
      $.component_definition,
      $.net_definition,
      $.pin_declaration,
      // The module promises to expose an interface's pins.
      $.implements_clause,
      $.assert_statement,
      // A module can be built from other modules.
      $.module_instance,
    ),

    // implements I2C
    //
    // A claim the checker holds the module to: every pin the interface
    // declares has to be a pin the module exposes. Written one per line, the
    // way `pin` is, so a module implementing two interfaces reads as two
    // statements rather than a list.
    implements_clause: $ => seq(
      'implements',
      field('interface', $.identifier),
    ),

    // use Module as Name [at X, Y] [rotate A] { PIN = net, ... }
    //
    // Instantiates a module: its components are placed with the instance name
    // as a prefix, and each of its exposed pins is wired to a net in the
    // enclosing design.
    module_instance: $ => seq(
      'use',
      field('module', $.identifier),
      'as',
      field('name', $.identifier),
      optional(field('position', $.position_property)),
      optional(field('rotation', $.rotation_property)),
      '{',
      repeat($.port_connection),
      '}',
    ),

    // PIN = net
    port_connection: $ => seq(
      field('pin', $.identifier),
      '=',
      field('net', $.identifier),
    ),

    // interface Name { pin declarations... }
    interface_definition: $ => seq(
      'interface',
      field('name', $.identifier),
      '{',
      repeat($.pin_declaration),
      '}',
    ),

    // pin Name
    pin_declaration: $ => seq(
      'pin',
      field('name', $.identifier),
    ),

    // accept "courtyard-clearance" on J1, J2 because "one shroud covers both"
    //
    // A finding the designer has looked at and will build. The kind is quoted
    // because it is the checker's word and not the language's: it is written
    // exactly as `cypcb check` prints it. The reason is not optional - a
    // finding put aside without one is a finding somebody has to look at again.
    accept_statement: $ => seq(
      'accept',
      field('finding', $.string),
      'on',
      field('subject', $.accept_subject),
      repeat(seq(',', field('subject', $.accept_subject))),
      'because',
      field('reason', $.string),
    ),

    // J1, U1.4 or net VCC
    accept_subject: $ => choice(
      seq('net', field('net', $.net_name)),
      $.pin_ref,
      field('part', $.identifier),
    ),

    // assert expression
    assert_statement: $ => seq(
      'assert',
      field('expression', $.assert_expression),
    ),

    assert_expression: $ => choice(
      $.assert_comparison,
      $.assert_within,
    ),

    // expr op expr (e.g., R1.value >= 10kohm)
    assert_comparison: $ => seq(
      field('left', $.assert_operand),
      field('op', $.comparison_operator),
      field('right', $.assert_operand),
    ),

    // expr within value +/- tolerance (e.g., R1.value within 10kohm +/- 5%)
    assert_within: $ => seq(
      field('left', $.assert_operand),
      'within',
      field('target', $.physical_value),
    ),

    assert_operand: $ => choice(
      $.qualified_name,
      $.physical_value,
      $.dimension,
      $.number,
    ),

    // Dotted name: R1.value, board.layers, etc.
    qualified_name: $ => seq(
      $.identifier,
      repeat1(seq('.', $.identifier)),
    ),

    comparison_operator: $ => choice('==', '!=', '>=', '<=', '>', '<'),

    // Physical value: number + physical_unit + optional tolerance
    physical_value: $ => seq(
      field('value', $.number),
      field('unit', $.physical_unit),
      optional(field('tolerance', $.tolerance)),
    ),

    // Tolerance: +/- N% | +/- N unit | to physical_value
    tolerance: $ => choice(
      $.tolerance_plus_minus,
      $.tolerance_range,
    ),

    // +/- 5% or +/- 0.1V
    tolerance_plus_minus: $ => seq(
      '+/-',
      field('value', $.number),
      field('kind', choice('%', $.physical_unit)),
    ),

    // to physical_value (e.g., 100nF to 220nF)
    tolerance_range: $ => seq(
      'to',
      field('upper', seq($.number, $.physical_unit)),
    ),

    // All electrical unit suffixes
    physical_unit: $ => choice(
      // Resistance
      'ohm', 'kohm', 'Mohm',
      // Capacitance
      'pF', 'nF', 'uF', 'mF',
      // Inductance
      'nH', 'uH', 'mH', 'H',
      // Voltage
      'mV', 'V', 'kV',
      // Current. The note that used to sit here said mA and A were "already
      // handled by current_unit"; they were not listed, so `assert X >= 1A`
      // would not parse while `current 2A` did.
      'uA', 'mA', 'A',
      // Frequency
      'Hz', 'kHz', 'MHz', 'GHz',
      // Power
      'mW', 'W',
    ),
  },
});
