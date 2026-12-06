//! Gestures: what the pointer and keys do, played without a browser.
//!
//! Unless a test says otherwise the view has the sheet's origin at the
//! top left and 16 pixels to a grid unit, so a sheet point is at 16
//! times its coordinates on screen.

use std::collections::BTreeMap;

use creda_schem::Command;
use creda_schem::draw::{Item, Style};
use creda_schem::editor::{Button, Editor, Tool};
use creda_schem::file::{read_module, write_module};
use creda_schem::geometry::{dangling_ends, disagreements, unrouted};
use creda_schem::model::{Instance, Module, Place, Wire};
use creda_schem::symbol::LibrarySymbols;
use creda_schem::view::View;
use creda_schem::{Document, Expr};

const COUNTER: &str = include_str!("../../../tests/projects/counter/modules/counter.ron");

fn editor_of(module: Module, zoom: f64, origin: (f64, f64)) -> Editor {
    let mut editor = Editor::new(module, 1280.0, 720.0, 1).unwrap();
    *editor.view_mut() = View {
        origin,
        zoom,
        size: (1280.0, 720.0),
    };
    editor
}

fn counter() -> Editor {
    editor_of(read_module(COUNTER).unwrap(), 16.0, (0.0, 0.0))
}

/// The screen point of a sheet point, in the usual view.
fn at(x: f64, y: f64) -> (f64, f64) {
    (x * 16.0, y * 16.0)
}

fn click(editor: &mut Editor, (x, y): (f64, f64)) {
    editor.pointer_down(x, y, Button::Left, false);
    editor.pointer_up(x, y);
}

fn drag(editor: &mut Editor, from: (f64, f64), to: (f64, f64)) {
    editor.pointer_down(from.0, from.1, Button::Left, false);
    // In steps, as a hand does.
    for step in 1..=4 {
        let part = f64::from(step) / 4.0;
        editor.pointer_move(
            from.0 + (to.0 - from.0) * part,
            from.1 + (to.1 - from.1) * part,
        );
    }
    editor.pointer_up(to.0, to.1);
}

fn selection(editor: &Editor) -> Vec<&str> {
    editor.selection().collect()
}

fn place_of(editor: &Editor, id: &str) -> Option<(i32, i32, u16)> {
    let places = &editor.module().geometry.places;
    places
        .iter()
        .find(|place| place.of == id)
        .map(|place| (place.x, place.y, place.rot))
}

fn instance<'a>(editor: &'a Editor, id: &str) -> &'a Instance {
    editor
        .module()
        .instances
        .iter()
        .find(|instance| instance.id == id)
        .unwrap()
}

fn count(items: &[Item], wanted: Style) -> usize {
    let style = |item: &Item| match item {
        Item::Grid { .. } => Style::Grid,
        Item::Line { style, .. }
        | Item::Rect { style, .. }
        | Item::Text { style, .. }
        | Item::Marker { style, .. }
        | Item::Circle { style, .. } => *style,
    };
    items.iter().filter(|item| style(item) == wanted).count()
}

#[test]
fn a_picture_of_the_module() {
    let mut editor = counter();
    // Selected, zoomed and moved away: the picture is the same, all of
    // the module, with nothing of the editing in it.
    let (items, (width, height)) = editor.picture(16.0).unwrap();
    click(&mut editor, at(35.0, 8.0));
    editor.wheel(100.0, 100.0, 3.0);
    assert_eq!(
        editor.picture(16.0).unwrap(),
        (items.clone(), (width, height))
    );
    assert_eq!(
        count(&items, Style::Selected) + count(&items, Style::Hover),
        0
    );
    assert!(!items.iter().any(|item| matches!(item, Item::Grid { .. })));
    // Everything in it, inside it; and as many wires as the sheet draws.
    let inside = |(x, y): (f64, f64)| (0.0..=width).contains(&x) && (0.0..=height).contains(&y);
    for item in &items {
        match item {
            Item::Line { from, to, .. } => assert!(inside(*from) && inside(*to), "{item:?}"),
            Item::Rect {
                x,
                y,
                width: w,
                height: h,
                ..
            } => {
                assert!(inside((*x, *y)) && inside((x + w, y + h)), "{item:?}")
            }
            _ => {}
        }
    }
    let wires = |items: &[Item]| count(items, Style::Wire) + count(items, Style::Bus);
    editor.fit();
    assert_eq!(wires(&items), wires(&editor.items()));
    // Twice the zoom, twice the size.
    let (_, twice) = editor.picture(32.0).unwrap();
    assert!((twice.0 - 2.0 * width).abs() <= 1.0 && (twice.1 - 2.0 * height).abs() <= 1.0);
}

#[test]
fn a_wire_selected_says_what_its_net_is_connected_to() {
    let mut editor = counter();
    let links = |editor: &Editor| -> Vec<(&'static str, String)> {
        let properties = editor.properties();
        (properties.links.iter())
            .map(|link| (link.role.name(), link.text.clone()))
            .collect()
    };
    let pair = |role: &'static str, text: &str| (role, text.to_owned());
    // A wire of q: the register drives it; the output, the wrap test and
    // the adder take it. Three wires draw it.
    click(&mut editor, at(28.0, 12.0));
    assert_eq!(selection(&editor), ["w_qall"]);
    assert_eq!(
        links(&editor),
        [
            pair("drives", "count.Q"),
            pair("takes", "output q"),
            pair("takes", "all_ones.A"),
            pair("takes", "inc.A"),
        ]
    );
    assert_eq!(editor.properties().wires, 3);
    // An input drives what it is on, seen from inside.
    click(&mut editor, at(10.0, 10.0));
    assert_eq!(
        links(&editor),
        [pair("drives", "input clk"), pair("takes", "count.CLK")]
    );
    // A net of no port.
    click(&mut editor, at(10.0, 8.0));
    assert_eq!(
        links(&editor),
        [pair("drives", "step.Y"), pair("takes", "inc.B")]
    );
    assert_eq!(editor.properties().wires, 1);
    // A link followed selects the instance; an instance has no links.
    editor.go_to("u_inc");
    assert_eq!(selection(&editor), ["u_inc"]);
    assert_eq!(links(&editor), []);
}

#[test]
fn a_wire_selected_lights_its_whole_net() {
    let mut editor = counter();
    // p_q is three wires: to the output, to the wrap test and back to the
    // adder. Picking one lights the other two, segment by segment.
    click(&mut editor, at(35.0, 8.0));
    assert_eq!(selection(&editor), ["w_q"]);
    // Drawn as it is: the net looks as one thing.
    assert_eq!(
        count(&editor.items(), Style::Selected),
        3 + 6 + 4,
        "its segment and two points; w_qall's two segments, w_qfb's four, and both their ends"
    );
    assert_eq!(count(&editor.items(), Style::Hover), 0);
    // A net of one wire lights nothing more; nor does an instance.
    click(&mut editor, at(10.0, 10.0));
    assert_eq!(selection(&editor), ["w_clk"]);
    assert_eq!(count(&editor.items(), Style::Hover), 0);
    click(&mut editor, at(24.0, 9.5));
    assert_eq!(count(&editor.items(), Style::Hover), 0);
}

#[test]
fn a_port_selected_lights_its_whole_net() {
    // alu_demo's LFSR: its output q is six wires, one back to each slice
    // that reads it and one to the port.
    const LFSR: &str = include_str!("../../../tests/projects/alu_demo/modules/lfsr.ron");
    let mut editor = editor_of(read_module(LFSR).unwrap(), 16.0, (0.0, 0.0));
    // A wire of it lights the other five as it is drawn itself, with a
    // dot at each of their ends: its segment and two points, then five
    // segments and two ends for each of the five.
    click(&mut editor, at(72.0, 3.0));
    assert_eq!(selection(&editor), ["w_q6"]);
    assert_eq!(count(&editor.items(), Style::Selected), 3 + 25 + 10);
    // The port itself lights all six: its outline, their segments, their
    // ends.
    click(&mut editor, at(74.5, 3.0));
    assert_eq!(selection(&editor), ["p_q"]);
    assert_eq!(count(&editor.items(), Style::Selected), 1 + 26 + 12);
}

