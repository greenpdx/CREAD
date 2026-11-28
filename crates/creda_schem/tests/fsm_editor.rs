//! A state machine drawn by gestures, as the page draws one: states put
//! down, transitions drawn between them, moved, given conditions and
//! outputs, reordered, copied, deleted, and undone.
//!
//! The view has the sheet's origin at the top left and 16 pixels to a
//! grid unit.

use creda_schem::draw::{Item, Style};
use creda_schem::editor::{Button, Editor, Tool};
use creda_schem::file::{read_module, write_module};
use creda_schem::model::{Dir, Module};
use creda_schem::view::View;

fn blank() -> Editor {
    let module = Module {
        name: "m".into(),
        ..Module::default()
    };
    let mut editor = Editor::new(module, 1280.0, 720.0, 1).unwrap();
    *editor.view_mut() = View {
        origin: (0.0, 0.0),
        zoom: 16.0,
        size: (1280.0, 720.0),
    };
    editor
}

fn at(x: f64, y: f64) -> (f64, f64) {
    (x * 16.0, y * 16.0)
}

fn click(editor: &mut Editor, (x, y): (f64, f64)) {
    editor.pointer_move(x, y);
    editor.pointer_down(x, y, Button::Left, false);
    editor.pointer_up(x, y);
}

fn drag(editor: &mut Editor, from: (f64, f64), to: (f64, f64)) {
    editor.pointer_move(from.0, from.1);
    editor.pointer_down(from.0, from.1, Button::Left, false);
    for step in 1..=4 {
        let part = f64::from(step) / 4.0;
        editor.pointer_move(
            from.0 + (to.0 - from.0) * part,
            from.1 + (to.1 - from.1) * part,
        );
    }
    editor.pointer_up(to.0, to.1);
}

fn selection(editor: &Editor) -> Vec<String> {
    editor.selection().map(str::to_owned).collect()
}

fn state(editor: &mut Editor, x: f64, y: f64) -> String {
    editor.set_tool(Tool::Place("state".into()));
    click(editor, at(x, y));
    assert_eq!(editor.message(), None);
    selection(editor)[0].clone()
}

fn names(editor: &Editor) -> Vec<String> {
    let fsm = editor.module().fsm.as_ref().unwrap();
    fsm.states.iter().map(|state| state.name.clone()).collect()
}

/// Each transition as `from>to when`, by the states' names.
fn transitions(editor: &Editor) -> Vec<String> {
    let fsm = editor.module().fsm.as_ref().unwrap();
    let name = |id: &str| fsm.state(id).unwrap().name.clone();
    fsm.transitions
        .iter()
        .map(|each| {
            format!("{}>{} {}", name(&each.from), name(&each.to), each.when)
                .trim()
                .to_owned()
        })
        .collect()
}

fn count(items: &[Item], wanted: Style) -> usize {
    items
        .iter()
        .filter(|item| matches!(item, Item::Circle { style, .. } if *style == wanted))
        .count()
}

#[test]
fn a_state_put_down_in_an_empty_module_makes_it_a_machine() {
    let mut editor = blank();
    let first = state(&mut editor, 20.0, 10.0);
    let module = editor.module();
    let fsm = module.fsm.as_ref().unwrap();
    assert_eq!(
        (fsm.start.as_str(), names(&editor)),
        (first.as_str(), vec!["s1".to_owned()])
    );
    // A clock and a reset are made for it, on the sheet to its left.
    let ports: Vec<(&str, Dir)> = module
        .ports
        .iter()
        .map(|port| (port.name.as_str(), port.dir))
        .collect();
    assert_eq!(ports, [("clk", Dir::In), ("rst", Dir::In)]);
    assert_eq!(module.geometry.places.len(), 2);
    assert_eq!(module.problems(), Vec::<String>::new());
    // A second is not the start, and has a name of its own.
    state(&mut editor, 34.0, 10.0);
    assert_eq!(names(&editor), ["s1", "s2"]);
    // Drawn: two rings, the start with an arrow into it.
    assert_eq!(count(&editor.items(), Style::State), 2);
    // Blocks are not put in a machine.
    editor.set_tool(Tool::Place("and".into()));
    click(&mut editor, at(20.0, 30.0));
    assert_eq!(
        editor.message(),
        Some("a state machine holds states; blocks go in a drawing of blocks")
    );
    // Each state was one step: undone, the module is as it was.
    editor.undo();
    editor.undo();
    assert_eq!(editor.module().fsm, None);
    assert!(editor.module().ports.is_empty());
}

