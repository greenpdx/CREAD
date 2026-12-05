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

/// The value of a field of what is selected, by its label.
fn field(work: &Workspace, label: &str) -> Option<String> {
    let fields = work.editor().properties().fields;
    let found = fields.into_iter().find(|field| field.label == label);
    found.map(|field| field.value)
}

fn ids(path: &[&str]) -> Vec<String> {
    path.iter().map(|step| (*step).to_owned()).collect()
}

#[test]
fn an_instance_is_entered_and_left_and_the_way_is_kept() {
    let mut work = open(&levels());
    let trail = |work: &Workspace| -> Vec<String> {
        let steps = work.trail().into_iter();
        steps.map(|(name, of)| format!("{name}:{of}")).collect()
    };
    assert_eq!((work.current(), work.path()), ("levels", Some(&[][..])));
    assert_eq!(trail(&work), ["levels:levels"]);

    // Into `big`, an `acc`, and into the `step` inside it.
    work.enter("u_big").unwrap();
    assert_eq!(work.current(), "acc");
    assert_eq!(work.path(), Some(&ids(&["u_big"])[..]));
    work.enter("u_calc").unwrap();
    assert_eq!(work.current(), "step");
    assert_eq!(work.path(), Some(&ids(&["u_big", "u_calc"])[..]));
    assert_eq!(trail(&work), ["levels:levels", "big:acc", "calc:step"]);

    // Up one, and the instance that was left is what is selected.
    assert!(work.leave());
    assert_eq!((work.current(), trail(&work).len()), ("acc", 2));
    assert_eq!(work.editor().selection().collect::<Vec<_>>(), ["u_calc"]);
    assert!(work.leave());
    assert_eq!(work.current(), "levels");
    assert_eq!(work.editor().selection().collect::<Vec<_>>(), ["u_big"]);
    assert!(!work.leave(), "the top is not left");

    // Straight to anywhere by its path, as the path above the sheet
    // and the tree of instances do.
    work.go(&ids(&["u_small", "u_calc"])).unwrap();
    assert_eq!(trail(&work), ["levels:levels", "little:acc", "calc:step"]);
    assert_eq!(
        work.go(&ids(&["u_calc"])).unwrap_err(),
        "there is no such instance"
    );
    assert_eq!(
        work.go(&ids(&["u_small", "u_gone"])).unwrap_err(),
        "there is no such instance"
    );
    assert_eq!(work.current(), "step", "a path to nowhere changes nothing");

    // What has nothing inside is not entered, and why is said.
    work.go(&[]).unwrap();
    // The menu of a right click offers to go into what can be.
    work.edit(|editor| editor.select("u_big"));
    assert!(work.enterable());
    work.edit(|editor| editor.select("u_and"));
    assert!(!work.enterable());
    assert_eq!(work.probed(), None, "an instance is not probed");
    assert_eq!(
        work.enter("u_and").unwrap_err(),
        "`and_both` is a `and`, a block of the library: there is nothing inside it to show"
    );
    assert_eq!(
        work.enter("u_gone").unwrap_err(),
        "there is no instance `u_gone` here"
    );
    assert_eq!(work.current(), "levels");
}

