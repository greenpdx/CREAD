//! Sessions driven as a hand would drive them, against what Icarus
//! Verilog made of the same designs and the same stimulus.
//!
//! The references are built by `cargo xtask ref`; a test that needs one
//! that is not there says so and is not counted as a pass.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use creda_core::value::Value;
use creda_live::bench::{self, Unsized};
use creda_live::{Drive, Session};
use creda_schem::Project;
use creda_schem::file::read_project;
use creda_sim::PowerUp;
use creda_wave::vcd::Vcd;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn project(name: &str) -> Project {
    let dir = root().join("tests/projects").join(name);
    let read = |path: PathBuf| std::fs::read_to_string(path).unwrap();
    let module = format!("{name}.ron");
    read_project(
        &read(dir.join("creda.toml")),
        &[(module.clone(), read(dir.join("modules").join(&module)))],
    )
    .unwrap()
}

/// What a session's signals were at every instant something changed.
#[derive(Default)]
struct Trace {
    names: Vec<String>,
    /// In time order. Several entries may share a time; the last holds.
    instants: Vec<(u64, Vec<Value>)>,
}

impl Trace {
    fn note(&mut self, session: &Session) {
        if self.names.is_empty() {
            self.names = session.signals().iter().map(|s| s.name.clone()).collect();
        }
        self.instants.push((session.time(), session.values()));
    }

    /// The values that hold at the end of each instant.
    fn settled(&self) -> BTreeMap<u64, &Vec<Value>> {
        self.instants
            .iter()
            .map(|(time, values)| (*time, values))
            .collect()
    }
}

/// The reference of a design, if `cargo xtask ref` has built it.
fn reference(design: &str, power_up: PowerUp) -> Option<Vcd> {
    let stem = match power_up {
        PowerUp::X => "ref",
        PowerUp::Zero => "ref_zero",
    };
    let path = root()
        .join("target/ref")
        .join(design)
        .join(format!("{stem}.vcd"));
    let text = std::fs::read_to_string(&path).ok()?;
    Some(Vcd::parse(&text).unwrap())
}

/// Checks a trace against a reference: at every instant of either, each
/// port of the design has the same value in both. The reference counts
/// picoseconds and a session nanoseconds. Returns how many instants and
/// signals were compared.
fn same_as(trace: &Trace, reference: &Vcd, ports: &[&str], end: u64) -> (usize, usize) {
    assert_eq!(reference.timescale, "1ps");
    let codes: Vec<u32> = ports
        .iter()
        .map(|port| reference.code(&format!("tb.dut.{port}")).unwrap())
        .collect();
    let places: Vec<usize> = ports
        .iter()
        .map(|port| trace.names.iter().position(|name| name == port).unwrap())
        .collect();
    // The reference, as the values that hold at the end of each instant.
    let mut theirs: BTreeMap<u64, Vec<Option<Value>>> = BTreeMap::new();
    let mut now: Vec<Option<Value>> = vec![None; ports.len()];
    for change in &reference.changes {
        if let Some(place) = codes.iter().position(|code| *code == change.code) {
            now[place] = Some(change.value.clone());
        }
        assert_eq!(
            change.time % 1000,
            0,
            "the reference keeps to whole nanoseconds"
        );
        theirs.insert(change.time / 1000, now.clone());
    }
    let ours = trace.settled();
    let mut times: Vec<u64> = theirs.keys().chain(ours.keys()).copied().collect();
    times.sort_unstable();
    times.dedup();
    assert_eq!(times.last(), Some(&end), "both run to the same time");
    for time in &times {
        let their = theirs.range(..=time).next_back().unwrap().1;
        let our = ours.range(..=time).next_back().unwrap().1;
        for (place, port) in ports.iter().enumerate() {
            assert_eq!(
                Some(&our[places[place]]),
                their[place].as_ref(),
                "`{port}` at {time} ns"
            );
        }
    }
    (times.len(), ports.len())
}

