//! Gates with as many inputs as their instance says: one `nand` is a
//! NAND of two, three or eight.

use std::collections::BTreeMap;

use creda_core::elab::elaborate;
use creda_schem::editor::{Button, Editor, Tool};
use creda_schem::file::{read_module, write_module};
use creda_schem::library::{self, preset, presets};
use creda_schem::lower;
use creda_schem::model::{Module, Project};
use creda_schem::symbol::{LibrarySymbols, Symbols};

fn editor() -> Editor {
    let module = Module {
        name: "gates".into(),
        ..Module::default()
    };
    Editor::new(module, 800.0, 600.0, 1).unwrap()
}

/// Puts down whatever the palette calls `tool` at a point of the sheet,
/// and gives the ID of what was placed.
fn place(editor: &mut Editor, tool: &str, x: i32, y: i32) -> String {
    let before: Vec<String> = editor.module().ids().map(str::to_owned).collect();
    editor.set_tool(Tool::Place(tool.to_owned()));
    click(editor, x + 2, y + 1);
    assert_eq!(editor.message(), None, "placing {tool}");
    let new = editor
        .module()
        .ids()
        .find(|id| !before.iter().any(|old| old == id));
    new.unwrap_or_else(|| panic!("nothing placed for {tool}"))
        .to_owned()
}

fn click(editor: &mut Editor, x: i32, y: i32) {
    let view = editor.view();
    let at = (
        (f64::from(x) - view.origin.0) * view.zoom,
        (f64::from(y) - view.origin.1) * view.zoom,
    );
    editor.pointer_move(at.0, at.1);
    editor.pointer_down(at.0, at.1, Button::Left, false);
    editor.pointer_up(at.0, at.1);
}

fn wire(editor: &mut Editor, points: &[(i32, i32)]) {
    editor.set_tool(Tool::Wire);
    for (x, y) in points {
        click(editor, *x, *y);
    }
    assert_eq!(editor.message(), None, "the wire {points:?}");
    assert!(!editor.status().wiring, "the wire {points:?} did not end");
    editor.set_tool(Tool::Select);
}

/// The pins of an instance, as the symbol has them: name and place.
fn pins(editor: &Editor, id: &str) -> Vec<(String, i32, i32)> {
    let instance = editor
        .module()
        .instances
        .iter()
        .find(|each| each.id == id)
        .unwrap();
    let symbol = LibrarySymbols.symbol_of(instance).unwrap();
    symbol
        .pins
        .into_iter()
        .map(|pin| (pin.name, pin.dx, pin.dy))
        .collect()
}

fn cells(module: &Module) -> Result<Vec<String>, String> {
    let project = Project {
        name: module.name.clone(),
        top: module.name.clone(),
        modules: BTreeMap::from([(module.name.clone(), module.clone())]),
    };
    let design = lower(&project).map_err(|error| error.to_string())?;
    let netlist = elaborate(&design).map_err(|error| error.to_string())?;
    Ok(netlist
        .cells
        .iter()
        .map(|cell| format!("{} {}", cell.name, cell.kind))
        .collect())
}

