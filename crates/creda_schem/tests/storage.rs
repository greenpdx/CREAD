//! Storage as it is placed and set: a register's edge and reset, chosen
//! by name, and a memory's second read port.

use creda_schem::editor::{Button, Editor, Tool};
use creda_schem::lower;
use creda_schem::model::{Module, Project};

fn editor() -> Editor {
    let module = Module {
        name: "store".into(),
        ..Module::default()
    };
    Editor::new(module, 800.0, 600.0, 1).unwrap()
}

fn place(editor: &mut Editor, tool: &str, x: i32, y: i32) -> String {
    let before: Vec<String> = editor.module().ids().map(str::to_owned).collect();
    editor.set_tool(Tool::Place(tool.to_owned()));
    let view = editor.view();
    let at = (
        (f64::from(x + 2) - view.origin.0) * view.zoom,
        (f64::from(y + 1) - view.origin.1) * view.zoom,
    );
    editor.pointer_move(at.0, at.1);
    editor.pointer_down(at.0, at.1, Button::Left, false);
    editor.pointer_up(at.0, at.1);
    assert_eq!(editor.message(), None, "placing {tool}");
    editor.set_tool(Tool::Select);
    let new = editor
        .module()
        .ids()
        .find(|id| !before.iter().any(|old| old == id));
    new.unwrap().to_owned()
}

/// A field of the selected instance's properties: its value and the
/// values it may have.
fn field(editor: &Editor, key: &str) -> (String, Vec<String>) {
    let properties = editor.properties();
    let field = properties
        .fields
        .iter()
        .find(|field| field.key == key)
        .unwrap();
    (field.value.clone(), field.choices.clone())
}

#[test]
fn a_registers_edge_and_reset_are_chosen_by_name() {
    let mut editor = editor();
    let reg = place(&mut editor, "reg", 10, 4);
    editor.select(&reg);
    let named = |editor: &Editor, key: &str| field(editor, key);
    assert_eq!(
        named(&editor, "param:FALLING"),
        (
            "rising edge".into(),
            vec!["rising edge".into(), "falling edge".into()]
        )
    );
    assert_eq!(named(&editor, "param:ASYNC").0, "reset on the clock");
    // Chosen by name, kept as a number; the default is kept as nothing.
    assert!(editor.set(&reg, "param:FALLING", "falling edge"));
    assert!(editor.set(&reg, "param:ASYNC", "reset at once"));
    let params = |editor: &Editor| {
        let instance = editor
            .module()
            .instances
            .iter()
            .find(|each| each.id == reg)
            .unwrap();
        instance
            .params
            .iter()
            .map(|(name, value)| format!("{name}={value}"))
            .collect::<Vec<_>>()
    };
    assert_eq!(params(&editor), ["ASYNC=1", "FALLING=1"]);
    assert_eq!(named(&editor, "param:FALLING").0, "falling edge");
    assert!(editor.set(&reg, "param:FALLING", "rising edge"));
    assert_eq!(params(&editor), ["ASYNC=1"]);
    // A number may still be typed, and an expression; then it is shown
    // as it is.
    assert!(editor.set(&reg, "param:ASYNC", "0"));
    assert_eq!(named(&editor, "param:ASYNC").0, "reset on the clock");
    // An expression in the module's parameters is not a choice; it is
    // shown as written, with no choices.
    assert!(editor.set(&reg, "param:FALLING", "1 - 1"));
    assert_eq!(named(&editor, "param:FALLING"), ("1 - 1".into(), vec![]));
}

