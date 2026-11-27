//! A session of a design of three levels: every port and net of every
//! instance has a value and a history, and they are what Icarus Verilog
//! has for the same design under the same stimulus.
//!
//! The reference is built by `cargo xtask ref levels`.

use std::path::{Path, PathBuf};

use creda_live::bench::{self, Unsized};
use creda_live::{Session, key};
use creda_schem::Project;
use creda_schem::file::read_project;
use creda_sim::PowerUp;
use creda_wave::same::compare;
use creda_wave::vcd::Vcd;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn levels() -> (Project, Unsized) {
    let dir = root().join("tests/projects/levels");
    let read = |path: PathBuf| std::fs::read_to_string(path).unwrap();
    let modules: Vec<(String, String)> = ["acc", "levels", "step"]
        .iter()
        .map(|name| {
            let file = format!("{name}.ron");
            (file.clone(), read(dir.join("modules").join(file)))
        })
        .collect();
    let project = read_project(&read(dir.join("creda.toml")), &modules).unwrap();
    (project, bench::read(&read(dir.join("bench.ron"))).unwrap())
}

fn played(power_up: PowerUp) -> Session {
    let (project, mut bench) = levels();
    bench.power_up = power_up;
    Session::replay(&project, &bench, &mut |_| {}).unwrap()
}

#[test]
fn every_level_matches_icarus_at_every_instant() {
    for (power_up, stem) in [(PowerUp::X, "ref"), (PowerUp::Zero, "ref_zero")] {
        let session = played(power_up);
        let mut out = Vec::new();
        creda_live::vcd::export(&session, "levels", &mut out).unwrap();
        let ours = Vcd::parse(&String::from_utf8(out).unwrap()).unwrap();
        let path = root().join("target/ref/levels").join(format!("{stem}.vcd"));
        let text = std::fs::read_to_string(&path).expect("run `cargo xtask ref levels` first");
        let reference = Vcd::parse(&text).unwrap();

        // Every name the session has, the reference has by the same
        // path: none is left out of the comparison.
        let names: Vec<String> = session.signals().iter().map(|s| s.name.clone()).collect();
        assert_eq!(names.len(), 38);
        let same = compare(&ours, "levels", &reference, "tb.dut", &names).unwrap();
        assert_eq!(same.difference, None, "{stem}");
        assert_eq!(
            (same.signals, same.instants, same.last_time),
            (38, 29, 140_000)
        );
    }
}

#[test]
fn every_port_and_net_at_every_level_is_a_signal() {
    let session = played(PowerUp::X);
    let names: Vec<&str> = session.signals().iter().map(|s| s.name.as_str()).collect();
    // The top's first, ports and then nets, and then each instance with
    // what is inside it.
    assert_eq!(
        names[..12],
        [
            "clk", "rst", "d", "sub", "wide", "narrow", "both", "low", "zero4", "zero8", "big.clk",
            "big.rst"
        ]
    );
    let after = |name: &str| names.iter().position(|each| *each == name).unwrap();
    assert!(after("big.next") < after("big.calc.a"));
    assert!(after("big.calc.sum") < after("little.clk"));
    assert_eq!(names.last(), Some(&"little.calc.sum"));

    // A level is asked for by the instances on the way to it, by their
    // IDs, which a rename does not change: `little` is still `u_small`.
    let level = |path: &[&str]| -> Vec<String> {
        let path: Vec<String> = path.iter().map(|step| (*step).to_owned()).collect();
        let signals = session.level(&path);
        signals.map(|(_, signal)| signal.id.clone()).collect()
    };
    assert_eq!(level(&[]).len(), 10);
    assert_eq!(
        level(&["u_big"]),
        [
            "p_clk", "p_rst", "p_d", "p_sub", "p_q", "p_zero", "n_any", "n_next"
        ]
    );
    assert_eq!(
        level(&["u_small", "u_calc"]),
        ["p_a", "p_b", "p_sub", "p_y", "n_diff", "n_sum"]
    );
    assert_eq!(level(&["u_calc"]), [] as [&str; 0], "not from the top");

    // And one signal by its key: the path and its own ID.
    let found = |key: &str| session.find(key).map(|number| names[number]);
    assert_eq!(found("p_wide"), Some("wide"));
    assert_eq!(found("u_big/p_q"), Some("big.q"));
    assert_eq!(found("u_small/u_calc/n_sum"), Some("little.calc.sum"));
    assert_eq!(found("u_calc/n_sum"), None);
    assert_eq!(found("u_big/u_calc/n_gone"), None);
    assert_eq!(
        key(&["u_big".into(), "u_calc".into()], "n_sum"),
        "u_big/u_calc/n_sum"
    );
    assert_eq!(key(&[], "p_wide"), "p_wide");
    for (number, signal) in session.signals().iter().enumerate() {
        assert_eq!(session.find(&signal.key()), Some(number));
    }
}

