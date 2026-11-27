//! The first run of a drawn project in a worker, for milestone P0 of
//! phase 3: enough to show the simulator working off the main thread
//! and to measure what the plan asked. The session of P1 replaces it.

use creda_core::elab::elaborate;
use creda_core::ir::Dir;
use creda_core::netlist::SignalId;
use creda_core::value::Value;
use creda_schem::lower;
use creda_sim::{Engine, Options, PowerUp, Sim};
use serde_json::json;
use wasm_bindgen::prelude::*;

use crate::project::read_files;

/// Half a clock period, in time units.
const HALF: u64 = 5;

/// What a trial run found.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Outcome {
    pub time: u64,
    pub cycles: u64,
    /// The watched signal at the end, most significant bit first.
    pub value: String,
    /// For each port and net of the top module, how many times its
    /// value changed. This is what a history of the run would hold.
    pub changes: Vec<(String, u32, u64)>,
}

/// Runs a project's top module. `script` is words apart by spaces: a
/// `name=number` sets an input, and `*N` runs N cycles of the input
/// called `clock`. Registers power up as X.
pub fn run(
    files: &[(String, String)],
    clock: &str,
    script: &str,
    watch: &str,
) -> Result<Outcome, String> {
    let (project, ..) = read_files(files)?;
    let design = lower(&project).map_err(|error| error.to_string())?;
    let netlist = elaborate(&design).map_err(|error| error.to_string())?;
    let options = Options {
        engine: Engine::Fast,
        power_up: PowerUp::X,
        ..Options::default()
    };
    let mut sim = Sim::new(&netlist, options).map_err(|error| error.to_string())?;

    let input = |name: &str| -> Result<(SignalId, u32), String> {
        let port = netlist
            .ports
            .iter()
            .find(|port| port.name == name && port.dir == Dir::In);
        let signal = port.and_then(|port| Some((port.signal?, port.width)));
        signal.ok_or(format!("the top module has no input `{name}`"))
    };
    // What a history would record: the names of the top module itself.
    let recorded: Vec<usize> = (0..netlist.nets.len())
        .filter(|number| {
            let net = &netlist.nets[*number];
            net.public && !net.name.contains('.')
        })
        .collect();
    let watched = netlist
        .nets
        .iter()
        .find(|net| net.name == watch)
        .ok_or(format!("the top module has no signal `{watch}`"))?;
    let read = |sim: &Sim| -> Vec<Value> {
        let nets = recorded.iter().map(|number| &netlist.nets[*number]);
        nets.map(|net| sim.read(&net.parts)).collect()
    };

    let fail = |error: creda_sim::SimError| error.to_string();
    let mut time = 0;
    let mut cycles = 0;
    let mut counts = vec![0u64; recorded.len()];
    sim.settle().map_err(fail)?;
    let mut last = read(&sim);
    let mut note = |sim: &Sim, counts: &mut Vec<u64>| {
        let now = read(sim);
        for (number, value) in now.iter().enumerate() {
            if *value != last[number] {
                counts[number] += 1;
            }
        }
        last = now;
    };
    for word in script.split_whitespace() {
        if let Some(count) = word.strip_prefix('*') {
            let count: u64 = count
                .parse()
                .map_err(|_| format!("`{word}` is not a number of cycles"))?;
            let (signal, _) = input(clock)?;
            for _ in 0..count {
                for level in [1, 0] {
                    sim.poke(signal, Value::from_u64(1, level));
                    time += HALF;
                    sim.advance(time).map_err(fail)?;
                    note(&sim, &mut counts);
                }
            }
            cycles += count;
        } else if let Some((name, number)) = word.split_once('=') {
            let number: u64 = number
                .parse()
                .map_err(|_| format!("`{word}` does not set a number"))?;
            let (signal, width) = input(name)?;
            sim.poke(signal, Value::from_u64(width, number));
            sim.settle().map_err(fail)?;
            note(&sim, &mut counts);
        } else {
            return Err(format!("`{word}` is neither `name=number` nor `*cycles`"));
        }
    }
    let changes = recorded
        .iter()
        .zip(counts)
        .map(|(number, count)| {
            let net = &netlist.nets[*number];
            (net.name.clone(), net.width, count)
        })
        .collect();
    Ok(Outcome {
        time,
        cycles,
        value: sim.read(&watched.parts).to_string(),
        changes,
    })
}