#[test]
fn a_second_read_needs_its_address() {
    let mut editor = editor();
    let ram = place(&mut editor, "ram", 10, 4);
    let mut module = editor.module().clone();
    let instance = module
        .instances
        .iter_mut()
        .find(|each| each.id == ram)
        .unwrap();
    for (pin, port) in [
        ("CLK", "p_clk"),
        ("WE", "p_we"),
        ("WADDR", "p_waddr"),
        ("WDATA", "p_wdata"),
        ("RADDR", "p_raddr"),
        ("RDATA", "p_rdata"),
        ("RDATA2", "p_rdata2"),
    ] {
        instance.conn.insert(pin.into(), port.into());
    }
    use creda_schem::expr::Expr;
    use creda_schem::model::{Dir, Port};
    for (name, dir, width) in [
        ("clk", Dir::In, 1),
        ("we", Dir::In, 1),
        ("waddr", Dir::In, 4),
        ("wdata", Dir::In, 8),
        ("raddr", Dir::In, 4),
        ("rdata", Dir::Out, 8),
        ("rdata2", Dir::Out, 8),
    ] {
        module.ports.push(Port {
            id: format!("p_{name}"),
            name: name.into(),
            dir,
            width: Expr::Int(width),
            side: Default::default(),
            show: Default::default(),
            note: String::new(),
            start: None,
        });
    }
    let project = Project {
        name: "store".into(),
        top: "store".into(),
        modules: [("store".to_owned(), module)].into(),
    };
    let error = lower(&project).unwrap_err().to_string();
    assert!(
        error.ends_with(
            "`RDATA2` is connected and `RADDR2` is not: the second read needs an address"
        ),
        "{error}"
    );
}

#[test]
fn a_memory_renamed_keeps_its_contents_under_its_new_name() {
    use creda_schem::file::{memory_files, read_memories};
    // Another block placed first, so the memory is not the first.
    let mut editor = editor();
    place(&mut editor, "not", 10, 16);
    let rom = place(&mut editor, "rom", 10, 4);
    let mut project = Project {
        name: "store".into(),
        top: "store".into(),
        modules: [("store".to_owned(), editor.module().clone())].into(),
    };
    let instances = &editor.module().instances;
    let name = instances
        .iter()
        .find(|each| each.id == rom)
        .unwrap()
        .name
        .clone();
    let files = [(format!("store.{name}.hex"), "01 02\n".to_owned())];
    read_memories(&mut project, &files).unwrap();
    assert_eq!(
        memory_files(&project),
        [(format!("memory/store.{name}.hex"), "01 02\n".to_owned())]
    );
    // Renamed in the editor that holds the module with its contents.
    let mut editor = Editor::new(project.modules["store"].clone(), 800.0, 600.0, 1).unwrap();
    assert!(editor.set(&rom, "name", "table"));
    let project = Project {
        modules: [("store".to_owned(), editor.module().clone())].into(),
        ..project
    };
    assert_eq!(
        memory_files(&project),
        [("memory/store.table.hex".to_owned(), "01 02\n".to_owned())]
    );
    // Taken away, it has no file.
    let mut editor = Editor::new(project.modules["store"].clone(), 800.0, 600.0, 1).unwrap();
    editor.select(&rom);
    editor.key("Delete", false, false);
    let project = Project {
        modules: [("store".to_owned(), editor.module().clone())].into(),
        ..project
    };
    assert_eq!(memory_files(&project), []);
}

#[test]
fn a_memory_file_for_what_is_not_there_is_refused() {
    use creda_schem::file::read_memories;
    let mut editor = editor();
    place(&mut editor, "rom", 10, 4);
    let mut project = Project {
        name: "store".into(),
        top: "store".into(),
        modules: [("store".to_owned(), editor.module().clone())].into(),
    };
    for (file, wanted) in [
        (
            "store.nothing.hex",
            "memory/store.nothing.hex: there is no instance `nothing` in `store`",
        ),
        (
            "other.rom1.hex",
            "memory/other.rom1.hex: there is no module `other`",
        ),
        (
            "store.hex",
            "memory/store.hex: not a name of the form `module.instance.hex`",
        ),
    ] {
        let files = [(file.to_owned(), "00".to_owned())];
        assert_eq!(read_memories(&mut project, &files), Err(wanted.to_owned()));
    }
}
