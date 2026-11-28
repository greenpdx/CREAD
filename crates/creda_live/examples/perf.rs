//! Measures a session running flat out, natively, and prints a table.
//!
//!   cargo run --release -p creda_live --example perf
//!
//! Two designs: the counter of `tests/projects/counter`, and 2,000
//! blocks with registers made by rule, in which every net changes every
//! cycle. For each: cycles a second, and what the history takes.

use std::collections::BTreeMap;
use std::path::Path;
use std::time::Instant;

use creda_live::Session;
use creda_schem::file::read_module;
use creda_schem::generate::{nested, registers};
use creda_schem::model::Project;
use creda_sim::PowerUp;

fn counter() -> Project {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/projects/counter/modules/counter.ron");
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    let module = read_module(&text).expect("the counter reads");
    Project {
        name: "counter".into(),
        top: "counter".into(),
        modules: BTreeMap::from([("counter".to_owned(), module)]),
    }
}

fn made() -> Project {
    Project {
        name: "big".into(),
        top: "big".into(),
        modules: BTreeMap::from([("big".to_owned(), registers("big", 50, 40))]),
    }
}

/// The same 2,000 blocks as [`made`], in 20 leaves of 100, in four
/// groups of five: three levels.
fn deep() -> Project {
    let modules = nested("deep", 4, 5, 10, 10);
    Project {
        name: "deep".into(),
        top: "deep".into(),
        modules: modules
            .into_iter()
            .map(|module| (module.name.clone(), module))
            .collect(),
    }
}

fn measure(what: &str, project: &Project, prepare: &[(&str, &str)], cycles: u64) {
    let mut session = Session::new(project, PowerUp::Zero).expect("it is a circuit");
    session.set_clock("clk", 10).expect("it has a clock");
    for (input, value) in prepare {
        session.set_text(input, value).expect("it has the input");
    }
    let start = Instant::now();
    session.run(cycles).expect("it runs");
    let seconds = start.elapsed().as_secs_f64();
    let history = session.history();
    let megabyte = 1024.0 * 1024.0;
    println!(
        "| {what} | {} | {} | {cycles} | {:.2} | {:.0} | {:.1} | {} |",
        session.signals().len(),
        session.tracks(),
        seconds,
        cycles as f64 / seconds,
        history.bytes() as f64 / megabyte,
        match history.start() {
            0 => "all of it".to_owned(),
            start => format!("from time {start}"),
        },
    );
}

fn main() {
    println!(
        "| Design | Signals | Histories | Cycles | Seconds | Cycles a second | History, MB | History kept |"
    );
    println!("| --- | --- | --- | --- | --- | --- | --- | --- |");
    measure("counter", &counter(), &[("en", "1")], 1_000_000);
    measure("2,000 blocks with registers", &made(), &[], 10_000);
    measure("2,000 blocks with registers", &made(), &[], 100_000);
    measure("the same in three levels", &deep(), &[], 10_000);
}