#[test]
fn a_press_selects() {
    let mut editor = counter();
    // On the body of the register.
    click(&mut editor, at(24.0, 9.5));
    assert_eq!(selection(&editor), ["u_reg"]);
    assert_eq!(count(&editor.items(), Style::Selected), 1);
    // Another press selects that instead.
    click(&mut editor, at(14.0, 7.5));
    assert_eq!(selection(&editor), ["u_inc"]);

    // A wire is picked from within 6 pixels of it, not from 10.
    click(&mut editor, (at(10.0, 10.0).0, at(10.0, 10.0).1 + 5.0));
    assert_eq!(selection(&editor), ["w_clk"]);
    assert_eq!(
        count(&editor.items(), Style::Selected),
        7,
        "its three segments and four points"
    );
    click(&mut editor, (at(10.0, 10.0).0, at(10.0, 10.0).1 + 10.0));
    assert_eq!(selection(&editor), [] as [&str; 0]);

    // With shift a press adds, and a second takes away.
    click(&mut editor, at(24.0, 9.5));
    editor.pointer_down(at(14.0, 7.5).0, at(14.0, 7.5).1, Button::Left, true);
    editor.pointer_up(at(14.0, 7.5).0, at(14.0, 7.5).1);
    assert_eq!(selection(&editor), ["u_inc", "u_reg"]);
    editor.pointer_down(at(24.0, 9.5).0, at(24.0, 9.5).1, Button::Left, true);
    assert_eq!(selection(&editor), ["u_inc"]);
    // A port, by its line and name.
    click(&mut editor, at(1.2, 10.0));
    assert_eq!(selection(&editor), ["p_clk"]);
    // A press on nothing selects nothing, and Escape does too.
    click(&mut editor, at(30.0, 30.0));
    assert_eq!(selection(&editor), [] as [&str; 0]);
    click(&mut editor, at(24.0, 9.5));
    assert!(editor.key("Escape", false, false));
    assert_eq!(selection(&editor), [] as [&str; 0]);
}

#[test]
fn a_drag_moves_what_is_selected() {
    let mut editor = counter();
    let start = write_module(editor.module());
    // The register, two units right and one down.
    let (from, to) = (at(24.0, 9.5), at(26.0, 10.5));
    editor.pointer_down(from.0, from.1, Button::Left, false);
    editor.pointer_move(from.0 + 2.0, from.1);
    assert_eq!(count(&editor.items(), Style::Preview), 0, "not yet a drag");
    editor.pointer_move(to.0 - 3.0, to.1 + 2.0);
    let outlines = |editor: &Editor| {
        editor
            .items()
            .iter()
            .filter(|item| {
                matches!(
                    item,
                    Item::Rect {
                        style: Style::Preview,
                        ..
                    }
                )
            })
            .count()
    };
    assert_eq!(outlines(&editor), 1, "where it would go");
    assert!(
        count(&editor.items(), Style::Preview) > 1,
        "and where its wires would"
    );
    assert_eq!(
        place_of(&editor, "u_reg"),
        Some((22, 7, 0)),
        "nothing moves until the button comes up"
    );
    editor.pointer_up(to.0 - 3.0, to.1 + 2.0);
    assert_eq!(
        place_of(&editor, "u_reg"),
        Some((24, 8, 0)),
        "to the nearest grid point"
    );
    assert_eq!(selection(&editor), ["u_reg"]);
    // One step back.
    assert!(editor.key("z", true, false));
    assert_eq!(write_module(editor.module()), start);
    assert!(editor.key("z", true, true));
    assert_eq!(place_of(&editor, "u_reg"), Some((24, 8, 0)));
    editor.key("y", true, false);
    editor.undo();

    // A move that would put a pin on the end of a wire of another net is
    // refused: `step` onto the adder's input.
    drag(&mut editor, at(6.0, 8.2), at(10.0, 7.2));
    assert_eq!(
        editor.message(),
        Some("a wire of `q` reaches step.Y at (12, 7), which is connected to `one`")
    );
    assert_eq!(write_module(editor.module()), start);
    // The next press clears the message.
    click(&mut editor, at(30.0, 30.0));
    assert_eq!(editor.message(), None);

    // Several things move together, wires too.
    click(&mut editor, at(6.0, 8.2));
    editor.pointer_down(at(10.0, 8.0).0, at(10.0, 8.0).1, Button::Left, true);
    editor.pointer_up(at(10.0, 8.0).0, at(10.0, 8.0).1);
    assert_eq!(selection(&editor), ["u_one", "w_one"]);
    drag(&mut editor, at(6.0, 8.2), at(6.0, 11.2));
    assert_eq!(editor.message(), None);
    assert_eq!(place_of(&editor, "u_one"), Some((4, 10, 0)));
    let wire = editor
        .module()
        .geometry
        .wires
        .iter()
        .find(|wire| wire.id == "w_one")
        .unwrap();
    assert_eq!(wire.path, [(8, 11), (12, 11)]);
}

#[test]
fn keys_turn_and_delete() {
    let mut editor = counter();
    let start = write_module(editor.module());
    click(&mut editor, at(32.0, 16.0));
    assert_eq!(selection(&editor), ["u_all"]);
    // It turns about its middle, and each turn is a step.
    assert!(editor.key("r", false, false));
    assert_eq!(place_of(&editor, "u_all"), Some((33, 14, 90)));
    editor.key("r", false, false);
    assert_eq!(place_of(&editor, "u_all"), Some((34, 17, 180)));
    while editor.undo() {}
    // Four turns bring a thing round to where it was.
    editor.set_tool(Tool::Place("mux2".into()));
    click(&mut editor, at(40.0, 25.0));
    editor.set_tool(Tool::Select);
    click(&mut editor, at(40.0, 26.0));
    let new = selection(&editor)[0].to_owned();
    let mut seen = vec![place_of(&editor, &new).unwrap()];
    for _ in 0..4 {
        editor.key("r", false, false);
        assert_eq!(editor.message(), None);
        seen.push(place_of(&editor, &new).unwrap());
    }
    assert_eq!(
        seen,
        [
            (38, 24, 0),
            (42, 24, 90),
            (42, 28, 180),
            (38, 28, 270),
            (38, 24, 0)
        ]
    );
    while editor.undo() {}
    assert_eq!(write_module(editor.module()), start);

    // An instance goes with its connections. Its net and wires stay.
    click(&mut editor, at(6.0, 8.2));
    assert!(editor.key("Delete", false, false));
    assert_eq!(editor.message(), None);
    assert!(
        editor
            .module()
            .instances
            .iter()
            .all(|instance| instance.id != "u_one")
    );
    assert_eq!(place_of(&editor, "u_one"), None);
    assert!(editor.module().nets.iter().any(|net| net.id == "n_one"));
    assert_eq!(dangling_ends(editor.module(), &LibrarySymbols).len(), 1);
    assert_eq!(selection(&editor), [] as [&str; 0]);
    // And comes back whole in one step.
    editor.undo();
    assert_eq!(instance(&editor, "u_one").conn["Y"], "n_one");

    // A wire.
    click(&mut editor, at(10.0, 8.0));
    editor.key("Backspace", false, false);
    assert!(
        editor
            .module()
            .geometry
            .wires
            .iter()
            .all(|wire| wire.id != "w_one")
    );
    editor.undo();

    // A port that is still connected cannot be deleted.
    click(&mut editor, at(1.2, 10.0));
    editor.key("Delete", false, false);
    assert_eq!(
        editor.message(),
        Some("`p_clk` is still connected to instance `count`")
    );
    while editor.undo() {}
    assert_eq!(write_module(editor.module()), start);
}

