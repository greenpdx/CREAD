//! State machines simulated: the detector of 1011 stepped by hand, and
//! machines made at random, each against Verilog written for it here by
//! its own path, a `case` on the number of the state, under Icarus.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::PathBuf;
use std::process::Command;

use creda_live::Session;
use creda_schem::cond::parse;
use creda_schem::expr::Expr;
use creda_schem::fsm::{Encoding, Fsm, Reset, ResetKind, State, Transition};
use creda_schem::model::{Dir, Module, Port, Project};
use creda_sim::PowerUp;

fn project(module: Module) -> Project {
    Project {
        name: module.name.clone(),
        top: module.name.clone(),
        modules: BTreeMap::from([(module.name.clone(), module)]),
    }
}

fn detector() -> Module {
    creda_schem::file::read_module(include_str!("../../creda_schem/tests/fsm_detector.ron"))
        .unwrap()
}

#[test]
fn the_detector_finds_1011_on_its_last_bit() {
    let mut session = Session::new(&project(detector()), PowerUp::X).unwrap();
    let bit = |session: &Session, name: &str| session.value_of(name).unwrap().to_string();
    let clock = |session: &mut Session| {
        session.set_text("clk", "1").unwrap();
        session.set_text("clk", "0").unwrap();
    };
    session.set_text("clk", "0").unwrap();
    session.set_text("din", "0").unwrap();
    session.set_text("rst", "1").unwrap();
    clock(&mut session);
    session.set_text("rst", "0").unwrap();
    // 1 0 1 1 0 1 1: found on the fourth bit, and again on the seventh,
    // overlapping.
    let mut found = Vec::new();
    for din in ['1', '0', '1', '1', '0', '1', '1'] {
        session.set_text("din", &din.to_string()).unwrap();
        found.push(bit(&session, "found"));
        clock(&mut session);
    }
    assert_eq!(found, ["0", "0", "0", "1", "0", "0", "1"]);
}

#[test]
fn a_safe_machine_leaves_a_code_no_state_has_and_another_stays() {
    // One-hot, with no reset, powered up as 0: a code no state has. Its
    // outputs are their defaults there. Safe, the next clock takes it to
    // its start; else it stays.
    for (safe, wanted) in [(true, ["0", "0", "1"]), (false, ["0", "0", "0"])] {
        let mut module = detector();
        let fsm = module.fsm.as_mut().unwrap();
        fsm.reset = None;
        fsm.encoding = Encoding::OneHot;
        fsm.safe = safe;
        // In the start state, `found` is 1 while din is.
        fsm.states[0].outputs.insert("p_found".into(), "din".into());
        let mut session = Session::new(&project(module), PowerUp::Zero).unwrap();
        session.set_text("clk", "0").unwrap();
        session.set_text("din", "1").unwrap();
        session.set_text("rst", "0").unwrap();
        let mut seen = vec![session.value_of("found").unwrap().to_string()];
        // din is 1, so from the start the machine goes on to `one` at the
        // edge; until then it shows where it is.
        session.set_text("din", "0").unwrap();
        session.set_text("clk", "1").unwrap();
        session.set_text("clk", "0").unwrap();
        seen.push(session.value_of("found").unwrap().to_string());
        session.set_text("din", "1").unwrap();
        seen.push(session.value_of("found").unwrap().to_string());
        assert_eq!(seen, wanted, "safe: {safe}");
    }
}

/// SplitMix64: the same machines every run.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

/// The inputs other than the clock and reset.
const INPUTS: [(&str, u32); 3] = [("a", 1), ("b", 1), ("c", 3)];
/// The outputs.
const OUTPUTS: [(&str, u32); 2] = [("y", 1), ("z", 4)];

fn widths() -> BTreeMap<String, u32> {
    INPUTS
        .iter()
        .map(|(name, width)| ((*name).to_owned(), *width))
        .collect()
}

