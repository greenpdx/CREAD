//! Replaying a reference simulation: the design's inputs are driven from
//! a reference VCD file, and everything else can be compared with it.
//!
//! The reference must not change a design input in the same instant as
//! the clock edge that samples it. A VCD file records only the final
//! values of an instant, so the order within it cannot be recovered.

use std::collections::BTreeMap;
use std::fmt;
use std::io::Write;

use crate::vcd::{Vcd, Writer};
use creda_core::Value;
use creda_core::ir::Dir;
use creda_core::netlist::{Driver, Netlist, Part, SignalId};
use creda_sim::engine::Stats;
use creda_sim::{Options, Sim};

pub struct Job<'a> {
    pub netlist: &'a Netlist,
    pub reference: &'a Vcd,
    /// Path of the design instance inside the reference, such as `tb.dut`.
    pub scope: &'a str,
    pub options: Options,
    /// Compare every signal with the reference at every instant.
    pub compare: bool,
    /// How many times to take a snapshot, run a few instants ahead, and
    /// return to the snapshot before going on. The results must be the
    /// same as with none, which is how snapshots are checked on real
    /// designs.
    pub rewinds: u32,
}

/// One signal that differs.
#[derive(Clone, Debug)]
pub struct Difference {
    pub name: String,
    pub reference: Value,
    pub ours: Value,
    /// What drives the signal in the design.
    pub driver: String,
}

/// The first instant at which the simulation and the reference differ.
#[derive(Clone, Debug)]
pub struct Mismatch {
    pub time: u64,
    pub differences: Vec<Difference>,
}

impl fmt::Display for Mismatch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        const SHOWN: usize = 12;
        writeln!(
            f,
            "at time {}, signals that differ: {}",
            self.time,
            self.differences.len()
        )?;
        for difference in self.differences.iter().take(SHOWN) {
            writeln!(f, "  {}", difference.name)?;
            writeln!(f, "    reference: {:?}", difference.reference)?;
            writeln!(f, "    creda:     {:?}", difference.ours)?;
            writeln!(f, "    driven by: {}", difference.driver)?;
        }
        if self.differences.len() > SHOWN {
            writeln!(f, "  and {} more", self.differences.len() - SHOWN)?;
        }
        Ok(())
    }
}

#[derive(Clone, Debug)]
pub struct Outcome {
    /// Instants simulated, or matched before the first difference.
    pub instants: usize,
    pub last_time: u64,
    /// Signals compared at every instant.
    pub compared: usize,
    /// Public nets the reference does not have.
    pub absent: usize,
    pub mismatch: Option<Mismatch>,
    /// Rewinds actually made.
    pub rewinds: u32,
    pub stats: Stats,
}

/// A named net or port, where its bits are, and the reference signal of
/// the same name if there is one.
struct Target<'a> {
    name: &'a str,
    parts: &'a [Part],
    code: Option<u32>,
}

fn driver(netlist: &Netlist, parts: &[Part]) -> String {
    let signal = parts.iter().find_map(|part| match part {
        Part::Signal { signal, .. } => Some(*signal),
        Part::Const(_) => None,
    });
    match signal.map(|signal| &netlist.signal(signal).driver) {
        Some(Driver::Cell { cell, .. }) => {
            let cell = netlist.cell(*cell);
            let at = cell
                .src
                .as_ref()
                .map(|src| format!(" ({src})"))
                .unwrap_or_default();
            format!("{} cell `{}`{at}", cell.kind, cell.name)
        }
        Some(Driver::Input { port }) => format!("input `{}`", netlist.ports[*port].name),
        Some(Driver::Const(_)) | None => "a constant".into(),
    }
}

/// Writes the simulated waveforms, if a file was asked for.
struct Recorder<W: Write> {
    writer: Option<Writer<W>>,
    /// The value last written for each target.
    written: Vec<Option<Value>>,
}

impl<W: Write> Recorder<W> {
    /// Writes every target that changed since it was last written.
    fn record(&mut self, sim: &Sim, targets: &[Target], time: u64) -> Result<(), String> {
        let Some(writer) = &mut self.writer else {
            return Ok(());
        };
        for (index, target) in targets.iter().enumerate() {
            let value = sim.read(target.parts);
            if self.written[index].as_ref() != Some(&value) {
                writer
                    .change(time, index, &value)
                    .map_err(|e| e.to_string())?;
                self.written[index] = Some(value);
            }
        }
        Ok(())
    }
}

/// How long after the last reference instant delayed changes are followed.
const TAIL: u64 = 10_000;

