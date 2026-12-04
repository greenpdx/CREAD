//! State machines: a module that is states and transitions, in its file,
//! and what is wrong with one.

use std::collections::BTreeMap;

use creda_schem::Expr;
use creda_schem::file::{format_of, read_module, write_module};
use creda_schem::fsm::{Encoding, Fsm, Reset, ResetKind, State, Transition};
use creda_schem::model::{Dir, Module, Port};
use proptest::prelude::*;

/// The detector of the bit sequence 1011 of `tests/designs/fsm`, as a
/// file holds it: `found` is 1 on the last bit.
const DETECTOR: &str = include_str!("fsm_detector.ron");

fn detector() -> Module {
    read_module(DETECTOR).unwrap()
}

#[test]
fn a_state_machine_is_read_and_written_as_it_was() {
    let module = detector();
    assert_eq!(module.problems(), Vec::<String>::new());
    let fsm = module.fsm.as_ref().unwrap();
    assert_eq!(fsm.states.len(), 4);
    assert_eq!(fsm.start, "s_none");
    assert_eq!(fsm.encoding, Encoding::Binary);
    assert_eq!(
        fsm.reset,
        Some(Reset {
            port: "p_rst".into(),
            kind: ResetKind::Sync,
            low: false
        })
    );
    // Out of one_zero, in order: on 1 to one_zero_one, else to none.
    let out: Vec<&str> = fsm
        .out_of("s_onezero")
        .map(|each| each.id.as_str())
        .collect();
    assert_eq!(out, ["t_c", "t_d"]);
    assert_eq!(fsm.transitions[4].outputs["p_found"], "1");
    assert_eq!(write_module(&module), DETECTOR);
    assert_eq!(format_of([&module]), 6);
    // Its IDs are the module's, so that new ones are not the same.
    let ids: Vec<&str> = module.ids().collect();
    assert!(
        ids.contains(&"s_onezero") && ids.contains(&"t_f"),
        "{ids:?}"
    );
}

/// The detector with one thing changed, and what is then wrong.
fn wrong(change: impl FnOnce(&mut Module)) -> Vec<String> {
    let mut module = detector();
    change(&mut module);
    module.problems()
}

fn fsm(module: &mut Module) -> &mut Fsm {
    module.fsm.as_mut().unwrap()
}