/// An expression of the inputs at random.
fn expression(rng: &mut Rng, depth: u32) -> String {
    if depth == 0 || rng.below(3) == 0 {
        let (name, width) = INPUTS[rng.below(3) as usize];
        return match rng.below(4) {
            0 => rng.below(10).to_string(),
            1 if width > 1 => format!("{name}[{}]", rng.below(u64::from(width))),
            _ => name.to_owned(),
        };
    }
    match rng.below(6) {
        0 => format!("!({})", expression(rng, depth - 1)),
        1 => format!("~({})", expression(rng, depth - 1)),
        _ => {
            let op = ["&", "|", "^", "==", "!=", "<", ">=", "+", "-", "&&", "||"]
                [rng.below(11) as usize];
            format!(
                "({}) {op} ({})",
                expression(rng, depth - 1),
                expression(rng, depth - 1)
            )
        }
    }
}

/// A condition at random: one bit, or nothing for always.
fn condition(rng: &mut Rng) -> String {
    if rng.below(6) == 0 {
        return String::new();
    }
    let text = expression(rng, 2);
    match parse(&text).unwrap().width(&widths()).unwrap() {
        1 => text,
        _ => format!("({text}) != 0"),
    }
}

/// A value at random for an output of `width` bits.
fn value(rng: &mut Rng, width: u32) -> String {
    let text = expression(rng, 2);
    match parse(&text).unwrap().width(&widths()).unwrap() <= width {
        true => text,
        false => rng.below(1 << width).to_string(),
    }
}

/// What to set, at random: some outputs, each to a value.
fn sets(rng: &mut Rng, chance: u64) -> BTreeMap<String, String> {
    let mut set = BTreeMap::new();
    for (name, width) in OUTPUTS {
        if rng.below(chance) == 0 {
            set.insert(format!("p_{name}"), value(rng, width));
        }
    }
    set
}

/// A machine at random: up to seven states, each with up to three
/// transitions out, a reset of each kind or none, each encoding.
fn machine(rng: &mut Rng, number: usize) -> Module {
    let count = 1 + rng.below(7) as usize;
    let states: Vec<State> = (0..count)
        .map(|index| State {
            id: format!("s_{index}"),
            name: format!("s{index}"),
            x: 0,
            y: 0,
            outputs: sets(rng, 2),
            note: String::new(),
        })
        .collect();
    let mut transitions = Vec::new();
    for from in 0..count {
        for _ in 0..rng.below(4) {
            transitions.push(Transition {
                id: format!("t_{}", transitions.len()),
                from: format!("s_{from}"),
                to: format!("s_{}", rng.below(count as u64)),
                when: condition(rng),
                outputs: sets(rng, 3),
            });
        }
    }
    // Shuffled, so that a state's transitions are not side by side.
    for index in (1..transitions.len()).rev() {
        let other = rng.below(index as u64 + 1) as usize;
        transitions.swap(index, other);
    }
    let reset = match rng.below(5) {
        0 => None,
        kind => Some(Reset {
            port: "p_rst".into(),
            kind: if kind % 2 == 0 {
                ResetKind::Sync
            } else {
                ResetKind::Async
            },
            low: kind > 2,
        }),
    };
    // With no reset, the machine starts as its register powers up: at 0,
    // which is a state only in binary and Gray, and is the first.
    let encoding = match (rng.below(3), &reset) {
        (0, _) => Encoding::Gray,
        (1, Some(_)) => Encoding::OneHot,
        _ => Encoding::Binary,
    };
    let start = match reset {
        Some(_) => format!("s_{}", rng.below(count as u64)),
        None => "s_0".into(),
    };
    let port = |name: &str, dir: Dir, width: u32| Port {
        id: format!("p_{name}"),
        name: name.into(),
        dir,
        width: Expr::Int(u64::from(width)),
        side: Default::default(),
        show: Default::default(),
        note: String::new(),
        start: None,
    };
    let mut ports = vec![port("clk", Dir::In, 1), port("rst", Dir::In, 1)];
    ports.extend(
        INPUTS
            .iter()
            .map(|(name, width)| port(name, Dir::In, *width)),
    );
    ports.extend(
        OUTPUTS
            .iter()
            .map(|(name, width)| port(name, Dir::Out, *width)),
    );
    Module {
        name: format!("m{number}"),
        ports,
        fsm: Some(Fsm {
            clock: "p_clk".into(),
            reset,
            start,
            encoding,
            safe: rng.below(2) == 0,
            defaults: sets(rng, 2),
            states,
            transitions,
        }),
        ..Module::default()
    }
}