/// The counter, driven as `tests/designs/counter/tb.v` drives it.
fn drive_counter(power_up: PowerUp) -> (Session, Trace) {
    let mut trace = Trace::default();
    let mut session = Session::new(&project("counter"), power_up).unwrap();
    {
        let mut act = |session: &mut Session, what: &dyn Fn(&mut Session) -> Result<(), String>| {
            what(session).unwrap();
            trace.note(session);
        };
        // reg clk = 0, rst = 1, en = 0; always #5 clk = ~clk;
        act(&mut session, &|s| s.set_clock("clk", 10));
        act(&mut session, &|s| s.set_text("rst", "1"));
        act(&mut session, &|s| s.set_text("en", "0"));
    }
    let wait = |session: &mut Session, trace: &mut Trace, cycles: u64| {
        session
            .wait_with(cycles * 10, &mut |s| trace.note(s))
            .unwrap();
    };
    let set = |session: &mut Session, trace: &mut Trace, name: &str, text: &str| {
        session.set_text(name, text).unwrap();
        trace.note(session);
    };
    // repeat (2) @(negedge clk); rst = 0; en = 1;
    wait(&mut session, &mut trace, 2);
    set(&mut session, &mut trace, "rst", "0");
    set(&mut session, &mut trace, "en", "1");
    // repeat (5) @(negedge clk); en = 0;
    wait(&mut session, &mut trace, 5);
    assert_eq!(session.value_of("q"), Some(Value::from_u64(8, 5)));
    set(&mut session, &mut trace, "en", "0");
    // repeat (3) @(negedge clk); en = 1;
    wait(&mut session, &mut trace, 3);
    assert_eq!(session.value_of("q"), Some(Value::from_u64(8, 5)));
    set(&mut session, &mut trace, "en", "1");
    // repeat (250) @(negedge clk); @(negedge clk); $finish;
    wait(&mut session, &mut trace, 250);
    assert_eq!(session.value_of("q"), Some(Value::from_u64(8, 255)));
    assert_eq!(session.value_of("wrap"), Some(Value::from_u64(1, 1)));
    wait(&mut session, &mut trace, 1);
    assert_eq!(session.value_of("q"), Some(Value::from_u64(8, 0)));
    (session, trace)
}

/// The small ALU, driven as `tests/designs/mini_alu/tb.v` drives it.
fn drive_alu(power_up: PowerUp) -> (Session, Trace) {
    let mut trace = Trace::default();
    let mut session = Session::new(&project("mini_alu"), power_up).unwrap();
    // Nothing is given a value before the first #5.
    for input in ["a", "b", "op"] {
        session.set_text(input, "x").unwrap();
    }
    trace.note(&session);
    let mut seed: u32 = 0x1234_5678;
    for i in 0..400u32 {
        session.wait_with(5, &mut |s| trace.note(s)).unwrap();
        let (a, b) = match i {
            0 => (0x00, 0x00),
            1 => (0xff, 0x01),
            2 => (0x80, 0x80),
            3 => (0x55, 0xaa),
            4 => (0x7f, 0x7f),
            _ => {
                seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                let a = (seed >> 16) & 0xff;
                (a, if i % 7 == 0 { a } else { (seed >> 8) & 0xff })
            }
        };
        session.set("a", Value::from_u64(8, u64::from(a))).unwrap();
        session.set("b", Value::from_u64(8, u64::from(b))).unwrap();
        session
            .set("op", Value::from_u64(2, u64::from(i & 3)))
            .unwrap();
        trace.note(&session);
        session.wait_with(5, &mut |s| trace.note(s)).unwrap();
    }
    (session, trace)
}

#[test]
fn the_counter_by_hand_matches_icarus() {
    for power_up in [PowerUp::X, PowerUp::Zero] {
        let (session, trace) = drive_counter(power_up);
        assert_eq!(session.time(), 2610);
        let Some(reference) = reference("counter", power_up) else {
            panic!("no reference for the counter; run `cargo xtask ref counter` first");
        };
        let compared = same_as(&trace, &reference, &["clk", "rst", "en", "q", "wrap"], 2610);
        assert_eq!(compared, (523, 5), "instants and signals compared");
    }
}

#[test]
fn the_alu_by_hand_matches_icarus() {
    for power_up in [PowerUp::X, PowerUp::Zero] {
        let (session, trace) = drive_alu(power_up);
        assert_eq!(session.time(), 4000);
        let Some(reference) = reference("mini_alu", power_up) else {
            panic!("no reference for the ALU; run `cargo xtask ref mini_alu` first");
        };
        let compared = same_as(&trace, &reference, &["a", "b", "op", "y", "zero"], 4000);
        assert_eq!(compared, (801, 5), "instants and signals compared");
    }
}

/// Plays a bench and gives the trace.
fn replayed(project: &Project, bench: &Unsized) -> (Session, Trace) {
    let mut trace = Trace::default();
    let session = Session::replay(project, bench, &mut |s| trace.note(s)).unwrap();
    (session, trace)
}

