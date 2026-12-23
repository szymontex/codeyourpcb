/**
 * TypeScript interfaces matching Rust BoardSnapshot
 * These types will be used when receiving data from the WASM module
 */

/** A finding the design accepts with an `accept` statement, and why. */
export interface AcceptedInfo {
  finding: ViolationInfo;
  reason: string;
}

export interface BoardSnapshot {
  board: BoardInfo | null;
  components: ComponentInfo[];
  nets: NetInfo[];
  violations: ViolationInfo[];
  /** Findings the design accepts, each with its reason (absent from older snapshots) */
  accepted?: AcceptedInfo[];
  traces: TraceInfo[];
  vias: ViaInfo[];
  ratsnest: RatsnestInfo[];
  /** Copper pours, as the copper they become (absent from older snapshots) */
  pours?: PourInfo[];
  /** Teardrops: copper where a track meets a land, one polygon each (absent when the board has none) */
  teardrops?: TeardropInfo[];
  /** Zones as the design states them, sent to the engine so it can fill them */
  zones?: ZoneInfo[];
  /**
   * The stack the design says it wants pressed, when it says.
   *
   * A stack is the one part of a design that is a table rather than a list of
   * statements, and until this field existed the language was the only way to
   * see any of it.
   */
  stackup?: StackupInfo;
}

/**
 * A zone as written: an outline, a layer and possibly a net.
 *
 * The host parses these because it holds the source text. What they become -
 * copper cut around every pad and trace on the layer - is computed in the
 * engine and comes back as `pours`, so the screen and the Gerber cannot
 * disagree.
 */
export interface ZoneInfo {
  /** Name the design gave it, empty when it gave none */
  name: string;
  /**
   * `"pour"` for copper, `"keepout"` for an area nothing may enter, `"flex"`
   * for the part of the board that bends, `"region"` for an area that means
   * nothing on its own and is there to be pointed at by name.
   *
   * A flexible region is none of the other two - copper crosses it, which is
   * what it is for - and it was missing from this list while the engine had
   * been sending it since rigid-flex shipped.
   */
  kind: string;
  /** Layers it covers, as a layer mask: bit 0 top, bit 1 bottom */
  layer_mask: number;
  /** Net name it pours to, empty when it names none */
  net: string;
  /** Its box: [min x, min y, max x, max y] in nm */
  bounds: [number, number, number, number];
  /** The corners it was drawn with, in nm, when it is not a rectangle. Absent for a rectangle, which is its `bounds`. */
  outline?: [number, number][];
}

/**
 * A copper pour, as the copper it actually becomes.
 *
 * The engine sends the rectangles a fabricator receives, not the zone the
 * designer drew: a plane is its outline minus every piece of foreign copper
 * and the clearance around it. Drawing the outline would hide exactly the
 * mistakes a pour causes - a plane swallowing a pad, an island cut off from
 * the net it is meant to be.
 */
export interface PourInfo {
  /** Net name this pour belongs to, empty when it names none */
  net: string;
  /** Copper layers it covers, as a layer mask */
  layer_mask: number;
  /** The filled copper: [min x, min y, max x, max y] in nm */
  rects: [number, number, number, number][];
  /** The filled copper of a pour drawn as a polygon: convex pieces, corners in nm. Absent for a rectangle pour. */
  polygons?: [number, number][][];
}

/**
 * A teardrop, as the copper it is: a polygon on one layer, on one net.
 *
 * The copper the checker measures and the Gerber carries, sent so the screen
 * shows what the fabricator receives.
 */
export interface TeardropInfo {
  /** Net name it belongs to, empty when the board names none */
  net: string;
  /** The one copper layer it is on, as a layer mask: bit 0 top, bit 1 bottom, then the inner layers */
  layer_mask: number;
  /** The corners in order round the shape: [x, y] in nm */
  points: [number, number][];
}

/**
 * A DRC violation for display in the viewer
 */
export interface ViolationInfo {
  /** Violation type: clearance, drill-size, unconnected-pin, etc. */
  kind: string;
  /**
   * 1-based line of the definition this is about, when the model knows it.
   *
   * A violation is discovered in board coordinates, not source ones, so this
   * comes from the offending entity's own span. Absent for a violation the
   * model cannot trace back to a definition.
   */
  line?: number;
  /** 1-based column, alongside `line`. */
  column?: number;
  /** X location in nanometers */
  x_nm: number;
  /** Y location in nanometers */
  y_nm: number;
  /** Human-readable message */
  message: string;
  /**
   * The copper this is about, where it is an area rather than a point:
   * [min x, min y, max x, max y] in nm.
   *
   * A clearance fault happens at a place. An orphaned pour island is a sheet,
   * and zooming to its centre shows copper that looks like every other part of
   * the plane.
   */
  area?: [number, number, number, number];
}