/// The machine as Verilog, by its own path: a register of the number of
/// the state, a `case` on it for the next, and one for the outputs.
fn verilog(module: &Module) -> String {
    let fsm = module.fsm.as_ref().unwrap();
    let index = |id: &str| fsm.states.iter().position(|state| state.id == id).unwrap();
    let cond = |text: &str| match text.trim() {
        "" => "1'b1".to_owned(),
        text => parse(text).unwrap().verilog(),
    };
    let value = |text: &str| parse(text).unwrap().verilog();
    let mut v = format!(
        "module {}(input clk, input rst, input a, input b, input [2:0] c, output reg y, output reg [3:0] z);\n  reg [7:0] st;\n",
        module.name
    );
    let start = index(&fsm.start);
    let (edge, active) = match &fsm.reset {
        Some(reset) if reset.kind == ResetKind::Async && reset.low => (" or negedge rst", "!rst"),
        Some(reset) if reset.kind == ResetKind::Async => (" or posedge rst", "rst"),
        Some(reset) if reset.low => ("", "!rst"),
        Some(_) => ("", "rst"),
        None => ("", "1'b0"),
    };
    if fsm.reset.is_none() {
        v.push_str("  initial st = 0;\n");
    }
    writeln!(
        v,
        "  always @(posedge clk{edge})\n    if ({active}) st <= {start};\n    else case (st)"
    )
    .unwrap();
    for (number, state) in fsm.states.iter().enumerate() {
        let out: Vec<&Transition> = fsm.out_of(&state.id).collect();
        if out.is_empty() {
            continue;
        }
        let arms: Vec<String> = out
            .iter()
            .map(|t| format!("if ({}) st <= {};", cond(&t.when), index(&t.to)))
            .collect();
        writeln!(v, "      {number}: {}", arms.join(" else ")).unwrap();
    }
    v.push_str("      default: ;\n    endcase\n");
    v.push_str("  always @* begin\n");
    for (name, _) in OUTPUTS {
        let default = fsm
            .defaults
            .get(&format!("p_{name}"))
            .map_or("0".to_owned(), |text| value(text));
        writeln!(v, "    {name} = {default};").unwrap();
    }
    v.push_str("    case (st)\n");
    for (number, state) in fsm.states.iter().enumerate() {
        let mut body = String::new();
        for (id, text) in &state.outputs {
            write!(body, " {} = {};", &id[2..], value(text)).unwrap();
        }
        let arms: Vec<String> = fsm
            .out_of(&state.id)
            .map(|t| {
                let sets: String = t
                    .outputs
                    .iter()
                    .map(|(id, text)| format!(" {} = {};", &id[2..], value(text)))
                    .collect();
                format!("if ({}) begin{sets} end", cond(&t.when))
            })
            .collect();
        if !arms.is_empty() {
            write!(body, " {}", arms.join(" else ")).unwrap();
        }
        writeln!(v, "      {number}: begin{body} end").unwrap();
    }
    v.push_str("      default: ;\n    endcase\n  end\nendmodule\n");
    v
}

/// The input changes of a run: first the reset, if there is one, and then
/// one input at a time at random, the clock most often.
fn steps(rng: &mut Rng, module: &Module, count: usize) -> Vec<(String, u64)> {
    let fsm = module.fsm.as_ref().unwrap();
    let mut steps = Vec::new();
    let (active, idle) = match &fsm.reset {
        Some(reset) if reset.low => (0, 1),
        _ => (1, 0),
    };
    if fsm.reset.is_some() {
        steps.extend([
            ("rst".to_owned(), active),
            ("clk".to_owned(), 1),
            ("clk".to_owned(), 0),
            ("rst".to_owned(), idle),
        ]);
    }
    let mut clock = 0;
    for _ in 0..count {
        let step = match rng.below(12) {
            0..=4 => {
                clock ^= 1;
                ("clk".to_owned(), clock)
            }
            5 if fsm.reset.is_some() => (
                "rst".to_owned(),
                if rng.below(4) == 0 { active } else { idle },
            ),
            _ => {
                let (name, width) = INPUTS[rng.below(3) as usize];
                (name.to_owned(), rng.below(1 << width))
            }
        };
        steps.push(step);
    }
    steps
}

