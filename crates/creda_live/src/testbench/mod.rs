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

mod bits;
mod eval;
mod format;
mod machine;
mod program;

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

/// Plays a testbench, `text` of the file `name`, on a project. A file
/// that cannot be played gives its problems, each as
/// `file:line:column: message`.
pub fn play(
    project: &Project,
    name: &str,
    text: &str,
    options: &Options,
) -> Result<Run, Vec<String>> {
    let read = creda_verilog::read(name, text, &|_| None, &[]);
    if !read.problems.is_empty() {
        return Err(read.said());
    }
    let session = Session::new(project, options.power_up)
        .map_err(|error| vec![format!("{name}: the design: {error}")])?;
    let top = project
        .modules
        .get(&project.top)
        .ok_or_else(|| vec![format!("there is no module `{}`", project.top)])?;
    let widths: HashMap<String, u32> = session
        .signals()
        .iter()
        .map(|signal| (signal.name.clone(), signal.width))
        .collect();
    let mut ports = Vec::new();
    for port in &top.ports {
        let width = widths.get(&port.name).copied().unwrap_or(1);
        ports.push((port.name.clone(), port.dir == Dir::In, width));
    }
    let design = program::Design {
        top: project.top.clone(),
        ports,
        signals: widths,
    };
    let program = program::compile(&read.source, &design).map_err(|problems| {
        problems
            .iter()
            .map(|problem| {
                read.sources.say(&creda_verilog::Problem {
                    span: problem.span,
                    message: problem.message.clone(),
                })
            })
            .collect::<Vec<_>>()
    })?;
    let module = program.module.clone();
    let mut machine = machine::Machine::new(
        program,
        read.sources.clone(),
        session,
        options.plusargs.clone(),
        options.steps,
    );
    if let Err(error) = machine.run(options.limit) {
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
        module,
    })
}
