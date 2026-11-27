//! A project being edited: steps that cross from one module to another,
//! and one undo for all of them.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use creda_schem::editor::{Button, Editor, Tool};
use creda_schem::file::{format_of, read_module, read_project, write_module};
use creda_schem::model::Project;
use creda_schem::{Workspace, lower};

fn levels() -> Project {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/projects/levels");
    let read = |path: PathBuf| std::fs::read_to_string(path).unwrap();
    let modules: Vec<(String, String)> = ["acc", "levels", "step"]
        .iter()
        .map(|name| {
            let file = format!("{name}.ron");
            (file.clone(), read(dir.join("modules").join(file)))
        })
        .collect();
    read_project(&read(dir.join("creda.toml")), &modules).unwrap()
}

fn open(project: &Project) -> Workspace {
    Workspace::open(project, 800.0, 600.0, 1).unwrap()
}

/// The files of the modules as they would be written, by name, and the
/// top.
fn files(work: &Workspace) -> (BTreeMap<String, String>, String) {
    let project = work.project();
    let files = project
        .modules
        .iter()
        .map(|(name, module)| (name.clone(), write_module(module)));
    (files.collect(), project.top)
}

/// Puts down whatever the tool in hand places, somewhere on the sheet.
fn click(editor: &mut Editor, x: f64, y: f64) {
    editor.pointer_down(x, y, Button::Left, false);
    editor.pointer_up(x, y);
}

#[test]
fn a_module_that_is_used_is_renamed_everywhere_and_one_undo_takes_it_back() {
    let mut work = open(&levels());
    let before = files(&work);
    let cells = lower(&work.project()).unwrap().modules.len();

    work.rename("acc", "accumulator").unwrap();
    let (after, top) = files(&work);
    assert_eq!(top, "levels");
    assert_eq!(
        after.keys().collect::<Vec<_>>(),
        ["accumulator", "levels", "step"]
    );
    assert!(after["accumulator"].starts_with("Module(\n  name: \"accumulator\","));
    // Both instances of it, and nothing else of the module that holds
    // them: two lines of its file.
    let changed: Vec<(&str, &str)> = before.0["levels"]
        .lines()
        .zip(after["levels"].lines())
        .filter(|(was, is)| was != is)
        .collect();
    assert_eq!(changed.len(), 2, "{changed:?}");
    for (was, is) in changed {
        assert_eq!(was.replace("of: \"acc\"", "of: \"accumulator\""), is);
    }
    assert_eq!(after["step"], before.0["step"]);
    // It is the same circuit.
    assert_eq!(lower(&work.project()).unwrap().modules.len(), cells);
    assert!(work.can_undo() && !work.can_redo());

    assert!(work.undo());
    assert_eq!(files(&work), before, "every file as it was");
    assert!(!work.can_undo() && work.can_redo());
    assert!(work.redo());
    assert_eq!(files(&work).0, after);
    assert!(work.undo());

    // The top, renamed, is still the top, and is still on screen.
    assert_eq!(work.current(), "levels");
    work.rename("levels", "both").unwrap();
    assert_eq!((work.top(), work.current()), ("both", "both"));
    assert!(work.module("levels").is_none());
    assert_eq!(work.module("both").unwrap().name, "both");
    assert!(work.undo());
    assert_eq!(files(&work), before);
    assert_eq!((work.top(), work.current()), ("levels", "levels"));
}

#[test]
fn a_name_that_cannot_be_is_refused_and_nothing_changes() {
    let mut work = open(&levels());
    let before = files(&work);
    for (from, to, why) in [
        ("acc", "step", "there is already a module `step`"),
        ("acc", "add", "`add` is a block of the library"),
        (
            "acc",
            "2nd",
            "`2nd` cannot name a module: letters, digits and `_`, not starting with a digit",
        ),
        (
            "acc",
            "a.b",
            "`a.b` cannot name a module: letters, digits and `_`, not starting with a digit",
        ),
        ("gone", "here", "there is no module `gone`"),
    ] {
        assert_eq!(work.rename(from, to).unwrap_err(), why);
    }
    // Its own name is no change, and no step.
    work.rename("acc", " acc ").unwrap();
    assert_eq!(files(&work), before);
    assert!(!work.can_undo());

    // Nor may anything inside a module have a dot in its name: a dot is
    // what joins the names of a path.
    work.show("acc").unwrap();
    assert!(!work.edit(|editor| editor.set("u_calc", "name", "calc.one")));
    assert_eq!(
        work.editor().message(),
        Some("the instance name `calc.one` has a dot in it, which a name may not")
    );
    assert!(!work.edit(|editor| editor.set("n_next", "name", "next.one")));
    assert_eq!(files(&work), before);
}