#[test]
fn transitions_are_drawn_from_state_to_state() {
    let mut editor = blank();
    let a = state(&mut editor, 20.0, 10.0);
    state(&mut editor, 34.0, 10.0);
    editor.set_tool(Tool::Wire);
    // A drag from one to the other.
    drag(&mut editor, at(20.0, 10.0), at(34.0, 10.0));
    assert_eq!(transitions(&editor), ["s1>s2"]);
    let made = selection(&editor);
    assert_eq!(
        editor.tool(),
        &Tool::Select,
        "and it is selected, to be given a condition"
    );
    assert!(made[0].starts_with("t_"));
    // Two presses: from the second back to the first.
    editor.set_tool(Tool::Wire);
    click(&mut editor, at(34.0, 10.0));
    assert!(editor.wiring());
    click(&mut editor, at(20.0, 10.0));
    assert_eq!(transitions(&editor), ["s1>s2", "s2>s1"]);
    // Dragged out of a state and back to it: a loop.
    editor.set_tool(Tool::Wire);
    drag(&mut editor, at(20.0, 10.0), at(21.0, 11.0));
    assert_eq!(transitions(&editor), ["s1>s2", "s2>s1", "s1>s1"]);
    // Pressed on nothing: said why, and nothing is made.
    editor.set_tool(Tool::Wire);
    click(&mut editor, at(27.0, 25.0));
    assert_eq!(
        editor.message(),
        Some("a transition goes from a state to a state")
    );
    // Escape gives up one begun.
    click(&mut editor, at(20.0, 10.0));
    assert!(editor.wiring());
    editor.key("Escape", false, false);
    assert!(!editor.wiring());
    assert_eq!(
        editor.tool(),
        &Tool::Wire,
        "the first Escape gives up the transition, not the tool"
    );
    assert_eq!(transitions(&editor).len(), 3);
    // A press on a transition's curve selects it; on a state, the state.
    // Two between the same states bow apart, each to its left: the one
    // from s1 to s2 runs below the line between them.
    editor.set_tool(Tool::Select);
    click(&mut editor, at(27.0, 11.4));
    let picked = selection(&editor);
    let fsm = editor.module().fsm.as_ref().unwrap();
    assert!(
        fsm.transitions.iter().any(|each| each.id == picked[0]),
        "{picked:?}"
    );
    click(&mut editor, at(20.5, 10.5));
    assert_eq!(selection(&editor), [a]);
}

