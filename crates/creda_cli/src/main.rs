//! The `creda` command line tool.

mod info;
mod power_up;

use std::fs;
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Args, Parser, Subcommand, ValueEnum};
use creda_core::elab::elaborate;
use creda_core::netlist::Netlist;
use creda_sim::{Delay, Engine, Options, PowerUp};
use creda_wave::replay;
use creda_wave::vcd::Vcd;

#[derive(Parser)]
#[command(name = "creda", version, about = "CReda digital design tool")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Load a Yosys JSON netlist and describe it.
    Info {
        #[command(flatten)]
        design: Design,
        /// Print only `<cell type> <count>` lines, for comparing with Yosys.
        #[arg(long)]
        cells: bool,
    },
    /// Simulate, driving the inputs from a reference VCD file.
    Sim {
        #[command(flatten)]
        design: Design,
        #[command(flatten)]
        run: Run,
        /// Write the simulated waveforms to this VCD file.
        #[arg(long)]
        vcd: Option<PathBuf>,
        /// Delay model.
        #[arg(long, value_enum, default_value = "zero")]
        delay: DelayArg,
    },
    /// Simulate as `sim` does and compare every signal with the reference.
    /// Exits with failure at the first difference.
    Compare {
        #[command(flatten)]
        design: Design,
        #[command(flatten)]
        run: Run,
    },
    /// Print a Verilog module that gives a reference simulation of the
    /// netlist the same power-up state as creda: the initial values the
    /// design declares, and zero elsewhere if asked.
    PowerUp {
        #[command(flatten)]
        design: Design,
        /// Verilog path of the design instance in the testbench.
        #[arg(long, default_value = "tb.dut")]
        scope: String,
        /// What state with no declared initial value starts as.
        #[arg(long, value_enum, default_value = "x")]
        powerup: PowerUpArg,
    },
}

#[derive(Args)]
struct Design {
    /// Netlist written by Yosys `write_json`.
    netlist: PathBuf,
    /// Top module, if the netlist does not mark one.
    #[arg(long)]
    top: Option<String>,
}

#[derive(Args)]
struct Run {
    /// Reference VCD file; its values for the design's inputs are replayed.
    #[arg(long = "ref", value_name = "VCD")]
    reference: PathBuf,
    /// Path of the design instance inside the reference.
    #[arg(long, default_value = "tb.dut")]
    scope: String,
    /// What flops, latches and memories hold at power-up.
    #[arg(long, value_enum, default_value = "x")]
    powerup: PowerUpArg,
    /// Take a snapshot this many times, run ahead, and return to it. The
    /// results must not change; this checks snapshots on a real design.
    #[arg(long, default_value_t = 0)]
    rewinds: u32,
    /// How logic is evaluated. Both give the same results; `level` does
    /// less work, and `event` is the reference and the only one with a
    /// delay model.
    #[arg(long, value_enum, default_value = "event")]
    engine: EngineArg,
}

#[derive(Copy, Clone, ValueEnum)]
enum EngineArg {
    Event,
    Level,
}

#[derive(Copy, Clone, ValueEnum)]
enum PowerUpArg {
    X,
    Zero,
}

#[derive(Copy, Clone, ValueEnum)]
enum DelayArg {
    Zero,
    Unit,
}

fn main() -> ExitCode {
    let result = match Cli::parse().command {
        Command::Info { design, cells } => {
            info::info(&design.netlist, design.top.as_deref(), cells)
        }
        Command::Sim {
            design,
            run,
            vcd,
            delay,
        } => {
            let delay = match delay {
                DelayArg::Zero => Delay::Zero,
                DelayArg::Unit => Delay::Unit,
            };
            simulate(&design, &run, delay, vcd.as_deref(), false)
        }
        Command::Compare { design, run } => simulate(&design, &run, Delay::Zero, None, true),
        Command::PowerUp {
            design,
            scope,
            powerup,
        } => load(&design.netlist, design.top.as_deref()).map(|netlist| {
            print!(
                "{}",
                power_up::power_up(&netlist, &scope, matches!(powerup, PowerUpArg::Zero))
            )
        }),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("creda: {message}");
            ExitCode::FAILURE
        }
    }
}

/// Reads and elaborates a netlist.
fn load(path: &Path, top: Option<&str>) -> Result<Netlist, String> {
    let at = |error: &dyn std::fmt::Display| format!("{}: {error}", path.display());
    let text = fs::read_to_string(path).map_err(|e| at(&e))?;
    let design = creda_hdl::yosys_json::read(&text, top).map_err(|e| at(&e))?;
    elaborate(&design).map_err(|e| at(&e))
}

fn simulate(
    design: &Design,
    run: &Run,
    delay: Delay,
    vcd_out: Option<&Path>,
    compare: bool,
) -> Result<(), String> {
    let started = std::time::Instant::now();
    let netlist = load(&design.netlist, design.top.as_deref())?;
    let at = |error: &dyn std::fmt::Display| format!("{}: {error}", run.reference.display());
    let text = fs::read_to_string(&run.reference).map_err(|e| at(&e))?;
    let reference = Vcd::parse(&text).map_err(|e| at(&e))?;
    let power_up = match run.powerup {
        PowerUpArg::X => PowerUp::X,
        PowerUpArg::Zero => PowerUp::Zero,
    };
    let out = match vcd_out {
        Some(path) => {
            let file = fs::File::create(path).map_err(|e| format!("{}: {e}", path.display()))?;
            Some(BufWriter::new(file))
        }
        None => None,
    };
    let job = replay::Job {
        netlist: &netlist,
        reference: &reference,
        scope: &run.scope,
        options: Options {
            engine: match run.engine {
                EngineArg::Event => Engine::Event,
                EngineArg::Level => Engine::Level,
            },
            power_up,
            delay,
        },
        compare,
        rewinds: run.rewinds,
    };
    let outcome = replay::run(&job, out).map_err(|e| at(&e))?;

    // Reading, elaborating and simulating, start to finish.
    let took = format!("{:.1} ms", started.elapsed().as_secs_f64() * 1000.0);
    let stats = outcome.stats;
    let rewound = match outcome.rewinds {
        0 => String::new(),
        count => format!(", {count} rewinds"),
    };
    let work = format!(
        "{} evaluations in {} rounds{rewound}",
        stats.evaluations, stats.rounds
    );
    match (&outcome.mismatch, compare) {
        (Some(mismatch), _) => {
            eprint!("{mismatch}");
            Err(format!(
                "differs from the reference at time {}, after {} matching instants",
                mismatch.time, outcome.instants
            ))
        }
        (None, true) => {
            println!(
                "match: {} signals at {} instants, to time {} {}",
                outcome.compared, outcome.instants, outcome.last_time, reference.timescale
            );
            if outcome.absent > 0 {
                println!(
                    "  {} public nets are not in the reference and were not compared",
                    outcome.absent
                );
            }
            println!("  {work}");
            println!("  took {took}");
            Ok(())
        }
        (None, false) => {
            println!(
                "simulated {} instants, to time {} {}; {work}",
                outcome.instants, outcome.last_time, reference.timescale
            );
            println!("  took {took}");
            Ok(())
        }
    }
}