#[test]
fn undo_goes_back_through_every_module_in_the_order_things_were_done() {
    let mut work = open(&levels());
    let start = files(&work);
    // In one module, across the project, in another module, and the
    // modules themselves.
    work.show("acc").unwrap();
    assert!(work.edit(|editor| editor.set("n_next", "name", "then")));
    let one = files(&work);
    work.rename("acc", "sum").unwrap();
    let two = files(&work);
    work.show("step").unwrap();
    assert!(work.edit(|editor| editor.set("n_sum", "name", "total")));
    let three = files(&work);
    work.add("spare").unwrap();
    let four = files(&work);
    work.make_top("spare").unwrap();
    let five = files(&work);
    assert_eq!((five.1.as_str(), work.current()), ("spare", "spare"));
    work.make_top("levels").unwrap();
    work.remove("spare").unwrap();
    assert_eq!(files(&work), three);
    assert_eq!(work.current(), "levels");

    // Back, one step at a time. Each shows the module it changed, and
    // says so when that is not the one that was on screen.
    assert!(work.undo());
    assert_eq!(files(&work).0.len(), 4, "the spare module is back");
    assert_eq!(
        (work.current(), work.message()),
        ("spare", Some("undone in `spare`"))
    );
    assert!(work.undo());
    assert_eq!(files(&work), five);
    assert!(work.undo());
    assert_eq!(files(&work), four);
    assert!(work.undo());
    assert_eq!(files(&work), three);
    assert_eq!(work.current(), "levels", "what was on screen is gone");
    // By the key, as the page sends it.
    assert!(work.key("z", true, false));
    assert_eq!(files(&work), two);
    assert_eq!(
        (work.current(), work.message()),
        ("step", Some("undone in `step`"))
    );
    assert!(work.undo());
    assert_eq!(files(&work), one);
    // The step before the module was renamed is found under the name
    // it has again.
    assert!(work.undo());
    assert_eq!(files(&work), start);
    assert_eq!(work.current(), "acc");
    assert!(!work.undo());

    // And forward again, all of it.
    for expected in [&one, &two, &three, &four, &five] {
        assert!(work.key("Z", true, true));
        assert_eq!(files(&work), *expected);
    }
    assert!(work.redo() && work.redo());
    assert_eq!(files(&work), three);
    assert!(!work.redo());

    // A new step forgets what was undone, in every module.
    assert!(work.undo() && work.undo() && work.undo());
    assert_eq!(files(&work), four);
    work.show("levels").unwrap();
    assert!(work.edit(|editor| editor.set("n_low", "name", "bottom")));
    assert!(!work.can_redo());
    assert!(work.undo());
    assert_eq!(files(&work), four);
}

#[test]
fn ports_put_in_another_order_move_the_pins_on_every_sheet_the_module_is_on() {
    let mut work = open(&levels());
    let pins = |work: &Workspace| -> Vec<(String, i32, i32)> {
        let symbol = work.editor_of("levels").unwrap().parts().part("acc");
        let pins = symbol.unwrap().symbol().pins;
        pins.into_iter()
            .map(|pin| (pin.name, pin.dx, pin.dy))
            .collect()
    };
    let at = |work: &Workspace, name: &str| {
        let found = pins(work).into_iter().find(|pin| pin.0 == name).unwrap();
        (found.1, found.2)
    };
    assert_eq!(
        [
            at(&work, "clk"),
            at(&work, "sub"),
            at(&work, "q"),
            at(&work, "zero")
        ],
        [(0, 1), (0, 4), (4, 1), (4, 2)]
    );
    assert_eq!(work.editor_of("levels").unwrap().problems().len(), 0);
    assert_eq!(format_of(work.project().modules.values()), 1);

    // `sub` first among the ports of `acc`: it is the first pin on the
    // left wherever an `acc` is, and the others are each one down.
    work.show("acc").unwrap();
    let place = |work: &Workspace| {
        let fields = work.editor().properties().fields;
        fields
            .into_iter()
            .find(|field| field.key == "place")
            .unwrap()
    };
    work.edit(|editor| editor.select_signal("p_sub"));
    assert_eq!(
        (place(&work).value.as_str(), place(&work).hint.as_str()),
        ("4", "1 to 6")
    );
    assert!(work.edit(|editor| editor.set("p_sub", "place", "1")));
    assert_eq!(place(&work).value, "1");
    assert_eq!(
        [
            at(&work, "sub"),
            at(&work, "clk"),
            at(&work, "d"),
            at(&work, "q")
        ],
        [(0, 1), (0, 2), (0, 4), (4, 1)]
    );
    // The wires on the sheet that holds it no longer meet its pins, and
    // that sheet says so. Nothing is lost: the connections are by name.
    work.show("levels").unwrap();
    let problems = work.editor().problems();
    assert!(!problems.is_empty());
    assert!(
        problems.iter().any(|problem| problem.text.contains("big")),
        "{problems:?}"
    );
    assert!(lower(&work.project()).is_ok(), "still the same circuit");
    // The order of the ports is the order in the file.
    let file = write_module(work.module("acc").unwrap());
    assert!(file.find("\"p_sub\", name").unwrap() < file.find("\"p_clk\", name").unwrap());

    // And a port put on the other side: `zero` on the left, last there.
    work.show("acc").unwrap();
    assert!(work.edit(|editor| editor.set("p_zero", "side", "left")));
    assert_eq!([at(&work, "zero"), at(&work, "q")], [(0, 5), (4, 1)]);
    let file = write_module(work.module("acc").unwrap());
    assert!(
        file.contains("Port(id: \"p_zero\", name: \"zero\", dir: Out, width: 1, side: Left),"),
        "{file}"
    );
    assert_eq!(read_module(&file).unwrap(), *work.module("acc").unwrap());
    // A side is what makes a project format 3.
    assert_eq!(format_of(work.project().modules.values()), 3);
    assert!(work.edit(|editor| editor.set("p_zero", "side", "auto")));
    assert_eq!(format_of(work.project().modules.values()), 1);

    // What is not a place or a side is refused, with why.
    for (key, value, why) in [
        ("place", "0", "`0` is not a place among the ports: 1 to 6"),
        ("place", "7", "`7` is not a place among the ports: 1 to 6"),
        (
            "place",
            "top",
            "`top` is not a place among the ports: 1 to 6",
        ),
        ("side", "up", "`up` is not a side: auto, left or right"),
    ] {
        assert!(!work.edit(|editor| editor.set("p_zero", key, value)));
        assert_eq!(work.editor().message(), Some(why));
    }

    // Three steps back and the sheet above is whole again.
    assert!(work.undo() && work.undo() && work.undo());
    assert_eq!(work.project(), levels());
    assert_eq!(work.editor_of("levels").unwrap().problems().len(), 0);
}