#[test]
fn a_log_played_again_gives_the_same_run() {
    for (name, drive) in [
        ("counter", drive_counter as fn(PowerUp) -> (Session, Trace)),
        ("mini_alu", drive_alu),
    ] {
        for power_up in [PowerUp::X, PowerUp::Zero] {
            let (session, trace) = drive(power_up);
            // Through the file, as it would be saved.
            let text = bench::write(&session.bench());
            let read = bench::read(&text).unwrap();
            let (again, replay) = replayed(&project(name), &read);
            assert_eq!(again.time(), session.time());
            assert_eq!(again.values(), session.values());
            assert_eq!(
                replay.settled(),
                trace.settled(),
                "{name}: the same values at every instant"
            );
            // And the log of the replay is the log it was played from.
            assert_eq!(bench::write(&again.bench()), text);
        }
    }
    // What the counter's log looks like.
    let text = bench::write(&drive_counter(PowerUp::X).0.bench());
    assert_eq!(
        text,
        r#"Bench(
  power_up: X,
  until: 2610,
  steps: [
    Step(at: 0, input: "clk", clock: 10),
    Step(at: 0, input: "rst", value: "1"),
    Step(at: 0, input: "en", value: "0"),
    Step(at: 20, input: "rst", value: "0"),
    Step(at: 20, input: "en", value: "1"),
    Step(at: 70, input: "en", value: "0"),
    Step(at: 100, input: "en", value: "1"),
  ],
)
"#
    );
}

/// The bench kept with the counter of `tests/projects` is the log of
/// its testbench's sequence, and the VCD written from it is the run.
#[test]
fn a_bench_file_plays_to_a_vcd_that_matches_icarus() {
    let kept = std::fs::read_to_string(root().join("tests/projects/counter/bench.ron")).unwrap();
    assert_eq!(kept, bench::write(&drive_counter(PowerUp::X).0.bench()));
    let read = bench::read(&kept).unwrap();
    let mut out = Vec::new();
    let session = creda_live::vcd::play(&project("counter"), &read, &mut out).unwrap();
    assert_eq!(session.time(), 2610);
    let text = String::from_utf8(out).unwrap();
    assert!(
        text.starts_with("$version CReda $end\n$timescale 1ns $end\n$scope module counter $end\n")
    );
    assert!(
        text.ends_with("\n#2610\n"),
        "the file runs to the end of the bench"
    );
    // Written twice, the same bytes.
    let mut again = Vec::new();
    creda_live::vcd::play(&project("counter"), &read, &mut again).unwrap();
    assert_eq!(String::from_utf8(again).unwrap(), text);

    // Read back as a trace, it is what Icarus has.
    let vcd = Vcd::parse(&text).unwrap();
    let names = ["clk", "rst", "en", "q", "wrap", "next", "one"];
    let codes: Vec<u32> = names
        .iter()
        .map(|name| vcd.code(&format!("counter.{name}")).unwrap())
        .collect();
    let mut trace = Trace {
        names: names.map(str::to_owned).to_vec(),
        instants: Vec::new(),
    };
    let mut now: Vec<Value> = codes
        .iter()
        .map(|code| Value::zeros(vcd.widths[*code as usize]))
        .collect();
    for change in &vcd.changes {
        let place = codes.iter().position(|code| *code == change.code).unwrap();
        now[place] = change.value.clone();
        trace.instants.push((change.time, now.clone()));
    }
    // The writer leaves out what did not change: far fewer lines than
    // seven signals at 523 instants.
    assert!(vcd.changes.len() < 1400, "{}", vcd.changes.len());
    trace.instants.push((2610, now));
    let reference = reference("counter", PowerUp::X).expect("run `cargo xtask ref counter` first");
    same_as(&trace, &reference, &["clk", "rst", "en", "q", "wrap"], 2610);
}

/// The history a session keeps is the run: at every instant, what
/// every signal was. So a signal looked at only after the run, as a
/// probe added late is, has the whole of it.
#[test]
fn the_history_holds_the_whole_run() {
    for (name, drive) in [
        ("counter", drive_counter as fn(PowerUp) -> (Session, Trace)),
        ("mini_alu", drive_alu),
    ] {
        for power_up in [PowerUp::X, PowerUp::Zero] {
            let (session, trace) = drive(power_up);
            let history = session.history();
            assert_eq!((history.start(), history.end()), (0, session.time()));
            let settled = trace.settled();
            let mut compared = 0;
            for (time, values) in &settled {
                let wanted: Vec<Option<Value>> = values.iter().cloned().map(Some).collect();
                assert_eq!(session.values_at(*time), wanted, "{name} at {time}");
                // And just before the next instant it is still so.
                let next = settled
                    .range(time + 1..)
                    .next()
                    .map_or(session.time(), |(next, _)| *next);
                assert_eq!(
                    session.values_at(next.max(time + 1) - 1),
                    wanted,
                    "{name} before {next}"
                );
                compared += 1;
            }
            assert!(compared > 400, "{compared}");

            // What the session exports is what its log, played, exports:
            // the file the command line writes, byte for byte.
            let mut exported = Vec::new();
            creda_live::vcd::export(&session, name, &mut exported).unwrap();
            let text = bench::write(&session.bench());
            let mut played = Vec::new();
            creda_live::vcd::play(&project(name), &bench::read(&text).unwrap(), &mut played)
                .unwrap();
            assert!(exported == played, "{name}: the two files differ");
        }
    }

    // The counter's history is small: the clock takes nothing, and `q`
    // and `next` five bytes a change.
    let (session, _) = drive_counter(PowerUp::X);
    let counted = 2 * 258 + 2;
    let bytes = session.history().bytes();
    assert!(bytes > counted * 5 && bytes < counted * 5 + 200, "{bytes}");
    // Drawn into 261 columns, one a cycle: `q` changes once in each
    // column in which it counts, and the clock twice in every one.
    let q = session
        .signals()
        .iter()
        .position(|signal| signal.name == "q")
        .unwrap();
    let window = session.history().window(q, 0, 2610, 261);
    let changing = window.iter().filter(|column| column.changes == 1).count();
    assert_eq!(
        changing, 257,
        "from X to 0 at the reset, 255 counts, and the wrap to 0"
    );
    // At time 1000: five counts by 70, three idle cycles, ninety more.
    assert_eq!(window[100].value, Some(Value::from_u64(8, 95)));
    let clock = session.history().window(0, 0, 2610, 261);
    assert!(
        clock
            .iter()
            .all(|column| column.changes == 1 && column.value == Some(Value::zeros(1)))
    );

    // Reset, the history starts again.
    let (mut session, _) = drive_counter(PowerUp::X);
    session.reset(PowerUp::Zero).unwrap();
    assert_eq!(session.history().end(), 0);
    assert_eq!(session.history().value_at(q, 0), Some(Value::zeros(8)));
}