#[test]
fn a_module_is_drawn_with_the_widths_of_the_instance_it_is_entered_through() {
    let mut work = open(&levels());
    let widths = |work: &mut Workspace| {
        work.edit(|editor| editor.select_signal("n_next"));
        (
            field(work, "width").unwrap(),
            field(work, "width here"),
            field(work, "width by default"),
        )
    };
    // Through `big`, eight bits; through `little`, four. The width as
    // it is written is the same for both: it is the module's.
    work.enter("u_big").unwrap();
    assert_eq!(widths(&mut work), ("W".into(), Some("8".into()), None));
    assert_eq!(work.editor().params()["W"], 8);
    work.enter("u_calc").unwrap();
    work.edit(|editor| editor.select_signal("n_sum"));
    assert_eq!(
        field(&work, "width here").as_deref(),
        Some("8"),
        "and so on down"
    );
    work.go(&ids(&["u_small"])).unwrap();
    assert_eq!(widths(&mut work), ("W".into(), Some("4".into()), None));
    work.enter("u_calc").unwrap();
    work.edit(|editor| editor.select_signal("p_y"));
    assert_eq!(field(&work, "width here").as_deref(), Some("4"));
    // A width that is a plain number needs no working out.
    work.edit(|editor| editor.select_signal("p_sub"));
    assert_eq!(
        (field(&work, "width").as_deref(), field(&work, "width here")),
        (Some("1"), None)
    );

    // A parameter set to one makes its buses wires, where it is one:
    // the drawing of the same module differs by the way in.
    let buses = |work: &Workspace| {
        let items = creda_schem::draw::dump(&work.editor().items());
        items
            .lines()
            .filter(|line| line.starts_with("line bus "))
            .count()
    };
    work.go(&ids(&["u_small"])).unwrap();
    let four = buses(&work);
    assert!(four > 0);
    work.go(&[]).unwrap();
    assert!(work.edit(|editor| editor.set("u_small", "param:W", "1")));
    work.go(&ids(&["u_small"])).unwrap();
    assert_eq!(buses(&work), 0, "one bit wide, nothing in it is a bus");
    work.go(&ids(&["u_big"])).unwrap();
    assert_eq!(buses(&work), four, "and through the other it is as it was");
    assert!(work.undo());
}

#[test]
fn a_module_opened_by_its_name_is_seen_as_its_one_instance_or_as_none() {
    let mut work = open(&levels());
    // `acc` is used twice: opened by name it is no one of them.
    work.show("acc").unwrap();
    assert_eq!(work.path(), None);
    assert!(work.trail().is_empty());
    work.edit(|editor| editor.select_signal("n_next"));
    assert_eq!(
        (
            field(&work, "width here"),
            field(&work, "width by default").as_deref()
        ),
        (None, Some("4"))
    );
    // The ways in are there to choose from.
    let ways = |work: &Workspace, name: &str| -> Vec<String> {
        let ways = work.ways_to(name, 10).into_iter();
        ways.map(|(path, label)| format!("{label} {}", path.join("/")))
            .collect()
    };
    let mut to_acc = ways(&work, "acc");
    to_acc.sort();
    assert_eq!(to_acc, ["big u_big", "little u_small"]);
    let mut to_step = ways(&work, "step");
    to_step.sort();
    assert_eq!(
        to_step,
        ["big.calc u_big/u_calc", "little.calc u_small/u_calc"]
    );
    assert_eq!(ways(&work, "levels"), [" "]);
    assert_eq!(work.ways_to("step", 1).len(), 1);
    // Entered from where nothing is an instance, what is inside is
    // none either; and there is nowhere up to go.
    work.enter("u_calc").unwrap();
    assert_eq!((work.current(), work.path()), ("step", None));
    assert!(!work.leave());

    // The top by name is the top. A module used once is that instance.
    work.show("levels").unwrap();
    assert_eq!(work.path(), Some(&[][..]));
    work.edit(|editor| {
        editor.select("u_small");
        editor.key("Delete", false, false)
    });
    assert_eq!(ways(&work, "acc"), ["big u_big"]);
    work.show("acc").unwrap();
    assert_eq!(work.path(), Some(&ids(&["u_big"])[..]));
    work.show("step").unwrap();
    assert_eq!(work.path(), Some(&ids(&["u_big", "u_calc"])[..]));
    // The instance looked through is taken away: undo brings back the
    // other, and now there are two, and this is neither.
    work.show("levels").unwrap();
    work.go(&ids(&["u_big"])).unwrap();
    assert!(work.undo());
    assert_eq!(work.current(), "levels", "the step undone was there");
    work.go(&ids(&["u_small"])).unwrap();
    assert!(work.redo());
    assert_eq!(work.current(), "levels");
    assert!(work.undo());
}