#[test]
#[ignore = "needs iverilog; run with `cargo xtask blocks`"]
fn machines_made_at_random_are_as_verilog_has_them() {
    let mut rng = Rng(17);
    let machines: Vec<Module> = (0..300).map(|number| machine(&mut rng, number)).collect();
    let (mut source, mut bench) = (String::new(), String::from("module tb;\n"));
    let mut ours: Vec<String> = Vec::new();
    let mut compared = 0;
    for (number, module) in machines.iter().enumerate() {
        assert_eq!(
            module.problems(),
            Vec::<String>::new(),
            "{}",
            creda_schem::file::write_module(module)
        );
        source.push_str(&verilog(module));
        let fsm = module.fsm.as_ref().unwrap();
        let power_up = match fsm.reset {
            Some(_) => PowerUp::X,
            None => PowerUp::Zero,
        };
        let mut session = Session::new(&project(module.clone()), power_up)
            .unwrap_or_else(|error| panic!("{}: {error}", module.name));
        let name = |pin: &str| format!("{pin}_{number}");
        for (pin, width) in [("clk", 1), ("rst", 1)].into_iter().chain(INPUTS) {
            writeln!(bench, "  reg [{}:0] {};", width - 1, name(pin)).unwrap();
        }
        writeln!(bench, "  wire {};\n  wire [3:0] {};", name("y"), name("z")).unwrap();
        let wiring: Vec<String> = ["clk", "rst", "a", "b", "c", "y", "z"]
            .iter()
            .map(|pin| format!(".{pin}({})", name(pin)))
            .collect();
        writeln!(bench, "  {} u{number}({});", module.name, wiring.join(", ")).unwrap();
        // Each machine in a stretch of time of its own; every input 0
        // to begin with, the reset idle.
        let idle = u64::from(fsm.reset.as_ref().is_some_and(|reset| reset.low));
        writeln!(bench, "  initial begin\n    #{};", number * 1000).unwrap();
        for (pin, _) in [("clk", 1), ("rst", 1)].into_iter().chain(INPUTS) {
            let value = if pin == "rst" { idle } else { 0 };
            session.set_text(pin, &value.to_string()).unwrap();
            writeln!(bench, "    {} = {value};", name(pin)).unwrap();
        }
        let run = steps(&mut rng, module, 400);
        // Compared once the reset has been through, or at once with none.
        let from = if fsm.reset.is_some() { 4 } else { 0 };
        for (step, (pin, value)) in run.iter().enumerate() {
            session.set_text(pin, &value.to_string()).unwrap();
            writeln!(bench, "    #1 {} = {value};", name(pin)).unwrap();
            if step + 1 >= from {
                let y = session.value_of("y").unwrap();
                let z = session.value_of("z").unwrap();
                ours.push(format!("{number} {step} {y} {z}"));
                writeln!(
                    bench,
                    "    #0.5 $display(\"{number} {step} %b %b\", {}, {});",
                    name("y"),
                    name("z")
                )
                .unwrap();
                compared += 1;
            }
        }
        bench.push_str("  end\n");
    }
    bench.push_str("endmodule\n");

    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("fsm_random");
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("tb.v");
    std::fs::write(&file, format!("`timescale 1ns/100ps\n{source}{bench}")).unwrap();
    let compiled = dir.join("tb.vvp");
    let built = Command::new("iverilog")
        .args(["-g2012", "-o"])
        .arg(&compiled)
        .arg(&file)
        .output()
        .unwrap();
    assert!(
        built.status.success(),
        "{}",
        String::from_utf8_lossy(&built.stderr)
    );
    let run = Command::new("vvp")
        .arg("-n")
        .arg(&compiled)
        .output()
        .unwrap();
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    let theirs: Vec<String> = String::from_utf8_lossy(&run.stdout)
        .lines()
        .map(str::to_owned)
        .collect();
    assert_eq!(theirs.len(), ours.len());
    for (ours, theirs) in ours.iter().zip(&theirs) {
        if ours != theirs {
            let number: usize = ours.split(' ').next().unwrap().parse().unwrap();
            panic!(
                "creda: {ours}\nicarus: {theirs}\n{}\n{}",
                creda_schem::file::write_module(&machines[number]),
                verilog(&machines[number])
            );
        }
    }
    println!(
        "state machines: {} made at random, {compared} steps, the same as Verilog under Icarus",
        machines.len()
    );
}

