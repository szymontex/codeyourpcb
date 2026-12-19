//! Score command implementation.
//!
//! Routes a board - `.cypcb` or `.kicad_pcb` - and outputs a quality score
//! breakdown as JSON.
//! Uses the `score_board()` function from `cypcb_autoroute::scoring` to
//! compute all 7 routing quality metrics.

use clap::Args;
use miette::{IntoDiagnostic, Result, WrapErr};
use std::path::PathBuf;

use cypcb_autoroute::scoring::{score_board, ScoreWeights};
use cypcb_autoroute::{route_board, AutorouteConfig};
use cypcb_drc::DesignRules;
use cypcb_router::apply_routes;
use cypcb_world::footprint::FootprintLibrary;
use cypcb_world::sync_ast_to_world;
use cypcb_world::BoardWorld;

/// What `score` prints: the metrics, and the table they were counted against.
#[derive(serde::Serialize)]
struct Scored<'a> {
    preset: &'a str,
    #[serde(flatten)]
    score: &'a cypcb_autoroute::scoring::RoutingScore,
}

/// Route a board and print quality metrics as JSON.
///
/// The board arrives unrouted: this routes it and grades what it laid. The
/// help line used to call it "a routed .cypcb file" in the same sentence as
/// "routes the board", and named one of the two formats it reads.
#[derive(Args)]
pub struct ScoreCommand {
    /// Input board: a `.cypcb` design or a `.kicad_pcb` file
    #[arg(value_name = "FILE")]
    pub file: PathBuf,

    // `--weights` used to live here, hidden, documented as "future-proofing -
    // currently uses equal defaults". It was read nowhere: the scoring call
    // has always used `ScoreWeights::default()`. A hidden option that is
    // accepted and ignored is a promise nobody can see and nothing keeps.
    /// Fabrication rules to score against.
    ///
    /// A score is a count of violations against somebody's rules, so which
    /// rules decides the number. This used to be JLCPCB whatever the board was
    /// for.
    #[arg(long)]
    pub preset: Option<String>,
}

impl ScoreCommand {
    /// Run the score command.
    pub fn run(&self) -> Result<()> {
        // A KiCad board is a board. `check`, `export` and `route` have gone
        // through `board_source` for a while; this command did not, so
        // `cypcb score board.kicad_pcb` handed a `(kicad_pcb ...)` file to the
        // DSL parser and printed thirty-five diagnostics about missing net
        // names on lines of perfectly good KiCad. The benchmark fixtures this
        // project measures the router with are all KiCad files - the one
        // command whose whole job is to put a number on a routed board could
        // not read any of them.
        if crate::board_source::is_kicad(&self.file) {
            let loaded = crate::board_source::load_kicad(&self.file)?;
            return self.score_world(loaded.world, loaded.library);
        }

        // Read input file
        let source = std::fs::read_to_string(&self.file)
            .into_diagnostic()
            .wrap_err_with(|| format!("Failed to read {}", self.file.display()))?;

        // Parse source
        let result = cypcb_parser::parse(&source);

        if result.has_errors() {
            for err in result.errors {
                eprintln!("{:?}", miette::Report::new(err));
            }
            return Err(miette::miette!("Parse errors in {}", self.file.display()));
        }

        let ast = result.value;

        // Bring in whatever the file imports, resolved against its own
        // directory. Errors are collected rather than fatal so the rest of the
        // design is still checked.
        let mut import_errors = Vec::new();
        let ast = cypcb_parser::resolve_imports(&ast, &self.file, &mut import_errors);
        for error in &import_errors {
            eprintln!("Import error: {error}");
        }

        // Build world from AST
        let mut world = BoardWorld::new();
        let mut library = cypcb_library::design::footprint_library_for(&ast, &self.file);
        let sync_result = sync_ast_to_world(&ast, &source, &mut world, &mut library);

        if !sync_result.errors.is_empty() {
            for err in &sync_result.errors {
                eprintln!("{:?}", miette::Report::new(err.clone()));
            }
            return Err(miette::miette!(
                "Semantic errors in {}",
                self.file.display()
            ));
        }

        // The same warnings `check` prints: what the board did not say.
        for warning in &sync_result.warnings {
            eprintln!("{:?}", miette::Report::new(warning.clone()));
        }

        self.score_world(world, library)
    }

    /// Score a board that is already in the model, however it was read.
    fn score_world(&self, mut world: BoardWorld, library: FootprintLibrary) -> Result<()> {
        // The table `check` would use: named by the caller, then by the board,
        // then JLCPCB for the board's layer count.
        let preset = crate::preset_choice::resolve(self.preset.as_deref(), &world)?;
        let rules = cypcb_drc::ruleset_for_world(preset, &world);

        // Score the board in front of us, and route only a board that has no
        // copper yet.
        //
        // This used to route unconditionally. A file that already carries
        // traces parses them as `Manual`, and `apply_routes` only clears
        // `Autorouted` ones - so scoring a routed board laid a second routing
        // on top of the first and measured the pile. Measured on
        // examples/blink.cypcb routed with `--in-house`: 11 violations from
        // `score` against 6 from `cypcb check` on the same file.
        let already_routed = {
            let ecs = world.ecs_mut();
            let mut query = ecs.query::<&cypcb_world::components::trace::Trace>();
            query.iter(ecs).count()
        };

        if already_routed == 0 {
            // Which router, said out loud. `cypcb route` ranks every
            // default variant and keeps the best; this routes once with the defaults,
            // because scoring is a measurement of a board rather than a search
            // for one. The two therefore grade different copper from the same
            // file, and a reader comparing the numbers deserves to know that
            // before wondering which is wrong.
            // Counted from the list, so the sentence cannot fall behind it.
            eprintln!(
                "No traces in the file - routing it once with the default settings. \
                 `cypcb route` ranks {} variants and keeps the best, so it produces a \
                 different board.",
                cypcb_autoroute::variant::default_variant_configs().len()
            );
            let config = AutorouteConfig::one_run();
            let routing_result = route_board(&mut world, &library, &rules, &config);
            apply_routes(&mut world, &routing_result);
        } else {
            eprintln!("Scoring the {already_routed} trace(s) the file carries.");
        }

        // Rebuild spatial index with traces for accurate scoring
        world.rebuild_spatial_index_from_library(&library);

        // Score the routed board
        let weights = ScoreWeights::default();
        // The rules the board is being scored against, not a fixed fab.
        let drc_rules = DesignRules::from_constraints(&preset.constraints());
        let score = score_board(&mut world, &drc_rules, &weights);

        // Output as pretty JSON, led by the table it was scored against. The
        // doc on `--preset` says which rules decide the number, and the number
        // used to arrive without them.
        let json = serde_json::to_string_pretty(&Scored {
            preset: preset.name(),
            score: &score,
        })
        .into_diagnostic()
        .wrap_err("Failed to serialize RoutingScore to JSON")?;

        println!("{json}");

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_score_command_parses() {
        use clap::Parser;

        #[derive(Parser)]
        struct TestCli {
            #[command(flatten)]
            score: ScoreCommand,
        }

        let cli = TestCli::parse_from(["test", "design.cypcb"]);
        assert_eq!(cli.score.file, PathBuf::from("design.cypcb"));
        // The preset is what decides the number this command prints. The flag
        // no longer carries a default, because a default in the flag cannot be
        // told apart from a caller asking for JLCPCB - the board says which fab
        // it is for, and `preset_choice::resolve` falls back to JLCPCB when
        // neither the flag nor the board does.
        assert_eq!(cli.score.preset, None);
    }
}