#[test]
fn what_is_done_inside_one_instance_is_done_to_the_module_and_so_to_every_instance() {
    let mut work = open(&levels());
    work.go(&ids(&["u_big"])).unwrap();
    assert!(work.edit(|editor| editor.set("n_any", "name", "some_set")));
    // Through the other instance it is the same module, changed.
    work.go(&ids(&["u_small"])).unwrap();
    work.edit(|editor| editor.select_signal("n_any"));
    assert_eq!(field(&work, "name").as_deref(), Some("some_set"));
    assert_eq!(work.path(), Some(&ids(&["u_small"])[..]));
    // Undone from here, it is undone there, and the way in is kept.
    assert!(work.undo());
    assert_eq!(work.path(), Some(&ids(&["u_small"])[..]));
    work.go(&ids(&["u_big"])).unwrap();
    work.edit(|editor| editor.select_signal("n_any"));
    assert_eq!(field(&work, "name").as_deref(), Some("any"));
}

#[test]
fn keys_and_a_double_click_go_in_and_out() {
    let mut work = open(&levels());
    // Where `big` is on the screen: the middle of its body.
    let spot = |work: &Workspace, x: f64, y: f64| {
        let view = work.editor().view();
        (
            (x - view.origin.0) * view.zoom,
            (y - view.origin.1) * view.zoom,
        )
    };
    let (x, y) = spot(&work, 22.0, 5.0);
    assert_eq!(work.editor().instance_at(x, y).as_deref(), Some("u_big"));
    assert!(work.double_click(x, y));
    assert_eq!(work.path(), Some(&ids(&["u_big"])[..]));
    // `U` goes up; Enter, with an instance selected, goes in.
    assert!(work.key("u", false, false));
    assert_eq!(work.current(), "levels");
    assert!(work.key("Enter", false, false), "what was left is selected");
    assert_eq!(work.path(), Some(&ids(&["u_big"])[..]));
    assert!(work.key("U", false, false));
    assert!(!work.key("u", false, false), "nowhere up from the top");

    // A double click on a block of the library, on a wire or on
    // nothing is not the project's: the editor has it, to bend a wire.
    let (x, y) = spot(&work, 32.0, 9.0);
    assert_eq!(work.editor().instance_at(x, y).as_deref(), Some("u_and"));
    assert!(!work.double_click(x, y));
    let (x, y) = spot(&work, 30.0, 4.0);
    assert!(!work.double_click(x, y), "a wire");
    let (x, y) = spot(&work, 35.0, 20.0);
    assert!(!work.double_click(x, y), "nothing");
    assert_eq!(work.current(), "levels");
    // Enter on a block says why not; with nothing selected it is not a key
    // of the project's at all.
    work.edit(|editor| editor.select("u_and"));
    assert!(work.key("Enter", false, false), "answered, with why not");
    assert_eq!(work.current(), "levels");
    assert!(work.message().unwrap().contains("nothing inside it"));
    work.edit(|editor| editor.select("w_wide"));
    assert!(!work.key("Enter", false, false));
}

/// How many probe marks are drawn on the sheet.
fn marks(work: &Workspace) -> usize {
    let items = creda_schem::draw::dump(&work.editor().items());
    items
        .lines()
        .filter(|line| line.contains(" probe "))
        .count()
}