#[test]
fn the_place_tool_puts_down_instances() {
    let mut editor = counter();
    editor.set_tool(Tool::Place("add".into()));
    editor.pointer_move(at(30.0, 20.0).0, at(30.0, 20.0).1);
    // Where it would go is shown: an outline and its five pins.
    let items = editor.items();
    assert_eq!(count(&items, Style::Preview), 6);
    assert!(items.contains(&Item::Rect {
        x: 28.0 * 16.0,
        y: 19.0 * 16.0,
        width: 64.0,
        height: 64.0,
        style: Style::Preview
    }));
    // Off the sheet, as when it is dragged from the palette, it is not
    // shown until the pointer is back on it.
    editor.pointer_away();
    assert_eq!(count(&editor.items(), Style::Preview), 0);
    editor.set_tool(Tool::Port(creda_schem::model::Dir::In));
    assert_eq!(count(&editor.items(), Style::Preview), 0);
    editor.pointer_move(at(30.0, 20.0).0, at(30.0, 20.0).1);
    assert_eq!(count(&editor.items(), Style::Preview), 1, "a port's mark");
    editor.set_tool(Tool::Place("add".into()));
    assert_eq!(count(&editor.items(), Style::Preview), 6);

    click(&mut editor, at(30.2, 19.9));
    let placed: Vec<&Instance> = editor
        .module()
        .instances
        .iter()
        .filter(|instance| instance.of == "add")
        .collect();
    let new = placed
        .iter()
        .find(|instance| instance.name == "add_0")
        .expect("named after its block");
    assert_eq!(
        place_of(&editor, &new.id),
        Some((28, 19, 0)),
        "the pointer on its first pin row"
    );
    assert!(new.conn.is_empty());
    // What was put down is selected, to be moved or have its properties
    // set, and the tool is given up.
    let id = new.id.clone();
    assert_eq!(editor.tool(), &Tool::Select);
    assert_eq!(selection(&editor), [id.as_str()]);
    editor.undo();

    // With shift held the tool stays, for another, and nothing is
    // selected.
    editor.set_tool(Tool::Place("add".into()));
    editor.pointer_down(at(30.2, 19.9).0, at(30.2, 19.9).1, Button::Left, true);
    editor.pointer_up(at(30.2, 19.9).0, at(30.2, 19.9).1);
    assert_eq!(
        editor.tool(),
        &Tool::Place("add".into()),
        "ready for another"
    );
    assert!(selection(&editor).is_empty());

    // The right button, pressed and let go where it is, gives up the
    // tool and puts nothing down. Dragged, it moves the sheet and the
    // tool stays.
    let before = editor.module().instances.len();
    let origin = editor.view().origin;
    editor.pointer_down(500.0, 300.0, Button::Right, false);
    editor.pointer_move(540.0, 300.0);
    editor.pointer_up(540.0, 300.0);
    assert_eq!(editor.tool(), &Tool::Place("add".into()), "a drag");
    assert_eq!(editor.view().origin, (origin.0 - 2.5, origin.1));
    editor.pointer_down(540.0, 300.0, Button::Right, false);
    editor.pointer_move(500.0, 300.0);
    editor.pointer_up(500.0, 300.0);
    editor.pointer_down(500.0, 300.0, Button::Right, false);
    editor.pointer_up(501.0, 300.0);
    assert_eq!(editor.tool(), &Tool::Select, "a press");
    assert_eq!(editor.module().instances.len(), before);
    // Under the select tool it asks for a menu, once, for what is under
    // it: that alone is selected, unless it is already; on nothing,
    // nothing is. Dragged, it asks for none.
    click(&mut editor, at(24.0, 9.5));
    assert_eq!(editor.take_menu(), None);
    let (x, y) = at(24.0, 9.5);
    editor.pointer_down(x, y, Button::Right, false);
    editor.pointer_up(x, y);
    assert_eq!(selection(&editor), ["u_reg"]);
    assert_eq!(editor.take_menu(), Some((x, y)));
    assert_eq!(editor.take_menu(), None, "once");
    assert!(editor.turnable());
    editor.pointer_down(500.0, 300.0, Button::Right, false);
    editor.pointer_up(500.0, 300.0);
    assert_eq!(selection(&editor), Vec::<&str>::new());
    assert!(!editor.turnable());
    assert_eq!(editor.take_menu(), Some((500.0, 300.0)));
    editor.pointer_down(500.0, 300.0, Button::Right, false);
    editor.pointer_move(540.0, 300.0);
    editor.pointer_up(540.0, 300.0);
    assert_eq!(editor.take_menu(), None, "a drag");
    editor.pointer_down(540.0, 300.0, Button::Right, false);
    editor.pointer_move(500.0, 300.0);
    editor.pointer_up(500.0, 300.0);
    click(&mut editor, at(24.0, 9.5));
    // It gives up a wire in hand, and then the wire tool.
    editor.set_tool(Tool::Wire);
    click(&mut editor, at(8.0, 8.0));
    assert!(editor.status().wiring);
    editor.pointer_down(500.0, 300.0, Button::Right, false);
    editor.pointer_up(500.0, 300.0);
    assert!(!editor.status().wiring);
    assert_eq!(editor.tool(), &Tool::Wire);
    editor.pointer_down(500.0, 300.0, Button::Right, false);
    editor.pointer_up(500.0, 300.0);
    assert_eq!(editor.tool(), &Tool::Select);
    assert_eq!(editor.module().geometry.wires.len(), 9);

    // Turned before it is put down.
    editor.set_tool(Tool::Place("add".into()));
    editor.key("r", false, false);
    click(&mut editor, at(40.0, 25.0));
    let second = editor
        .module()
        .instances
        .iter()
        .find(|instance| instance.name == "add_1")
        .unwrap();
    assert_eq!(place_of(&editor, &second.id.clone()), Some((41, 23, 90)));
    // Each is one step.
    editor.undo();
    assert_eq!(editor.module().instances.len(), 5);

    // Where its pin would land on the end of a wire, it is refused.
    editor.set_tool(Tool::Place("not".into()));
    click(&mut editor, at(24.0, 8.0));
    assert_eq!(
        editor.message(),
        Some("a wire of `clk` reaches not_0.A at (22, 8), which is not connected")
    );
    assert_eq!(editor.module().instances.len(), 5);

    editor.key("Escape", false, false);
    assert_eq!(editor.tool(), &Tool::Select);
    editor.set_tool(Tool::Place("no_such".into()));
    click(&mut editor, at(40.0, 20.0));
    assert_eq!(editor.message(), Some("there is no block `no_such`"));
}

/// The counter with two inverters put down, `a` with its pins at (28, 3)
/// and (32, 3), `b` at (38, 3) and (42, 3).
fn with_inverters() -> Editor {
    let mut editor = counter();
    editor.set_tool(Tool::Place("not".into()));
    editor.pointer_down(at(30.0, 3.0).0, at(30.0, 3.0).1, Button::Left, true);
    editor.pointer_up(at(30.0, 3.0).0, at(30.0, 3.0).1);
    click(&mut editor, at(40.0, 3.0));
    editor.set_tool(Tool::Wire);
    editor
}

fn named<'a>(editor: &'a Editor, name: &str) -> &'a Instance {
    editor
        .module()
        .instances
        .iter()
        .find(|instance| instance.name == name)
        .unwrap()
}