export interface BoardInfo {
  name: string;
  width_nm: number;
  height_nm: number;
  layer_count: number;
  /**
   * The board's real edge, when the design states one.
   *
   * `[x, y]` pairs in nanometres, closing back on the first. Absent means the
   * board is the rectangle `width_nm` by `height_nm` describes - which is what
   * this screen drew for every board, whatever shape it was, until the outline
   * reached the snapshot.
   */
  outline?: Array<[number, number]>;
}

export interface ComponentInfo {
  refdes: string;
  value: string;
  x_nm: number;
  y_nm: number;
  rotation_mdeg: number;
  footprint: string;
  pads: PadInfo[];
  /** Component body width in nanometers (from footprint bounds). */
  body_width_nm: number;
  /** Component body height in nanometers (from footprint bounds). */
  body_height_nm: number;
  /**
   * The catalogue part the design names, when it names one.
   *
   * Read from the model rather than out of the source text: this used to be a
   * regular expression over the raw `.cypcb`, which is a second reader of the
   * language and the thing `docs/one-parser.md` exists to prevent.
   */
  lcsc?: string;
  /**
   * Which face of the board the part is soldered to.
   *
   * The pads already say it - a bottom part's pads carry bottom-copper layer
   * bits and mirrored coordinates - but its ink does not: silkscreen and the
   * body outline come from a footprint that has no layer of its own, so
   * without this the browser prints a bottom part's legend on the top of the
   * board. Optional because a snapshot built by hand need not state it, and
   * absent means the top.
   */
  side?: 'top' | 'bottom';
  /** Optional path/key to a GLB 3D model file (null until populated). */
  model_3d: string | null;
  /** Silkscreen shapes (outlines, markers, text) relative to component origin */
  silk: SilkShape[];
}

/**
 * A silkscreen drawing primitive, relative to component origin.
 * Coordinates in nanometers.
 */
/**
 * A shape names no side. The engine keeps one legend per footprint and prints
 * it on the face the part is on, so the part's `side` decides for every shape
 * of it - in the Gerber, in the 2D view and in the 3D view alike. A `layer` on
 * a shape was read by the 3D view alone and sent by nobody the engine hears
 * from; the engine now refuses the field.
 */
export type SilkShape =
  | { type: 'segment'; x1: number; y1: number; x2: number; y2: number; width: number }
  | { type: 'circle'; cx: number; cy: number; radius: number; width: number }
  | { type: 'arc'; cx: number; cy: number; radius: number; startAngle: number; endAngle: number; width: number };

export interface PadInfo {
  number: string;
  x_nm: number;
  y_nm: number;
  width_nm: number;
  height_nm: number;
  shape: string;
  layer_mask: number;
  /** Narrow dimension of the hole, which for a round one is its diameter. */
  drill_nm: number | null;
  /** `[width, height]` when the hole is a slot, milled rather than drilled. */
  slot_nm?: [number, number] | null;
  /**
   * Where the hole is from the pad's middle, `[dx, dy]` in nanometres in the
   * footprint's frame (y up) - absent when the hole is in the middle of its
   * copper, which is nearly every hole.
   */
  hole_offset_nm?: [number, number] | null;
  /**
   * The copper drawn on the pad beside its anchor, as convex pieces in the
   * footprint's frame (y up), the pad's own turn already taken up - absent
   * when the pad has none, which is nearly every pad.
   */
  drawn?: DrawnPieceInfo[];
}

/**
 * A convex piece of copper drawn on a pad: its core - one point, the two ends
 * of a line, or the corners of a polygon - grown by `radius_nm`.
 */
export interface DrawnPieceInfo {
  /** `[x, y]` in nanometres in the footprint's frame, y up. */
  core: [number, number][];
  radius_nm: number;
}

export interface NetInfo {
  name: string;
  id: number;
  connections: PinRef[];
  /** Trace width constraint in nm (from `[width 0.3mm]`). */
  width_nm?: number;
  /** Clearance constraint in nm (from `[clearance 0.2mm]`). */
  clearance_nm?: number;
  /** Current constraint in milliamps (from `[current 2A]`). */
  current_ma?: number;
}

export interface PinRef {
  component: string;
  pin: string;
}