/// What trying a machine finds, shown true by simulating it: with the
/// transitions found never taken and the states found never reached
/// taken away, and the states found the same merged, a machine does on
/// every step what it did.
#[test]
fn what_trying_a_machine_finds_is_so_when_it_runs() {
    use creda_schem::fsm_analysis::analyse;
    use creda_schem::fsm_edit::{merge, remove};
    let mut rng = Rng(41);
    let (mut checked, mut taken_away, mut merged) = (0, 0, 0);
    for number in 0..400 {
        let mut module = machine(&mut rng, number);
        // With a reset, so that both start where they are put.
        if module.fsm.as_ref().unwrap().reset.is_none() {
            continue;
        }
        // A twin of a state: its outputs and the transitions out of it,
        // with some of those into it going to the twin instead. Trying
        // the machine must find the two the same.
        let twin = {
            let fsm = module.fsm.as_mut().unwrap();
            let original = fsm.states[rng.below(fsm.states.len() as u64) as usize].clone();
            let twin = State {
                id: "s_twin".into(),
                name: "twin".into(),
                ..original.clone()
            };
            let out: Vec<Transition> = fsm
                .out_of(&original.id)
                .enumerate()
                .map(|(n, each)| Transition {
                    id: format!("t_twin{n}"),
                    from: twin.id.clone(),
                    ..each.clone()
                })
                .collect();
            fsm.states.push(twin);
            fsm.transitions.extend(out);
            for each in fsm.transitions.iter_mut() {
                if each.to == original.id && rng.below(2) == 0 {
                    each.to = "s_twin".into();
                }
            }
            original.id
        };
        let fsm = module.fsm.as_ref().unwrap();
        let found = analyse(&module, fsm).unwrap();
        assert!(found.every_way, "five bits of input");
        assert!(
            found
                .same
                .iter()
                .any(|group| group.contains(&twin) && group.contains(&"s_twin".to_owned())),
            "{}: the twin of {twin} is not found the same: {:?}",
            module.name,
            found.same
        );
        let mut simpler = module.clone();
        let gone: std::collections::BTreeSet<String> = found
            .dead
            .iter()
            .chain(&found.never)
            .chain(&found.unreachable)
            .cloned()
            .collect();
        taken_away += gone.len();
        simpler = remove(&simpler, &gone);
        for group in &found.same {
            for other in &group[1..] {
                // A state taken away as unreachable is not merged.
                if simpler.fsm.as_ref().unwrap().state(other).is_some()
                    && simpler.fsm.as_ref().unwrap().state(&group[0]).is_some()
                {
                    simpler = merge(&simpler, other, &group[0]).unwrap();
                    merged += 1;
                }
            }
        }
        assert_eq!(simpler.problems(), Vec::<String>::new());
        let mut one = Session::new(&project(module.clone()), PowerUp::X).unwrap();
        let mut two = Session::new(&project(simpler.clone()), PowerUp::X).unwrap();
        let idle = u64::from(fsm.reset.as_ref().is_some_and(|reset| reset.low));
        for pin in ["clk", "rst", "a", "b", "c"] {
            let value = if pin == "rst" { idle } else { 0 };
            one.set_text(pin, &value.to_string()).unwrap();
            two.set_text(pin, &value.to_string()).unwrap();
        }
        for (step, (pin, value)) in steps(&mut rng, &module, 300).iter().enumerate() {
            one.set_text(pin, &value.to_string()).unwrap();
            two.set_text(pin, &value.to_string()).unwrap();
            if step >= 3 {
                for output in ["y", "z"] {
                    assert_eq!(
                        one.value_of(output).unwrap().to_string(),
                        two.value_of(output).unwrap().to_string(),
                        "{} at step {step}: {output}\n{}\nsimpler:\n{}",
                        module.name,
                        creda_schem::file::write_module(&module),
                        creda_schem::file::write_module(&simpler)
                    );
                }
            }
        }
        checked += 1;
    }
    assert!(
        checked > 200 && taken_away > 500 && merged > 40,
        "{checked} {taken_away} {merged}"
    );
    println!(
        "state machines: {checked} run with and without the {taken_away} transitions and states found never taken or reached, and {merged} states merged: the same"
    );
}