/// How much a long run takes, and how long the questions take: printed
/// for the plan.
#[test]
#[ignore = "a measurement; run with --release -- --ignored --nocapture"]
fn a_million_cycles_of_history() {
    let mut session = Session::new(&project("counter"), PowerUp::X).unwrap();
    session.set_clock("clk", 10).unwrap();
    session.set_text("rst", "1").unwrap();
    session.wait(20).unwrap();
    session.set_text("rst", "0").unwrap();
    session.set_text("en", "1").unwrap();
    let start = std::time::Instant::now();
    session.run(1_000_000).unwrap();
    println!("run and record: {:.2} s", start.elapsed().as_secs_f64());
    let history = session.history();
    println!(
        "{} bytes, known from {} to {}",
        history.bytes(),
        history.start(),
        history.end()
    );
    let q = session
        .signals()
        .iter()
        .position(|signal| signal.name == "q")
        .unwrap();
    let timed = |what: &str, action: &mut dyn FnMut() -> u64| {
        let start = std::time::Instant::now();
        let mut sum = 0;
        for _ in 0..100 {
            sum += action();
        }
        println!(
            "{what}: {:.3} ms ({sum})",
            start.elapsed().as_secs_f64() * 10.0
        );
    };
    let end = history.end();
    timed("a window of all of it, 1000 columns", &mut || {
        history
            .window(q, 0, end, 1000)
            .iter()
            .map(|c| c.changes)
            .sum()
    });
    timed("a window of a thousandth of it, 1000 columns", &mut || {
        history
            .window(q, end / 2, end / 2 + end / 1000, 1000)
            .iter()
            .map(|c| c.changes)
            .sum()
    });
    timed("every signal at a time", &mut || {
        session.values_at(end / 3).len() as u64
    });
    let start = std::time::Instant::now();
    let mut out = Vec::new();
    creda_live::vcd::export(&session, "counter", &mut out).unwrap();
    println!(
        "export: {:.2} s, {} bytes of VCD",
        start.elapsed().as_secs_f64(),
        out.len()
    );
}