#[test]
fn a_wire_connects_what_it_joins() {
    let mut editor = with_inverters();
    let wires = editor.module().geometry.wires.len();

    // From an open pin to a wire: the pin joins the wire's net.
    editor.pointer_move(at(28.3, 3.2).0, at(28.3, 3.2).1);
    assert_eq!(editor.status().hover.as_deref(), Some("not_0.A"));
    assert_eq!(count(&editor.items(), Style::Hover), 1);
    click(&mut editor, at(28.3, 3.2));
    assert!(editor.status().wiring);
    // What it would be is shown as the pointer moves: the longer way
    // first.
    editor.pointer_move(at(20.0, 3.9).0, at(20.0, 3.9).1);
    let preview: Vec<Item> = editor
        .items()
        .into_iter()
        .filter(|item| {
            matches!(
                item,
                Item::Line {
                    style: Style::Preview,
                    ..
                }
            )
        })
        .collect();
    assert_eq!(
        preview,
        [
            Item::Line {
                from: at(28.0, 3.0),
                to: at(20.0, 3.0),
                style: Style::Preview
            },
            Item::Line {
                from: at(20.0, 3.0),
                to: at(20.0, 4.0),
                style: Style::Preview
            }
        ]
    );
    click(&mut editor, at(20.0, 3.9));
    assert!(!editor.status().wiring);
    assert_eq!(editor.message(), None);
    assert_eq!(named(&editor, "not_0").conn["A"], "p_q");
    let wire = editor
        .module()
        .geometry
        .wires
        .iter()
        .find(|wire| wire.path[0] == (28, 3))
        .unwrap();
    assert_eq!(
        (wire.net.as_str(), &wire.path[..]),
        ("p_q", &[(28, 3), (20, 3), (20, 4)][..])
    );
    assert_eq!(unrouted(editor.module(), &LibrarySymbols), []);
    // Where it meets the wire there is a junction.
    assert!(editor.items().contains(&Item::Marker {
        at: at(20.0, 4.0),
        radius: 2.4,
        style: Style::Junction
    }));

    // Between two open pins, by way of two corners: a new net, as wide
    // as the pins.
    click(&mut editor, at(32.0, 3.0));
    click(&mut editor, at(35.0, 1.0));
    assert!(editor.status().wiring, "a press in the open is a corner");
    click(&mut editor, at(38.0, 3.0));
    let net = editor
        .module()
        .nets
        .iter()
        .find(|net| net.name == "n1")
        .expect("a new net");
    assert_eq!(net.width, Expr::Int(1));
    assert_eq!(
        (
            &named(&editor, "not_0").conn["Y"],
            &named(&editor, "not_1").conn["A"]
        ),
        (&net.id, &net.id)
    );
    let wire = editor
        .module()
        .geometry
        .wires
        .iter()
        .find(|wire| wire.net == net.id)
        .unwrap();
    assert_eq!(wire.path, [(32, 3), (35, 3), (35, 1), (38, 1), (38, 3)]);
    assert_eq!(editor.module().geometry.wires.len(), wires + 2);

    // Each wire is one step, connections and all.
    editor.undo();
    assert!(
        !named(&editor, "not_0").conn.contains_key("Y")
            && editor.module().nets.iter().all(|net| net.name != "n1")
    );
    editor.undo();
    assert!(named(&editor, "not_0").conn.is_empty());
    assert_eq!(
        disagreements(editor.module(), &LibrarySymbols),
        Vec::<String>::new()
    );
}

#[test]
fn a_wire_between_two_nets_makes_them_one() {
    let mut editor = with_inverters();
    // A loose wire from each inverter: two new nets.
    drag(&mut editor, at(32.0, 3.0), at(34.0, 3.0));
    drag(&mut editor, at(38.0, 3.0), at(36.0, 3.0));
    let (first, second) = (
        named(&editor, "not_0").conn["Y"].clone(),
        named(&editor, "not_1").conn["A"].clone(),
    );
    assert_ne!(first, second);
    assert_eq!(editor.module().nets.len(), 4);
    // A wire from the end of one to the end of the other.
    click(&mut editor, at(34.0, 3.0));
    click(&mut editor, at(36.0, 3.0));
    assert_eq!(editor.message(), None);
    assert!(!editor.status().wiring);
    let module = editor.module();
    assert_eq!(module.nets.len(), 3, "the second was absorbed");
    assert_eq!(named(&editor, "not_1").conn["A"], first);
    assert!(module.geometry.wires.iter().all(|wire| wire.net != second));
    assert_eq!(dangling_ends(module, &LibrarySymbols), []);
    assert_eq!(unrouted(module, &LibrarySymbols), []);
    editor.undo();
    assert_eq!(named(&editor, "not_1").conn["A"], second);
    editor.redo();

    // A net joined to a port becomes the port: down onto the wire of `q`.
    click(&mut editor, at(35.0, 3.0));
    click(&mut editor, at(35.0, 8.0));
    assert_eq!(editor.message(), None);
    assert_eq!(
        (
            named(&editor, "not_0").conn["Y"].as_str(),
            named(&editor, "not_1").conn["A"].as_str()
        ),
        ("p_q", "p_q")
    );
    assert_eq!(editor.module().nets.len(), 2);
    editor.undo();

    // Two ports cannot be joined. The wire stays in hand for another
    // try, and Escape gives it up.
    let before = write_module(editor.module());
    click(&mut editor, at(5.0, 10.0));
    click(&mut editor, at(5.0, 12.0));
    assert_eq!(
        editor.message(),
        Some("a wire cannot join the ports `clk` and `en`")
    );
    assert!(editor.status().wiring);
    editor.key("Escape", false, false);
    assert!(!editor.status().wiring);
    assert_eq!(
        editor.tool(),
        &Tool::Wire,
        "the first Escape gives up the wire, not the tool"
    );
    assert_eq!(write_module(editor.module()), before);
}

#[test]
fn a_wire_may_end_in_the_open() {
    let mut editor = with_inverters();
    // A drag from a pin, let go in the open.
    drag(&mut editor, at(32.0, 3.0), at(35.0, 3.0));
    assert!(!editor.status().wiring);
    let net = named(&editor, "not_0").conn["Y"].clone();
    assert_eq!(
        dangling_ends(editor.module(), &LibrarySymbols)
            .iter()
            .map(|end| end.at)
            .collect::<Vec<_>>(),
        [(35, 3)]
    );
    assert!(editor.items().contains(&Item::Marker {
        at: at(35.0, 3.0),
        radius: 3.2,
        style: Style::Dangling
    }));

    // Carried on from its loose end, with corners, and ended with Enter.
    click(&mut editor, at(35.0, 3.0));
    click(&mut editor, at(35.0, 6.0));
    editor.pointer_move(at(37.0, 6.0).0, at(37.0, 6.0).1);
    assert!(editor.key("Enter", false, false));
    assert!(!editor.status().wiring);
    let last = editor
        .module()
        .geometry
        .wires
        .iter()
        .find(|wire| wire.path[0] == (35, 3))
        .unwrap();
    assert_eq!(
        (last.net.as_str(), &last.path[..]),
        (net.as_str(), &[(35, 3), (35, 6)][..])
    );
    // Or with a second press on the same spot.
    click(&mut editor, at(35.0, 6.0));
    click(&mut editor, at(36.0, 6.0));
    click(&mut editor, at(36.0, 6.0));
    assert!(!editor.status().wiring);
    assert_eq!(
        dangling_ends(editor.module(), &LibrarySymbols)
            .iter()
            .map(|end| end.at)
            .collect::<Vec<_>>(),
        [(36, 6)]
    );

    // A wire from nothing to nothing is of no net, and is not made.
    let wires = editor.module().geometry.wires.len();
    drag(&mut editor, at(50.0, 30.0), at(55.0, 30.0));
    assert_eq!(
        editor.message(),
        Some("a wire must start or end on a pin or on another wire")
    );
    assert_eq!(editor.module().geometry.wires.len(), wires);
    assert!(!editor.status().wiring);
}