/// What a run has been through: the states the machine was in and the
/// transitions it took, worked out from the history, a little at a time
/// or all at once, the same either way.
#[test]
fn a_run_covers_the_states_and_transitions_it_goes_through() {
    use creda_live::cover::Cover;
    let module = detector();
    let mut session = Session::new(&project(module.clone()), PowerUp::X).unwrap();
    // The state is a signal, and is in the waveform by name.
    assert_eq!(session.value_of("state").unwrap().to_string(), "xx");
    let mut cover = Cover::new(Vec::new());
    let clock = |session: &mut Session| {
        session.wait(1).unwrap();
        session.set_text("clk", "1").unwrap();
        session.wait(1).unwrap();
        session.set_text("clk", "0").unwrap();
    };
    session.set_text("clk", "0").unwrap();
    session.set_text("din", "0").unwrap();
    session.set_text("rst", "1").unwrap();
    clock(&mut session);
    session.set_text("rst", "0").unwrap();
    // While it is reset, it is in none and takes nothing.
    cover.update(&session, &module);
    assert_eq!((cover.states.len(), cover.transitions.len()), (1, 0));
    assert!(cover.states.contains("s_none"));
    // 1 0 1: to one, one_zero, one_zero_one, by t_a, t_b, t_c.
    for din in ["1", "0", "1"] {
        session.set_text("din", din).unwrap();
        clock(&mut session);
    }
    cover.update(&session, &module);
    let taken: Vec<&str> = cover.transitions.iter().map(String::as_str).collect();
    assert_eq!(taken, ["t_a", "t_b", "t_c"]);
    assert_eq!(cover.states.len(), 4);
    // 1 then 0: t_e to one, then t_b again; t_d and t_f not yet.
    for din in ["1", "0"] {
        session.set_text("din", din).unwrap();
        clock(&mut session);
    }
    cover.update(&session, &module);
    let taken: Vec<&str> = cover.transitions.iter().map(String::as_str).collect();
    assert_eq!(taken, ["t_a", "t_b", "t_c", "t_e"]);
    // In one_zero, whose t_d is taken always: but reset at this edge,
    // it is not.
    session.set_text("rst", "1").unwrap();
    clock(&mut session);
    session.set_text("rst", "0").unwrap();
    cover.update(&session, &module);
    assert!(
        !cover.transitions.contains("t_d"),
        "a reset is no transition"
    );
    // Looked at all at once, the same.
    let mut whole = Cover::new(Vec::new());
    whole.update(&session, &module);
    assert_eq!(
        (whole.states, whole.transitions),
        (cover.states.clone(), cover.transitions.clone())
    );
    // Reset to time zero: looked at afresh.
    session.reset(PowerUp::X).unwrap();
    cover.update(&session, &module);
    assert!(cover.transitions.is_empty());
}