#[test]
fn a_probe_inside_an_instance_is_the_top_modules_and_is_on_that_instance_alone() {
    let mut work = open(&levels());
    let untouched = (
        write_module(work.module("acc").unwrap()),
        write_module(work.module("step").unwrap()),
    );
    // The sum inside the step inside `big`, by the key P.
    work.go(&ids(&["u_big", "u_calc"])).unwrap();
    work.edit(|editor| editor.select_signal("n_sum"));
    assert_eq!((work.probe_field("n_sum"), marks(&work)), ("none", 0));
    assert!(work.key("p", false, false));
    assert_eq!((work.probe_field("n_sum"), marks(&work)), ("hex", 1));

    // It is kept in the top module, with the way to it. The modules it
    // is inside are as they were: it is not a probe of every instance.
    let probes = work.module("levels").unwrap().probes.clone();
    assert_eq!(probes.len(), 1);
    assert_eq!(
        (
            probes[0].of.as_str(),
            probes[0].via.clone(),
            probes[0].key()
        ),
        (
            "n_sum",
            ids(&["u_big", "u_calc"]),
            "u_big/u_calc/n_sum".to_owned()
        )
    );
    assert_eq!(
        (
            write_module(work.module("acc").unwrap()),
            write_module(work.module("step").unwrap())
        ),
        untouched
    );
    // Its row is named by the way to it.
    let rows = work.rows();
    assert_eq!(
        (rows[0].1.as_str(), rows[0].2.as_str()),
        ("u_big/u_calc/n_sum", "big.calc.sum")
    );
    // Through the other instance the same net has none, and no mark.
    work.go(&ids(&["u_small", "u_calc"])).unwrap();
    work.edit(|editor| editor.select_signal("n_sum"));
    assert_eq!((work.probe_field("n_sum"), marks(&work)), ("none", 0));
    assert_eq!(work.selected_row(), None);
    // And it may have one of its own, written another way.
    assert!(work.set_probe("n_sum", "decimal"));
    assert_eq!(work.rows().len(), 2);
    assert_eq!(work.rows()[1].2, "little.calc.sum");
    assert_eq!(work.selected_row(), Some(work.rows()[1].0.clone()));
    assert!(work.set_probe("n_sum", "signed"));
    assert_eq!(work.probe_field("n_sum"), "signed");
    assert_eq!(
        work.rows().len(),
        2,
        "written another way, not another probe"
    );
    assert!(!work.set_probe("n_sum", "octal"));
    assert_eq!(
        work.message(),
        Some("`octal` is not a way to write a probe's value")
    );
    assert!(work.key("P", false, false), "and off again by the key");
    assert_eq!((work.rows().len(), marks(&work)), (1, 0));

    // A port of an instance has the ID its module gives it, which the
    // top may have for a port of its own: `p_clk` is in both. A probe
    // on the one is not on the other.
    work.go(&ids(&["u_big"])).unwrap();
    assert!(work.set_probe("p_clk", "hex"));
    assert_eq!(work.rows()[1].2, "big.clk");
    work.go(&[]).unwrap();
    work.edit(|editor| editor.select_signal("p_clk"));
    assert_eq!(field(&work, "probe").as_deref(), Some("none"));
    assert_eq!(work.selected_row(), None);
    assert_eq!(marks(&work), 0);
    assert!(work.key("p", false, false));
    assert_eq!(work.rows().len(), 3);
    assert_eq!(
        (work.rows()[2].1.as_str(), work.rows()[2].2.as_str()),
        ("p_clk", "clk")
    );
    assert_eq!(marks(&work), 1);
    assert_eq!(
        work.module("levels").unwrap().problems(),
        Vec::<String>::new()
    );

    // Looked at as no instance, there is nothing to put a probe on.
    work.show("step").unwrap();
    assert!(!work.set_probe("n_sum", "hex"));
    assert_eq!(
        work.message(),
        Some(
            "`step` is shown as no one instance of it: go in through an instance to probe what is inside"
        )
    );
    assert_eq!(work.rows().len(), 3);
}

