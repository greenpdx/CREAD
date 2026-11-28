//! The library project, `library/`: modules drawn from the blocks, to be
//! placed in a project as its own.

use std::path::{Path, PathBuf};

use creda_schem::Workspace;
use creda_schem::editor::{Button, Editor, Tool};
use creda_schem::file::{memory_files, read_memories, read_project};
use creda_schem::model::{Module, Project};

fn library() -> Project {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../library");
    let read = |path: PathBuf| std::fs::read_to_string(path).unwrap();
    let list = |folder: &str| -> Vec<(String, String)> {
        let mut paths: Vec<PathBuf> = std::fs::read_dir(dir.join(folder))
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect();
        paths.sort();
        paths
            .into_iter()
            .map(|path| {
                (
                    path.file_name().unwrap().to_str().unwrap().to_owned(),
                    read(path),
                )
            })
            .collect()
    };
    let mut project = read_project(&read(dir.join("creda.toml")), &list("modules")).unwrap();
    read_memories(&mut project, &list("memory")).unwrap();
    project
}

#[test]
fn every_module_of_the_library_is_drawn_whole() {
    let project = library();
    let work = Workspace::open(&project, 1200.0, 800.0, 1).unwrap();
    let mut seen = Vec::new();
    for name in project.modules.keys() {
        let editor = work.editor_of(name).unwrap();
        let problems: Vec<String> = editor
            .problems()
            .into_iter()
            .map(|problem| problem.text)
            .collect();
        assert_eq!(problems, Vec::<String>::new(), "{name}");
        // Every module but the top says what it is.
        if name != "everything" {
            assert!(!project.modules[name].note.is_empty(), "{name}");
        }
        seen.push(name.as_str());
    }
    assert_eq!(
        seen,
        [
            "bcd_counter",
            "can_controller",
            "can_crc",
            "can_frame_control",
            "can_stuff",
            "can_timing",
            "can_timing_control",
            "clock_divider",
            "counter",
            "counter_mod",
            "counter_updown",
            "debounce",
            "detect_1011",
            "edge_detect",
            "eth_rx",
            "everything",
            "full_adder",
            "i2c_master",
            "i2c_master_control",
            "i2c_slave",
            "i2c_slave_control",
            "jk_ff",
            "multicycle_control",
            "register_file",
            "seven_segment",
            "shift_register",
            "skid_buffer",
            "spi_master",
            "spi_master_control",
            "spi_slave",
            "spi_slave_control",
            "sr_ff",
            "sync",
            "t_ff",
            "traffic_light",
            "uart_rx",
            "uart_rx_control",
            "uart_tx",
            "uart_tx_control"
        ]
    );
    // The seven segments' words are the library's own file.
    let rom = &project.modules["seven_segment"];
    assert_eq!(rom.memories.len(), 1);
}

/// Puts down a block or module at a point of the sheet of the module on
/// screen, and gives the ID of what was placed.
fn place(work: &mut Workspace, tool: &str, x: i32, y: i32) -> Option<String> {
    let before: Vec<String> = work.editor().module().ids().map(str::to_owned).collect();
    work.edit(|editor: &mut Editor| {
        editor.set_tool(Tool::Place(tool.to_owned()));
        let view = editor.view();
        let at = (
            (f64::from(x) - view.origin.0) * view.zoom,
            (f64::from(y) - view.origin.1) * view.zoom,
        );
        editor.pointer_move(at.0, at.1);
        editor.pointer_down(at.0, at.1, Button::Left, false);
        editor.pointer_up(at.0, at.1);
        editor.set_tool(Tool::Select);
    });
    let module = work.editor().module();
    let new = module.ids().find(|id| !before.iter().any(|old| old == id));
    new.map(str::to_owned)
}

fn modules(work: &Workspace) -> Vec<String> {
    work.modules().map(str::to_owned).collect()
}