#[test]
fn two_instances_of_one_module_have_their_own_values_and_histories() {
    let session = played(PowerUp::X);
    let number = |name: &str| {
        let found = session.signals().iter().position(|s| s.name == name);
        found.unwrap_or_else(|| panic!("`{name}`"))
    };
    let at = |name: &str, time: u64| session.value_at(number(name), time).unwrap().to_string();
    let width = |name: &str| session.signals()[number(name)].width;
    assert_eq!((width("big.calc.sum"), width("little.calc.sum")), (8, 4));

    // After five clocks of adding 0x13: 0x5f in eight bits, and five
    // threes, 0xf, in four. The sum is one step ahead of the register.
    assert_eq!(
        (at("big.q", 70).as_str(), at("little.q", 70).as_str()),
        ("01011111", "1111")
    );
    assert_eq!(
        (
            at("big.calc.sum", 70).as_str(),
            at("little.calc.sum", 70).as_str()
        ),
        ("01110010", "0010")
    );
    // Before the first clock nothing has been stored.
    assert_eq!(at("big.q", 4), "xxxxxxxx");
    assert_eq!(at("little.calc.diff", 4), "xxxx");
    // What is now is the last of what was.
    for (number, signal) in session.signals().iter().enumerate() {
        assert_eq!(
            session.value_at(number, 140),
            Some(session.value(number)),
            "{}",
            signal.name
        );
        assert_eq!(session.values_at(140)[number], Some(session.value(number)));
        assert_eq!(session.value_of(&signal.name), Some(session.value(number)));
    }
    let changes = |name: &str| -> u64 {
        let columns = session.window(number(name), 0, 141, 1);
        columns.iter().map(|column| column.changes).sum()
    };
    // The wide one changes on every clock after reset, and once more
    // when it is cleared: 12 rising edges from 25 on, less none.
    assert_eq!((changes("big.q"), changes("little.q")), (13, 13));
    assert_ne!(changes("big.calc.diff"), 0);
    // The clock is the top's clock at every level: 28 edges in 140.
    assert_eq!(
        (changes("clk"), changes("big.clk"), changes("little.clk")),
        (28, 28, 28)
    );
    assert_eq!(
        (at("big.clk", 5).as_str(), at("big.clk", 10).as_str()),
        ("1", "0")
    );
}

#[test]
fn signals_that_are_the_same_bits_share_one_history() {
    let session = played(PowerUp::X);
    let number = |name: &str| {
        session
            .signals()
            .iter()
            .position(|s| s.name == name)
            .unwrap()
    };
    let history = session.history();
    // 38 names, 18 histories.
    let tracks = session.tracks();
    let named: usize = (0..tracks)
        .map(|track| session.signals_of(track).len())
        .sum();
    assert_eq!((tracks, named), (18, 38));
    // The top's output, the port of the accumulator that drives it,
    // and the input of the step inside, are one.
    let together = |names: &[&str]| {
        let mut numbers: Vec<usize> = names.iter().map(|name| number(name)).collect();
        numbers.sort_unstable();
        let found = (0..tracks).find(|track| session.signals_of(*track).contains(&numbers[0]));
        let mut of_track = session.signals_of(found.unwrap()).to_vec();
        of_track.sort_unstable();
        assert_eq!(of_track, numbers, "{names:?}");
    };
    together(&["wide", "big.q", "big.calc.a"]);
    together(&["narrow", "little.q", "little.calc.a"]);
    together(&["clk", "big.clk", "little.clk"]);
    together(&[
        "sub",
        "big.sub",
        "little.sub",
        "big.calc.sub",
        "little.calc.sub",
    ]);
    together(&["low", "little.d", "little.calc.b"]);
    together(&["big.next", "big.calc.y"]);
    together(&["big.calc.sum"]);
    // So the history is no bigger for the names: what the wide count
    // takes is taken once. 13 changes of a byte, 5 bytes each.
    let alone = {
        let (project, bench) = levels();
        let mut session = Session::replay(&project, &bench, &mut |_| {}).unwrap();
        session.set_history_cap(1 << 30);
        session.history().bytes()
    };
    assert_eq!(alone, history.bytes());
    assert!(history.bytes() < 18 * 30 * 6, "{}", history.bytes());
}

#[test]
fn a_waveform_is_asked_for_by_key_at_any_level() {
    use creda_live::wave::{Request, window};
    let session = played(PowerUp::X);
    let request = Request {
        signals: vec![
            "p_wide".into(),
            "u_big/u_calc/n_sum".into(),
            "u_small/u_calc/n_sum".into(),
            "u_calc/n_sum".into(),
        ],
        from: 0,
        to: 140,
        columns: 14,
        cursor: Some(70),
    };
    let answer = window(&session, &request);
    let traces: Vec<Option<(u32, Option<String>)>> = answer
        .traces
        .iter()
        .map(|trace| {
            trace
                .as_ref()
                .map(|trace| (trace.width, trace.at_cursor.clone()))
        })
        .collect();
    assert_eq!(
        traces,
        [
            Some((8, Some("01011111".into()))),
            Some((8, Some("01110010".into()))),
            Some((4, Some("0010".into()))),
            None,
        ]
    );
    // The whole run of each: all fourteen columns, from the first.
    for trace in answer.traces.iter().flatten() {
        let columns: u32 = trace.stretches.iter().map(|stretch| stretch.count).sum();
        assert_eq!((trace.stretches[0].from, columns), (0, 14), "{trace:?}");
    }
}