/// The sums of products of the maps of machines made at random, written
/// as Verilog, against a `case` written for each machine by its own
/// path, under Icarus: for every state and every value of the inputs,
/// the next state's code and the outputs.
#[test]
#[ignore = "needs iverilog; run with `cargo xtask blocks`"]
fn the_equations_of_the_maps_are_as_verilog_has_the_machine() {
    use creda_schem::fsm_analysis::analyse;
    use creda_schem::fsm_tables::{tables, written};
    let mut rng = Rng(53);
    let (mut source, mut bench) = (String::new(), String::from("module tb;\n  initial begin\n"));
    let mut ours = Vec::new();
    let mut machines = 0;
    for number in 0..300 {
        let module = machine(&mut rng, number);
        let fsm = module.fsm.as_ref().unwrap();
        let found = tables(&module, fsm, &analyse(&module, fsm).unwrap());
        if found.maps.is_empty() {
            continue;
        }
        machines += 1;
        let (width, codes) = creda_schem::lower_fsm::codes(fsm);
        let w = width - 1;
        // The equations: the state's bits as q[...].
        let names: Vec<String> = found
            .variables
            .iter()
            .map(|name| match name.strip_prefix('q') {
                Some(bit) if bit.parse::<u32>().is_ok() => format!("q[{bit}]"),
                _ => name.clone(),
            })
            .collect();
        writeln!(
            source,
            "module e{number}(input [{w}:0] q, input a, input b, input [2:0] c, output [{w}:0] next, output y, output [3:0] z);"
        )
        .unwrap();
        for map in &found.maps {
            let target = match map.name.as_str() {
                "y" => "y".to_owned(),
                other => other.to_owned(),
            };
            writeln!(
                source,
                "  assign {target} = {};",
                written(&map.terms, &names).replace('!', "~")
            )
            .unwrap();
        }
        source.push_str("endmodule\n");
        // The case, of the number of the state.
        let index = |id: &str| fsm.states.iter().position(|state| state.id == id).unwrap();
        let cond = |text: &str| match text.trim() {
            "" => "1'b1".to_owned(),
            text => parse(text).unwrap().verilog(),
        };
        let value = |text: &str| parse(text).unwrap().verilog();
        writeln!(
            source,
            "module m{number}(input [7:0] st, input a, input b, input [2:0] c, output reg [{w}:0] next, output reg y, output reg [3:0] z);\n  always @* begin"
        )
        .unwrap();
        for (name, _) in OUTPUTS {
            let default = fsm
                .defaults
                .get(&format!("p_{name}"))
                .map_or("0".to_owned(), |text| value(text));
            writeln!(source, "    {name} = {default};").unwrap();
        }
        source.push_str("    next = 0;\n    case (st)\n");
        for (n, state) in fsm.states.iter().enumerate() {
            let mut body = format!(" next = {width}'d{};", codes[n]);
            for (id, text) in &state.outputs {
                write!(body, " {} = {};", &id[2..], value(text)).unwrap();
            }
            let arms: Vec<String> = fsm
                .out_of(&state.id)
                .map(|t| {
                    let sets: String = t
                        .outputs
                        .iter()
                        .map(|(id, text)| format!(" {} = {};", &id[2..], value(text)))
                        .collect();
                    format!(
                        "if ({}) begin next = {width}'d{};{sets} end",
                        cond(&t.when),
                        codes[index(&t.to)]
                    )
                })
                .collect();
            if !arms.is_empty() {
                write!(body, " {}", arms.join(" else ")).unwrap();
            }
            writeln!(source, "      {n}: begin{body} end").unwrap();
        }
        source.push_str("    endcase\n  end\nendmodule\n");
        // Every state, every value of the inputs.
        writeln!(
            bench,
            "  end\n  reg [7:0] st{number}; reg [{w}:0] q{number}; reg a{number}, b{number}; reg [2:0] c{number};\n  wire [{w}:0] en{number}, mn{number}; wire ey{number}, my{number}; wire [3:0] ez{number}, mz{number};\n  e{number} ue{number}(q{number}, a{number}, b{number}, c{number}, en{number}, ey{number}, ez{number});\n  m{number} um{number}(st{number}, a{number}, b{number}, c{number}, mn{number}, my{number}, mz{number});\n  initial begin"
        )
        .unwrap();
        for (n, code) in codes.iter().enumerate() {
            for inputs in 0..32u32 {
                let (a, b, c) = (inputs >> 4 & 1, inputs >> 3 & 1, inputs & 7);
                writeln!(
                    bench,
                    "    #1 st{number} = {n}; q{number} = {code}; a{number} = {a}; b{number} = {b}; c{number} = {c};\n    #1 $display(\"%b %b %b %b %b %b\", en{number}, mn{number}, ey{number}, my{number}, ez{number}, mz{number});"
                )
                .unwrap();
                ours.push(());
            }
        }
    }
    bench.push_str("  end\nendmodule\n");
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("fsm_maps");
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("tb.v");
    std::fs::write(&file, format!("{source}{bench}")).unwrap();
    let compiled = dir.join("tb.vvp");
    let built = Command::new("iverilog")
        .args(["-g2012", "-o"])
        .arg(&compiled)
        .arg(&file)
        .output()
        .unwrap();
    assert!(
        built.status.success(),
        "{}",
        String::from_utf8_lossy(&built.stderr)
    );
    let run = Command::new("vvp")
        .arg("-n")
        .arg(&compiled)
        .output()
        .unwrap();
    let lines: Vec<String> = String::from_utf8_lossy(&run.stdout)
        .lines()
        .map(str::to_owned)
        .collect();
    assert_eq!(lines.len(), ours.len());
    for line in &lines {
        let parts: Vec<&str> = line.split(' ').collect();
        assert!(
            parts[0] == parts[1] && parts[2] == parts[3] && parts[4] == parts[5],
            "equations against the case: {line}"
        );
    }
    assert!(machines > 150, "{machines}");
    println!(
        "state machines: the equations of the maps of {machines} made at random, {} states and values of the inputs, the same as Verilog under Icarus",
        lines.len()
    );
}

