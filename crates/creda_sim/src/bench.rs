//! Running the PicoRV32 reference core directly, with no testbench and no
//! waveform file: a memory and two ports are modeled here and the core is
//! clocked as fast as the engine goes. This is what the speed numbers are
//! measured with.
//!
//! The model is the testbench `tests/designs/picorv32/tb_bench.v` cycle
//! for cycle, so a run here and a run under Icarus or Verilator execute
//! the same number of clock cycles and write the same outputs.

use creda_core::Value;
use creda_core::ir::Dir;
use creda_core::netlist::{Netlist, Part, SignalId};

use crate::engine::{Options, Sim, Stats};

/// Words of RAM, at address 0.
const RAM_WORDS: usize = 1024;
/// A write here is an output of the program.
const OUTPUT_PORT: u32 = 0x1000_0000;
/// A read here gives the program its loop count.
const LOOPS_PORT: u32 = 0x1000_0004;
/// `addi x0, x0, 0`, which fills the RAM the program does not.
const NOP: u32 = 0x0000_0013;
/// Clock edges with reset held, as in the testbench.
const RESET_CYCLES: u64 = 4;

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Run {
    /// Every word the program wrote to the output port.
    pub outputs: Vec<u32>,
    /// Clock cycles from the start, reset included.
    pub cycles: u64,
    /// True if the program ended by trapping; false if it ran out of
    /// cycles.
    pub trapped: bool,
    pub stats: Stats,
}

/// A port that is read every cycle: its signal if it is exactly one, which
/// can be read without building a value, or else its parts.
enum Probe<'a> {
    Signal(SignalId),
    Parts(&'a [Part]),
}

impl Probe<'_> {
    /// The value if every bit is known.
    fn read(&self, sim: &Sim) -> Option<u64> {
        match self {
            Probe::Signal(signal) => match sim.peek_word(*signal) {
                (value, 0) => Some(value),
                _ => None,
            },
            Probe::Parts(parts) => sim.read(parts).to_u64(),
        }
    }
}

/// Runs `program`, an image of 32 bit words loaded at address 0, until the
/// core traps or `max_cycles` clock cycles have passed.
pub fn run_picorv32(
    netlist: &Netlist,
    options: Options,
    program: &[u32],
    loops: u32,
    max_cycles: u64,
) -> Result<Run, String> {
    if program.len() > RAM_WORDS {
        return Err(format!(
            "the program is {} words; the RAM holds {RAM_WORDS}",
            program.len()
        ));
    }
    let port = |name: &str, dir: Dir, width: u32| {
        let found = netlist
            .ports
            .iter()
            .find(|port| port.name == name && port.dir == dir);
        match found {
            Some(port) if port.width == width => Ok(port),
            Some(port) => Err(format!(
                "port `{name}` is {} bits, expected {width}",
                port.width
            )),
            None => Err(format!("the design has no port `{name}`; is it PicoRV32?")),
        }
    };
    let input = |name: &str, width: u32| -> Result<SignalId, String> {
        Ok(port(name, Dir::In, width)?
            .signal
            .expect("inputs have a signal"))
    };
    let output = |name: &str, width: u32| -> Result<Probe, String> {
        let parts = &port(name, Dir::Out, width)?.parts[..];
        Ok(match parts {
            &[
                Part::Signal {
                    signal,
                    offset: 0,
                    width: part,
                },
            ] if part == width && width <= 64 => Probe::Signal(signal),
            _ => Probe::Parts(parts),
        })
    };

    let (clk, resetn) = (input("clk", 1)?, input("resetn", 1)?);
    let (mem_ready, mem_rdata) = (input("mem_ready", 1)?, input("mem_rdata", 32)?);
    let mem_valid = output("mem_valid", 1)?;
    let mem_addr = output("mem_addr", 32)?;
    let mem_wdata = output("mem_wdata", 32)?;
    let mem_wstrb = output("mem_wstrb", 4)?;
    let trap = output("trap", 1)?;

    let mut sim = Sim::new(netlist, options).map_err(|e| e.to_string())?;
    // Inputs the benchmark does not use are held at zero.
    for port in netlist.ports.iter().filter(|port| port.dir != Dir::Out) {
        sim.poke(
            port.signal.expect("inputs have a signal"),
            Value::zeros(port.width),
        );
    }
    sim.settle().map_err(|e| e.to_string())?;

    let mut ram = vec![NOP; RAM_WORDS];
    ram[..program.len()].copy_from_slice(program);
    let mut run = Run {
        outputs: Vec::new(),
        cycles: 0,
        trapped: false,
        stats: Stats::default(),
    };
    // The testbench's own registers. `ready` may be unknown early on, as
    // it is there, because the core's `mem_valid` is.
    let mut ready: Option<bool> = Some(false);
    let mut rdata = 0u32;

    while run.cycles < max_cycles {
        // What the testbench's clocked block sees: values from before the
        // edge.
        let valid = mem_valid.read(&sim).map(|bit| bit == 1);
        let trapped = trap.read(&sim) == Some(1);
        let request = valid == Some(true) && ready == Some(false);
        let (address, data, strobe) = if request {
            let word = |probe: &Probe| probe.read(&sim).map(|value| value as u32);
            (
                word(&mem_addr),
                word(&mem_wdata),
                word(&mem_wstrb).unwrap_or(0),
            )
        } else {
            (None, None, 0)
        };

        sim.poke(clk, Value::from_u64(1, 1));
        sim.settle().map_err(|e| e.to_string())?;
        run.cycles += 1;

        // `mem_ready <= mem_valid && !mem_ready`, in three valued logic.
        ready = match (valid, ready) {
            (Some(false), _) | (_, Some(true)) => Some(false),
            (Some(true), Some(false)) => Some(true),
            _ => None,
        };
        if let (true, Some(address)) = (request, address) {
            if (address as usize) < RAM_WORDS * 4 {
                let word = &mut ram[address as usize / 4];
                rdata = *word;
                for byte in (0..4).filter(|byte| strobe >> byte & 1 == 1) {
                    let mask = 0xff << (byte * 8);
                    *word = (*word & !mask) | (data.unwrap_or(0) & mask);
                }
            } else if address == OUTPUT_PORT && strobe != 0 {
                run.outputs.push(data.unwrap_or(0));
            } else if address == LOOPS_PORT {
                rdata = loops;
            }
        }
        if trapped {
            run.trapped = true;
            break;
        }

        // The testbench drives the core a moment after the edge.
        match ready {
            Some(ready) => sim.poke_word(mem_ready, u64::from(ready), 0),
            None => sim.poke_word(mem_ready, 1, 1),
        }
        sim.poke_word(mem_rdata, u64::from(rdata), 0);
        if run.cycles == RESET_CYCLES {
            sim.poke_word(resetn, 1, 0);
        }
        sim.settle().map_err(|e| e.to_string())?;
        sim.poke_word(clk, 0, 0);
        sim.settle().map_err(|e| e.to_string())?;
    }
    run.stats = sim.stats();
    Ok(run)
}

/// Reads a program image: one 32 bit word in hexadecimal per line.
pub fn parse_hex(text: &str) -> Result<Vec<u32>, String> {
    text.split_whitespace()
        .map(|word| {
            u32::from_str_radix(word, 16)
                .map_err(|_| format!("`{word}` is not a 32 bit hexadecimal word"))
        })
        .collect()
}