/**
 * A single segment of a trace (line from start to end)
 */
export interface TraceSegmentInfo {
  start_x: number;
  start_y: number;
  end_x: number;
  end_y: number;
  /** The width this segment runs at, when it is not the trace's */
  width?: number;
}

/**
 * Trace information for rendering
 */
export interface CurveInfo {
  /** Centre X in nanometres */
  centre_x: number;
  /** Centre Y in nanometres */
  centre_y: number;
  /** Radius in nanometres */
  radius: number;
  /** Where the curve starts, in degrees counter-clockwise from +X */
  start_degrees: number;
  /** How far it turns, in degrees. Negative turns clockwise. */
  sweep_degrees: number;
}

export interface TraceInfo {
  /** Entity index for selection/hit-testing */
  id: number;
  segments: TraceSegmentInfo[];
  width: number;
  layer: string;
  net_name: string;
  locked: boolean;
  /**
   * The curve this copper was drawn as, when it was drawn as one.
   *
   * The segments are still the copper and are still what a hit test measures.
   * This is what a canvas can draw in one call instead of a dozen facets.
   */
  curve?: CurveInfo | null;
}

/**
 * Via information for rendering
 */
export interface ViaInfo {
  /** Entity index for selection/hit-testing */
  id: number;
  x: number;
  y: number;
  drill: number;
  outer_diameter: number;
  net_name: string;
  /**
   * Layer the via starts on, named the way the DSL names it.
   *
   * Absent on snapshots made before the span was carried, and a via that says
   * nothing goes through - which is what every via was until then.
   */
  start_layer?: string;
  /** Layer the via ends on. */
  end_layer?: string;
}

/**
 * Ratsnest line for unrouted connections
 */
export interface RatsnestInfo {
  start_x: number;
  start_y: number;
  end_x: number;
  end_y: number;
  net_name: string;
}


/** A stack as the design states it. */
export interface StackupInfo {
  /** Every layer, top to bottom. */
  layers: StackupLayerInfo[];
  /** The surface finish asked for, empty when none. */
  finish: string;
  /** Copper on the routed outline. */
  edges_plated: boolean;
  /** Plated holes cut in half by the outline. */
  castellated_pads: boolean;
  /** `''`, `'plain'` or `'bevelled'`. */
  edge_connector: string;
  /** The fabricator holds the dielectric to this stack. */
  impedance_controlled: boolean;
  /** The drill spans this build makes, as pairs of layer names. */
  drill_pairs: [string, string][];
  /** The whole stack in nanometres, absent when any layer stated no thickness. */
  total_thickness_nm?: number;
  /**
   * The build over each area a layer stops at, in the order the stack names
   * them. Empty on a board whose layers stop nowhere.
   *
   * Computed in the engine, because the filter that decides which layers are
   * over an area is the same one the fabricator's document asks.
   */
  areas: StackupAreaInfo[];
}

/** The stack over one named area of the board. */
export interface StackupAreaInfo {
  /** The area's own name, as the design spelled it. */
  name: string;
  /** Which entries of `StackupInfo.layers` are pressed over it, by index. */
  layers: number[];
  /** How thick the board is there, absent when a layer there stated nothing. */
  thickness_nm?: number;
}

/** One entry of a stack, with every sheet it is pressed from. */
export interface StackupLayerInfo {
  /** `copper`, `prepreg`, `core`, `mask`, `silk`, `paste`, `coverlay`, `stiffener`. */
  kind: string;
  /** What the fabricator calls it, empty when the design did not say. */
  name: string;
  /** Its own first sheet, in nanometres. */
  thickness_nm?: number;
  /** Every sheet including the first: a slot is not one sheet of laminate. */
  sheets_nm: number[];
  /** The whole slot, first sheet plus the rest. */
  slot_thickness_nm?: number;
  /** The laminate or foil, empty when unstated. */
  material: string;
  /** The colour asked for. Mask and silkscreen only. */
  color: string;
  /** Dielectric constant in thousandths. */
  dk_x1000?: number;
  /** Loss tangent in millionths. */
  df_x1000000?: number;
  /**
   * The area this layer stops at, empty when it runs the whole panel.
   *
   * `stiffener 0.2mm outside bend` is a layer pressed over part of the panel.
   * The 3D view reads this instead of the rule it used to apply - "a stiffener
   * is not in the bend" - which is true of a stiffener and of nothing else.
   */
  coverage_region: string;
  /** `true` for `covers`, `false` for `outside`. Ask about the region first. */
  coverage_covers: boolean;
}