#[test]
fn a_clock_is_stepped_an_edge_at_a_time() {
    let mut session = Session::new(&project("counter"), PowerUp::Zero).unwrap();
    let q = |session: &Session| session.value_of("q").unwrap().to_u64();
    let clk = |session: &Session| session.value_of("clk").unwrap().to_u64();
    // With no clock there is no edge to step to.
    assert_eq!(session.next_edge(), None);
    assert_eq!(session.step_edge(), Ok(false));
    assert_eq!(session.run(3), Ok(false));
    assert_eq!(session.time(), 0);
    // Inputs start at zero; registers were powered up as zero.
    assert_eq!((q(&session), clk(&session)), (Some(0), Some(0)));

    session.set_text("en", "1").unwrap();
    session.set_clock("clk", 10).unwrap();
    assert_eq!((session.next_edge(), session.cycle()), (Some(5), Some(10)));
    // Up: the count goes on. Down: nothing.
    let mut seen = Vec::new();
    for _ in 0..6 {
        assert_eq!(session.step_edge(), Ok(true));
        seen.push((session.time(), clk(&session).unwrap(), q(&session).unwrap()));
    }
    assert_eq!(
        seen,
        [
            (5, 1, 1),
            (10, 0, 1),
            (15, 1, 2),
            (20, 0, 2),
            (25, 1, 3),
            (30, 0, 3)
        ]
    );
    // Whole cycles, and time that passes between edges.
    assert_eq!(session.run(10), Ok(true));
    assert_eq!((session.time(), q(&session)), (130, Some(13)));
    session.wait(4).unwrap();
    assert_eq!(
        (session.time(), q(&session), session.next_edge()),
        (134, Some(13), Some(135))
    );
    session.wait(1).unwrap();
    assert_eq!(q(&session), Some(14));

    // A clock given a value stops; made a clock again it starts low
    // from now, with another period.
    session.set_text("clk", "0").unwrap();
    assert_eq!(session.next_edge(), None);
    session.wait(100).unwrap();
    assert_eq!((session.time(), q(&session)), (235, Some(14)));
    // In the history too it stopped: low from 135 on, with no edges.
    let stopped = session.history().window(0, 135, 235, 1);
    assert_eq!(
        (stopped[0].value.clone(), stopped[0].changes),
        (Some(Value::zeros(1)), 0)
    );
    assert_eq!(session.history().value_at(0, 140), Some(Value::zeros(1)));
    assert_eq!(
        session.history().value_at(0, 130).unwrap().to_u64(),
        Some(0)
    );
    assert_eq!(
        session.history().value_at(0, 126).unwrap().to_u64(),
        Some(1)
    );
    session.set_clock("clk", 4).unwrap();
    assert_eq!(
        session.inputs()[0].drive,
        Drive::Clock {
            period: 4,
            since: 235
        }
    );
    session.wait(4).unwrap();
    assert_eq!((clk(&session), q(&session)), (Some(0), Some(15)));

    // Reset: time zero, registers as said, inputs as they were.
    session.reset(PowerUp::X).unwrap();
    assert_eq!(
        (session.time(), q(&session), session.power_up()),
        (0, None, PowerUp::X)
    );
    assert_eq!(session.value_of("en").unwrap().to_u64(), Some(1));
    assert_eq!(session.next_edge(), Some(2));
    assert_eq!(
        bench::write(&session.bench()),
        "Bench(\n  power_up: X,\n  until: 0,\n  steps: [\n    Step(at: 0, input: \"clk\", clock: 4),\n    Step(at: 0, input: \"rst\", value: \"0\"),\n    Step(at: 0, input: \"en\", value: \"1\"),\n  ],\n)\n"
    );
    // No reset was given, so the count is unknown and stays so.
    session.run(5).unwrap();
    assert_eq!(session.value_of("q").unwrap().to_string(), "xxxxxxxx");
}

#[test]
fn what_cannot_be_done_says_why() {
    let mut session = Session::new(&project("mini_alu"), PowerUp::X).unwrap();
    let before = session.values();
    for (result, reason) in [
        (
            session.set_text("y", "1"),
            "the top module has no input `y`",
        ),
        (
            session.set_text("c", "1"),
            "the top module has no input `c`",
        ),
        (session.set_text("a", "256"), "`256` does not fit in 8 bits"),
        (
            session.set("a", Value::from_u64(4, 1)),
            "`a` is 8 bits wide and the value is 4",
        ),
        (
            session.set_clock("a", 10),
            "`a` is 8 bits wide; a clock is one bit",
        ),
        (
            session.set_clock("nothing", 10),
            "the top module has no input `nothing`",
        ),
    ] {
        assert_eq!(result, Err(reason.to_owned()));
    }
    assert_eq!(session.values(), before);
    assert!(
        session.bench().steps.is_empty(),
        "nothing refused is logged"
    );

    let mut counter = Session::new(&project("counter"), PowerUp::X).unwrap();
    for period in [0, 1, 7] {
        assert_eq!(
            counter.set_clock("clk", period),
            Err(format!(
                "a clock's period is an even number of time units, 2 or more, not {period}"
            ))
        );
    }

    // A bench for another design.
    let wrong = bench::read(
        r#"Bench(power_up: X, until: 9, steps: [Step(at: 3, input: "clk", clock: 10)])"#,
    )
    .unwrap();
    let error = Session::replay(&project("mini_alu"), &wrong, &mut |_| {})
        .err()
        .unwrap();
    assert_eq!(error, "at 3: the top module has no input `clk`");

    // A project that is not a circuit.
    let mut broken = project("counter");
    broken.top = "gone".into();
    assert!(Session::new(&broken, PowerUp::X).is_err());
}