#[test]
fn a_module_is_not_placed_inside_itself_however_far_down() {
    // `main` holds `middle`, which holds `leaf`.
    let mut work = Workspace::blank("loop", 800.0, 600.0, 1).unwrap();
    work.add("middle").unwrap();
    work.add("leaf").unwrap();
    let place = |work: &mut Workspace, into: &str, what: &str| {
        work.show(into).unwrap();
        work.edit(|editor| {
            editor.set_tool(Tool::Place(what.to_owned()));
            click(editor, 200.0, 200.0);
        });
        let editor = work.editor();
        (
            editor.module().instances.len(),
            editor.message().map(str::to_owned),
        )
    };
    assert_eq!(place(&mut work, "main", "middle"), (1, None));
    assert_eq!(place(&mut work, "middle", "leaf"), (1, None));
    let steps = work.project();

    // Two levels down, the top is refused, and so is each on the way.
    assert_eq!(
        place(&mut work, "leaf", "main"),
        (
            0,
            Some(
                "`leaf` cannot hold `main`: `main` holds `middle` holds `leaf`, which would then hold itself"
                    .to_owned()
            )
        )
    );
    assert_eq!(
        place(&mut work, "leaf", "middle"),
        (
            0,
            Some(
                "`leaf` cannot hold `middle`: `middle` holds `leaf`, which would then hold itself"
                    .to_owned()
            )
        )
    );
    assert_eq!(
        place(&mut work, "leaf", "leaf"),
        (0, Some("`leaf` cannot hold itself".to_owned()))
    );
    assert_eq!(
        place(&mut work, "middle", "main"),
        (
            1,
            Some(
                "`middle` cannot hold `main`: `main` holds `middle`, which would then hold itself"
                    .to_owned()
            )
        )
    );
    assert_eq!(work.project(), steps, "nothing was placed");
    // What may be placed is what is offered: in the leaf nothing, in
    // the top both of the others.
    let offered = |work: &Workspace, name: &str| -> Vec<String> {
        let parts = work.editor_of(name).unwrap().parts();
        parts.modules().map(str::to_owned).collect()
    };
    assert_eq!(offered(&work, "leaf"), [] as [&str; 0]);
    assert_eq!(offered(&work, "middle"), ["leaf"]);
    assert_eq!(offered(&work, "main"), ["leaf", "middle"]);

    // Going down is no loop: the leaf goes in the top as well.
    assert_eq!(place(&mut work, "main", "leaf"), (2, None));
    // With the instance that made the way gone, the way is open.
    work.show("middle").unwrap();
    assert!(
        work.undo() && work.undo(),
        "the leaf out of main, then out of middle"
    );
    assert_eq!(work.module("middle").unwrap().instances.len(), 0);
    assert_eq!(place(&mut work, "leaf", "middle"), (1, None));
}
