//! The `creda` command line tool.

mod flow;
mod info;
mod mcp;
mod power_up;
mod project;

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
    /// Simulate a project, playing a bench: a file the editor saved of
    /// what was done to each input of the top module, and when; or a
    /// testbench in Verilog (`.v` or `.sv`) that places the top. A
    /// testbench prints what it prints, writes the VCD its `$dumpfile`
    /// names, and exits with failure if it failed (`$error`, `$fatal`,
    /// or a `$display` begun `FAIL` or `ERROR`) or did not reach
    /// `$finish`.
    Play {
        /// The project folder, which holds `creda.toml`.
        project: PathBuf,
        /// The bench file, as the editor saves it, or a testbench.
        bench: PathBuf,
        /// Write the waveforms of the top module to this VCD file.
        #[arg(long)]
        vcd: Option<PathBuf>,
        /// A testbench's `+name=value` argument, as `vvp` takes them.
        #[arg(long = "plusarg", value_name = "+NAME=VALUE")]
        plusargs: Vec<String>,
        /// The latest time a testbench may reach without `$finish`.
        #[arg(long, default_value_t = 100_000_000)]
        limit: u64,
    },
    /// Run a project's top module by hand: clocks and inputs given, a
    /// reset held, then cycles until a breakpoint comes true or there
    /// have been as many as asked. Says where it stopped, and what the
    /// signals watched (or the top's ports) are then.
    Run {
        /// The project folder, which holds `creda.toml`.
        project: PathBuf,
        /// An input made a clock, as `clk=10`: its period in time units.
        #[arg(long = "clock", value_name = "NAME=PERIOD")]
        clocks: Vec<String>,
        /// An input given a value, as `en=1` or `op=0x3`.
        #[arg(long = "set", value_name = "NAME=VALUE")]
        set: Vec<String>,
        /// An input held at 1 for 2 cycles before the run, then 0;
        /// `NAME=CYCLES` for another count, `!NAME` for one active low.
        #[arg(long)]
        reset: Option<String>,
        /// At most this many cycles.
        #[arg(long, default_value_t = 1000)]
        cycles: u64,
        /// A breakpoint, as `"cpu.pc == 0x100"` or `"done rises"`: a
        /// signal, then `== V`, `!= V`, `> V`, `< V`, `>= V`, `<= V`,
        /// `unknown`, `changes`, `rises` or `falls`.
        #[arg(long = "break", value_name = "SIGNAL CONDITION")]
        breaks: Vec<String>,
        /// A signal to show at the end; the top module's ports and nets if none is.
        #[arg(long)]
        watch: Vec<String>,
        /// Registers powered up as 0, not X.
        #[arg(long)]
        zero: bool,
    },
    /// Serve creda's tools over the Model Context Protocol, on standard
    /// input and output: check, play and run projects, with
    /// breakpoints, and read what the LibreLane server has run and why
    /// a run is slow.
    Mcp {
        /// Also start, run again and stop runs on the LibreLane server,
        /// each hours of its time.
        #[arg(long)]
        allow_runs: bool,
    },
    /// Write a project's drawing as Verilog: its top and every module it
    /// uses, each as a person would write it, parameters kept; a Verilog
    /// block as its own source.
    Verilog {
        /// The project folder, which holds `creda.toml`.
        project: PathBuf,
        /// Write it to this file, and not to standard output.
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Compare a VCD file of a project's top module, as `play` and the
    /// editor write them, with a reference VCD: every port, at every
    /// instant either file has a change to one. Exits with failure at
    /// the first difference.
    Same {
        /// The project folder, which holds `creda.toml`.
        project: PathBuf,
        /// The VCD file to compare.
        vcd: PathBuf,
        /// The reference VCD file.
        #[arg(long = "ref", value_name = "VCD")]
        reference: PathBuf,
        /// Path of the design instance inside the reference.
        #[arg(long, default_value = "tb.dut")]
        scope: String,
        /// Compare as well every port and net of every instance below
        /// the top that the reference names by the same path.
        #[arg(long)]
        inside: bool,
    },
    /// Bring Verilog into a project as a block that can be placed like
    /// any other: Yosys makes a netlist of it, and the project keeps
    /// the Verilog and the netlist in `verilog/`. Only synthesizable
    /// Verilog comes through.
    Import {
        /// The project folder, which holds `creda.toml`.
        project: PathBuf,
        /// The Verilog files.
        #[arg(required_unless_present = "filelist")]
        sources: Vec<PathBuf>,
        /// A file that lists Verilog files, one a line, `//` for a
        /// comment; a file's place is from the list's folder.
        #[arg(long, short = 'f')]
        filelist: Option<PathBuf>,
        /// Draw the design as modules that keep its hierarchy, its own
        /// logic as cells of the library, into a new project folder; what
        /// cannot be drawn comes in as Verilog blocks. Needs --top.
        #[arg(long)]
        hierarchy: bool,
        /// With --hierarchy: a module to bring in as a Verilog block
        /// though it could be drawn.
        #[arg(long = "block", value_name = "MODULE")]
        keep: Vec<String>,
        /// The module that is the block, if the files have more than
        /// one that could be.
        #[arg(long)]
        top: Option<String>,
        /// A value for a parameter of that module, as `WIDTH=8`. The
        /// block has it from then on.
        #[arg(long = "param", value_name = "NAME=VALUE")]
        params: Vec<String>,
        /// What the block is called in the project, if not what the
        /// module is called.
        #[arg(long = "as", value_name = "NAME")]
        name: Option<String>,
        /// Make the netlist with CReda's own synthesis, not Yosys.
        #[arg(long)]
        creda: bool,
    },
    /// Check a project: that every module is well formed and that the
    /// project makes a circuit the simulator can run.
    Check {
        /// The project folder, which holds `creda.toml`.
        project: PathBuf,
    },
    /// Draw every module of a project that has no drawing: where its
    /// ports and blocks go, and a wire for each connection. For a
    /// module written by hand, or by another program.
    LayOut {
        /// The project folder, which holds `creda.toml`.
        project: PathBuf,
        /// A module to draw again, though it has a drawing: its drawing
        /// is replaced.
        #[arg(long = "again")]
        again: Vec<String>,
    },
    /// Rewrite a project's files in the one form creda writes them in.
    Fmt {
        /// The project folder, which holds `creda.toml`.
        project: PathBuf,
        /// Change nothing; fail if any file is not already in that form.
        #[arg(long)]
        check: bool,
    },
    /// Run a program on the PicoRV32 reference core as fast as the engine
    /// goes, with a memory modeled here and no waveform file, and report
    /// the speed.
    Bench {
        #[command(flatten)]
        design: Design,
        /// The program: one 32 bit hexadecimal word per line.
        #[arg(long)]
        hex: PathBuf,
        /// The loop count the program reads from its input port.
        #[arg(long, default_value_t = 20)]
        loops: u32,
        /// Stop after this many clock cycles if the program has not ended.
        #[arg(long, default_value_t = 100_000_000)]
        max_cycles: u64,
        #[arg(long, value_enum, default_value = "fast")]
        engine: EngineArg,
        #[arg(long, value_enum, default_value = "x")]
        powerup: PowerUpArg,
    },
    /// The LibreLane server: designs sent to it, hardened, and what came
    /// of them brought back. The server is `CREDA_FLOW_SERVER`, if set,
    /// with `CREDA_FLOW_TOKEN`, from the environment or `.env`; else one on
    /// this machine (`http://localhost:8080`).
    Flow {
        #[command(subcommand)]
        what: FlowCommand,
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

#[derive(Subcommand)]
enum FlowCommand {
    /// Whether the server answers, and what it has run.
    Doctor,
    /// Send Verilog to be hardened; print its log as it runs; take its
    /// results (the GDS, the netlists, the metrics and a picture) into a
    /// folder of its own; and say whether it came out clean.
    Run {
        /// Verilog files to send.
        files: Vec<PathBuf>,
        /// A job file, as the server takes a job: `design_name`, `files`,
        /// `config` and `pdk`. Files and settings given here are added.
        #[arg(long)]
        job: Option<PathBuf>,
        /// The top module.
        #[arg(long)]
        top: Option<String>,
        /// A LibreLane setting, as `CLOCK_PERIOD=10` or
        /// `DIE_AREA=[0,0,100,100]`.
        #[arg(long = "set", value_name = "KEY=VALUE")]
        set: Vec<String>,
        /// The PDK, if not the server's own (sky130A).
        #[arg(long)]
        pdk: Option<String>,
        /// A name for the run, to find it by.
        #[arg(long)]
        name: Option<String>,
        /// Where the results go, a folder for each job.
        #[arg(long, default_value = "runs")]
        out: PathBuf,
        /// Print only the flow's steps, not all of its log.
        #[arg(long)]
        quiet: bool,
        /// How long it may take, in seconds, if not the server's limit.
        #[arg(long)]
        timeout: Option<u64>,
    },
    /// Stop a run: one waiting before it runs, one running where it is.
    Stop { id: String },
    /// Run a run again: the same sources and settings, with settings
    /// changed (`--set`) and taken away (`--unset`); followed and its
    /// results taken as `run` does.
    Again {
        id: String,
        #[arg(long = "set", value_name = "KEY=VALUE")]
        set: Vec<String>,
        #[arg(long = "unset", value_name = "KEY")]
        unset: Vec<String>,
        #[arg(long)]
        name: Option<String>,
        #[arg(long)]
        timeout: Option<u64>,
        #[arg(long, default_value = "runs")]
        out: PathBuf,
        #[arg(long)]
        quiet: bool,
    },
    /// LibreLane's settings, as the server's LibreLane has them: each its
    /// default and units, and what it is for. Those with this in their
    /// name or description, if given.
    Variables { matching: Option<String> },
    /// Why a run is slow: the paths that fail, grouped by the registers
    /// they start and end at (or the five slowest, when none fails); the
    /// slowest taken apart into clock, logic, buffers and wires; and what
    /// might help, each with why. Read from the run's folder under `out`
    /// if it was taken back, else from the server.
    Slow {
        id: String,
        /// The corner, as `nom_tt_025C_1v80`; the nominal typical one if
        /// not given.
        #[arg(long)]
        corner: Option<String>,
        /// Every failing endpoint as well, not only the groups.
        #[arg(long)]
        every: bool,
        #[arg(long, default_value = "runs")]
        out: PathBuf,
    },
    /// List the server's runs, newest first.
    Runs {
        #[arg(long)]
        design: Option<String>,
        /// `queued`, `running`, `succeeded` or `failed`.
        #[arg(long)]
        status: Option<String>,
        #[arg(long)]
        name: Option<String>,
        #[arg(long)]
        limit: Option<usize>,
    },
    /// List the files of a run.
    Files {
        id: String,
        /// Only those under this, as `reports/`.
        #[arg(long)]
        prefix: Option<String>,
    },
    /// Read one file of a run.
    Get {
        id: String,
        /// Its path in the run, as `files` lists it.
        path: String,
        /// Write it here, not to standard output.
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Delete a finished run from the server.
    Delete { id: String },
}

#[derive(Args)]
struct Design {
    /// A netlist written by Yosys `write_json`, a project folder, or
    /// Verilog (`.v`, `.sv`) made into a netlist by CReda without Yosys.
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
    /// Which engine. All give the same results. `event` is the reference
    /// and the only one with a delay model, `level` evaluates logic in
    /// dependency order, and `fast` does that on compiled operations.
    #[arg(long, value_enum, default_value = "event")]
    engine: EngineArg,
}

#[derive(Copy, Clone, ValueEnum)]
enum EngineArg {
    Event,
    Level,
    Fast,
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
        Command::Run {
            project,
            clocks,
            set,
            reset,
            cycles,
            breaks,
            watch,
            zero,
        } => project::run(
            &project,
            &project::Run {
                clocks,
                set,
                reset,
                cycles,
                breaks,
                watch,
                zero,
            },
        ),
        Command::Mcp { allow_runs } => mcp::serve(allow_runs),
        Command::Play {
            project,
            bench,
            vcd,
            plusargs,
            limit,
        } => {
            if bench
                .extension()
                .is_some_and(|ext| ext == "v" || ext == "sv")
            {
                project::play_testbench(&project, &bench, vcd.as_deref(), plusargs, limit)
            } else {
                project::play(&project, &bench, vcd.as_deref())
            }
        }
        Command::Verilog { project, out } => project::verilog(&project, out.as_deref()),
        Command::Same {
            project,
            vcd,
            reference,
            scope,
            inside,
        } => project::same(&project, &vcd, &reference, &scope, inside),
        Command::Import {
            project,
            sources,
            filelist,
            hierarchy,
            keep,
            top,
            params,
            name,
            creda,
        } => project::listed(&sources, filelist.as_deref()).and_then(|sources| {
            if hierarchy {
                let top = top.as_deref().ok_or("--hierarchy needs --top")?;
                project::import_hierarchy(&project, &sources, top, &params, &keep)
            } else {
                project::import(&project, &sources, top.as_deref(), &params, name.as_deref(), creda)
            }
        }),
        Command::Check { project } => project::check(&project),
        Command::Fmt { project, check } => project::fmt(&project, check),
        Command::LayOut { project, again } => project::lay_out(&project, &again),
        Command::Bench {
            design,
            hex,
            loops,
            max_cycles,
            engine,
            powerup,
        } => bench(&design, &hex, loops, max_cycles, engine, powerup),
        Command::Flow { what } => {
            let server = creda_flow::Server::from_env();
            match what {
                FlowCommand::Doctor => flow::doctor(&server),
                FlowCommand::Run {
                    files,
                    job,
                    top,
                    set,
                    pdk,
                    name,
                    out,
                    quiet,
                    timeout,
                } => {
                    let request = flow::Request {
                        job_file: job,
                        files,
                        top,
                        set,
                        pdk,
                        name,
                        timeout,
                    };
                    flow::run(&server, &request, &out, quiet)
                }
                FlowCommand::Stop { id } => flow::stop(&server, &id),
                FlowCommand::Again {
                    id,
                    set,
                    unset,
                    name,
                    timeout,
                    out,
                    quiet,
                } => flow::again(
                    &server,
                    &id,
                    &flow::Again {
                        set,
                        unset,
                        name,
                        timeout,
                    },
                    &out,
                    quiet,
                ),
                FlowCommand::Variables { matching } => {
                    flow::variables(&server, matching.as_deref())
                }
                FlowCommand::Slow {
                    id,
                    corner,
                    every,
                    out,
                } => flow::slow(&server, &id, corner.as_deref(), every, &out),
                FlowCommand::Runs {
                    design,
                    status,
                    name,
                    limit,
                } => flow::runs(
                    &server,
                    &creda_flow::Filter {
                        design: design.unwrap_or_default(),
                        status: status.unwrap_or_default(),
                        name: name.unwrap_or_default(),
                        limit,
                        ..creda_flow::Filter::default()
                    },
                ),
                FlowCommand::Files { id, prefix } => {
                    flow::files(&server, &id, prefix.as_deref().unwrap_or(""))
                }
                FlowCommand::Get { id, path, out } => {
                    flow::get(&server, &id, &path, out.as_deref())
                }
                FlowCommand::Delete { id } => {
                    server.delete(&id).map(|()| println!("run {id}: deleted"))
                }
            }
        }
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

fn engine_of(engine: EngineArg) -> Engine {
    match engine {
        EngineArg::Event => Engine::Event,
        EngineArg::Level => Engine::Level,
        EngineArg::Fast => Engine::Fast,
    }
}

fn bench(
    design: &Design,
    hex: &Path,
    loops: u32,
    max_cycles: u64,
    engine: EngineArg,
    powerup: PowerUpArg,
) -> Result<(), String> {
    let netlist = load(&design.netlist, design.top.as_deref())?;
    let at = |error: &dyn std::fmt::Display| format!("{}: {error}", hex.display());
    let text = fs::read_to_string(hex).map_err(|e| at(&e))?;
    let program = creda_sim::bench::parse_hex(&text).map_err(|e| at(&e))?;
    let options = Options {
        engine: engine_of(engine),
        power_up: if matches!(powerup, PowerUpArg::Zero) {
            PowerUp::Zero
        } else {
            PowerUp::X
        },
        delay: Delay::Zero,
    };
    let started = std::time::Instant::now();
    let run = creda_sim::bench::run_picorv32(&netlist, options, &program, loops, max_cycles)?;
    let seconds = started.elapsed().as_secs_f64();
    for word in &run.outputs {
        println!("OUT {word:08x}");
    }
    println!(
        "{}",
        if run.trapped {
            "TRAP"
        } else {
            "RAN OUT OF CYCLES"
        }
    );
    println!("CYCLES {}", run.cycles);
    let per_cycle = |count: u64| count as f64 / run.cycles as f64;
    println!(
        "{:.3} s, {:.0} cycles per second, {:.1} evaluations per cycle, {:.2} of them by reference kernels",
        seconds,
        run.cycles as f64 / seconds,
        per_cycle(run.stats.evaluations),
        per_cycle(run.stats.slow)
    );
    Ok(())
}

/// Reads and elaborates a design: a Yosys JSON netlist, or a project
/// folder.
fn load(path: &Path, top: Option<&str>) -> Result<Netlist, String> {
    if path.is_dir() {
        return project::netlist(path, top);
    }
    let at = |error: &dyn std::fmt::Display| format!("{}: {error}", path.display());
    let text = fs::read_to_string(path).map_err(|e| at(&e))?;
    if path
        .extension()
        .is_some_and(|ext| ext == "v" || ext == "sv")
    {
        let files = [(path.display().to_string(), text)];
        let design =
            creda_synth::synthesize(&files, top).map_err(|problems| problems.join("\n"))?;
        return elaborate(&design).map_err(|e| at(&e));
    }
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
            engine: engine_of(run.engine),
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