/// Two inverters a hundred units apart, seen from far off or near.
fn far_apart(zoom: f64) -> Editor {
    let mut module = read_module(r#"Module(name: "m", params: [], ports: [], instances: [], nets: [], geometry: Geometry(places: [], wires: []))"#).unwrap();
    for (id, x) in [("u_a", 0), ("u_b", 100)] {
        module.instances.push(Instance {
            id: id.into(),
            name: id[2..].into(),
            of: "not".into(),
            params: BTreeMap::new(),
            conn: BTreeMap::new(),
            note: String::new(),
        });
        module.geometry.places.push(Place {
            of: id.into(),
            x,
            y: 0,
            rot: 0,
        });
    }
    let mut editor = editor_of(module, zoom, (-10.0, -10.0));
    editor.set_tool(Tool::Wire);
    editor
}

/// The second of the ChipInventor problems: zoomed out, wire connections
/// miss. Here the reach of a pin is in screen pixels, so it is as easy
/// to hit from far off as from near.
#[test]
fn zoomed_out_a_wire_still_finds_its_pin() {
    // 10% is 1.6 pixels to a grid unit: the whole inverter is 6 pixels.
    for zoom in [1.6, 5.0, 16.0, 30.0] {
        let screen = |x: f64, y: f64| ((x + 10.0) * zoom, (y + 10.0) * zoom);
        let (from, pin) = (screen(4.0, 1.0), screen(100.0, 1.0));

        // Let go 8 pixels short of the pin: connected.
        let mut editor = far_apart(zoom);
        editor.pointer_down(from.0, from.1, Button::Left, false);
        editor.pointer_move(pin.0 - 8.0, pin.1 + 1.0);
        assert_eq!(
            editor.status().hover.as_deref(),
            Some("b.A"),
            "at {zoom}: the pin lights before the button comes up"
        );
        assert_eq!(count(&editor.items(), Style::Hover), 1);
        editor.pointer_up(pin.0 - 8.0, pin.1 + 1.0);
        let module = editor.module();
        assert_eq!(
            module.instances[0].conn.get("Y"),
            module.instances[1].conn.get("A"),
            "at {zoom}"
        );
        assert!(module.instances[1].conn.contains_key("A"), "at {zoom}");
        assert_eq!(
            module.geometry.wires[0].path,
            [(4, 1), (100, 1)],
            "at {zoom}: the wire ends on the pin itself"
        );
        assert_eq!(dangling_ends(module, &LibrarySymbols), [], "at {zoom}");
        assert_eq!(unrouted(module, &LibrarySymbols), [], "at {zoom}");

        // Let go 20 pixels short: not connected, and the end is marked.
        let mut editor = far_apart(zoom);
        editor.pointer_down(from.0, from.1, Button::Left, false);
        editor.pointer_move(pin.0 - 20.0, pin.1);
        assert_eq!(editor.status().hover, None, "at {zoom}");
        editor.pointer_up(pin.0 - 20.0, pin.1);
        let module = editor.module();
        assert!(
            module.instances[0].conn.contains_key("Y") && module.instances[1].conn.is_empty(),
            "at {zoom}"
        );
        let loose = dangling_ends(module, &LibrarySymbols);
        assert_eq!(loose.len(), 1, "at {zoom}");
        assert_ne!(loose[0].at, (100, 1));
        editor.fit();
        assert_eq!(
            count(&editor.items(), Style::Dangling),
            1,
            "at {zoom}: drawn red"
        );
    }

    // Close in, where a grid unit is more pixels than the reach, the
    // nearest grid point is what counts, and a pin on it is found.
    let mut editor = far_apart(60.0);
    drag(
        &mut editor,
        (14.0 * 60.0, 11.0 * 60.0),
        (110.0 * 60.0 - 20.0, 11.0 * 60.0 + 20.0),
    );
    assert_eq!(editor.message(), None);
    assert!(editor.module().instances[1].conn.contains_key("A"));
}

/// The fourth of the ChipInventor problems: wires overlay other wires.
/// Two nets may cross, and may never lie one along the other.
#[test]
fn a_wire_may_not_run_along_another_net() {
    let mut editor = with_inverters();
    let before = write_module(editor.module());
    // From the wire of `rst` straight up. It crosses `en`, which is
    // fine, and would run along the upright part of `next`.
    click(&mut editor, at(18.0, 14.0));
    editor.pointer_move(at(18.0, 10.0).0, at(18.0, 10.0).1);
    assert_eq!(
        count(&editor.items(), Style::Error),
        0,
        "crossing is no fault"
    );
    editor.pointer_move(at(18.0, 5.4).0, at(18.0, 5.4).1);
    assert_eq!(
        count(&editor.items(), Style::Error),
        1,
        "shown before the press"
    );
    click(&mut editor, at(18.0, 5.4));
    assert_eq!(
        editor.message(),
        Some("a wire cannot run along a wire of `next`, from (18, 7) to (18, 9)")
    );
    assert!(editor.status().wiring, "still in hand, to go another way");
    assert_eq!(write_module(editor.module()), before);
    // Round it instead.
    click(&mut editor, at(16.0, 14.0 - 3.0 + 2.4));
    assert_eq!(editor.message(), None);
    editor.key("Escape", false, false);

    // A wire may run along one of its own net, and along the net it
    // ends on: from `one` back along `one`.
    click(&mut editor, at(10.0, 8.0));
    click(&mut editor, at(10.0, 6.0));
    click(&mut editor, at(9.0, 6.0));
    click(&mut editor, at(9.0, 8.0));
    assert_eq!(editor.message(), None);
    editor.undo();

    // Whatever makes the change, the document refuses it too.
    let mut document = Document::new(editor.module().clone(), &LibrarySymbols).unwrap();
    let wire = Wire {
        id: "w_bad".into(),
        net: "p_rst".into(),
        path: vec![(18, 14), (18, 5)],
        hand: true,
    };
    let refused = document
        .apply(&[Command::AddWire { wire }], &LibrarySymbols)
        .unwrap_err();
    assert_eq!(
        refused,
        "a wire of `rst` runs along a wire of `next` from (18, 7) to (18, 9)"
    );
    // Moving a wire onto another is the same.
    editor.set_tool(Tool::Select);
    click(&mut editor, at(10.0, 12.0));
    assert_eq!(selection(&editor), ["w_en"]);
    drag(&mut editor, at(10.0, 12.0), at(10.0, 14.0));
    assert!(editor.message().is_some(), "refused");
    assert_eq!(write_module(editor.module()), before);
}

fn path_of<'a>(editor: &'a Editor, id: &str) -> &'a [(i32, i32)] {
    &editor
        .module()
        .geometry
        .wires
        .iter()
        .find(|wire| wire.id == id)
        .unwrap()
        .path
}

fn connections(editor: &Editor) -> Vec<(String, BTreeMap<String, String>)> {
    editor
        .module()
        .instances
        .iter()
        .map(|instance| (instance.id.clone(), instance.conn.clone()))
        .collect()
}

/// The third of the ChipInventor problems: no way to adjust a wire or
/// bus path. A segment is dragged sideways, its neighbors stretch, and
/// what the wire connects is as it was.
#[test]
fn a_dragged_segment_moves_and_its_neighbors_stretch() {
    let mut editor = counter();
    let before = connections(&editor);
    assert_eq!(
        path_of(&editor, "w_qfb"),
        [(28, 8), (28, 4), (10, 4), (10, 7), (12, 7)]
    );

    // The top of the bus that carries `q` back to the adder, two up.
    editor.pointer_down(at(20.0, 4.0).0, at(20.0, 4.0).1, Button::Left, false);
    assert_eq!(selection(&editor), ["w_qfb"]);
    editor.pointer_move(at(21.0, 3.0).0, at(21.0, 3.0).1);
    let preview: Vec<Item> = editor
        .items()
        .into_iter()
        .filter(|item| {
            matches!(
                item,
                Item::Line {
                    style: Style::Preview,
                    ..
                }
            )
        })
        .collect();
    assert_eq!(preview.len(), 4, "the whole wire as it would be");
    assert_eq!(
        preview[1],
        Item::Line {
            from: at(28.0, 3.0),
            to: at(10.0, 3.0),
            style: Style::Preview
        }
    );
    assert_eq!(
        path_of(&editor, "w_qfb")[1],
        (28, 4),
        "nothing moves until the button comes up"
    );
    editor.pointer_up(at(23.0, 2.2).0, at(23.0, 2.2).1);
    assert_eq!(editor.message(), None);
    // Only across the segment: the three units along it are ignored.
    assert_eq!(
        path_of(&editor, "w_qfb"),
        [(28, 8), (28, 2), (10, 2), (10, 7), (12, 7)]
    );
    // An upright one, sideways.
    drag(&mut editor, at(10.0, 5.0), at(8.0, 5.5));
    assert_eq!(
        path_of(&editor, "w_qfb"),
        [(28, 8), (28, 2), (8, 2), (8, 7), (12, 7)]
    );

    // The net is connected as it was, and drawn whole.
    assert_eq!(connections(&editor), before);
    assert_eq!(dangling_ends(editor.module(), &LibrarySymbols), []);
    assert_eq!(unrouted(editor.module(), &LibrarySymbols), []);
    assert_eq!(
        disagreements(editor.module(), &LibrarySymbols),
        Vec::<String>::new()
    );

    // The segment at an end of a wire: the end stays on its pin, and a
    // new piece joins it to the segment.
    drag(&mut editor, at(37.0, 16.0), at(37.0, 18.0));
    assert_eq!(
        path_of(&editor, "w_wrap"),
        [(34, 16), (34, 18), (40, 18), (40, 16)]
    );
    assert_eq!(dangling_ends(editor.module(), &LibrarySymbols), []);
    // Dragged back, the wire is as it was, with no corners left over.
    drag(&mut editor, at(37.0, 18.0), at(37.0, 16.0));
    assert_eq!(path_of(&editor, "w_wrap"), [(34, 16), (40, 16)]);

    // Each drag is a step.
    for _ in 0..4 {
        assert!(editor.undo());
    }
    assert_eq!(write_module(editor.module()), COUNTER);

    // A drag that would lay the wire over a pin of another net, or
    // along another net, is refused.
    drag(&mut editor, at(10.0, 8.0), at(10.0, 7.0));
    assert_eq!(
        editor.message(),
        Some("a wire of `one` reaches inc.A at (12, 7), which is connected to `q`")
    );
    // Down to the clock's row it would pass the adder's carry in first.
    drag(&mut editor, at(10.0, 8.0), at(10.0, 10.0));
    assert_eq!(
        editor.message(),
        Some("a wire of `one` reaches inc.CIN at (12, 9), which is not connected")
    );
    assert_eq!(write_module(editor.module()), COUNTER);
}