#[test]
fn what_is_wrong_with_a_state_machine_is_said() {
    assert_eq!(
        wrong(|m| fsm(m).states[1].name = "none".into()),
        ["the state name `none` is used more than once"]
    );
    assert_eq!(
        wrong(|m| fsm(m).states[1].name = String::new()),
        ["a state has no name"]
    );
    // An ID changed under its transitions: they go to nowhere as well.
    let dangling = |problems: &[String]| {
        problems
            .iter()
            .filter(|each| each.ends_with("`s_one`, which is not a state"))
            .count()
    };
    let problems = wrong(|m| fsm(m).states[1].id = "s_none".into());
    assert_eq!(problems[0], "the ID `s_none` is used more than once");
    assert_eq!(dangling(&problems), 3, "{problems:?}");
    let problems = wrong(|m| fsm(m).states[1].id = "p_clk".into());
    assert_eq!(
        problems[..2],
        [
            "state `one` has the ID `p_clk`, which should be `s_` and lower case letters or digits",
            "the ID `p_clk` is used more than once"
        ]
    );
    assert_eq!(dangling(&problems), 3, "{problems:?}");
    assert_eq!(
        wrong(|m| fsm(m).transitions[0].to = "s_gone".into()),
        ["transition `t_a` goes to `s_gone`, which is not a state"]
    );
    assert_eq!(
        wrong(|m| fsm(m).transitions[0].from = "s_gone".into()),
        ["transition `t_a` goes from `s_gone`, which is not a state"]
    );
    assert_eq!(
        wrong(|m| fsm(m).start = "s_gone".into()),
        ["the machine starts in `s_gone`, which is not a state"]
    );
    assert_eq!(
        wrong(|m| fsm(m).clock = "p_gone".into()),
        ["the clock is `p_gone`, which is not a port"]
    );
    assert_eq!(
        wrong(|m| fsm(m).clock = "p_found".into()),
        ["the clock is `found`, which is not an input",]
    );
    assert_eq!(
        wrong(|m| m.ports[0].width = Expr::Int(2)),
        ["the clock is `clk`, which is not one bit wide"]
    );
    assert_eq!(
        wrong(|m| fsm(m).reset.as_mut().unwrap().port = "p_clk".into()),
        ["the reset is the clock"]
    );
    assert_eq!(
        wrong(|m| fsm(m).reset.as_mut().unwrap().port = "p_found".into()),
        ["the reset is `found`, which is not an input"]
    );
    assert_eq!(
        wrong(|m| {
            fsm(m).states[2].outputs.insert("p_din".into(), "1".into());
        }),
        ["state `one_zero` sets `din`, which is not an output"]
    );
    assert_eq!(
        wrong(|m| {
            fsm(m).defaults.insert("p_gone".into(), "1".into());
        }),
        ["the machine by default sets `p_gone`, which is not a port"]
    );
    assert_eq!(
        wrong(|m| {
            fsm(m).transitions[0]
                .outputs
                .insert("p_rst".into(), "1".into());
        }),
        ["the transition from `none` to `one` sets `rst`, which is not an output"]
    );
    assert_eq!(
        wrong(|m| m.nets.push(creda_schem::model::Net {
            id: "n_x".into(),
            name: "x".into(),
            width: Expr::Int(1),
            note: String::new(),
        })),
        [
            "a state machine has instances, nets or wires: a module is a drawing of blocks or a state machine, not both"
        ]
    );
    // No reset is allowed: the machine powers up as registers do.
    assert_eq!(wrong(|m| fsm(m).reset = None), Vec::<String>::new());
}

#[test]
fn a_state_machine_lowers_to_a_register_of_its_state_and_its_logic() {
    let project = creda_schem::model::Project {
        name: "d".into(),
        top: "detector".into(),
        modules: BTreeMap::from([("detector".to_owned(), detector())]),
    };
    let design = creda_schem::lower::lower(&project).unwrap();
    let module = &design.modules[design.top];
    // Four states in two bits, the register reset on the clock.
    let state = module.nets.iter().find(|net| net.name == "state").unwrap();
    assert_eq!(state.bits.len(), 2);
    let flops: Vec<&str> = module
        .instances
        .iter()
        .map(|cell| cell.kind.as_str())
        .filter(|kind| kind.contains("ff"))
        .collect();
    assert_eq!(flops, ["$sdff"]);
    let ports: Vec<&str> = module.ports.iter().map(|port| port.name.as_str()).collect();
    assert_eq!(ports, ["clk", "rst", "din", "found"]);
}

/// A name a state may have, with what a file must take care over.
fn name() -> impl Strategy<Value = String> {
    "[a-z][a-z0-9_]{0,6}( \"q\"|\\\\)?"
}

/// A value or condition as text: anything, for the file does not read
/// it.
fn text() -> impl Strategy<Value = String> {
    "[a-z0-9 &|!=\"\\\\]{0,8}"
}