#[test]
fn a_transition_gets_a_condition_outputs_and_its_place() {
    let mut editor = blank();
    state(&mut editor, 20.0, 10.0);
    state(&mut editor, 34.0, 10.0);
    // An input to read, and an output to set.
    editor.set_tool(Tool::Port(Dir::In));
    click(&mut editor, at(6.0, 20.0));
    let din = selection(&editor)[0].clone();
    assert!(editor.set(&din, "name", "din"));
    editor.set_tool(Tool::Port(Dir::Out));
    click(&mut editor, at(50.0, 10.0));
    let found = selection(&editor)[0].clone();
    assert!(editor.set(&found, "name", "found"));
    editor.set_tool(Tool::Wire);
    drag(&mut editor, at(20.0, 10.0), at(34.0, 10.0));
    let go = selection(&editor)[0].clone();
    editor.set_tool(Tool::Wire);
    drag(&mut editor, at(20.0, 10.0), at(21.0, 11.0));
    let stay = selection(&editor)[0].clone();

    // A condition: wrong, refused with why; right, kept.
    assert!(!editor.set(&go, "when", "din &"));
    assert_eq!(
        editor.message(),
        Some(
            "the transition from `s1` to `s2`, when `din &`: the expression ends too soon at character 6"
        )
    );
    assert!(editor.set(&go, "when", "din"));
    assert!(editor.set(&go, "out:found", "1"));
    editor.select(&go);
    let fsm = editor.module().fsm.as_ref().unwrap();
    assert_eq!(
        (
            fsm.transitions[0].when.as_str(),
            fsm.transitions[0].outputs.len()
        ),
        ("din", 1)
    );
    // Its fields: where it goes, when, which it is tried, the outputs.
    let fields = editor.properties();
    assert_eq!(fields.title, "transition s1 to s2");
    let shown: Vec<(&str, &str)> = fields
        .fields
        .iter()
        .map(|field| (field.label.as_str(), field.value.as_str()))
        .collect();
    assert_eq!(
        shown,
        [
            ("from", "s1"),
            ("to", "s2"),
            ("when", "din"),
            ("tried", "1"),
            ("found", "1")
        ]
    );
    // The loop is tried second; put first.
    assert!(editor.set(&stay, "order", "1"));
    assert_eq!(transitions(&editor), ["s1>s1", "s1>s2 din"]);
    assert!(!editor.set(&stay, "order", "3"));
    assert_eq!(editor.message(), Some("`3` is not a place: 1 to 2"));
    // An output left empty is unset.
    assert!(editor.set(&go, "out:found", ""));
    assert!(
        editor.module().fsm.as_ref().unwrap().transitions[1]
            .outputs
            .is_empty()
    );

    // The machine's own fields, with nothing selected.
    editor.key("Escape", false, false);
    let machine = editor.properties();
    let keys: Vec<&str> = machine
        .fields
        .iter()
        .map(|field| field.key.as_str())
        .collect();
    for key in [
        "fsm:clock",
        "fsm:reset",
        "fsm:reset_kind",
        "fsm:reset_low",
        "fsm:start",
        "fsm:encoding",
        "fsm:safe",
        "fsm:default:found",
    ] {
        assert!(keys.contains(&key), "{key} in {keys:?}");
    }
    assert!(editor.set("", "fsm:start", "s2"));
    assert!(editor.set("", "fsm:encoding", "one-hot"));
    assert!(editor.set("", "fsm:reset_kind", "at once"));
    assert!(editor.set("", "fsm:reset_low", "0"));
    assert!(editor.set("", "fsm:default:found", "0"));
    assert!(editor.set("", "fsm:safe", "go to the start"));
    assert!(!editor.set("", "fsm:clock", "found"));
    assert_eq!(editor.message(), Some("`found` is not an input"));
    // The reset can be none, and then has no kind.
    assert!(editor.set("", "fsm:reset", "none"));
    assert!(!editor.set("", "fsm:reset_kind", "at once"));
    assert_eq!(editor.message(), Some("the machine has no reset"));

    // Written and read back, it is the same machine.
    let written = write_module(editor.module());
    assert_eq!(read_module(&written).unwrap().fsm, editor.module().fsm);
    assert!(written.contains("encoding: OneHot,"), "{written}");
}

#[test]
fn states_move_and_go_with_what_goes_from_them() {
    let mut editor = blank();
    let a = state(&mut editor, 20.0, 10.0);
    let b = state(&mut editor, 34.0, 10.0);
    state(&mut editor, 34.0, 24.0);
    editor.set_tool(Tool::Wire);
    drag(&mut editor, at(20.0, 10.0), at(34.0, 10.0));
    editor.set_tool(Tool::Wire);
    drag(&mut editor, at(34.0, 10.0), at(34.0, 24.0));
    editor.set_tool(Tool::Wire);
    drag(&mut editor, at(34.0, 24.0), at(20.0, 10.0));

    // Dragged: the state moves, in one step.
    editor.set_tool(Tool::Select);
    drag(&mut editor, at(34.0, 10.0), at(40.0, 4.0));
    let fsm = editor.module().fsm.as_ref().unwrap();
    let moved = fsm.state(&b).unwrap();
    assert_eq!((moved.x, moved.y), (40, 4));
    editor.undo();
    let back = editor
        .module()
        .fsm
        .as_ref()
        .unwrap()
        .state(&b)
        .unwrap()
        .clone();
    assert_eq!((back.x, back.y), (34, 10));

    // Deleted, the start: its transitions go with it, and the next
    // state is the start.
    click(&mut editor, at(20.0, 10.0));
    assert_eq!(selection(&editor), std::slice::from_ref(&a));
    editor.key("Delete", false, false);
    assert_eq!(names(&editor), ["s2", "s3"]);
    assert_eq!(transitions(&editor), ["s2>s3"]);
    assert_eq!(editor.module().fsm.as_ref().unwrap().start, b);
    assert_eq!(editor.module().problems(), Vec::<String>::new());
    editor.undo();
    assert_eq!(names(&editor), ["s1", "s2", "s3"]);
    assert_eq!(transitions(&editor).len(), 3);

    // Copied and pasted, two states and the one transition between
    // them; a duplicate likewise, beside them.
    click(&mut editor, at(20.0, 10.0));
    editor.pointer_down(at(34.0, 10.0).0, at(34.0, 10.0).1, Button::Left, true);
    editor.pointer_up(at(34.0, 10.0).0, at(34.0, 10.0).1);
    assert_eq!(selection(&editor).len(), 2);
    let clip = editor.copy().unwrap();
    assert_eq!(clip.len(), 3);
    editor.pointer_move(at(20.0, 40.0).0, at(20.0, 40.0).1);
    assert!(editor.paste(&clip, true));
    assert_eq!(names(&editor), ["s1", "s2", "s3", "s1_1", "s2_1"]);
    assert_eq!(transitions(&editor).last().unwrap(), "s1_1>s2_1");
    let fsm = editor.module().fsm.as_ref().unwrap();
    let pasted = fsm
        .states
        .iter()
        .find(|state| state.name == "s1_1")
        .unwrap();
    assert_eq!((pasted.x, pasted.y), (20, 40));
    assert_eq!(selection(&editor).len(), 3, "what was pasted is selected");
    assert!(editor.duplicate());
    assert_eq!(names(&editor).len(), 7);
    assert_eq!(editor.module().problems(), Vec::<String>::new());

    // Deleting every state makes it a module of ports again.
    let fsm = editor.module().fsm.as_ref().unwrap().clone();
    for state in &fsm.states {
        editor.select_also(&state.id);
    }
    editor.key("Delete", false, false);
    assert_eq!(editor.module().fsm, None);
    assert_eq!(editor.module().ports.len(), 2);
}

