//! A testbench in Verilog, played on a drawn project: the testbench as
//! one would write it for Icarus, its `initial` and `always` blocks run
//! here against the project's top simulated as it is.
//!
//! ```verilog
//! module testbench();
//!   reg [31:0] i_instruction = 0;
//!   wire [31:0] o_immediate;
//!   top ai45(.i_instruction(i_instruction), .o_immediate(o_immediate));
//!   initial begin
//!     #10 i_instruction = 32'h00500093;
//!     #10 if (o_immediate !== 32'd5) $error("addi: got %h", o_immediate);
//!     #1000 $finish;
//!   end
//! endmodule
//! ```
//!
//! The file is read by `creda_verilog`. The design is not in it: the
//! module placed must be the project's top, by name, and is simulated
//! from the drawing; what the testbench gives its inputs is given to the
//! session, and what it reads of the design (its outputs, or `dut.x` for
//! a wire inside) comes from it. `always #h clk = ~clk;` for a `reg`
//! starting at 0 is the session's clock. What is printed is kept, each
//! line with its time and the line of the file that printed it; `$error`,
//! `$fatal`, and a `$display` that begins `FAIL` or `ERROR` are failures.

mod eval;
mod format;
mod machine;
mod program;

pub use program::Dump;

use std::collections::HashMap;

use creda_schem::Project;
use creda_schem::model::Dir;
use creda_sim::PowerUp;

use crate::Session;

/// A line written by the testbench.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub time: u64,
    /// The line of the file that wrote it; 0 if none did.
    pub line: usize,
    pub text: String,
    /// `$error`, `$fatal`, or begun `FAIL` or `ERROR`.
    pub failed: bool,
}

/// Something that went wrong in a run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failure {
    pub time: u64,
    pub line: usize,
    pub message: String,
}

#[derive(Clone, Debug)]
pub struct Options {
    pub power_up: PowerUp,
    /// The latest time a run may reach without `$finish`.
    pub limit: u64,
    /// `+name=value` arguments, as `vvp` is given them.
    pub plusargs: Vec<String>,
    /// The most steps a process may take in one instant: more, and it is
    /// taken to be looping with no wait.
    pub steps: u64,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            power_up: PowerUp::X,
            limit: 100_000_000,
            plusargs: Vec::new(),
            steps: 20_000_000,
        }
    }
}

pub struct Run {
    /// The design's simulation, with all of the run in its history.
    pub session: Session,
    pub entries: Vec<Entry>,
    pub failures: Vec<Failure>,
    /// Ended by `$finish` (or `$stop`, or `$fatal`).
    pub finished: bool,
    /// The file `$dumpfile` named, if it did.
    pub dumpfile: Option<String>,
    /// What each `$dumpvars` named, in order: the waveform's probes.
    pub dumps: Vec<Dump>,
    /// The testbench module's name.
    pub module: String,
}

impl Run {
    /// What was printed, as Icarus prints it.
    pub fn log(&self) -> String {
        self.entries
            .iter()
            .map(|entry| format!("{}\n", entry.text))
            .collect()
    }
}

/// Something wrong with a testbench, and where: its line and column
/// (from 1; 0 if it is not of a place in the file).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Said {
    pub line: usize,
    pub column: usize,
    pub message: String,
}

impl Said {
    /// As `file:line:column: message`.
    pub fn text(&self, name: &str) -> String {
        if self.line == 0 {
            format!("{name}: {}", self.message)
        } else {
            format!("{name}:{}:{}: {}", self.line, self.column, self.message)
        }
    }
}

fn said(sources: &creda_verilog::Sources, span: creda_verilog::Span, message: String) -> Said {
    let (line, column) = sources.line_column(span);
    Said {
        line,
        column,
        message,
    }
}

/// A testbench read and made ready to run on a project: its program,
/// its sources, and the design's session.
fn prepare(
    project: &Project,
    name: &str,
    text: &str,
    power_up: PowerUp,
) -> Result<(program::Program, creda_verilog::Sources, Session), Vec<Said>> {
    let read = creda_verilog::read(name, text, &|_| None, &[]);
    if !read.problems.is_empty() {
        return Err(read
            .problems
            .iter()
            .map(|problem| said(&read.sources, problem.span, problem.message.clone()))
            .collect());
    }
    let alone = |message: String| {
        vec![Said {
            line: 0,
            column: 0,
            message,
        }]
    };
    let session =
        Session::new(project, power_up).map_err(|error| alone(format!("the design: {error}")))?;
    let top = project
        .modules
        .get(&project.top)
        .ok_or_else(|| alone(format!("there is no module `{}`", project.top)))?;
    // The drawing's signals, and the wires inside Verilog blocks.
    let mut widths: HashMap<String, u32> = session
        .nets()
        .map(|(name, width)| (name.to_owned(), width))
        .collect();
    widths.extend(
        session
            .signals()
            .iter()
            .map(|signal| (signal.name.clone(), signal.width)),
    );
    let mut ports = Vec::new();
    for port in &top.ports {
        let width = widths.get(&port.name).copied().unwrap_or(1);
        ports.push((port.name.clone(), port.dir == Dir::In, width));
    }
    let memories = session
        .memories()
        .into_iter()
        .map(|memory| (memory.name, memory.width))
        .collect();
    let design = program::Design {
        top: project.top.clone(),
        ports,
        signals: widths,
        memories,
    };
    let program = program::compile(&read.source, &design).map_err(|problems| {
        problems
            .iter()
            .map(|problem| said(&read.sources, problem.span, problem.message.clone()))
            .collect::<Vec<_>>()
    })?;
    Ok((program, read.sources, session))
}