#[test]
fn a_probe_with_a_way_to_it_is_format_three_and_reads_back() {
    let mut work = open(&levels());
    let project = |work: &Workspace| work.project();
    assert_eq!(format_of(project(&work).modules.values()), 1);
    // One of the top's own: format 2, as it was before there were
    // levels, and written as it was.
    work.edit(|editor| editor.select_signal("p_wide"));
    assert!(work.key("p", false, false));
    assert_eq!(format_of(project(&work).modules.values()), 2);
    let file = write_module(work.module("levels").unwrap());
    let line = file.lines().find(|line| line.contains("Probe(")).unwrap();
    assert!(
        line.ends_with("of: \"p_wide\", radix: Hex),") && !file.contains("via"),
        "{line}"
    );
    assert_eq!(read_module(&file).unwrap(), *work.module("levels").unwrap());
    assert_eq!(write_module(&read_module(&file).unwrap()), file);

    // One inside: format 3, and the way to it is in the file.
    work.go(&ids(&["u_small"])).unwrap();
    assert!(work.set_probe("n_next", "binary"));
    assert_eq!(format_of(project(&work).modules.values()), 3);
    let file = write_module(work.module("levels").unwrap());
    let line = file.lines().rfind(|line| line.contains("Probe(")).unwrap();
    assert!(
        line.ends_with("of: \"n_next\", radix: Bin, via: [\"u_small\"]),"),
        "{line}"
    );
    let read = read_module(&file).unwrap();
    assert_eq!(read, *work.module("levels").unwrap());
    assert_eq!(write_module(&read), file);
    // Opened again from its files, the rows are the same, in order.
    let mut kept = work.project();
    kept.modules.insert("levels".to_owned(), read);
    assert_eq!(open(&kept).rows(), work.rows());
    assert_eq!(
        work.rows()
            .iter()
            .map(|row| row.2.as_str())
            .collect::<Vec<_>>(),
        ["wide", "little.next"]
    );
    // Taken off, it is format 2 again.
    assert!(work.set_probe("n_next", "none"));
    assert_eq!(format_of(project(&work).modules.values()), 2);
}

#[test]
fn a_row_shows_its_signal_where_it_is_and_a_signal_marks_its_row() {
    let mut work = open(&levels());
    work.go(&ids(&["u_big", "u_calc"])).unwrap();
    assert!(work.set_probe("n_sum", "hex"));
    work.go(&ids(&["u_small"])).unwrap();
    assert!(work.set_probe("p_q", "hex"));
    work.go(&[]).unwrap();
    work.edit(|editor| editor.select_signal("p_both"));
    assert!(work.key("p", false, false));
    let rows = work.rows();
    assert_eq!(
        rows.iter().map(|row| row.2.as_str()).collect::<Vec<_>>(),
        ["big.calc.sum", "little.q", "both"]
    );

    // A row pressed: the sheet goes to where its signal is, and every
    // wire of it is selected there.
    work.select_row(&rows[0].1).unwrap();
    assert_eq!(
        (work.current(), work.path()),
        ("step", Some(&ids(&["u_big", "u_calc"])[..]))
    );
    assert_eq!(work.editor().selection().collect::<Vec<_>>(), ["w_sum"]);
    assert_eq!(work.selected_row(), Some(rows[0].0.clone()));
    work.select_row(&rows[1].1).unwrap();
    assert_eq!(
        (work.current(), work.path()),
        ("acc", Some(&ids(&["u_small"])[..]))
    );
    assert_eq!(work.selected_row(), Some(rows[1].0.clone()));
    let selected: Vec<&str> = work.editor().selection().collect();
    assert!(
        selected.contains(&"p_q") && selected.contains(&"w_qfb"),
        "{selected:?}"
    );
    work.select_row(&rows[2].1).unwrap();
    assert_eq!((work.current(), work.path()), ("levels", Some(&[][..])));
    assert_eq!(work.selected_row(), Some(rows[2].0.clone()));
    // Already there, the sheet does not move.
    work.select_row(&rows[2].1).unwrap();
    assert_eq!(work.current(), "levels");
    // The same net through the other instance is another signal, and
    // marks no row.
    work.go(&ids(&["u_big"])).unwrap();
    work.edit(|editor| editor.select_signal("p_q"));
    assert_eq!(work.selected_row(), None);
    assert_eq!(
        work.select_row("u_gone/n_sum").unwrap_err(),
        "there is no such instance"
    );
}