/// A state machine of up to six states on two inputs and two outputs,
/// with what refers to states and ports always referring to some.
fn machine() -> impl Strategy<Value = Module> {
    let outputs = || {
        proptest::collection::btree_map(
            prop_oneof![Just("p_y"), Just("p_z")].prop_map(String::from),
            text(),
            0..3,
        )
    };
    (
        proptest::collection::btree_set(name(), 1..7),
        proptest::collection::vec(
            (
                any::<prop::sample::Index>(),
                any::<prop::sample::Index>(),
                text(),
                outputs(),
            ),
            0..10,
        ),
        proptest::collection::vec((-50i32..50, -50i32..50, outputs(), "[a-z ]{0,5}"), 6),
        (
            any::<prop::sample::Index>(),
            prop_oneof![
                Just(None),
                Just(Some(ResetKind::Sync)),
                Just(Some(ResetKind::Async))
            ],
            any::<bool>(),
        ),
        (
            prop_oneof![
                Just(Encoding::Binary),
                Just(Encoding::Gray),
                Just(Encoding::OneHot)
            ],
            any::<bool>(),
            outputs(),
        ),
    )
        .prop_map(
            |(names, transitions, places, (start, reset, low), (encoding, safe, defaults))| {
                let names: Vec<String> = names.into_iter().collect();
                let states: Vec<State> = names
                    .iter()
                    .enumerate()
                    .map(|(index, name)| {
                        let (x, y, outputs, note) = places[index].clone();
                        State {
                            id: format!("s_{index}"),
                            name: name.clone(),
                            x,
                            y,
                            outputs,
                            note,
                        }
                    })
                    .collect();
                let transitions = transitions
                    .into_iter()
                    .enumerate()
                    .map(|(index, (from, to, when, outputs))| Transition {
                        id: format!("t_{index}"),
                        from: states[from.index(states.len())].id.clone(),
                        to: states[to.index(states.len())].id.clone(),
                        when,
                        outputs,
                    })
                    .collect();
                let port = |id: &str, dir: Dir| Port {
                    id: id.into(),
                    name: id[2..].into(),
                    dir,
                    width: Expr::Int(1),
                    side: Default::default(),
                    show: Default::default(),
                    note: String::new(),
                    start: None,
                };
                Module {
                    name: "m".into(),
                    ports: vec![
                        port("p_clk", Dir::In),
                        port("p_rst", Dir::In),
                        port("p_a", Dir::In),
                        port("p_y", Dir::Out),
                        port("p_z", Dir::Out),
                    ],
                    fsm: Some(Fsm {
                        clock: "p_clk".into(),
                        reset: reset.map(|kind| Reset {
                            port: "p_rst".into(),
                            kind,
                            low,
                        }),
                        start: states[start.index(states.len())].id.clone(),
                        encoding,
                        safe,
                        defaults,
                        states,
                        transitions,
                    }),
                    ..Module::default()
                }
            },
        )
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1000))]

    #[test]
    // Its conditions and values are any text, for the file does not
    // read them: what they say is for `cond` to check.
    fn a_state_machine_survives_its_file(module in machine()) {
        let written = write_module(&module);
        let read = read_module(&written);
        prop_assert!(read.is_ok(), "{}\n{}", read.unwrap_err(), written);
        let read = read.unwrap();
        prop_assert_eq!(&read, &module);
        prop_assert_eq!(write_module(&read), written);
    }
}

#[test]
fn each_encoding_gives_each_state_its_code() {
    use creda_schem::lower_fsm::codes;
    let mut fsm = detector().fsm.unwrap();
    // Five states: three bits, or five for one-hot.
    let mut fifth = fsm.states[0].clone();
    fifth.id = "s_five".into();
    fifth.name = "five".into();
    fsm.states.push(fifth);
    assert_eq!(codes(&fsm), (3, vec![0, 1, 2, 3, 4]));
    fsm.encoding = Encoding::Gray;
    assert_eq!(codes(&fsm), (3, vec![0b000, 0b001, 0b011, 0b010, 0b110]));
    fsm.encoding = Encoding::OneHot;
    assert_eq!(codes(&fsm), (5, vec![1, 2, 4, 8, 16]));
    // One state is one bit, whatever the encoding.
    fsm.states.truncate(1);
    fsm.encoding = Encoding::Binary;
    assert_eq!(codes(&fsm), (1, vec![0]));
}

#[test]
fn a_state_machine_is_not_laid_out() {
    let mut module = detector();
    module.geometry.places.push(creda_schem::model::Place {
        of: "p_clk".into(),
        x: -4,
        y: 2,
        rot: 0,
    });
    let before = module.clone();
    let project = creda_schem::model::Project {
        name: "d".into(),
        top: "detector".into(),
        modules: BTreeMap::from([("detector".to_owned(), module.clone())]),
    };
    creda_schem::layout::lay_out(&mut module, &project).unwrap();
    assert_eq!(module, before, "drawn as its states are placed");
}