#[test]
fn a_module_placed_from_the_library_is_copied_in_with_what_it_holds() {
    let library = library();
    let mut work = Workspace::blank_with("mine", Some(&library), 800.0, 600.0, 1).unwrap();
    let offered: Vec<&str> = work
        .library_offered()
        .into_iter()
        .map(|(name, _)| name)
        .collect();
    assert!(offered.contains(&"clock_divider"), "{offered:?}");
    assert!(
        !offered.contains(&"everything"),
        "the library's top is not offered"
    );
    assert_eq!(modules(&work), ["main"]);

    let placed = place(&mut work, "clock_divider", 10, 6).expect("placed");
    assert_eq!(modules(&work), ["clock_divider", "counter_mod", "main"]);
    assert_eq!(
        work.message(),
        Some("`clock_divider` and `counter_mod` are copied into the project from the library")
    );
    assert_eq!(work.editor().module().instances[0].of, "clock_divider");
    assert!(placed.starts_with('u'), "{placed}");
    // The copies are the library's, and no longer offered from it.
    assert_eq!(
        work.module("counter_mod"),
        library.modules.get("counter_mod")
    );
    let offered: Vec<&str> = work
        .library_offered()
        .into_iter()
        .map(|(name, _)| name)
        .collect();
    assert!(!offered.contains(&"clock_divider") && !offered.contains(&"counter_mod"));

    // One undo takes the instance and the copies away; one redo brings
    // them back.
    assert!(work.undo());
    assert_eq!(modules(&work), ["main"]);
    assert!(work.editor().module().instances.is_empty());
    assert!(work.redo());
    assert_eq!(modules(&work), ["clock_divider", "counter_mod", "main"]);
    assert_eq!(work.editor().module().instances.len(), 1);

    // A second placed copies nothing more.
    place(&mut work, "clock_divider", 10, 20).expect("placed");
    assert_eq!(modules(&work), ["clock_divider", "counter_mod", "main"]);
    assert_eq!(work.message(), None);
}

#[test]
fn the_projects_own_module_of_a_name_is_used_and_the_library_is_not_changed() {
    let library = library();
    // A project with a `counter_mod` of its own, which is not the
    // library's.
    let own = Module {
        name: "counter_mod".into(),
        note: "mine".into(),
        ..library.modules["counter_mod"].clone()
    };
    let main = Module {
        name: "main".into(),
        ..Module::default()
    };
    let project = Project {
        name: "mine".into(),
        top: "main".into(),
        modules: [("main".to_owned(), main), ("counter_mod".to_owned(), own)].into(),
    };
    let mut work = Workspace::open_with(&project, Some(&library), 800.0, 600.0, 1).unwrap();
    place(&mut work, "clock_divider", 10, 6).expect("placed");
    assert_eq!(
        work.message(),
        Some("`clock_divider` is copied into the project from the library")
    );
    assert_eq!(work.module("counter_mod").unwrap().note, "mine");

    // The copy changed: the library's own is as it was.
    work.show("clock_divider").unwrap();
    assert!(work.edit(|editor| editor.set("", "note", "changed")));
    assert_eq!(work.module("clock_divider").unwrap().note, "changed");
    assert_ne!(library.modules["clock_divider"].note, "changed");
    let other = Workspace::blank_with("other", Some(&library), 800.0, 600.0, 1).unwrap();
    let offered = other.library_offered();
    let note = offered
        .iter()
        .find(|(name, _)| *name == "clock_divider")
        .unwrap()
        .1;
    assert_eq!(note, library.modules["clock_divider"].note);
}

#[test]
fn a_memory_placed_from_the_library_brings_its_words() {
    let library = library();
    let mut work = Workspace::blank_with("mine", Some(&library), 800.0, 600.0, 1).unwrap();
    place(&mut work, "seven_segment", 10, 6).expect("placed");
    let files = memory_files(&work.project());
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].0, "memory/seven_segment.digits.hex");
    assert!(files[0].1.contains("3f"), "{}", files[0].1);
}

/// The layout that drew the library, drawing each of its modules again
/// from nothing: every module whole, and drawn the same as it is kept.
#[test]
fn the_layout_draws_every_module_of_the_library_whole() {
    let project = library();
    let mut redrawn = project.clone();
    // A state machine is drawn as its states are placed: not laid out.
    for (name, module) in redrawn
        .modules
        .iter_mut()
        .filter(|(_, module)| module.fsm.is_none())
    {
        module.geometry = Default::default();
        // Given in another order, drawn the same.
        module.instances.reverse();
        creda_schem::layout::lay_out(module, &project)
            .unwrap_or_else(|error| panic!("{name}: {error}"));
        assert_eq!(
            module.geometry, project.modules[name].geometry,
            "{name}: drawn as it is kept"
        );
    }
    let work = Workspace::open(&redrawn, 1200.0, 800.0, 1).unwrap();
    for name in redrawn.modules.keys() {
        let problems: Vec<String> = work
            .editor_of(name)
            .unwrap()
            .problems()
            .into_iter()
            .map(|problem| problem.text)
            .collect();
        assert_eq!(problems, Vec::<String>::new(), "{name}");
    }
}