#[test]
fn bends_are_added_and_removed() {
    let mut editor = counter();
    // B on a straight wire adds a point to it, which shows when the
    // wire is selected.
    editor.pointer_move(at(37.2, 16.3).0, at(37.2, 16.3).1);
    assert!(editor.key("b", false, false));
    assert_eq!(path_of(&editor, "w_wrap"), [(34, 16), (37, 16), (40, 16)]);
    assert_eq!(selection(&editor), ["w_wrap"]);
    let points = editor
        .items()
        .into_iter()
        .filter(|item| {
            matches!(
                item,
                Item::Marker {
                    style: Style::Selected,
                    ..
                }
            )
        })
        .count();
    assert_eq!(points, 3);
    // Each half can now be dragged by itself: a step in the wire.
    drag(&mut editor, at(38.5, 16.0), at(38.5, 18.0));
    assert_eq!(
        path_of(&editor, "w_wrap"),
        [(34, 16), (37, 16), (37, 18), (40, 18), (40, 16)]
    );
    assert_eq!(dangling_ends(editor.module(), &LibrarySymbols), []);

    // B on a bend takes it out, with the one beside it.
    editor.pointer_move(at(37.0, 18.0).0, at(37.0, 18.0).1);
    editor.key("b", false, false);
    assert_eq!(editor.message(), None);
    assert_eq!(path_of(&editor, "w_wrap"), [(34, 16), (40, 16)]);
    for _ in 0..3 {
        editor.undo();
    }
    assert_eq!(write_module(editor.module()), COUNTER);

    // What cannot be: the only bend between two ends, an end, nothing.
    for (spot, reason) in [
        (
            (28.0, 16.0),
            "this bend cannot be removed: both ends of the wire are held",
        ),
        ((40.0, 16.0), "the end of a wire is not a bend"),
        ((45.0, 25.0), "there is no wire here to bend"),
    ] {
        editor.pointer_move(at(spot.0, spot.1).0, at(spot.0, spot.1).1);
        editor.key("b", false, false);
        assert_eq!(editor.message(), Some(reason), "{spot:?}");
    }
    assert_eq!(write_module(editor.module()), COUNTER);
}

#[test]
fn wires_follow_what_moves() {
    let mut editor = counter();
    let before = connections(&editor);
    let whole = |editor: &Editor| {
        assert_eq!(dangling_ends(editor.module(), &LibrarySymbols), []);
        assert_eq!(unrouted(editor.module(), &LibrarySymbols), []);
    };
    // The register two to the right: its wires get longer or shorter.
    drag(&mut editor, at(24.0, 9.5), at(26.0, 9.5));
    assert_eq!(editor.message(), None);
    assert_eq!(place_of(&editor, "u_reg"), Some((24, 7, 0)));
    assert_eq!(
        path_of(&editor, "w_clk"),
        [(2, 10), (19, 10), (19, 8), (24, 8)]
    );
    assert_eq!(path_of(&editor, "w_q"), [(28, 8), (40, 8)]);
    whole(&editor);
    editor.undo();

    // `all_ones` three down. The wire into it has a corner that slides;
    // the one out of it is straight, and gets a step in the middle.
    drag(&mut editor, at(32.0, 16.5), at(32.0, 19.5));
    assert_eq!(editor.message(), None);
    assert_eq!(path_of(&editor, "w_qall"), [(28, 8), (28, 19), (30, 19)]);
    assert_eq!(
        path_of(&editor, "w_wrap"),
        [(34, 19), (37, 19), (37, 16), (40, 16)]
    );
    whole(&editor);
    // A port moves the same way.
    drag(&mut editor, at(41.2, 16.0), at(43.2, 14.0));
    assert_eq!(place_of(&editor, "p_wrap"), Some((42, 14, 0)));
    assert_eq!(
        path_of(&editor, "w_wrap"),
        [(34, 19), (37, 19), (37, 14), (42, 14)]
    );
    whole(&editor);
    // Turned, its pins go to other sides and the wires go with them.
    click(&mut editor, at(32.0, 19.5));
    editor.key("r", false, false);
    assert_eq!(editor.message(), None);
    whole(&editor);
    assert_eq!(connections(&editor), before);
    // Each was one step, wires and all.
    for _ in 0..3 {
        assert!(editor.undo());
    }
    assert_eq!(write_module(editor.module()), COUNTER);

    // Two things moved together take the wire between them along whole.
    click(&mut editor, at(6.0, 8.2));
    editor.pointer_down(at(14.0, 7.5).0, at(14.0, 7.5).1, Button::Left, true);
    editor.pointer_up(at(14.0, 7.5).0, at(14.0, 7.5).1);
    assert_eq!(selection(&editor), ["u_inc", "u_one"]);
    drag(&mut editor, at(14.0, 7.5), at(14.0, 5.5));
    assert_eq!(editor.message(), None);
    assert_eq!(path_of(&editor, "w_one"), [(8, 6), (12, 6)]);
    whole(&editor);
    editor.undo();

    // Where the wires cannot follow by this simple rule, the move is
    // still made, the wires are left with loose ends, and the message
    // says so. Here two of the register's wires would lie on each other.
    drag(&mut editor, at(24.0, 9.5), at(26.0, 10.5));
    assert_eq!(
        editor.message(),
        Some(
            "the wires were left behind: a wire of `clk` runs along a wire of `next` from (18, 10) to (19, 10)"
        )
    );
    assert_eq!(place_of(&editor, "u_reg"), Some((24, 8, 0)));
    assert_eq!(
        path_of(&editor, "w_clk"),
        [(2, 10), (19, 10), (19, 8), (22, 8)]
    );
    assert_eq!(dangling_ends(editor.module(), &LibrarySymbols).len(), 5);
    assert_eq!(count(&editor.items(), Style::Dangling), 5);
    assert_eq!(connections(&editor), before, "the netlist is as it was");
    editor.undo();
    assert_eq!(write_module(editor.module()), COUNTER);
}

#[test]
fn the_view_moves_under_any_tool() {
    let mut editor = counter();
    for tool in [Tool::Select, Tool::Wire, Tool::Place("add".into())] {
        editor.set_tool(tool.clone());
        let before = *editor.view();
        let module = write_module(editor.module());
        // The middle button drags the sheet.
        editor.pointer_down(300.0, 300.0, Button::Middle, false);
        editor.pointer_move(340.0, 280.0);
        editor.pointer_up(340.0, 280.0);
        assert_eq!(
            editor.view().origin,
            (before.origin.0 - 2.5, before.origin.1 + 1.25),
            "{tool:?}"
        );
        // The wheel zooms about the pointer.
        let under = editor.view().to_sheet((500.0, 100.0));
        editor.wheel(500.0, 100.0, 1.5);
        assert_eq!(editor.view().zoom, 24.0);
        let now = editor.view().to_sheet((500.0, 100.0));
        assert!((now.0 - under.0).abs() < 1e-9 && (now.1 - under.1).abs() < 1e-9);
        assert_eq!(
            write_module(editor.module()),
            module,
            "{tool:?}: nothing was edited"
        );
        *editor.view_mut() = before;
    }
    // With the select tool a left drag on nothing draws a box and does
    // not move the sheet; the right button drags it.
    editor.set_tool(Tool::Select);
    let before = *editor.view();
    drag(&mut editor, at(30.0, 30.0), at(31.0, 32.0));
    assert_eq!(editor.view().origin, before.origin);
    editor.pointer_down(300.0, 300.0, Button::Right, false);
    editor.pointer_move(340.0, 280.0);
    editor.pointer_up(340.0, 280.0);
    assert_eq!(
        editor.view().origin,
        (before.origin.0 - 2.5, before.origin.1 + 1.25)
    );
    assert!(editor.key("f", false, false));
    assert!(!editor.key("q", false, false) && !editor.key("q", true, false));
}