#[test]
fn simulated_the_state_it_is_in_is_lit_and_what_a_run_missed_dashed() {
    use creda_schem::draw::Values;
    let module = read_module(include_str!("fsm_detector.ron")).unwrap();
    let mut editor = Editor::new(module, 1280.0, 720.0, 1).unwrap();
    editor.fit();
    let circles = |editor: &Editor, wanted: Style| {
        editor
            .items()
            .iter()
            .filter(|item| matches!(item, Item::Circle { style, .. } if *style == wanted))
            .count()
    };
    let lines = |editor: &Editor, wanted: Style| {
        editor
            .items()
            .iter()
            .filter(|item| matches!(item, Item::Line { style, .. } if *style == wanted))
            .count()
    };
    assert_eq!(circles(&editor, Style::State), 4);
    // In one_zero, code 2; the run has been in none and one, by t_a.
    editor.set_values(Some(Values {
        bits: [(creda_schem::fsm::STATE.to_owned(), "10".to_owned())].into(),
        visited: Some((
            ["s_none", "s_one", "s_onezero"].map(String::from).into(),
            ["t_a", "t_b"].map(String::from).into(),
        )),
    }));
    assert_eq!(circles(&editor, Style::Current), 1);
    assert_eq!(circles(&editor, Style::Unvisited), 1, "one_zero_one");
    assert_eq!(circles(&editor, Style::State), 2);
    // Four transitions not taken: each a curve of 16 lines and an arrow
    // of 2.
    assert_eq!(lines(&editor, Style::Unvisited), 4 * 18);
    // A state's name in the waveform is for the state of a machine only.
    editor.key("Escape", false, false);
    let probe = editor
        .properties()
        .fields
        .into_iter()
        .find(|field| field.key == "fsm:probe")
        .unwrap();
    assert_eq!(probe.choices, ["none", "state", "binary", "hex", "decimal"]);
    let module = editor.module().clone();
    let port = module.ports.iter().find(|port| port.name == "din").unwrap();
    editor.select(&port.id);
    let choices = editor
        .properties()
        .fields
        .into_iter()
        .find(|field| field.key == "probe")
        .unwrap()
        .choices;
    assert!(!choices.contains(&"state".to_owned()), "{choices:?}");
    // The machine's state probed from its fields, by name.
    editor.key("Escape", false, false);
    assert!(editor.set("", "fsm:probe", "state"));
    let probes = &editor.module().probes;
    assert_eq!(
        (probes[0].of.as_str(), probes[0].radix),
        (creda_schem::fsm::STATE, creda_schem::model::Radix::State)
    );
    assert_eq!(creda_schem::file::format_of([editor.module()]), 6);
}
