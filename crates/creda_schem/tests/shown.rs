//! Ports shown as switches, buttons, clocks, lamps and digits: drawn and
//! pressed that way while simulating, and ports all the same in files and
//! in what is simulated.

use std::collections::HashMap;

use creda_core::elab::elaborate;
use creda_schem::draw::{Item, Style, Values};
use creda_schem::editor::{Button, Editor, Tool};
use creda_schem::file::{format_of, read_module, write_module};
use creda_schem::lower;
use creda_schem::model::{Module, Project};

/// A module with an input `a` of one bit, an input `bus` of eight, an
/// output `y` of one and an output `count` of eight, drawn, `a` through
/// a buffer to `y` and `bus` to `count`.
fn module() -> Module {
    read_module(
        r#"Module(
  name: "panel",
  note: "",
  params: [],
  ports: [
    Port(id: "p_a", name: "a", dir: In, width: 1),
    Port(id: "p_bus", name: "bus", dir: In, width: 8),
    Port(id: "p_y", name: "y", dir: Out, width: 1),
    Port(id: "p_count", name: "count", dir: Out, width: 8),
  ],
  instances: [
    Inst(id: "u_one", name: "one", of: "buf", params: {}, conn: {"A": "p_a", "Y": "p_y"}),
    Inst(id: "u_many", name: "many", of: "buf", params: {"WIDTH": 8}, conn: {"A": "p_bus", "Y": "p_count"}),
  ],
  nets: [],
  geometry: Geometry(
    places: [
      Place(of: "p_a", x: 4, y: 3, rot: 0),
      Place(of: "p_bus", x: 4, y: 9, rot: 0),
      Place(of: "p_count", x: 20, y: 9, rot: 0),
      Place(of: "p_y", x: 20, y: 3, rot: 0),
      Place(of: "u_many", x: 10, y: 8, rot: 0),
      Place(of: "u_one", x: 10, y: 2, rot: 0),
    ],
    wires: [
      Wire(id: "w_a", net: "p_a", path: [(4, 3), (10, 3)]),
      Wire(id: "w_bus", net: "p_bus", path: [(4, 9), (10, 9)]),
      Wire(id: "w_count", net: "p_count", path: [(14, 9), (20, 9)]),
      Wire(id: "w_y", net: "p_y", path: [(14, 3), (20, 3)]),
    ],
  ),
)"#,
    )
    .unwrap()
}

fn editor() -> Editor {
    Editor::new(module(), 800.0, 600.0, 1).unwrap()
}

fn choices(editor: &mut Editor, port: &str) -> (String, Vec<String>) {
    editor.select(port);
    let properties = editor.properties();
    let field = properties
        .fields
        .iter()
        .find(|field| field.key == "show")
        .unwrap();
    (field.value.clone(), field.choices.clone())
}

#[test]
fn each_port_is_offered_the_ways_that_fit_it() {
    let mut editor = editor();
    let names =
        |list: &[&str]| -> Vec<String> { list.iter().map(|each| (*each).to_owned()).collect() };
    assert_eq!(
        choices(&mut editor, "p_a"),
        (
            "plain".into(),
            names(&["plain", "switch", "button", "clock"])
        )
    );
    assert_eq!(choices(&mut editor, "p_bus").1, names(&["plain"]));
    assert_eq!(
        choices(&mut editor, "p_y").1,
        names(&["plain", "lamp", "digit"])
    );
    assert_eq!(
        choices(&mut editor, "p_count").1,
        names(&["plain", "digit"])
    );

    assert!(editor.set("p_a", "show", "switch"));
    assert!(editor.set("p_y", "show", "lamp"));
    assert!(editor.set("p_count", "show", "digit"));
    assert_eq!(choices(&mut editor, "p_a").0, "switch");
    for (port, value, why) in [
        (
            "p_a",
            "lamp",
            "`a` cannot be shown as a lamp: for an output of one bit",
        ),
        (
            "p_bus",
            "switch",
            "`bus` cannot be shown as a switch: for an input of one bit",
        ),
        (
            "p_count",
            "lamp",
            "`count` cannot be shown as a lamp: for an output of one bit",
        ),
        (
            "p_y",
            "dial",
            "`dial` is not a way to show a port: plain, switch, button, clock, lamp or digit",
        ),
    ] {
        assert!(!editor.set(port, "show", value), "{port} {value}");
        assert_eq!(editor.message(), Some(why));
    }
    // One step each, taken back as one.
    assert!(editor.undo());
    assert_eq!(choices(&mut editor, "p_count").0, "plain");
}