/// The same from JavaScript: the files as paths and texts in the same
/// order, and the outcome as JSON.
#[wasm_bindgen]
pub fn trial_run(
    paths: Vec<String>,
    texts: Vec<String>,
    clock: &str,
    script: &str,
    watch: &str,
) -> Result<String, JsError> {
    let files: Vec<(String, String)> = paths.into_iter().zip(texts).collect();
    let outcome = run(&files, clock, script, watch).map_err(|error| JsError::new(&error))?;
    let changes: Vec<_> = outcome
        .changes
        .iter()
        .map(|(name, width, count)| json!({"name": name, "width": width, "changes": count}))
        .collect();
    Ok(json!({
        "time": outcome.time,
        "cycles": outcome.cycles,
        "value": outcome.value,
        "changes": changes,
    })
    .to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn counter() -> Vec<(String, String)> {
        [
            (
                "creda.toml",
                include_str!("../../../tests/projects/counter/creda.toml"),
            ),
            (
                "modules/counter.ron",
                include_str!("../../../tests/projects/counter/modules/counter.ron"),
            ),
        ]
        .map(|(path, text)| (path.to_owned(), text.to_owned()))
        .to_vec()
    }

    const SCRIPT: &str = "rst=1 en=0 *2 rst=0 en=1 *1000";

    #[test]
    fn the_counter_counts() {
        let outcome = run(&counter(), "clk", SCRIPT, "q").unwrap();
        // A thousand counts, kept to eight bits.
        assert_eq!(outcome.value, format!("{:08b}", 1000 % 256));
        assert_eq!((outcome.time, outcome.cycles), (10_020, 1002));
        // Every port and net of the drawing is there by its own name.
        let names: Vec<&str> = outcome
            .changes
            .iter()
            .map(|(name, ..)| name.as_str())
            .collect();
        for name in ["clk", "rst", "en", "q", "wrap", "next", "one"] {
            assert!(names.contains(&name), "{name} in {names:?}");
        }
        let count = |name: &str| {
            let found = outcome.changes.iter().find(|(each, ..)| each == name);
            found.unwrap().2
        };
        assert_eq!(count("clk"), 2004);
        // From X to 0 at the reset, then once a cycle.
        assert_eq!(count("q"), 1001);
        assert_eq!(count("one"), 0);

        // Without a reset, registers that power up as X stay so.
        let unknown = run(&counter(), "clk", "rst=0 en=1 *10", "q").unwrap();
        assert_eq!(unknown.value, "xxxxxxxx");
    }

    #[test]
    fn what_cannot_be_run_says_why() {
        let error = |clock: &str, script: &str, watch: &str| {
            run(&counter(), clock, script, watch).unwrap_err()
        };
        assert_eq!(
            error("clock", "*1", "q"),
            "the top module has no input `clock`"
        );
        assert_eq!(error("clk", "q=1", "q"), "the top module has no input `q`");
        assert_eq!(
            error("clk", "*1", "sum"),
            "the top module has no signal `sum`"
        );
        assert_eq!(
            error("clk", "*many", "q"),
            "`*many` is not a number of cycles"
        );
        assert_eq!(
            error("clk", "go", "q"),
            "`go` is neither `name=number` nor `*cycles`"
        );
        assert_eq!(
            run(&[], "clk", "*1", "q").unwrap_err(),
            "there is no `creda.toml`, so this is not a project"
        );
    }

    /// The question the plan asked before P0: after lowering and
    /// elaboration, is every port and net of a drawing still a signal
    /// with the drawing's own name?
    #[test]
    fn every_net_of_a_drawing_is_a_named_signal() {
        let grid = creda_schem::generate::grid("grid", 12, 9);
        let counter = creda_schem::file::read_module(&counter()[1].1).unwrap();
        for module in [counter, grid] {
            let project = creda_schem::Project {
                name: module.name.clone(),
                top: module.name.clone(),
                modules: [(module.name.clone(), module.clone())].into(),
            };
            let netlist = elaborate(&lower(&project).unwrap()).unwrap();
            let ports = module.ports.iter().map(|port| (&port.name, &port.width));
            let nets = module.nets.iter().map(|net| (&net.name, &net.width));
            let params = module.default_params();
            for (name, width) in ports.chain(nets) {
                let found: Vec<_> = netlist
                    .nets
                    .iter()
                    .filter(|net| net.name == *name && net.public)
                    .collect();
                assert_eq!(found.len(), 1, "`{name}` of `{}`", module.name);
                assert_eq!(u64::from(found[0].width), width.eval(&params).unwrap());
            }
        }
    }

    /// How much history a long run makes: printed, for the plan.
    #[test]
    #[ignore = "a measurement; run with --ignored --nocapture"]
    fn a_million_cycles_of_history() {
        let start = std::time::Instant::now();
        let outcome = run(&counter(), "clk", "rst=1 en=0 *2 rst=0 en=1 *1000000", "q").unwrap();
        println!("{:.2} s", start.elapsed().as_secs_f64());
        let mut total = 0;
        for (name, width, count) in &outcome.changes {
            println!("{name:<8} {width:>3} bits {count:>9} changes");
            total += count;
        }
        println!("{total} changes in all");
    }
}