#[test]
fn a_probe_goes_with_what_it_is_on_and_comes_back_with_it() {
    let mut work = open(&levels());
    work.go(&ids(&["u_big", "u_calc"])).unwrap();
    assert!(work.set_probe("n_sum", "hex"));
    work.go(&ids(&["u_small", "u_calc"])).unwrap();
    assert!(work.set_probe("n_diff", "hex"));
    work.go(&ids(&["u_small"])).unwrap();
    assert!(work.set_probe("n_any", "hex"));
    let names =
        |work: &Workspace| -> Vec<String> { work.rows().into_iter().map(|row| row.2).collect() };
    let all = ["big.calc.sum", "little.calc.diff", "little.any"];
    assert_eq!(names(&work), all);
    let before = work.project();

    // The step inside `acc` deleted, which is inside both: the probes
    // on what was in it go, in the same step, though they are kept in
    // another module.
    let delete = |work: &mut Workspace, id: &str| {
        work.edit(|editor| {
            editor.select(id);
            editor.key("Delete", false, false)
        })
    };
    assert!(delete(&mut work, "u_calc"));
    assert_eq!(names(&work), ["little.any"]);
    assert!(work.undo(), "one undo");
    assert_eq!(names(&work), all);
    assert_eq!(work.project(), before);
    assert!(work.redo());
    assert_eq!(names(&work), ["little.any"]);
    assert!(work.undo());

    // An instance deleted at the top takes the probes inside it.
    work.go(&[]).unwrap();
    assert!(delete(&mut work, "u_small"));
    assert_eq!(names(&work), ["big.calc.sum"]);
    assert!(work.undo());
    assert_eq!(work.project(), before);

    // A net that is probed from above is deleted inside: wire first,
    // then what is on it. The probe goes when the net does.
    work.go(&ids(&["u_small", "u_calc"])).unwrap();
    assert!(delete(&mut work, "u_minus"));
    assert_eq!(names(&work), all, "the net is still there, on nothing");
    assert!(delete(&mut work, "w_diff"));
    let diff_there = |work: &Workspace| {
        work.module("step")
            .unwrap()
            .nets
            .iter()
            .any(|net| net.id == "n_diff")
    };
    if diff_there(&work) {
        assert_eq!(names(&work), all);
    } else {
        assert_eq!(names(&work), ["big.calc.sum", "little.any"]);
    }
    while work.undo() {}
    assert_eq!(work.project(), levels());
    assert_eq!(names(&work), [] as [&str; 0]);
}

#[test]
fn the_commands_hold_a_probe_with_a_way_to_what_it_is_on() {
    use creda_schem::Command;
    use creda_schem::model::{Net, Probe, Radix};
    let mut top = levels().modules["levels"].clone();
    let probe = |id: &str, via: &[&str], of: &str| Probe {
        id: id.into(),
        names: None,
        of: of.into(),
        radix: Radix::Hex,
        via: ids(via),
    };
    let add = |probe: Probe| Command::AddProbe { index: 0, probe };
    // The way must start at an instance that is there. What is at the
    // end of it is another module's, and not this one's to check.
    assert_eq!(
        top.apply(&add(probe("b_a", &["u_gone"], "n_next")))
            .unwrap_err(),
        "there is no instance `u_gone`"
    );
    top.apply(&add(probe("b_a", &["u_big"], "n_spare")))
        .unwrap();
    // A net of the top's own with the ID of what is probed inside is
    // not probed by it: it comes and goes as any net.
    let spare = Net {
        id: "n_spare".into(),
        name: "spare".into(),
        width: creda_schem::Expr::Int(1),
        note: String::new(),
    };
    top.apply(&Command::AddNet { net: spare }).unwrap();
    top.apply(&Command::RemoveNet {
        id: "n_spare".into(),
    })
    .unwrap();
    // The instance on the way does not go while the probe is there.
    for pin in ["clk", "d", "q", "rst", "sub", "zero"] {
        let off = Command::Disconnect {
            instance: "u_big".into(),
            pin: pin.into(),
        };
        top.apply(&off).unwrap();
    }
    let lift = Command::SetPlace {
        of: "u_big".into(),
        place: None,
    };
    top.apply(&lift).unwrap();
    let remove = Command::RemoveInstance { id: "u_big".into() };
    assert_eq!(
        top.apply(&remove).unwrap_err(),
        "instance `u_big` still has probes inside it"
    );
    top.apply(&Command::RemoveProbe { id: "b_a".into() })
        .unwrap();
    top.apply(&remove).unwrap();
}