#[test]
fn a_port_shown_another_way_is_a_port_in_files_and_in_the_netlist() {
    let mut editor = editor();
    let plain = editor.module().clone();
    editor.set("p_a", "show", "button");
    editor.set("p_y", "show", "lamp");
    let shown = editor.module().clone();
    // In its file: the port, with how it is shown; format 4, and plain
    // ports still format 1.
    let text = write_module(&shown);
    assert!(
        text.contains(r#"Port(id: "p_a", name: "a", dir: In, width: 1, show: Button)"#),
        "{text}"
    );
    assert!(
        text.contains(r#"Port(id: "p_y", name: "y", dir: Out, width: 1, show: Lamp)"#),
        "{text}"
    );
    assert_eq!(read_module(&text).unwrap(), shown);
    assert_eq!((format_of([&shown]), format_of([&plain])), (4, 1));
    // What is simulated is the same as for plain ports.
    let netlist = |module: &Module| {
        let project = Project {
            name: "panel".into(),
            top: "panel".into(),
            modules: [("panel".to_owned(), module.clone())].into(),
        };
        format!("{:?}", elaborate(&lower(&project).unwrap()).unwrap())
    };
    assert_eq!(netlist(&shown), netlist(&plain));
}

#[test]
fn a_port_that_no_longer_fits_how_it_is_shown_is_a_problem() {
    let mut editor = editor();
    editor.set("p_y", "show", "lamp");
    assert!(editor.problems().is_empty());
    editor.set("p_y", "width", "4");
    let problems: Vec<String> = editor
        .problems()
        .into_iter()
        .map(|problem| problem.text)
        .collect();
    assert!(
        problems
            .contains(&"port `y` is shown as a lamp, which is for an output of one bit".to_owned()),
        "{problems:?}"
    );
}

/// What is drawn on the middle of a port's line, while simulating with
/// these values.
fn drawn(editor: &mut Editor, values: &[(&str, &str)]) -> Vec<Style> {
    let bits: HashMap<String, String> = values
        .iter()
        .map(|(id, bits)| ((*id).to_owned(), (*bits).to_owned()))
        .collect();
    editor.set_values(Some(Values {
        bits,
        ..Values::default()
    }));
    let items = editor.items();
    let styles = items.iter().filter_map(|item| match item {
        Item::Marker { style, .. }
            if matches!(style, Style::Lit | Style::Dark | Style::Unknown) =>
        {
            Some(*style)
        }
        _ => None,
    });
    styles.collect()
}

#[test]
fn a_lamp_is_lit_by_a_one_and_a_switch_shows_where_it_is() {
    let mut editor = editor();
    editor.set("p_y", "show", "lamp");
    assert_eq!(drawn(&mut editor, &[("p_y", "1")]), [Style::Lit]);
    assert_eq!(drawn(&mut editor, &[("p_y", "0")]), [Style::Dark]);
    assert_eq!(drawn(&mut editor, &[("p_y", "x")]), [Style::Unknown]);
    editor.set_values(None);
    assert_eq!(
        editor
            .items()
            .iter()
            .filter(|item| matches!(
                item,
                Item::Marker {
                    style: Style::Dark,
                    ..
                }
            ))
            .count(),
        1,
        "dark while not simulating"
    );

    // A switch's lever is to the right at 1 and to the left at 0.
    editor.set("p_y", "show", "plain");
    editor.set("p_a", "show", "switch");
    let lever = |editor: &mut Editor, bits: &str| {
        drawn(editor, &[("p_a", bits)]);
        editor.items().into_iter().find_map(|item| match item {
            Item::Marker {
                at,
                style: Style::Lit | Style::Dark,
                ..
            } => Some(at.0),
            _ => None,
        })
    };
    let (on, off) = (
        lever(&mut editor, "1").unwrap(),
        lever(&mut editor, "0").unwrap(),
    );
    assert!(on > off, "{on} {off}");

    // A digit shows the value in hex, and no value as `-`.
    editor.set("p_a", "show", "plain");
    editor.set("p_count", "show", "digit");
    editor.set_values(Some(Values {
        bits: [("p_count".to_owned(), "00101010".to_owned())].into(),
        ..Values::default()
    }));
    // In the digit's own box: the text at its middle. The wire beside
    // it shows the value too.
    let items = editor.items();
    let middle = items.iter().find_map(|item| match item {
        Item::Rect {
            x,
            y,
            width,
            height,
            style: Style::Control,
        } => Some((x + width / 2.0, y + height / 2.0)),
        _ => None,
    });
    let (cx, cy) = middle.expect("the digit's box");
    let inside: Vec<&str> = items
        .iter()
        .filter_map(|item| match item {
            Item::Text { at, text, .. } if (at.0 - cx).abs() < 0.5 && (at.1 - cy).abs() < 0.5 => {
                Some(text.as_str())
            }
            _ => None,
        })
        .collect();
    assert_eq!(inside, ["2a"]);
}

#[test]
fn a_button_is_held_and_a_switch_pressed() {
    let mut editor = editor();
    editor.set("p_a", "show", "button");
    editor.set_tool(Tool::Select);
    editor.set_values(Some(Values {
        bits: [("p_a".to_owned(), "0".to_owned())].into(),
        ..Values::default()
    }));
    let view = editor.view();
    // On the middle of the port's line, which goes left of its place.
    let at = (
        (3.5 - view.origin.0) * view.zoom,
        (3.0 - view.origin.1) * view.zoom,
    );
    editor.pointer_down(at.0, at.1, Button::Left, false);
    assert_eq!(editor.take_held_input().as_deref(), Some("p_a"));
    editor.pointer_up(at.0, at.1);
    assert_eq!(
        editor.take_pressed_input(),
        None,
        "a button is held, not pressed"
    );

    editor.set("p_a", "show", "switch");
    editor.pointer_down(at.0, at.1, Button::Left, false);
    assert_eq!(editor.take_held_input(), None);
    editor.pointer_up(at.0, at.1);
    assert_eq!(editor.take_pressed_input().as_deref(), Some("p_a"));

    // Not while not simulating.
    editor.set("p_a", "show", "button");
    editor.set_values(None);
    editor.pointer_down(at.0, at.1, Button::Left, false);
    assert_eq!(editor.take_held_input(), None);
}
