//! Names for values, a probe written with them, and a port's note and
//! value at the start: set in a module's properties, undone, and kept in
//! its file as format 7.

use creda_schem::editor::{Editor, names_text, read_names};
use creda_schem::file::{format_of, read_module, write_module};
use creda_schem::model::Module;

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

/// A field of what is selected: its value and its choices.
fn field(editor: &mut Editor, id: &str, key: &str) -> (String, Vec<String>) {
    // Nothing selected: the module's own.
    editor.select(id);
    let properties = editor.properties();
    let found = properties.fields.iter().find(|field| field.key == key);
    let found = found.unwrap_or_else(|| panic!("no field `{key}` of `{id}`"));
    (found.value.clone(), found.choices.clone())
}

#[test]
fn names_are_read_as_written_and_what_is_wrong_is_said() {
    let sets =
        read_names("mode[2]: 0 typed, 1 counted, 2 random, 0x3 random; flag[1]: 1 on").unwrap();
    assert_eq!(sets.len(), 2);
    assert_eq!((sets[0].name.as_str(), sets[0].width), ("mode", 2));
    assert_eq!(sets[0].values[&3], "random");
    assert_eq!(
        names_text(&sets),
        "mode[2]: 0 typed, 1 counted, 2 random, 3 random; flag[1]: 1 on"
    );
    assert_eq!(read_names(&names_text(&sets)).unwrap(), sets);
    assert_eq!(read_names("  ").unwrap(), []);
    for (text, said) in [
        ("mode: 0 a", "named with its width"),
        ("mode[2] 0 a", "a colon"),
        ("mode[0]: 0 a", "1 to 64 bits"),
        ("hex[2]: 0 a", "cannot name a set"),
        ("2x[2]: 0 a", "cannot name a set"),
        ("mode[2]: 4 a", "does not fit in 2 bits"),
        ("mode[2]: 1 a, 1 b", "1 is named twice"),
        ("mode[2]: one", "a number and its name"),
        ("mode[2]: 0 a; mode[3]: 0 b", "two sets named `mode`"),
        ("mode[2]: ", "names no values"),
    ] {
        let wrong = read_names(text).unwrap_err();
        assert!(wrong.contains(said), "{text}: {wrong}");
    }
}

#[test]
fn a_probe_is_written_with_names_as_wide_as_it() {
    let mut editor = editor();
    assert!(editor.set("", "names", "level[8]: 0 none, 255 full; flag[1]: 1 on"));
    assert_eq!(
        field(&mut editor, "", "names").0,
        "level[8]: 0 none, 255 full; flag[1]: 1 on"
    );
    // Each set offered for a signal as wide as it, and no other.
    assert!(
        field(&mut editor, "p_bus", "probe")
            .1
            .contains(&"level".to_owned())
    );
    assert!(
        !field(&mut editor, "p_bus", "probe")
            .1
            .contains(&"flag".to_owned())
    );
    assert!(
        field(&mut editor, "p_a", "probe")
            .1
            .contains(&"flag".to_owned())
    );
    // Chosen with no probe there: one made, written with the names.
    assert!(editor.set("p_bus", "probe", "level"));
    assert_eq!(field(&mut editor, "p_bus", "probe").0, "level");
    let probe = editor
        .module()
        .probes
        .iter()
        .find(|probe| probe.of == "p_bus")
        .unwrap();
    assert_eq!(probe.names.as_deref(), Some("level"));
    // A radix chosen: the names go, in one step.
    assert!(editor.set("p_bus", "probe", "decimal"));
    assert_eq!(field(&mut editor, "p_bus", "probe").0, "decimal");
    assert!(editor.undo());
    assert_eq!(field(&mut editor, "p_bus", "probe").0, "level");
    // Kept in the file, as format 7.
    let text = write_module(editor.module());
    assert!(text.contains(r#"names: "level")"#), "{text}");
    assert!(
        text.contains(r#"Names(name: "level", width: 8, values: {0: "none", 255: "full"}),"#),
        "{text}"
    );
    assert_eq!(&read_module(&text).unwrap(), editor.module());
    assert_eq!(
        (format_of([editor.module()]), format_of([&module()])),
        (7, 1)
    );
    // What is wrong with names is said, and nothing changes.
    let before = editor.module().clone();
    assert!(!editor.set("", "names", "level[8]: 300 lots"));
    assert!(editor.message().unwrap().contains("does not fit in 8 bits"));
    assert_eq!(editor.module(), &before);
}

#[test]
fn a_port_has_a_note_and_an_input_a_value_at_the_start() {
    let mut editor = editor();
    assert!(editor.set("p_a", "note", "turns the light on"));
    assert_eq!(field(&mut editor, "p_a", "note").0, "turns the light on");
    assert!(editor.set("p_bus", "start", "0x2a"));
    assert_eq!(field(&mut editor, "p_bus", "start").0, "42");
    // An output has a note and no value at the start.
    assert!(editor.set("p_y", "note", "lit"));
    editor.select("p_y");
    assert!(
        !editor
            .properties()
            .fields
            .iter()
            .any(|field| field.key == "start")
    );
    assert!(!editor.set("p_y", "start", "1"));
    assert!(!editor.set("p_a", "start", "2"));
    assert!(editor.message().unwrap().contains("does not fit in 1 bits"));
    // 0, or nothing, is none.
    assert!(editor.set("p_a", "start", "1"));
    assert!(editor.set("p_a", "start", "0"));
    assert_eq!(field(&mut editor, "p_a", "start").0, "");
    let text = write_module(editor.module());
    assert!(
        text.contains(r#"Port(id: "p_bus", name: "bus", dir: In, width: 8, start: 42)"#),
        "{text}"
    );
    assert!(
        text.contains(
            r#"Port(id: "p_a", name: "a", dir: In, width: 1, note: "turns the light on")"#
        ),
        "{text}"
    );
    assert_eq!(&read_module(&text).unwrap(), editor.module());
    assert_eq!(format_of([editor.module()]), 7);
    // Each undone.
    assert!(editor.undo() && editor.undo() && editor.undo());
    assert!(editor.undo());
    assert_eq!(field(&mut editor, "p_bus", "start").0, "");
    assert!(editor.undo());
    assert_eq!(field(&mut editor, "p_a", "note").0, "");
}