#[test]
fn a_gate_has_as_many_inputs_as_its_instance_says() {
    let mut editor = editor();
    let gate = place(&mut editor, "nand", 10, 4);
    // Two, as placed: `A` and `B` down the left, `Y` on the right.
    assert_eq!(
        pins(&editor, &gate),
        [("A".into(), 0, 1), ("B".into(), 0, 2), ("Y".into(), 4, 1)]
    );
    // Three: one more, under the two, which keep their places.
    assert!(editor.set(&gate, "param:INPUTS", "3"));
    assert_eq!(
        pins(&editor, &gate),
        [
            ("A".into(), 0, 1),
            ("B".into(), 0, 2),
            ("C".into(), 0, 3),
            ("Y".into(), 4, 1)
        ]
    );
    assert!(editor.set(&gate, "param:INPUTS", "8"));
    let eight = pins(&editor, &gate);
    assert_eq!(eight.len(), 9);
    assert_eq!(eight[7], ("H".into(), 0, 8));
    // The symbol is as tall as its inputs need.
    let instance = editor.module().instances[0].clone();
    assert_eq!(LibrarySymbols.symbol_of(&instance).unwrap().height, 9);
    // It is in the file as a parameter, and nothing when it is two.
    let file = write_module(editor.module());
    assert!(file.contains("params: {\"INPUTS\": 8}"), "{file}");
    assert_eq!(read_module(&file).unwrap(), *editor.module());
    assert!(editor.set(&gate, "param:INPUTS", ""));
    assert_eq!(pins(&editor, &gate).len(), 3);
    assert!(!write_module(editor.module()).contains("INPUTS"));
    // What is not a number it may have is refused.
    for typed in ["1", "9", "0", "three", "W"] {
        assert!(!editor.set(&gate, "param:INPUTS", typed));
        assert_eq!(
            editor.message(),
            Some(format!("a `nand` has from 2 to 8 inputs, not `{typed}`").as_str())
        );
    }
    assert_eq!(pins(&editor, &gate).len(), 3);
}

#[test]
fn a_pin_that_is_connected_is_not_taken_away() {
    let mut editor = editor();
    let gate = place(&mut editor, "and", 10, 4);
    assert!(editor.set(&gate, "param:INPUTS", "5"));
    // Wires on the first, the third and the fifth.
    for (row, port_y) in [(1, 5), (3, 7), (5, 9)] {
        editor.set_tool(Tool::Port(creda_schem::model::Dir::In));
        click(&mut editor, 2, port_y + 10);
        wire(
            &mut editor,
            &[
                (2, port_y + 10),
                (6 + row, port_y + 10),
                (6 + row, 4 + row),
                (10, 4 + row),
            ],
        );
    }
    let connected = |editor: &Editor| -> Vec<String> {
        editor.module().instances[0].conn.keys().cloned().collect()
    };
    assert_eq!(connected(&editor), ["A", "C", "E"]);
    let before = editor.module().clone();
    // Fewer than five would take away a pin that is connected, and the
    // first of those that would go is named.
    for (count, pin) in [("4", "E"), ("3", "E"), ("2", "C"), ("", "C")] {
        assert!(!editor.set(&gate, "param:INPUTS", count));
        let said = editor.message().unwrap().to_owned();
        assert!(
            said.starts_with(&format!("`and_0.{pin}` is connected")),
            "{said}"
        );
    }
    assert_eq!(*editor.module(), before, "nothing changed");
    // More is no trouble, and the wires are where they were.
    assert!(editor.set(&gate, "param:INPUTS", "6"));
    assert_eq!(editor.module().geometry.wires, before.geometry.wires);
    assert_eq!(connected(&editor), ["A", "C", "E"]);
    assert!(editor.set(&gate, "param:INPUTS", "5"));
    // A wire deleted is still a connection. A pin is taken off what it
    // is on in the gate's properties, by clearing it, and the wire that
    // ends on it goes with it; then the pin can go, and `D`, which has
    // nothing on it, with it.
    let wires = editor.module().geometry.wires.len();
    editor.select(&gate);
    let shown = |editor: &Editor, pin: &str| {
        let fields = editor.properties().fields;
        fields
            .into_iter()
            .find(|field| field.key == format!("pin:{pin}"))
            .unwrap()
            .value
    };
    assert_eq!(
        (shown(&editor, "E").as_str(), shown(&editor, "D").as_str()),
        ("in3", "")
    );
    assert!(editor.set(&gate, "pin:E", ""), "{:?}", editor.message());
    assert_eq!(shown(&editor, "E"), "");
    assert_eq!(
        editor.module().geometry.wires.len(),
        wires - 1,
        "its wire went with it"
    );
    assert!(
        editor
            .problems()
            .iter()
            .all(|problem| !problem.text.contains("and_0.E"))
    );
    assert_eq!(connected(&editor), ["A", "C"]);
    assert!(
        editor.set(&gate, "param:INPUTS", "3"),
        "{:?}",
        editor.message()
    );
    assert_eq!(pins(&editor, &gate).len(), 4);
    assert!(!editor.set(&gate, "param:INPUTS", "2"));
    assert!(
        editor
            .message()
            .unwrap()
            .starts_with("`and_0.C` is connected")
    );
    // And put on again, by the name of what it is to be on; a name
    // that is not there is refused.
    assert!(editor.set(&gate, "param:INPUTS", "5"));
    assert!(editor.set(&gate, "pin:E", "in1"));
    assert_eq!(connected(&editor), ["A", "C", "E"]);
    assert_eq!(
        editor.module().instances[0].conn["E"],
        editor.module().instances[0].conn["A"]
    );
    assert!(
        editor.set(&gate, "pin:E", "in2"),
        "moved from one to another in one step"
    );
    assert_eq!(shown(&editor, "E"), "in2");
    assert!(!editor.set(&gate, "pin:E", "nothing"));
    assert_eq!(
        editor.message(),
        Some("there is no port or net called `nothing`")
    );
    assert!(
        editor.set(&gate, "pin:D", ""),
        "clearing what is clear is nothing"
    );
}