#[test]
fn copied_in_one_module_and_pasted_in_another() {
    let mut work = open(&levels());
    assert!(!work.can_paste());
    assert!(work.key("v", true, false));
    assert_eq!(work.message(), Some("nothing has been copied"));
    work.edit(|editor| editor.select("u_and"));
    assert!(work.key("c", true, false));
    assert_eq!(work.message(), Some("copied 1 thing"));
    assert!(work.can_paste());
    work.enter("u_big").unwrap();
    let before = work.editor().module().instances.len();
    assert!(work.key("v", true, false));
    let module = work.editor().module();
    assert_eq!(module.instances.len(), before + 1);
    assert!(module.instances.iter().any(|instance| instance.of == "and"));
    // One undo takes it back.
    work.undo();
    assert_eq!(work.editor().module().instances.len(), before);
}

#[test]
fn cut_takes_it_away_and_pastes_it_back() {
    let mut work = open(&levels());
    let before = work.editor().module().instances.len();
    work.edit(|editor| editor.select("u_and"));
    assert!(work.key("x", true, false));
    assert_eq!(work.message(), Some("cut 1 thing"));
    assert!(work.can_paste());
    let module = work.editor().module();
    assert_eq!(module.instances.len(), before - 1);
    assert!(
        !module
            .instances
            .iter()
            .any(|instance| instance.id == "u_and")
    );
    // Pasted, it is back.
    assert!(work.key("v", true, false));
    assert_eq!(work.editor().module().instances.len(), before);
    // One undo for the paste, and one for the cut: as it was.
    work.undo();
    work.undo();
    let module = work.editor().module();
    assert_eq!(module.instances.len(), before);
    assert!(
        module
            .instances
            .iter()
            .any(|instance| instance.id == "u_and")
    );
    // With nothing selected nothing goes.
    work.key("Escape", false, false);
    assert!(work.key("x", true, false));
    assert_eq!(work.editor().module().instances.len(), before);
}

#[test]
fn what_dumpvars_names_is_probed_in_place_of_what_was() {
    let mut work = open(&levels());
    let names = |work: &Workspace| work.rows().into_iter().map(|row| row.2).collect::<Vec<_>>();
    // One by hand first.
    work.go(&ids(&["u_big"])).unwrap();
    assert!(work.set_probe("p_q", "decimal"));
    assert_eq!(names(&work), ["big.q"]);
    // The top alone: its ports, then its nets.
    assert_eq!(work.probe_dumps(&[(1, String::new())], 200), Ok((10, 0)));
    assert_eq!(
        names(&work),
        [
            "clk", "rst", "d", "sub", "wide", "narrow", "both", "low", "zero4", "zero8"
        ]
    );
    // Undone in one: the one by hand back.
    assert!(work.undo());
    assert_eq!(names(&work), ["big.q"]);
    // Every level: the top, each `acc` (6 ports, 2 nets) and the `step`
    // in each (4 and 2); two down, the steps left out.
    assert_eq!(work.probe_dumps(&[(0, String::new())], 200), Ok((38, 0)));
    assert_eq!(work.probe_dumps(&[(2, String::new())], 200), Ok((26, 0)));
    // From one instance down, by the names on the way; one net by its way;
    // twice named, once probed.
    assert_eq!(
        work.probe_dumps(
            &[
                (1, "big".into()),
                (0, "big.calc.sum".into()),
                (0, "big.calc.sum".into())
            ],
            200
        ),
        Ok((9, 0))
    );
    assert_eq!(
        names(&work),
        [
            "big.clk",
            "big.rst",
            "big.d",
            "big.sub",
            "big.q",
            "big.zero",
            "big.any",
            "big.next",
            "big.calc.sum"
        ]
    );
    // At most so many.
    assert_eq!(work.probe_dumps(&[(0, String::new())], 30), Ok((30, 8)));
    // A place the design has not.
    assert_eq!(
        work.probe_dumps(&[(0, "big.nothing".into())], 200),
        Err("the design has no `big.nothing` to probe".to_owned())
    );
}