#[test]
fn every_port_and_net_of_the_drawing_has_a_value() {
    let project = project("counter");
    let session = Session::new(&project, PowerUp::Zero).unwrap();
    let module = &project.modules["counter"];
    let drawn: Vec<&str> = module
        .ports
        .iter()
        .map(|port| port.id.as_str())
        .chain(module.nets.iter().map(|net| net.id.as_str()))
        .collect();
    let mapped: Vec<&str> = session.signals().iter().map(|s| s.id.as_str()).collect();
    assert_eq!(mapped, drawn);
    let names: Vec<(&str, u32)> = session
        .signals()
        .iter()
        .map(|s| (s.name.as_str(), s.width))
        .collect();
    assert_eq!(
        names,
        [
            ("clk", 1),
            ("rst", 1),
            ("en", 1),
            ("q", 8),
            ("wrap", 1),
            ("next", 8),
            ("one", 8)
        ]
    );
    // The constant is 1 and the adder has added it, with no clock yet.
    assert_eq!(session.value_of("one").unwrap().to_u64(), Some(1));
    assert_eq!(session.value_of("next").unwrap().to_u64(), Some(1));
    let inputs: Vec<&str> = session
        .inputs()
        .iter()
        .map(|input| input.name.as_str())
        .collect();
    assert_eq!(inputs, ["clk", "rst", "en"]);
}

/// A project of one module.
fn alone(module: creda_schem::model::Module) -> Project {
    Project {
        name: module.name.clone(),
        top: module.name.clone(),
        modules: BTreeMap::from([(module.name.clone(), module)]),
    }
}

#[test]
fn made_registers_change_every_net_on_every_rising_edge() {
    let project = alone(creda_schem::generate::registers("big", 9, 3));
    let mut session = Session::new(&project, PowerUp::Zero).unwrap();
    session.set_clock("clk", 10).unwrap();
    session.run(20).unwrap();
    let history = session.history();
    let clock = session.signals().iter().position(|s| s.name == "clk");
    for (number, signal) in session.signals().iter().enumerate() {
        if Some(number) == clock {
            continue;
        }
        // Rising edges are at 5, 15, 25 and on. Each signal is a bit
        // that is the other way after each.
        let bits: Vec<String> = (0..20)
            .map(|cycle| {
                history
                    .value_at(number, 5 + 10 * cycle)
                    .unwrap()
                    .to_string()
            })
            .collect();
        for pair in bits.windows(2) {
            assert!(
                pair[0] != pair[1] && pair.iter().all(|bit| bit == "0" || bit == "1"),
                "{}: {bits:?}",
                signal.name
            );
        }
        // And not on the falling edges between: 20 changes in 200 units.
        let changes: u64 = history
            .window(number, 0, 200, 1)
            .iter()
            .map(|column| column.changes)
            .sum();
        assert_eq!(changes, 20, "{}", signal.name);
        assert_eq!(session.value_at(number, 200), Some(session.value(number)));
    }
    // An inverter after a register is the register inverted.
    let at = |name: &str| session.value_of(name).unwrap().to_string();
    assert_ne!(at("n0_0"), at("n0_1"));
    assert_ne!(at("n0_4"), at("n0_5"));

    // Powered up as X nothing in it is ever known.
    let mut unknown = Session::new(&project, PowerUp::X).unwrap();
    unknown.set_clock("clk", 10).unwrap();
    unknown.run(20).unwrap();
    assert_eq!(unknown.value_of("out0").unwrap().to_string(), "x");
}

/// The history of a signal too wide to be looked at as one word is kept
/// as that of a narrow one is.
#[test]
fn a_signal_wider_than_a_word_has_its_history() {
    use creda_schem::expr::Expr;
    use creda_schem::model::{Dir, Instance, Module, Net, Port};
    let wide = || Expr::Int(100);
    let port = |id: &str, name: &str, dir| Port {
        id: id.into(),
        name: name.into(),
        dir,
        width: wide(),
        side: Default::default(),
        show: Default::default(),
        note: String::new(),
        start: None,
    };
    let not = |id: &str, from: &str, to: &str| Instance {
        id: id.into(),
        name: id.into(),
        of: "not".into(),
        params: BTreeMap::from([("WIDTH".to_owned(), wide())]),
        conn: BTreeMap::from([("A".to_owned(), from.into()), ("Y".to_owned(), to.into())]),
        note: String::new(),
    };
    let mut module = Module {
        name: "wide".into(),
        ports: vec![port("p_a", "a", Dir::In), port("p_y", "y", Dir::Out)],
        nets: vec![Net {
            id: "n_m".into(),
            name: "m".into(),
            width: wide(),
            note: String::new(),
        }],
        instances: vec![not("u_1", "p_a", "n_m"), not("u_2", "n_m", "p_y")],
        ..Module::default()
    };
    module.normalize();
    assert_eq!(module.problems(), Vec::<String>::new());
    let mut session = Session::new(&alone(module), PowerUp::X).unwrap();
    let all = "0xfffffffffffffffffffffffff";
    let some = "0x123456789abcdef0123456789";
    let shown = |text: &str| bench::parse_value(text, 100).unwrap();
    let steps = [
        (0, "0"),
        (3, some),
        (3, all),
        (7, some),
        (9, some),
        (12, "x"),
    ];
    for (time, text) in steps {
        session.wait(time - session.time()).unwrap();
        session.set_text("a", text).unwrap();
    }
    session.wait(3).unwrap();
    let number = |name: &str| {
        session
            .signals()
            .iter()
            .position(|s| s.name == name)
            .unwrap()
    };
    let (a, m, y) = (number("a"), number("m"), number("y"));
    for (time, text) in [
        (0, "0"),
        (2, "0"),
        (3, all),
        (6, all),
        (7, some),
        (11, some),
        (12, "x"),
        (15, "x"),
    ] {
        let value = shown(text);
        assert_eq!(
            session.value_at(a, time),
            Some(value.clone()),
            "a at {time}"
        );
        assert_eq!(
            session.value_at(y, time),
            Some(value.clone()),
            "y at {time}"
        );
        let inverted = session.value_at(m, time).unwrap();
        match value.is_known() {
            true => {
                let flipped: String = value
                    .to_string()
                    .chars()
                    .map(|bit| if bit == '0' { '1' } else { '0' })
                    .collect();
                assert_eq!(inverted.to_string(), flipped, "m at {time}");
            }
            false => assert!(!inverted.is_known()),
        }
    }
    // Set twice in one instant, and set to what it was: four changes.
    let changes = |signal| -> u64 {
        let columns = session.window(signal, 0, 16, 1);
        columns.iter().map(|column| column.changes).sum()
    };
    assert_eq!((changes(a), changes(m), changes(y)), (3, 3, 3));
}