#[test]
fn a_box_selects_what_it_holds() {
    let mut editor = counter();
    // Left to right: what is wholly inside. Around the adder and the
    // register, and the wire between them.
    drag(&mut editor, at(11.0, 5.0), at(28.0, 16.0));
    let held = selection(&editor)
        .iter()
        .map(|id| id.to_string())
        .collect::<Vec<_>>();
    assert!(
        held.contains(&"u_inc".to_owned()) && held.contains(&"u_reg".to_owned()),
        "{held:?}"
    );
    assert!(
        !held.contains(&"u_one".to_owned()) && !held.contains(&"p_clk".to_owned()),
        "{held:?}"
    );
    // While dragged: the box solid, what it would take outlined.
    editor.pointer_down(at(11.0, 5.0).0, at(11.0, 5.0).1, Button::Left, false);
    editor.pointer_move(at(28.0, 16.0).0, at(28.0, 16.0).1);
    assert!(count(&editor.items(), Style::Hover) >= 2);
    editor.pointer_up(at(28.0, 16.0).0, at(28.0, 16.0).1);
    // Right to left, the same box from the other side: what it touches,
    // more than that.
    let inside = held.len();
    drag(&mut editor, at(28.5, 2.0), at(11.0, 16.0));
    assert!(
        selection(&editor).len() > inside,
        "{:?}",
        selection(&editor)
    );
    // A box over the adder alone, left to right, then over the constant
    // with Shift: both. With Ctrl over the adder again: the constant.
    drag(&mut editor, at(11.0, 5.0), at(19.0, 12.0));
    assert_eq!(selection(&editor), ["u_inc"]);
    let held_down =
        |editor: &mut Editor, from: (f64, f64), to: (f64, f64), shift: bool, ctrl: bool| {
            editor.pointer_down_with(
                from.0,
                from.1,
                Button::Left,
                creda_schem::editor::Held { shift, ctrl },
            );
            editor.pointer_move(to.0, to.1);
            editor.pointer_up(to.0, to.1);
        };
    held_down(&mut editor, at(3.0, 5.0), at(10.0, 10.0), true, false);
    assert_eq!(selection(&editor), ["u_inc", "u_one"]);
    held_down(&mut editor, at(11.0, 5.0), at(19.0, 12.0), false, true);
    assert_eq!(selection(&editor), ["u_one"]);
    // Ctrl with a click takes one out, or puts it in.
    held_down(&mut editor, at(24.0, 9.5), at(24.0, 9.5), false, true);
    assert_eq!(selection(&editor), ["u_one", "u_reg"]);
    held_down(&mut editor, at(24.0, 9.5), at(24.0, 9.5), false, true);
    assert_eq!(selection(&editor), ["u_one"]);
    // A click on nothing, no drag: nothing selected.
    click(&mut editor, at(30.0, 30.0));
    assert_eq!(selection(&editor), [] as [&str; 0]);
    // Nothing was edited by any of it.
    assert!(!editor.status().can_undo);
}

#[test]
fn ctrl_a_selects_everything() {
    let mut editor = counter();
    assert!(editor.key("a", true, false));
    let module = editor.module();
    let all = module.instances.len() + module.ports.len() + module.geometry.wires.len();
    assert_eq!(selection(&editor).len(), all);
    // Deleted, all of it; one undo brings it back.
    let before = write_module(editor.module());
    assert!(editor.key("Delete", false, false));
    assert!(editor.module().instances.is_empty() && editor.module().geometry.wires.is_empty());
    assert!(editor.key("z", true, false));
    assert_eq!(write_module(editor.module()), before);
}

#[test]
fn arrow_keys_move_the_selection() {
    let mut editor = counter();
    click(&mut editor, at(24.0, 9.5));
    let (x, y, _) = place_of(&editor, "u_reg").unwrap();
    let clk = path_of(&editor, "w_clk").to_vec();
    assert!(editor.key("ArrowRight", false, false));
    assert_eq!(place_of(&editor, "u_reg").unwrap(), (x + 1, y, 0));
    // The wires to it follow.
    assert_ne!(path_of(&editor, "w_clk"), clk.as_slice());
    assert!(editor.key("ArrowDown", false, true));
    assert_eq!(place_of(&editor, "u_reg").unwrap(), (x + 1, y + 10, 0));
    assert!(editor.key("ArrowUp", false, true) && editor.key("ArrowLeft", false, false));
    assert_eq!(place_of(&editor, "u_reg").unwrap(), (x, y, 0));
    // Each press one step of undo.
    assert!(editor.key("z", true, false));
    assert_eq!(place_of(&editor, "u_reg").unwrap(), (x + 1, y, 0));
    // With nothing selected they mean nothing here.
    assert!(editor.key("Escape", false, false));
    assert!(!editor.key("ArrowRight", false, false));
}

/// SplitMix64.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn below(&mut self, bound: usize) -> usize {
        (self.next() % bound as u64) as usize
    }
}

/// Whatever the hand does, the module stays sound and can be undone.
#[test]
fn random_gestures_keep_the_module_sound() {
    let start = write_module(&read_module(COUNTER).unwrap());
    let (mut edits, mut refused, mut most_wires) = (0, 0, 0);
    for seed in 0..40u64 {
        let mut rng = Rng(seed);
        let mut editor = counter();
        let mut last = write_module(editor.module());
        for _ in 0..400 {
            // Mostly near things: on pins, on the grid, or anywhere.
            let pins = creda_schem::symbol::pin_points(editor.module(), &LibrarySymbols);
            let spot = match rng.below(3) {
                0 if !pins.is_empty() => {
                    let pin = pins[rng.below(pins.len())].at;
                    (
                        f64::from(pin.0) * 16.0 + rng.below(9) as f64 - 4.0,
                        f64::from(pin.1) * 16.0 + rng.below(9) as f64 - 4.0,
                    )
                }
                1 => (rng.below(50) as f64 * 16.0, rng.below(30) as f64 * 16.0),
                _ => (rng.below(800) as f64, rng.below(480) as f64),
            };
            match rng.below(16) {
                0..=4 => editor.pointer_down(spot.0, spot.1, Button::Left, rng.below(5) == 0),
                5..=7 => editor.pointer_move(spot.0, spot.1),
                8..=10 => editor.pointer_up(spot.0, spot.1),
                11 => {
                    let key = ["r", "Delete", "Enter", "Escape", "w", "s", "b", "b"][rng.below(8)];
                    editor.key(key, false, false);
                }
                12 => {
                    let block = ["not", "add", "reg", "const", "mux2"][rng.below(5)];
                    editor.set_tool(Tool::Place(block.into()));
                }
                13 => editor.set_tool([Tool::Wire, Tool::Select][rng.below(2)].clone()),
                14 => {
                    editor.key("z", true, rng.below(3) == 0);
                }
                _ => editor.pointer_down(spot.0, spot.1, Button::Middle, false),
            }
            // The view is put back, so that gestures stay on the sheet.
            *editor.view_mut() = View {
                origin: (0.0, 0.0),
                zoom: 16.0,
                size: (1280.0, 720.0),
            };

            let module = editor.module();
            let what = format!("seed {seed}");
            assert_eq!(module.problems(), Vec::<String>::new(), "{what}");
            assert_eq!(
                disagreements(module, &LibrarySymbols),
                Vec::<String>::new(),
                "{what}"
            );
            for wire in &module.geometry.wires {
                assert!(wire.path.len() >= 2, "{what}: {wire:?}");
                assert!(
                    wire.path
                        .windows(2)
                        .all(|pair| (pair[0].0 == pair[1].0) != (pair[0].1 == pair[1].1)),
                    "{what}: {wire:?}"
                );
            }
            let items = editor.items();
            assert!(!items.is_empty());
            editor.status();
            let now = write_module(module);
            if now != last {
                edits += 1;
                assert_eq!(&read_module(&now).unwrap(), module, "{what}");
                last = now;
            }
            refused += usize::from(editor.message().is_some());
            most_wires = most_wires.max(module.geometry.wires.len());
        }
        // Everything undone gives the starting file.
        editor.key("Escape", false, false);
        while editor.undo() {}
        assert_eq!(write_module(editor.module()), start, "seed {seed}");
    }
    println!(
        "random gestures: {edits} edits, {refused} refusals seen, most wires at once {most_wires}"
    );
    assert!(
        edits > 1500 && refused > 200 && most_wires > 12,
        "{edits} {refused} {most_wires}"
    );
}