/// What is wrong with a testbench for a project, each with its place:
/// nothing if it can be played. It is not run.
pub fn check(project: &Project, name: &str, text: &str) -> Vec<Said> {
    match prepare(project, name, text, PowerUp::X) {
        Ok(_) => Vec::new(),
        Err(said) => said,
    }
}

/// Plays a testbench, `text` of the file `name`, on a project. A file
/// that cannot be played gives its problems, each as
/// `file:line:column: message`.
pub fn play(
    project: &Project,
    name: &str,
    text: &str,
    options: &Options,
) -> Result<Run, Vec<String>> {
    let (program, sources, session) = prepare(project, name, text, options.power_up)
        .map_err(|said| said.iter().map(|one| one.text(name)).collect::<Vec<_>>())?;
    let module = program.module.clone();
    let mut machine = machine::Machine::new(
        program,
        sources,
        session,
        options.plusargs.clone(),
        options.steps,
    );
    let ran = machine.run(options.limit);
    // What it watched of its own reaches the end of its run.
    let end = machine.session.time();
    machine.session.end_watch(end);
    if let Err(error) = ran {
        machine.failures.push(Failure {
            time: machine.session.time(),
            line: 0,
            message: error,
        });
    }
    Ok(Run {
        session: machine.session,
        entries: machine.entries,
        failures: machine.failures,
        finished: machine.finished,
        dumpfile: machine.dumpfile,
        dumps: machine.dumps,
        module,
    })
}

/// A testbench to start from, for a project's top: its inputs as `reg`s
/// starting at 0, its outputs as `wire`s, the top placed; a clock, if
/// an input of one bit is named as one (`clk`, `clock`), and a reset let
/// go after two cycles if one is named as one (`rst`, `reset`, active
/// low if ending in `_n`); the waveform saved; an end.
pub fn template(project: &Project) -> Result<String, String> {
    let session =
        Session::new(project, PowerUp::X).map_err(|error| format!("the design: {error}"))?;
    let top = project
        .modules
        .get(&project.top)
        .ok_or_else(|| format!("there is no module `{}`", project.top))?;
    let width = |name: &str| {
        session
            .signals()
            .iter()
            .find(|signal| signal.name == name)
            .map_or(1, |signal| signal.width)
    };
    let range = |width: u32| {
        if width == 1 {
            String::new()
        } else {
            format!("[{}:0] ", width - 1)
        }
    };
    let lower = |name: &str| name.to_ascii_lowercase();
    let clock = top.ports.iter().find(|port| {
        port.dir == Dir::In
            && width(&port.name) == 1
            && matches!(
                lower(&port.name).as_str(),
                "clk" | "clock" | "clk_i" | "i_clk"
            )
    });
    let reset = top.ports.iter().find(|port| {
        port.dir == Dir::In && width(&port.name) == 1 && {
            let name = lower(&port.name);
            let base = name.trim_end_matches("_n").trim_end_matches("_ni");
            matches!(
                base,
                "rst" | "reset" | "rst_i" | "i_rst" | "arst" | "areset"
            )
        }
    });
    let low = |name: &str| lower(name).ends_with("_n") || lower(name).ends_with("_ni");
    let mut text = String::from("`timescale 1ns/1ps\nmodule testbench;\n");
    for port in top.ports.iter().filter(|port| port.dir == Dir::In) {
        let start = match reset {
            Some(reset) if reset.name == port.name => {
                if low(&port.name) {
                    0
                } else {
                    1
                }
            }
            _ => 0,
        };
        text.push_str(&format!(
            "  reg {}{} = {start};\n",
            range(width(&port.name)),
            port.name
        ));
    }
    for port in top.ports.iter().filter(|port| port.dir != Dir::In) {
        text.push_str(&format!(
            "  wire {}{};\n",
            range(width(&port.name)),
            port.name
        ));
    }
    if let Some(clock) = clock {
        text.push_str(&format!("\n  always #5 {0} = ~{0};\n", clock.name));
    }
    let conns: Vec<String> = top
        .ports
        .iter()
        .map(|port| format!(".{0}({0})", port.name))
        .collect();
    text.push_str(&format!(
        "\n  {} dut ({});\n\n",
        project.top,
        conns.join(", ")
    ));
    text.push_str(
        "  initial begin\n    $dumpfile(\"testbench.vcd\");\n    $dumpvars(0, testbench);\n",
    );
    if let Some(reset) = reset {
        let off = if low(&reset.name) { 1 } else { 0 };
        text.push_str(&format!("    #20 {} = {off};\n", reset.name));
    }
    text.push_str("    // Drive the inputs, and check the outputs with $error, here.\n    #1000 $finish;\n  end\nendmodule\n");
    // In the layout the writer has.
    let read = creda_verilog::read_text("testbench.v", &text);
    Ok(creda_verilog::write(&read))
}