#[test]
fn a_connection_to_a_pin_a_gate_does_not_have_is_a_problem() {
    // As a file changed by hand may hold: three connected, two inputs.
    let module = read_module(
        r#"Module(
  name: "short",
  ports: [
    Port(id: "p_a", name: "a", dir: In, width: 1),
    Port(id: "p_y", name: "y", dir: Out, width: 1),
  ],
  instances: [
    Inst(id: "u_g", name: "g", of: "or", conn: {"A": "p_a", "B": "p_a", "C": "p_a", "Y": "p_y"}),
  ],
)"#,
    )
    .unwrap();
    assert_eq!(
        cells(&module).unwrap_err(),
        "module `short`: instance `g`: a `or` has no pin `C`"
    );
    let editor = Editor::new(module, 800.0, 600.0, 1).unwrap();
    let problems: Vec<String> = editor
        .problems()
        .into_iter()
        .map(|problem| problem.text)
        .collect();
    assert!(
        problems.contains(
            &"instance `g` is connected at `C`, a pin a `or` does not have as it is".to_owned()
        ),
        "{problems:?}"
    );
}

#[test]
fn a_gate_of_several_inputs_is_a_chain_of_cells_of_two() {
    let gate = |of: &str, inputs: u64| -> Module {
        let letters = &library::LETTERS[..inputs as usize];
        let ports: Vec<String> = letters
            .iter()
            .map(|letter| {
                format!(
                    "    Port(id: \"p_{0}\", name: \"{0}\", dir: In, width: 4),",
                    letter.to_lowercase()
                )
            })
            .collect();
        let conn: Vec<String> = letters
            .iter()
            .map(|letter| format!("\"{letter}\": \"p_{}\"", letter.to_lowercase()))
            .collect();
        let text = format!(
            "Module(\n  name: \"one\",\n  ports: [\n{}\n    Port(id: \"p_y\", name: \"y\", dir: Out, width: 4),\n  ],\n  instances: [\n    Inst(id: \"u_g\", name: \"g\", of: \"{of}\", params: {{\"INPUTS\": {inputs}, \"WIDTH\": 4}}, conn: {{{}, \"Y\": \"p_y\"}}),\n  ],\n)",
            ports.join("\n"),
            conn.join(", ")
        );
        read_module(&text).unwrap()
    };
    // Two inputs: the one cell it always was, with the instance's name.
    assert_eq!(cells(&gate("and", 2)).unwrap(), ["g $and"]);
    assert_eq!(cells(&gate("xor", 2)).unwrap(), ["g $xor"]);
    // Four: three, the last with the instance's name.
    assert_eq!(
        cells(&gate("or", 4)).unwrap(),
        ["g$1 $or", "g$2 $or", "g $or"]
    );
    // One that inverts: its cells, and a `$not` with the name.
    assert_eq!(cells(&gate("nand", 2)).unwrap(), ["g$1 $and", "g $not"]);
    assert_eq!(
        cells(&gate("xnor", 3)).unwrap(),
        ["g$1 $xor", "g$2 $xor", "g $not"]
    );
    assert_eq!(cells(&gate("nor", 8)).unwrap().len(), 8);
    // An input left open is said, by its name.
    let mut open = gate("and", 3);
    open.instances[0].conn.remove("C");
    assert_eq!(
        cells(&open).unwrap_err(),
        "module `one`: instance `g`: input pin `C` is not connected"
    );
}