/// A wire that passes straight over a pin looks connected to it, so it
/// must be: the rule holds for the whole wire, not only its corners.
#[test]
fn a_wire_may_not_pass_over_a_pin_of_another_net() {
    // Straight down past both inputs of the adder, with no corner on
    // either.
    let mut module = read_module(COUNTER).unwrap();
    let wire = Wire {
        id: "w_over".into(),
        net: "n_next".into(),
        path: vec![(12, 5), (12, 9)],
        hand: true,
    };
    let mut document = Document::new(module.clone(), &LibrarySymbols).unwrap();
    assert!(
        document
            .apply(&[Command::AddWire { wire: wire.clone() }], &LibrarySymbols)
            .is_err()
    );
    module.geometry.wires.push(wire);
    let found = disagreements(&module, &LibrarySymbols);
    for expected in [
        "a wire of `next` reaches inc.A at (12, 7), which is connected to `q`",
        "a wire of `next` reaches inc.B at (12, 8), which is connected to `one`",
    ] {
        assert!(
            found.iter().any(|problem| problem == expected),
            "{expected}: {found:?}"
        );
    }

    // Over a pin of its own net it is connected there, corner or not.
    let mut module = read_module(COUNTER).unwrap();
    module.geometry.wires.retain(|wire| wire.id != "w_clk");
    assert_eq!(unrouted(&module, &LibrarySymbols).len(), 1);
    let through = Wire {
        id: "w_clk".into(),
        net: "p_clk".into(),
        path: vec![(0, 10), (19, 10), (19, 8), (25, 8)],
        hand: true,
    };
    module.geometry.wires.push(through);
    module.normalize();
    assert_eq!(
        disagreements(&module, &LibrarySymbols),
        Vec::<String>::new()
    );
    assert_eq!(
        unrouted(&module, &LibrarySymbols),
        [],
        "the port and the pin are both on the wire"
    );
}

#[test]
fn copied_and_pasted_at_the_pointer() {
    let mut editor = counter();
    // The constant and the adder, with the net between them: that net
    // goes with them, the others stay.
    editor.select("u_one");
    editor.select_also("u_inc");
    let clip = editor.copy().unwrap();
    assert_eq!(clip.len(), 3, "two instances and the wire between them");
    let before = editor.module().clone();
    editor.pointer_move(at(4.0, 20.0).0, at(4.0, 20.0).1);
    assert!(editor.paste(&clip, true), "{:?}", editor.message());
    let module = editor.module();
    assert_eq!(module.instances.len(), 6);
    assert_eq!(module.nets.len(), 3);
    assert_eq!(module.geometry.wires.len(), 10);
    let new = |of: &str| {
        module
            .instances
            .iter()
            .find(|instance| {
                instance.of == of && !before.instances.iter().any(|old| old.id == instance.id)
            })
            .unwrap()
            .clone()
    };
    let (one, inc) = (new("const"), new("add"));
    assert_eq!((one.name.as_str(), inc.name.as_str()), ("const_0", "add_0"));
    assert_eq!(
        one.params,
        before
            .instances
            .iter()
            .find(|i| i.id == "u_one")
            .unwrap()
            .params
    );
    // The corner of what was copied, (4, 6), is at the pointer.
    assert_eq!(place_of(&editor, &one.id), Some((4, 21, 0)));
    assert_eq!(place_of(&editor, &inc.id), Some((12, 20, 0)));
    // Its own net, named anew; the pins on signals that stayed are left
    // unconnected.
    let net = module
        .nets
        .iter()
        .find(|net| net.id == inc.conn["B"])
        .unwrap();
    assert_eq!(net.name, "one_1");
    assert_eq!(one.conn["Y"], net.id);
    assert_eq!(inc.conn.len(), 1, "{:?}", inc.conn);
    let wire = module
        .geometry
        .wires
        .iter()
        .find(|wire| wire.net == net.id)
        .unwrap();
    assert_eq!(wire.path, [(8, 22), (12, 22)]);
    // What was pasted is selected, to be moved.
    let mut pasted = selection(&editor);
    pasted.sort();
    let mut wanted = vec![one.id.as_str(), inc.id.as_str(), wire.id.as_str()];
    wanted.sort();
    assert_eq!(pasted, wanted);
    let problems = editor.problems();
    assert!(
        !problems
            .iter()
            .any(|problem| format!("{problem:?}").contains("one_1")),
        "the copied net is drawn: {problems:?}"
    );
    // One step.
    editor.undo();
    assert_eq!(editor.module(), &before);
    // Pasted again: a new copy each time.
    assert!(editor.paste(&clip, true));
    assert!(editor.paste(&clip, true));
    assert_eq!(editor.module().instances.len(), 8);
}

#[test]
fn duplicated_with_a_port() {
    let mut editor = counter();
    // The register and the clock port: the clock goes with it, as a new
    // port, and so does its wire.
    editor.select("u_reg");
    editor.select_also("p_clk");
    let before = editor.module().clone();
    assert!(editor.duplicate(), "{:?}", editor.message());
    let module = editor.module();
    assert_eq!(module.ports.len(), 6);
    let port = module.ports.last().unwrap().clone();
    assert_eq!(
        (port.name.as_str(), port.dir),
        ("clk_1", creda_schem::model::Dir::In)
    );
    let reg = module
        .instances
        .iter()
        .find(|instance| instance.of == "reg" && instance.id != "u_reg")
        .unwrap()
        .clone();
    assert_eq!(
        reg.conn,
        BTreeMap::from([("CLK".to_owned(), port.id.clone())])
    );
    assert_eq!(reg.note, "reset wins over enable");
    // Moved by the same amount, below and to the right.
    let (port_at, reg_at) = (
        place_of(&editor, &port.id).unwrap(),
        place_of(&editor, &reg.id).unwrap(),
    );
    let by = (port_at.0 - 2, port_at.1 - 10);
    assert!(by.0 > 0 && by.0 == by.1, "{by:?}");
    assert_eq!((reg_at.0 - 22, reg_at.1 - 7), by);
    let wire = module
        .geometry
        .wires
        .iter()
        .find(|wire| wire.net == port.id)
        .unwrap();
    assert_eq!(wire.path[0], (2 + by.0, 10 + by.1));
    editor.undo();
    assert_eq!(editor.module(), &before);

    // With nothing in the way, two grid squares down and right.
    editor.set_tool(Tool::Place("not".into()));
    editor.pointer_move(at(50.0, 30.0).0, at(50.0, 30.0).1);
    click(&mut editor, at(50.0, 30.0));
    let lone = selection(&editor)[0].to_owned();
    let was = place_of(&editor, &lone).unwrap();
    assert!(editor.duplicate());
    let copy = selection(&editor)[0].to_owned();
    assert_eq!(
        place_of(&editor, &copy),
        Some((was.0 + 2, was.1 + 2, was.2))
    );
}

#[test]
fn nothing_selected_is_nothing_to_copy() {
    let mut editor = counter();
    assert_eq!(editor.copy(), None);
    assert_eq!(editor.message(), Some("select something to copy"));
    assert!(!editor.duplicate());
    assert_eq!(editor.message(), Some("select something to duplicate"));
}

#[test]
fn a_name_must_be_one_verilog_can_have() {
    let mut editor = counter();
    for bad in ["has space", "9lives", "a-b", ""] {
        assert!(!editor.set("u_reg", "name", bad), "{bad:?}");
        assert!(
            editor
                .message()
                .is_some_and(|said| said.contains("cannot be a name") || said.contains("name")),
            "{bad:?}: {:?}",
            editor.message()
        );
    }
    assert_eq!(instance(&editor, "u_reg").name, "count");
    assert!(editor.set("u_reg", "name", "count_2"));
    assert_eq!(instance(&editor, "u_reg").name, "count_2");
}