pub fn run(job: &Job, out: Option<impl Write>) -> Result<Outcome, String> {
    let (netlist, reference) = (job.netlist, job.reference);
    let path = |name: &str| format!("{}.{name}", job.scope);

    // Inputs to drive, by reference code.
    let mut inputs: BTreeMap<u32, Vec<SignalId>> = BTreeMap::new();
    for port in netlist.ports.iter().filter(|port| port.dir != Dir::Out) {
        let var = reference
            .vars
            .iter()
            .find(|var| var.path == path(&port.name));
        let Some(var) = var else {
            return Err(format!(
                "the reference has no signal `{}` for input `{}`; is --scope right?",
                path(&port.name),
                port.name
            ));
        };
        if var.width != port.width {
            return Err(format!(
                "input `{}` is {} bits but the reference has {}",
                port.name, port.width, var.width
            ));
        }
        inputs
            .entry(var.code)
            .or_default()
            .push(port.signal.expect("inputs have a signal"));
    }

    // Everything with a public name, each name once.
    let mut named: BTreeMap<&str, (&[Part], u32)> = BTreeMap::new();
    for net in netlist.nets.iter().filter(|net| net.public) {
        named.insert(&net.name, (&net.parts, net.width));
    }
    for port in &netlist.ports {
        named.insert(&port.name, (&port.parts, port.width));
    }
    let targets: Vec<Target> = named
        .into_iter()
        .map(|(name, (parts, width))| {
            let var = reference
                .vars
                .iter()
                .find(|var| var.path == path(name) && var.width == width);
            Target {
                name,
                parts,
                code: var.map(|var| var.code),
            }
        })
        .collect();
    let compared = targets
        .iter()
        .filter(|target| target.code.is_some())
        .count();

    let writer = match out {
        Some(out) => {
            let paths: Vec<String> = targets
                .iter()
                .map(|target| format!("{}.{}", netlist.name, target.name))
                .collect();
            let vars: Vec<(&str, u32)> = paths
                .iter()
                .zip(&targets)
                .map(|(path, target)| (path.as_str(), target.parts.iter().map(Part::width).sum()))
                .collect();
            Some(Writer::new(out, &reference.timescale, &vars).map_err(|e| e.to_string())?)
        }
        None => None,
    };
    let mut recorder = Recorder {
        writer,
        written: vec![None; targets.len()],
    };

    let mut sim = Sim::new(netlist, job.options).map_err(|e| e.to_string())?;
    let mut current: Vec<Option<&Value>> = vec![None; reference.widths.len()];
    let mut outcome = Outcome {
        instants: 0,
        last_time: 0,
        compared,
        absent: targets.len() - compared,
        mismatch: None,
        rewinds: 0,
        stats: Stats::default(),
    };

    // The reference's changes, grouped into instants.
    let mut instants: Vec<(u64, std::ops::Range<usize>)> = Vec::new();
    for (index, change) in reference.changes.iter().enumerate() {
        match instants.last_mut() {
            Some((time, range)) if *time == change.time => range.end = index + 1,
            _ => instants.push((change.time, index..index + 1)),
        }
    }

    // With a delay model, changes also happen between the reference's
    // instants. Steps through those that come before `until`.
    let run_until =
        |sim: &mut Sim, mut recorder: Option<&mut Recorder<_>>, until: u64| -> Result<(), String> {
            while let Some(time) = sim.next_scheduled().filter(|&time| time < until) {
                sim.advance(time).map_err(|e| e.to_string())?;
                if let Some(recorder) = recorder.as_deref_mut() {
                    recorder.record(sim, &targets, time)?;
                }
            }
            Ok(())
        };
    // Brings the simulation to one of the reference's instants and drives
    // the inputs as the reference has them there.
    let enter =
        |sim: &mut Sim, recorder: Option<&mut Recorder<_>>, instant: usize| -> Result<(), String> {
            let (time, range) = &instants[instant];
            run_until(sim, recorder, *time)?;
            sim.advance(*time).map_err(|e| e.to_string())?;
            for change in &reference.changes[range.clone()] {
                for &signal in inputs.get(&change.code).into_iter().flatten() {
                    sim.poke(signal, change.value.clone());
                }
            }
            sim.settle().map_err(|e| e.to_string())
        };
    // Where to rewind: spread evenly, each a little way off the grid.
    let rewind_at = |instant: usize| -> Option<usize> {
        let (count, total) = (job.rewinds as usize, instants.len());
        if count == 0 || total < 2 {
            return None;
        }
        let stride = total.div_ceil(count).max(1);
        let slot = instant / stride;
        let jitter = (slot * 7919 + 13) % stride;
        (instant == slot * stride + jitter).then_some(1 + (slot * 31) % 8)
    };

    for instant in 0..instants.len() {
        let (time, range) = instants[instant].clone();
        enter(&mut sim, Some(&mut recorder), instant)?;
        for change in &reference.changes[range] {
            current[change.code as usize] = Some(&change.value);
        }
        recorder.record(&sim, &targets, time)?;

        if job.compare {
            let differences: Vec<Difference> = targets
                .iter()
                .filter_map(|target| {
                    let wanted = current[target.code? as usize]?;
                    let ours = sim.read(target.parts);
                    (ours != *wanted).then(|| Difference {
                        name: target.name.to_owned(),
                        reference: wanted.clone(),
                        ours,
                        driver: driver(netlist, target.parts),
                    })
                })
                .collect();
            if !differences.is_empty() {
                outcome.mismatch = Some(Mismatch { time, differences });
                break;
            }
        }
        outcome.instants += 1;
        outcome.last_time = time;

        // Run ahead unrecorded, then come back as if it never happened.
        if let Some(ahead) = rewind_at(instant) {
            let snapshot = sim.snapshot();
            for later in (instant + 1..instants.len()).take(ahead) {
                enter(&mut sim, None, later)?;
            }
            sim.restore(&snapshot).map_err(|e| e.to_string())?;
            outcome.rewinds += 1;
        }
    }
    // Let delayed changes after the last input play out, within reason:
    // an oscillator never goes quiet.
    run_until(
        &mut sim,
        Some(&mut recorder),
        outcome.last_time.saturating_add(TAIL),
    )?;
    if let Some(writer) = recorder.writer {
        writer.finish().map_err(|e| e.to_string())?;
    }
    outcome.stats = sim.stats();
    Ok(outcome)
}
