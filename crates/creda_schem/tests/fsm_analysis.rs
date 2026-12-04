//! What trying a state machine finds: states never reached, transitions
//! never taken, states never left or never come back from, where a state
//! stays, and states that are the same; and a state merged into another.

use std::collections::BTreeMap;

use creda_schem::editor::Editor;
use creda_schem::expr::Expr;
use creda_schem::file::read_module;
use creda_schem::fsm::{State, Transition};
use creda_schem::fsm_analysis::{Analysis, analyse};
use creda_schem::model::{Dir, Module, Port};

fn detector() -> Module {
    read_module(include_str!("fsm_detector.ron")).unwrap()
}

fn analysis(module: &Module) -> Analysis {
    analyse(module, module.fsm.as_ref().unwrap()).unwrap()
}

fn state(id: &str, name: &str) -> State {
    State {
        id: id.into(),
        name: name.into(),
        x: 0,
        y: 0,
        outputs: BTreeMap::new(),
        note: String::new(),
    }
}

fn transition(id: &str, from: &str, to: &str, when: &str) -> Transition {
    Transition {
        id: id.into(),
        from: from.into(),
        to: to.into(),
        when: when.into(),
        outputs: BTreeMap::new(),
    }
}

/// The problems an editor shows for a module, as text.
fn problems(module: Module) -> Vec<String> {
    let editor = Editor::new(module, 800.0, 600.0, 1).unwrap();
    editor
        .problems()
        .into_iter()
        .map(|problem| problem.text)
        .collect()
}

#[test]
fn the_detector_has_nothing_wrong_and_says_where_it_stays() {
    let found = analysis(&detector());
    assert!(found.every_way);
    assert_eq!(found.ways, 2, "din alone, 0 and 1");
    let empty: Vec<String> = Vec::new();
    for list in [
        &found.unreachable,
        &found.dead,
        &found.never,
        &found.stuck,
        &found.no_way_back,
    ] {
        assert_eq!(list, &empty);
    }
    assert!(found.same.is_empty());
    // none stays while din is 0, one while it is 1; the others always go.
    let stays: Vec<(&str, usize, &str)> = found
        .stays
        .iter()
        .map(|(id, (count, first))| (id.as_str(), *count, first.as_str()))
        .collect();
    assert_eq!(stays, [("s_none", 1, "din=0"), ("s_one", 1, "din=1")]);
    assert_eq!(problems(detector()), Vec::<String>::new());
}

#[test]
fn a_state_never_reached_and_transitions_never_taken_are_found() {
    let mut module = detector();
    let fsm = module.fsm.as_mut().unwrap();
    fsm.states.push(state("s_lost", "lost"));
    // Out of one_zero, after the one taken always: never taken.
    fsm.transitions
        .push(transition("t_late", "s_onezero", "s_lost", "din"));
    // A condition never 1.
    fsm.transitions
        .push(transition("t_never", "s_none", "s_lost", "din & !din"));
    let found = analysis(&module);
    assert_eq!(found.unreachable, ["s_lost"]);
    assert_eq!(found.dead, ["t_late"]);
    assert_eq!(found.never, ["t_never"]);
    assert_eq!(
        problems(module),
        [
            "state `lost` is never reached from the start, `none`",
            "the transition from `none` to `lost` is never taken: its condition is never 1",
            "the transition from `one_zero` to `lost` is never taken: one before it is, wherever it would be",
        ]
    );
}

#[test]
fn states_never_left_and_never_come_back_from_are_found() {
    let mut module = detector();
    let fsm = module.fsm.as_mut().unwrap();
    // From none on 0b..., a way off to `done`, which is never left; and
    // to `away` and `further`, which go between themselves.
    fsm.states.extend([
        state("s_done", "done"),
        state("s_away", "away"),
        state("s_further", "further"),
    ]);
    fsm.transitions
        .insert(0, transition("t_done", "s_onezeroone", "s_done", "!din"));
    fsm.transitions
        .insert(0, transition("t_away", "s_one", "s_away", "din"));
    fsm.transitions
        .push(transition("t_on", "s_away", "s_further", ""));
    fsm.transitions
        .push(transition("t_back", "s_further", "s_away", ""));
    let found = analysis(&module);
    assert_eq!(found.stuck, ["s_done"]);
    assert_eq!(found.no_way_back, ["s_away", "s_further"]);
    let shown = problems(module);
    assert!(
        shown.contains(&"the machine never leaves `done` but by its reset".to_owned()),
        "{shown:?}"
    );
    assert!(
        shown.contains(
            &"from `away` the machine never comes back to the start, `none`, but by its reset"
                .to_owned()
        ),
        "{shown:?}"
    );
}

#[test]
fn states_that_are_the_same_are_found_and_merged() {
    // A second `none`: the same transitions out, the same outputs, and
    // one_zero going to it.
    let mut module = detector();
    let fsm = module.fsm.as_mut().unwrap();
    fsm.states.push(state("s_again", "again"));
    fsm.transitions
        .push(transition("t_again", "s_again", "s_one", "din"));
    let to_none = fsm
        .transitions
        .iter_mut()
        .find(|each| each.id == "t_d")
        .unwrap();
    to_none.to = "s_again".into();
    let found = analysis(&module);
    assert_eq!(
        found.same,
        [vec!["s_none".to_owned(), "s_again".to_owned()]]
    );
    assert_eq!(
        problems(module.clone()),
        [
            "states `none` and `again` are the same: one is enough, and \"merge into\" in a state's properties makes it so"
        ]
    );

    // Merged from its properties: what went to it goes to `none`, and
    // the machine is the detector again.
    let mut editor = Editor::new(module, 800.0, 600.0, 1).unwrap();
    editor.select("s_again");
    let fields = editor.properties().fields;
    let merge = fields.iter().find(|field| field.key == "merge").unwrap();
    assert_eq!(merge.choices, ["", "none"]);
    let stays = fields
        .iter()
        .find(|field| field.label == "stays when")
        .unwrap();
    assert_eq!(stays.value, "din=0, and 1 of 2 ways in all");
    assert!(editor.set("s_again", "merge", "none"));
    assert_eq!(editor.module().fsm, detector().fsm);
    assert_eq!(editor.problems().len(), 0);
    // One step.
    editor.undo();
    assert_eq!(editor.module().fsm.as_ref().unwrap().states.len(), 5);
    assert!(!editor.set("s_again", "merge", "gone"));
    assert_eq!(editor.message(), Some("there is no state `gone`"));
}

#[test]
fn wide_inputs_are_tried_at_random_and_what_is_found_says_so() {
    let mut module = detector();
    module.ports.push(Port {
        id: "p_data".into(),
        name: "data".into(),
        dir: Dir::In,
        width: Expr::Int(16),
        side: Default::default(),
        show: Default::default(),
        note: String::new(),
        start: None,
    });
    let fsm = module.fsm.as_mut().unwrap();
    fsm.states.push(state("s_lost", "lost"));
    fsm.transitions.insert(
        0,
        transition("t_rare", "s_none", "s_lost", "data == 12345 && 0"),
    );
    let found = analysis(&module);
    assert!(!found.every_way);
    assert_eq!(found.ways, 4098, "4,096 at random, all 0 and all 1");
    // Not said to be the same when not every way was tried.
    assert!(found.same.is_empty());
    let shown = problems(module);
    assert!(
        shown.contains(&"state `lost` is never reached from the start, `none`, for the 4098 ways of the inputs tried".to_owned()),
        "{shown:?}"
    );
}