#[test]
fn the_palette_has_names_for_a_gate_with_its_parameters_set() {
    // By the number of inputs, and as a bus.
    let set = |name: &str| preset(name).map(|(block, set)| (block.name, set));
    assert_eq!(set("nand3"), Some(("nand", vec![("INPUTS", 3)])));
    assert_eq!(set("xor8"), Some(("xor", vec![("INPUTS", 8)])));
    assert_eq!(set("and16"), Some(("and", vec![("WIDTH", 16)])));
    assert_eq!(set("nor64"), Some(("nor", vec![("WIDTH", 64)])));
    for not_one in [
        "nand", "nand2", "nand9", "nand17", "add3", "not3", "3", "reg16", "nand3x",
    ] {
        assert_eq!(set(not_one), None, "{not_one}");
    }
    // Every one the palette lists is one, and places what it says.
    let listed = presets();
    // Five for each gate; three each for the mux, the decoder and the
    // encoder; two for the join.
    assert_eq!(listed.len(), 6 * 5 + 3 * 3 + 2);
    let mut editor = editor();
    for (number, (name, block, _)) in listed.iter().enumerate() {
        assert_eq!(set(name).map(|found| found.0), Some(*block), "{name}");
        let id = place(&mut editor, name, 10, 4 + 22 * number as i32);
        let instance = editor
            .module()
            .instances
            .iter()
            .find(|each| each.id == id)
            .unwrap();
        assert_eq!(instance.of, *block, "{name}");
        assert_eq!(instance.params.len(), 1, "{name}");
    }
    // `nand3` is a `nand` with three inputs, named as any `nand` is.
    let id = place(&mut editor, "nand3", 30, 4);
    let instance = editor
        .module()
        .instances
        .iter()
        .find(|each| each.id == id)
        .unwrap();
    assert_eq!(instance.params["INPUTS"].to_string(), "3");
    assert!(instance.name.starts_with("nand"), "{}", instance.name);
    assert_eq!(pins(&editor, &id).len(), 4);
    // Every block is in a group of the palette.
    for block in library::blocks() {
        assert!(
            [
                "Ports",
                "Gates",
                "Reduce",
                "Arithmetic",
                "Compare",
                "Select",
                "Storage",
                "Bus"
            ]
            .contains(&block.group),
            "{} is in `{}`",
            block.name,
            block.group
        );
    }
}

/// A project kept from before a block of the library had the name of
/// one of its modules is refused, not read as the block.
#[test]
fn a_module_with_the_name_of_a_new_block_is_refused() {
    let module = |name: &str| {
        format!(
            r#"Module(name: "{name}", note: "", params: [], ports: [], instances: [], nets: [], geometry: Geometry(places: [], wires: []))"#
        )
    };
    let project = "name = \"old\"\ntop = \"old\"\nformat = 1\n";
    let files = [
        ("old.ron".to_owned(), module("old")),
        ("mux.ron".to_owned(), module("mux")),
    ];
    let error = creda_schem::file::read_project_with(project, &files, &[]).unwrap_err();
    assert_eq!(
        error,
        "the module `mux` has the name of a block of the library, and would be taken for it: rename it, its file and where it is placed, to open the project"
    );
}