/// A net that is some bits of a wider signal has the history of those
/// bits and no others.
#[test]
fn a_run_of_bits_of_a_wider_signal_has_its_own_history() {
    use creda_schem::expr::Expr;
    use creda_schem::model::{Dir, Instance, Module, Port};
    let port = |id: &str, name: &str, dir, width| Port {
        id: id.into(),
        name: name.into(),
        dir,
        width: Expr::Int(width),
        side: Default::default(),
        show: Default::default(),
        note: String::new(),
        start: None,
    };
    let slice = |id: &str, offset, to: &str| Instance {
        id: id.into(),
        name: id.into(),
        of: "slice".into(),
        params: BTreeMap::from([
            ("IN_WIDTH".to_owned(), Expr::Int(8)),
            ("OFFSET".to_owned(), Expr::Int(offset)),
            ("WIDTH".to_owned(), Expr::Int(3)),
        ]),
        conn: BTreeMap::from([("A".to_owned(), "p_a".into()), ("Y".to_owned(), to.into())]),
        note: String::new(),
    };
    let mut module = Module {
        name: "bits".into(),
        ports: vec![
            port("p_a", "a", Dir::In, 8),
            port("p_low", "low", Dir::Out, 3),
            port("p_mid", "mid", Dir::Out, 3),
        ],
        instances: vec![slice("u_1", 0, "p_low"), slice("u_2", 4, "p_mid")],
        ..Module::default()
    };
    module.normalize();
    assert_eq!(module.problems(), Vec::<String>::new());
    let mut session = Session::new(&alone(module), PowerUp::X).unwrap();
    // Bits 6 to 4, bits 2 to 0, and the bits of neither: 7 and 3.
    let steps = [
        "0b01010011",
        "0b11011011",
        "0b0x010z11",
        "0b00100011",
        "0b10101011",
    ];
    for text in steps {
        session.set_text("a", text).unwrap();
        session.wait(1).unwrap();
    }
    let number = |name: &str| {
        session
            .signals()
            .iter()
            .position(|s| s.name == name)
            .unwrap()
    };
    let seen = |name: &str| -> Vec<String> {
        let times = 0..steps.len() as u64;
        times
            .map(|time| session.value_at(number(name), time).unwrap().to_string())
            .collect()
    };
    assert_eq!(seen("mid"), ["101", "101", "x01", "010", "010"]);
    assert_eq!(seen("low"), ["011", "011", "z11", "011", "011"]);
    // A change to a bit outside the run is no change to it.
    let changes = |name: &str| -> u64 {
        let columns = session.window(number(name), 0, steps.len() as u64, 1);
        columns.iter().map(|column| column.changes).sum()
    };
    assert_eq!((changes("a"), changes("mid"), changes("low")), (4, 2, 2));
    assert_eq!(session.value_of("mid").unwrap().to_string(), "010");
}

/// Every signal at every time from 0 to the end of a session's run.
fn every_value(session: &Session) -> Vec<Vec<Option<Value>>> {
    (0..=session.time())
        .map(|time| session.values_at(time))
        .collect()
}