/// The state table, against a run: at every step of runs of machines
/// made at random, the outputs are what the table has for the state and
/// the inputs, and at each rising edge of the clock the state goes where
/// the table says.
#[test]
fn the_state_table_is_what_a_run_does() {
    use creda_schem::fsm_analysis::analyse;
    let mut rng = Rng(67);
    let (mut outputs_checked, mut edges_checked) = (0, 0);
    for number in 0..150 {
        let module = machine(&mut rng, number);
        let fsm = module.fsm.as_ref().unwrap();
        let Some(reset) = fsm.reset.clone() else {
            continue;
        };
        let found = analyse(&module, fsm).unwrap();
        let codes = creda_schem::lower_fsm::codes(fsm).1;
        let mut session = Session::new(&project(module.clone()), PowerUp::X).unwrap();
        let idle = u64::from(reset.low);
        let mut now: BTreeMap<String, u64> = BTreeMap::new();
        for pin in ["clk", "rst", "a", "b", "c"] {
            let value = if pin == "rst" { idle } else { 0 };
            session.set_text(pin, &value.to_string()).unwrap();
            now.insert(pin.to_owned(), value);
        }
        // Where the state and the inputs are in the table.
        let place = |session: &Session, now: &BTreeMap<String, u64>| {
            let code = session.value_of("state").unwrap().to_u64()?;
            let state = codes.iter().position(|each| *each == code)?;
            let way = found
                .values
                .iter()
                .position(|way| way.iter().all(|(name, value)| now[name] == *value))?;
            Some((state, way))
        };
        for (pin, value) in steps(&mut rng, &module, 300) {
            let before = place(&session, &now);
            let rising = pin == "clk" && value == 1 && now["clk"] == 0;
            let resetting = now["rst"] != idle;
            session.set_text(&pin, &value.to_string()).unwrap();
            now.insert(pin, value);
            if let (true, false, Some((state, way))) = (rising, resetting, before) {
                let code = session.value_of("state").unwrap().to_u64();
                assert_eq!(code, Some(codes[found.goes[state][way]]), "{}", module.name);
                edges_checked += 1;
            }
            if let Some((state, way)) = place(&session, &now) {
                let shown: Vec<u64> = ["y", "z"]
                    .iter()
                    .map(|name| session.value_of(name).unwrap().to_u64().unwrap())
                    .collect();
                assert_eq!(shown, found.shows[state][way], "{}", module.name);
                outputs_checked += 1;
            }
        }
    }
    assert!(
        outputs_checked > 10_000 && edges_checked > 2_000,
        "{outputs_checked} {edges_checked}"
    );
    println!(
        "state machines: the state table, against runs: {outputs_checked} outputs and {edges_checked} edges, the same"
    );
}