/// An input set from a time in the past: the run played again with it
/// is the run made by hand with it set then, value for value at every
/// time, and its steps say so; the steps after it kept; undone, as it
/// was; refused, nothing changes.
#[test]
fn an_input_set_from_a_time_past_is_as_if_set_then() {
    let project = project("counter");
    let by_hand = |stop: Option<u64>| {
        let mut session = Session::new(&project, PowerUp::X).unwrap();
        session.set_clock("clk", 10).unwrap();
        session.set_text("rst", "1").unwrap();
        session.set_text("en", "1").unwrap();
        session.wait(20).unwrap();
        session.set_text("rst", "0").unwrap();
        match stop {
            Some(at) => {
                session.wait(at - 20).unwrap();
                session.set_text("en", "0").unwrap();
                session.wait(200 - at).unwrap();
            }
            None => session.wait(180).unwrap(),
        }
        session
    };
    let mut session = by_hand(None);
    let before = session.steps().to_vec();
    let all_along = every_value(&session);
    session
        .set_from(95, "en", creda_live::bench::What::Value(Value::zeros(1)))
        .unwrap();
    assert_eq!(session.time(), 200, "played again to where it was");
    let set_then = by_hand(Some(95));
    assert_eq!(every_value(&session), every_value(&set_then));
    assert_eq!(session.steps(), set_then.steps());
    assert_ne!(every_value(&session), all_along, "and it changed the run");
    // `q` stops counting at 95.
    let q = session
        .signals()
        .iter()
        .position(|signal| signal.name == "q")
        .unwrap();
    assert_eq!(session.value_at(q, 120), session.value_at(q, 199));
    assert_ne!(session.value_at(q, 60), session.value_at(q, 90));

    // Set again at the same time: in place of the step there.
    session
        .set_from(
            95,
            "en",
            creda_live::bench::What::Value(Value::from_u64(1, 1)),
        )
        .unwrap();
    assert_eq!(
        session.steps().iter().filter(|step| step.at == 95).count(),
        1
    );
    assert_eq!(
        every_value(&session),
        all_along,
        "set back, the run as it was"
    );

    // Before a step, which stays: `rst` held from 10, let go at 20 still.
    session
        .set_from(
            10,
            "rst",
            creda_live::bench::What::Value(Value::from_u64(1, 1)),
        )
        .unwrap();
    let rst: Vec<u64> = session
        .steps()
        .iter()
        .filter(|step| step.input == "rst")
        .map(|step| step.at)
        .collect();
    assert_eq!(rst, [0, 10, 20]);

    // A step at a time with others: after them, as made then.
    session
        .set_from(0, "en", creda_live::bench::What::Value(Value::zeros(1)))
        .unwrap();
    let at_zero: Vec<&str> = session
        .steps()
        .iter()
        .filter(|step| step.at == 0)
        .map(|step| step.input.as_str())
        .collect();
    assert_eq!(at_zero, ["clk", "rst", "en"]);

    // The steps as they were, played again: the run as it was.
    session.play_steps(&before).unwrap();
    assert_eq!(every_value(&session), all_along);

    // Refused: after the run, too wide, a clock of an odd period; nothing changes.
    let steps = session.steps().to_vec();
    for (at, input, what, said) in [
        (
            300,
            "en",
            creda_live::bench::What::Value(Value::zeros(1)),
            "300 is after the run, which has reached 200",
        ),
        (
            50,
            "en",
            creda_live::bench::What::Value(Value::zeros(4)),
            "`en` is 1 bits wide and the value is 4",
        ),
        (
            50,
            "clk",
            creda_live::bench::What::Clock(7),
            "a clock's period is an even number",
        ),
        (
            50,
            "nope",
            creda_live::bench::What::Value(Value::zeros(1)),
            "nope",
        ),
    ] {
        let error = session.set_from(at, input, what).unwrap_err();
        assert!(error.contains(said), "{error}");
        assert_eq!(session.steps(), steps.as_slice());
        assert_eq!(every_value(&session), all_along);
    }
}

/// An input first given a value after time zero is zero before it when
/// the run is played again, as it was.
#[test]
fn an_input_given_a_value_late_is_zero_before_it_played_again() {
    let project = project("counter");
    let mut session = Session::new(&project, PowerUp::X).unwrap();
    // The clock too only from 30: no edges before it, played again.
    session.wait(30).unwrap();
    session.set_clock("clk", 10).unwrap();
    session.set_text("rst", "1").unwrap();
    session.wait(20).unwrap();
    session.set_text("rst", "0").unwrap();
    session.set_text("en", "1").unwrap();
    session.wait(100).unwrap();
    let before = every_value(&session);
    session
        .set_from(100, "en", creda_live::bench::What::Value(Value::zeros(1)))
        .unwrap();
    session
        .set_from(
            100,
            "en",
            creda_live::bench::What::Value(Value::from_u64(1, 1)),
        )
        .unwrap();
    assert_eq!(every_value(&session), before);
}
