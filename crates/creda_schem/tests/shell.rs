//! What the page around the canvas asks of the editor: ports from the
//! palette, the properties of what is selected, the list of problems,
//! and modules of the project used as parts.

use creda_schem::Command;
use creda_schem::draw::{Item, Style, Values, written};
use creda_schem::editor::{Button, Editor, Field, Tool};
use creda_schem::file::{read_module, write_module};
use creda_schem::model::{Dir, Module, Radix};
use creda_schem::symbol::Parts;
use creda_schem::view::View;

const COUNTER: &str = include_str!("../../../tests/projects/counter/modules/counter.ron");

/// An editor whose view has the sheet's origin at the top left and 16
/// pixels to a grid unit.
fn usual(mut editor: Editor) -> Editor {
    *editor.view_mut() = View {
        origin: (0.0, 0.0),
        zoom: 16.0,
        size: (1280.0, 720.0),
    };
    editor
}

fn counter() -> Editor {
    usual(Editor::new(read_module(COUNTER).unwrap(), 1280.0, 720.0, 1).unwrap())
}

fn empty(name: &str, parts: Parts) -> Editor {
    let module = Module {
        name: name.to_owned(),
        ..Module::default()
    };
    usual(Editor::open(module, parts, 1280.0, 720.0, 1).unwrap())
}

fn click(editor: &mut Editor, x: f64, y: f64) {
    editor.pointer_down(x * 16.0, y * 16.0, Button::Left, false);
    editor.pointer_up(x * 16.0, y * 16.0);
}

fn field<'a>(fields: &'a [Field], label: &str) -> &'a Field {
    fields
        .iter()
        .find(|field| field.label == label)
        .unwrap_or_else(|| panic!("no field `{label}`"))
}

fn texts(editor: &Editor) -> Vec<String> {
    editor
        .problems()
        .into_iter()
        .map(|problem| problem.text)
        .collect()
}

#[test]
fn ports_are_put_down_from_the_palette() {
    let mut editor = empty("m", Parts::library());
    editor.set_tool(Tool::Port(Dir::In));
    assert_eq!(editor.status().tool, "port:in");
    // With shift, for another; without, the port is selected and the
    // tool given up.
    editor.pointer_down(4.0 * 16.0, 4.0 * 16.0, Button::Left, true);
    editor.pointer_up(4.0 * 16.0, 4.0 * 16.0);
    click(&mut editor, 4.2, 6.1);
    assert_eq!(editor.status().tool, "select");
    assert_eq!(editor.properties().title, "port in2");
    editor.set_tool(Tool::Port(Dir::Out));
    click(&mut editor, 20.0, 4.0);
    let ports: Vec<_> = editor
        .module()
        .ports
        .iter()
        .map(|port| (port.name.as_str(), port.dir, port.width.to_string()))
        .collect();
    assert_eq!(
        ports,
        [
            ("in1", Dir::In, "1".to_owned()),
            ("in2", Dir::In, "1".to_owned()),
            ("out1", Dir::Out, "1".to_owned())
        ]
    );
    let places: Vec<_> = editor
        .module()
        .geometry
        .places
        .iter()
        .map(|place| (place.x, place.y))
        .collect();
    assert_eq!(places.len(), 3);
    for spot in [(4, 4), (4, 6), (20, 4)] {
        assert!(places.contains(&spot), "{spot:?} in {places:?}");
    }

    // An inverter between two of them, wired, makes a circuit.
    editor.set_tool(Tool::Place("not".into()));
    click(&mut editor, 12.0, 4.0);
    editor.set_tool(Tool::Wire);
    click(&mut editor, 4.0, 4.0);
    click(&mut editor, 10.0, 4.0);
    click(&mut editor, 14.0, 4.0);
    click(&mut editor, 20.0, 4.0);
    assert_eq!(editor.message(), None);
    let inverter = &editor.module().instances[0];
    let id_of = |name: &str| {
        let ports = &editor.module().ports;
        ports
            .iter()
            .find(|port| port.name == name)
            .unwrap()
            .id
            .clone()
    };
    assert_eq!(inverter.conn["A"], id_of("in1"));
    assert_eq!(inverter.conn["Y"], id_of("out1"));

    // Each press was one step.
    for _ in 0..6 {
        assert!(editor.undo());
    }
    assert!(!editor.undo());
    assert!(editor.module().ports.is_empty());
}

#[test]
fn the_selection_has_properties() {
    let mut editor = counter();
    let module = editor.properties();
    assert_eq!(
        (module.title.as_str(), module.id.as_str()),
        ("module counter", "")
    );
    assert_eq!(field(&module.fields, "WIDTH").value, "8");
    assert_eq!(field(&module.fields, "WIDTH").key, "default:WIDTH");
    assert!(
        field(&module.fields, "note")
            .value
            .starts_with("The counter of")
    );
    assert_eq!(field(&module.fields, "new parameter").key, "new-param");

    // The register.
    click(&mut editor, 24.0, 9.5);
    let register = editor.properties();
    assert_eq!(
        (register.title.as_str(), register.id.as_str()),
        ("instance count", "u_reg")
    );
    let fields = &register.fields;
    assert_eq!(field(fields, "name").value, "count");
    assert!(field(fields, "of").fixed);
    assert_eq!(field(fields, "of").value, "reg");
    assert_eq!(field(fields, "WIDTH").value, "WIDTH");
    assert_eq!(field(fields, "WIDTH").hint, "1");
    // Left at its default, which the hint shows.
    assert_eq!(field(fields, "RESET_VALUE").value, "");
    assert_eq!(field(fields, "RESET_VALUE").hint, "0");
    assert_eq!(field(fields, "note").value, "reset wins over enable");
    assert_eq!(field(fields, "D").value, "next");
    assert_eq!(field(fields, "CLK").value, "clk");
    // What a pin is on can be changed here, by name.
    assert!(!field(fields, "CLK").fixed);
    assert_eq!(field(fields, "CLK").key, "pin:CLK");

    // A wire shows the net it is of, or the port.
    click(&mut editor, 18.0, 8.0);
    let net = editor.properties();
    assert_eq!(
        (net.title.as_str(), net.id.as_str()),
        ("net next", "n_next")
    );
    assert_eq!(field(&net.fields, "width").value, "WIDTH");
    click(&mut editor, 10.0, 10.0);
    let port = editor.properties();
    assert_eq!(
        (port.title.as_str(), port.id.as_str()),
        ("port clk", "p_clk")
    );
    assert_eq!(field(&port.fields, "direction").value, "in");
    assert_eq!(
        field(&port.fields, "direction").choices,
        ["in", "out", "inout"]
    );

    // More than one thing has none.
    editor.pointer_down(24.0 * 16.0, 9.5 * 16.0, Button::Left, true);
    editor.pointer_up(24.0 * 16.0, 9.5 * 16.0);
    let many = editor.properties();
    assert_eq!(many.title, "2 selected");
    assert!(many.fields.is_empty());
}

#[test]
fn properties_are_set_one_step_each() {
    let mut editor = counter();
    let steps = [
        ("u_reg", "name", "state"),
        ("u_reg", "note", "the count"),
        ("u_reg", "param:RESET_VALUE", "3"),
        ("u_reg", "param:RESET_VALUE", ""),
        ("n_next", "name", "sum"),
        ("n_next", "width", " WIDTH + 0 "),
        ("n_next", "note", "one more"),
        ("p_wrap", "name", "full"),
        ("p_wrap", "dir", "inout"),
        ("", "note", "counts"),
        ("", "default:WIDTH", "4"),
        ("", "new-param", "DEPTH"),
        ("", "default:DEPTH", "WIDTH * 2"),
    ];
    for (id, key, value) in steps {
        assert!(editor.set(id, key, value), "{key}: {:?}", editor.message());
    }
    let text = write_module(editor.module());
    for line in [
        r#"  note: "counts","#,
        r#"    Param(name: "WIDTH", default: 4),"#,
        r#"    Param(name: "DEPTH", default: "WIDTH*2"),"#,
        r#"    Port(id: "p_wrap", name: "full", dir: InOut, width: 1),"#,
        r#"    Inst(id: "u_reg", name: "state", of: "reg", params: {"WIDTH": "WIDTH"}, conn: {"CLK": "p_clk", "D": "n_next", "EN": "p_en", "Q": "p_q", "RST": "p_rst"}, note: "the count"),"#,
        r#"    Net(id: "n_next", name: "sum", width: "WIDTH + 0", note: "one more"),"#,
    ] {
        assert!(text.contains(line), "no {line} in\n{text}");
    }
    // A default left empty takes the parameter away.
    assert!(editor.set("", "default:DEPTH", ""));
    assert_eq!(editor.module().params.len(), 1);

    // What cannot be is refused, with the reason, and changes nothing.
    let before = write_module(editor.module());
    for (id, key, value, reason) in [
        (
            "u_reg",
            "name",
            "inc",
            "the instance name `inc` is used more than once",
        ),
        (
            "p_clk",
            "name",
            "sum",
            "the port or net name `sum` is used more than once",
        ),
        ("p_clk", "name", "", "a port or net has no name"),
        ("n_next", "width", "8 +", "ends too soon"),
        ("p_clk", "dir", "sideways", "`sideways` is not a direction"),
        ("", "new-param", "2nd", "`2nd` cannot name a parameter"),
        (
            "",
            "new-param",
            "WIDTH",
            "the parameter name `WIDTH` is used more than once",
        ),
        (
            "u_reg",
            "colour",
            "red",
            "there is nothing called `colour` to set",
        ),
        ("u_gone", "name", "x", "u_gone"),
    ] {
        assert!(!editor.set(id, key, value), "{key} = {value}");
        let message = editor.message().unwrap_or_default().to_owned();
        assert!(message.contains(reason), "`{message}` for {key} = {value}");
        assert_eq!(write_module(editor.module()), before);
    }

    for _ in 0..steps.len() + 1 {
        assert!(editor.undo());
    }
    assert!(!editor.undo());
    assert_eq!(write_module(editor.module()), COUNTER);
}

#[test]
fn problems_are_listed_with_where_they_are() {
    let mut editor = counter();
    assert_eq!(texts(&editor), Vec::<String>::new());

    // Without its wire, the connection is still there and not drawn.
    click(&mut editor, 10.0, 8.0);
    assert!(editor.key("Delete", false, false));
    let problems = editor.problems();
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert_eq!(
        problems[0].text,
        "`one` is not drawn between inc.B and step.Y"
    );
    let at = problems[0].at.unwrap();
    assert!([(8, 8), (12, 8)].contains(&at), "{at:?}");

    // A wire let go in the open.
    editor.set_tool(Tool::Wire);
    editor.pointer_down(8.0 * 16.0, 8.0 * 16.0, Button::Left, false);
    editor.pointer_move(8.0 * 16.0, 6.0 * 16.0);
    editor.pointer_up(8.0 * 16.0, 2.0 * 16.0);
    let problems = editor.problems();
    assert_eq!(
        (problems[0].text.as_str(), problems[0].at),
        ("a wire of `one` ends on nothing at (8, 2)", Some((8, 2)))
    );
    assert_eq!(problems.len(), 2);

    // Shown: the place comes to the middle of the screen.
    editor.wheel(100.0, 100.0, 3.0);
    editor.show((8, 2));
    let seen = editor.view().to_screen((8.0, 2.0));
    assert!((seen.0 - 640.0).abs() < 1e-9 && (seen.1 - 360.0).abs() < 1e-9);
}

#[test]
fn a_module_of_the_project_is_a_part() {
    let counter = read_module(COUNTER).unwrap();
    let parts = Parts::with_modules([&counter].into_iter());
    assert_eq!(parts.modules().collect::<Vec<_>>(), ["counter"]);
    let mut editor = empty("top", parts);

    editor.set_tool(Tool::Place("counter".into()));
    click(&mut editor, 10.0, 10.0);
    assert_eq!(editor.message(), None);
    let instance = &editor.module().instances[0];
    assert_eq!(
        (instance.name.as_str(), instance.of.as_str()),
        ("counter_0", "counter")
    );
    let id = instance.id.clone();

    // Its parameters and pins are those of the module.
    editor.set_tool(Tool::Select);
    click(&mut editor, 10.0, 11.5);
    let fields = editor.properties().fields;
    assert_eq!(field(&fields, "WIDTH").hint, "8");
    for pin in ["clk", "rst", "en", "q", "wrap"] {
        assert_eq!(field(&fields, pin).value, "");
        assert_eq!(field(&fields, pin).hint, "not connected");
    }

    // Its pins are where its ports put them: three in on the left, two
    // out on the right. A wire from `q` makes a net as wide as `q` is.
    editor.set_tool(Tool::Wire);
    editor.pointer_down(12.0 * 16.0, 10.0 * 16.0, Button::Left, false);
    editor.pointer_move(14.0 * 16.0, 10.0 * 16.0);
    editor.pointer_up(16.0 * 16.0, 10.0 * 16.0);
    assert_eq!(editor.message(), None);
    let net = &editor.module().nets[0];
    assert_eq!(net.width.to_string(), "8");
    assert_eq!(editor.module().instances[0].conn["q"], net.id);
    assert_eq!(
        texts(&editor),
        ["a wire of `n1` ends on nothing at (16, 10)"]
    );

    // The counter loses its first port: every pin on the left moves up
    // one, the symbol is drawn so, and nothing is hidden.
    let mut changed = counter.clone();
    changed.ports.remove(0);
    let before = editor.items();
    editor.set_parts(Parts::with_modules([&changed].into_iter()));
    assert_ne!(editor.items(), before);
    assert_eq!(
        texts(&editor),
        ["a wire of `n1` ends on nothing at (16, 10)"]
    );

    // It loses `q`, and the wire that was on it is on nothing.
    changed.ports.retain(|port| port.name != "q");
    editor.set_parts(Parts::with_modules([&changed].into_iter()));
    let now = texts(&editor);
    assert!(
        now.contains(&"a wire of `n1` ends on nothing at (12, 10)".to_owned()),
        "{now:?}"
    );

    // The module goes from the project altogether.
    editor.set_parts(Parts::library());
    let now = texts(&editor);
    assert!(
        now.contains(
            &"instance `counter_0` is of `counter`, which is not a block or a module of the project"
                .to_owned()
        ),
        "{now:?}"
    );
    // What is left can still be selected by its wire and removed.
    editor.set_tool(Tool::Select);
    assert!(editor.module().instances.iter().any(|each| each.id == id));
}

#[test]
fn a_drawing_that_disagrees_opens_and_can_be_put_right() {
    let crossed = COUNTER.replace(
        r#"Wire(id: "w_one", net: "n_one""#,
        r#"Wire(id: "w_one", net: "n_next""#,
    );
    let wrong = "a wire of `next` reaches inc.B at (12, 8), which is connected to `one`";
    let module = read_module(&crossed).unwrap();
    assert_eq!(
        Editor::new(module.clone(), 1280.0, 720.0, 1).err().unwrap(),
        wrong
    );
    let mut editor = usual(Editor::open(module, Parts::library(), 1280.0, 720.0, 1).unwrap());
    let listed = texts(&editor);
    assert!(listed.contains(&wrong.to_owned()), "{listed:?}");

    // What has nothing to do with it can be done.
    assert!(editor.set("u_reg", "name", "state"));
    // What would add to it cannot: a second wire of the wrong net.
    editor.set_tool(Tool::Wire);
    editor.pointer_down(18.0 * 16.0, 8.0 * 16.0, Button::Left, false);
    editor.pointer_move(18.0 * 16.0, 10.0 * 16.0);
    editor.pointer_up(19.0 * 16.0, 10.0 * 16.0);
    assert!(editor.message().is_some());
    assert_eq!(editor.module().geometry.wires.len(), 9);

    // Removing the wire puts it right; then nothing wrong is let in.
    editor.set_tool(Tool::Select);
    click(&mut editor, 10.0, 8.0);
    assert!(editor.key("Delete", false, false));
    assert!(!texts(&editor).iter().any(|text| text.contains("reaches")));
    assert_eq!(editor.module().geometry.wires.len(), 8);

    // A module that is not well formed does not open at all.
    let twice = COUNTER.replace(r#"id: "u_one""#, r#"id: "u_inc""#);
    let error = Editor::open(
        read_module(&twice).unwrap(),
        Parts::library(),
        640.0,
        400.0,
        1,
    );
    assert_eq!(
        error.err().unwrap(),
        "the ID `u_inc` is used more than once"
    );
}

#[test]
fn values_are_written_as_bits_or_hex() {
    for (bits, text) in [
        ("1", "1"),
        ("x", "x"),
        ("", ""),
        ("101", "5"),
        ("00001111", "0f"),
        ("0001xxxx", "1x"),
        ("zzzzzzzz", "zz"),
        ("000x", "X"),
        ("10zz1", "1X"),
        ("1111000010100101", "f0a5"),
    ] {
        assert_eq!(written(bits), text, "{bits}");
    }
}

#[test]
fn while_simulating_wires_show_what_they_carry() {
    let mut editor = counter();
    let plain = editor.items();
    let styles = |items: &[Item], wanted: Style| {
        let lines = items
            .iter()
            .filter(|item| matches!(item, Item::Line { style, .. } if *style == wanted));
        lines.count()
    };
    assert_eq!(styles(&plain, Style::One) + styles(&plain, Style::Zero), 0);

    let bits = [
        ("p_clk", "1"),
        ("p_en", "0"),
        ("p_rst", "x"),
        ("p_wrap", "z"),
        ("p_q", "00001111"),
        ("n_next", "0001xxxx"),
        ("n_one", "00000001"),
    ];
    editor.set_values(Some(Values {
        bits: bits
            .iter()
            .map(|(id, bits)| ((*id).to_owned(), (*bits).to_owned()))
            .collect(),
        ..Values::default()
    }));
    let live = editor.items();
    // Each one bit wire is three segments, or one for `wrap`, and the
    // line of its port: in the color of its value.
    assert_eq!(styles(&live, Style::One), 4, "clk");
    assert_eq!(styles(&live, Style::Zero), 4, "en");
    // Which is which: the first stretch of `clk` is 1, of `en` 0.
    for (y, style) in [(10.0, Style::One), (12.0, Style::Zero)] {
        let stretch = Item::Line {
            from: (2.0 * 16.0, y * 16.0),
            to: (if y == 10.0 { 19.0 } else { 20.0 } * 16.0, y * 16.0),
            style,
        };
        assert!(live.contains(&stretch), "{stretch:?}");
    }
    assert_eq!(styles(&live, Style::Unknown), 4, "rst");
    assert_eq!(styles(&live, Style::Floating), 2, "wrap");
    // Nothing one bit wide is left in the plain color; buses keep theirs.
    assert_eq!(styles(&live, Style::Wire), 0);
    assert_eq!(styles(&live, Style::Bus), styles(&plain, Style::Bus));
    assert_eq!(styles(&live, Style::Port), 1, "only the port of the bus q");

    // Values are written above every port, and where a bus leaves the
    // pin that drives it: the constant, the adder and the register.
    let mut written: Vec<&str> = live
        .iter()
        .filter_map(|item| match item {
            Item::Text {
                text,
                style: Style::Live,
                ..
            } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    written.sort_unstable();
    assert_eq!(written, ["0", "01", "0f", "0f", "1", "1x", "x", "z"]);
    // Beside the adder's output, at (16, 7): just right of the pin and
    // above the wire.
    assert!(live.contains(&Item::Text {
        at: (16.2 * 16.0, 6.55 * 16.0),
        text: "1x".into(),
        size: 0.55 * 16.0,
        align: creda_schem::draw::Align::Start,
        style: Style::Live,
    }));
    // Everything else is drawn as it was.
    assert_eq!(live.len(), plain.len() + 8);

    // Taken away, the sheet is as it was.
    editor.set_values(None);
    assert_eq!(editor.items(), plain);
}

#[test]
fn a_press_on_an_input_is_reported_while_simulating() {
    let mut editor = counter();
    // Not simulating: a press on a port only selects it.
    click(&mut editor, 1.2, 12.0);
    assert_eq!(editor.take_pressed_input(), None);

    editor.set_values(Some(Values::default()));
    click(&mut editor, 1.2, 12.0);
    assert_eq!(editor.properties().title, "port en");
    assert_eq!(editor.take_pressed_input().as_deref(), Some("p_en"));
    assert_eq!(editor.take_pressed_input(), None, "once");
    // An output is not an input, nor is an instance.
    click(&mut editor, 40.8, 8.0);
    assert_eq!(editor.properties().title, "port q");
    assert_eq!(editor.take_pressed_input(), None);
    click(&mut editor, 24.0, 9.5);
    assert_eq!(editor.take_pressed_input(), None);
    // Dragged, the port moves and is not pressed.
    editor.pointer_down(1.2 * 16.0, 12.0 * 16.0, Button::Left, false);
    editor.pointer_move(1.2 * 16.0, 13.0 * 16.0);
    editor.pointer_move(1.2 * 16.0, 17.0 * 16.0);
    editor.pointer_up(1.2 * 16.0, 17.0 * 16.0);
    assert_eq!(editor.take_pressed_input(), None);
}

#[test]
fn probes_are_put_on_and_kept_in_the_file() {
    let mut editor = counter();
    // On the net `next`, by its wire and the key; on the port `q`, by
    // the properties; on `clk`, by its port and the key.
    click(&mut editor, 18.0, 8.0);
    assert_eq!(field(&editor.properties().fields, "probe").value, "none");
    assert!(editor.key("p", false, false));
    assert_eq!(field(&editor.properties().fields, "probe").value, "hex");
    assert!(editor.set("p_q", "probe", "signed"));
    click(&mut editor, 1.2, 10.0);
    assert!(editor.key("P", false, false));
    assert_eq!(
        field(&editor.properties().fields, "probe").choices,
        ["none", "hex", "binary", "decimal", "signed"]
    );
    let probes: Vec<(&str, Radix)> = editor
        .module()
        .probes
        .iter()
        .map(|probe| (probe.of.as_str(), probe.radix))
        .collect();
    assert_eq!(
        probes,
        [
            ("n_next", Radix::Hex),
            ("p_q", Radix::Signed),
            ("p_clk", Radix::Hex)
        ]
    );
    let ids: Vec<String> = editor
        .module()
        .probes
        .iter()
        .map(|probe| probe.id.clone())
        .collect();
    assert!(
        ids.iter().all(|id| id.starts_with("b_") && id.len() == 6),
        "{ids:?}"
    );

    // In the file: a list of their own, in their order, after the nets.
    let text = write_module(editor.module());
    let wanted = format!(
        "  probes: [\n    Probe(id: \"{}\", of: \"n_next\", radix: Hex),\n    Probe(id: \"{}\", of: \"p_q\", radix: Signed),\n    Probe(id: \"{}\", of: \"p_clk\", radix: Hex),\n  ],\n  geometry: Geometry(\n",
        ids[0], ids[1], ids[2]
    );
    assert!(text.contains(&wanted), "{text}");
    assert_eq!(read_module(&text).unwrap(), *editor.module());
    assert_eq!(write_module(&read_module(&text).unwrap()), text);
    // Without the list, the file is the counter's, to the byte: a
    // module with no probes is written as before there were any.
    assert_eq!(text.replace(&wanted, "  geometry: Geometry(\n"), COUNTER);
    assert_eq!(creda_schem::file::format_of([editor.module()]), 2);
    assert_eq!(
        creda_schem::file::format_of([&read_module(COUNTER).unwrap()]),
        1
    );

    // Each is marked on the sheet: on the port, or on the first stretch
    // of the net's wire.
    let marks: Vec<(f64, f64)> = editor
        .items()
        .iter()
        .filter_map(|item| match item {
            Item::Marker {
                at,
                style: Style::Probe,
                ..
            } => Some(*at),
            _ => None,
        })
        .collect();
    assert_eq!(marks.len(), 3);
    assert!(
        marks.contains(&(2.0 * 16.0, 10.0 * 16.0)),
        "clk, on its port: {marks:?}"
    );
    assert!(
        marks.contains(&(17.0 * 16.0, 7.0 * 16.0)),
        "next, mid first stretch: {marks:?}"
    );

    // Changed, moved and taken off, from the panel and from outside.
    assert!(editor.set("p_q", "probe", "binary"));
    assert_eq!(editor.module().probes[1].radix, Radix::Bin);
    assert!(editor.run(&[Command::MoveProbe {
        id: ids[2].clone(),
        index: 0
    }]));
    assert_eq!(editor.module().probes[0].of, "p_clk");
    assert!(editor.set("n_next", "probe", "none"));
    assert!(
        editor.set("n_next", "probe", "none"),
        "already none is no change"
    );
    assert_eq!(editor.module().probes.len(), 2);
    assert!(!editor.set("p_q", "probe", "octal"));
    assert_eq!(
        editor.message(),
        Some("`octal` is not a way to write a probe's value")
    );
    assert!(!editor.run(&[Command::RemoveProbe {
        id: "b_gone".into()
    }]));
    assert_eq!(editor.message(), Some("there is no probe `b_gone`"));

    // Every step undone, the counter is as it began.
    while editor.undo() {}
    assert_eq!(write_module(editor.module()), COUNTER);

    // With nothing or an instance selected, the key says what it needs.
    editor.key("Escape", false, false);
    editor.key("p", false, false);
    assert_eq!(editor.message(), Some("select a wire or a port to probe"));
}

#[test]
fn a_signal_is_selected_whole() {
    let mut editor = counter();
    let chosen = |editor: &Editor| editor.selection().map(str::to_owned).collect::<Vec<_>>();
    // A net: every wire of it. `q` is a port with three wires.
    editor.select_signal("p_q");
    assert_eq!(chosen(&editor), ["p_q", "w_q", "w_qall", "w_qfb"]);
    assert_eq!(editor.selected_signal().as_deref(), Some("p_q"));
    assert_eq!(
        editor.properties().title,
        "port q",
        "several wires of one net are that net"
    );
    editor.select_signal("n_next");
    assert_eq!(chosen(&editor), ["w_next"]);
    assert_eq!(editor.selected_signal().as_deref(), Some("n_next"));
    // The tool in hand is given up for it.
    editor.set_tool(Tool::Wire);
    editor.select_signal("p_clk");
    assert_eq!(
        (editor.status().tool.as_str(), chosen(&editor)),
        ("select", vec!["p_clk".to_owned(), "w_clk".to_owned()])
    );
    // What is not there selects nothing.
    editor.select_signal("n_gone");
    assert!(chosen(&editor).is_empty());
    assert_eq!(editor.selected_signal(), None);

    // By hand: one wire, or a port, is its signal; wires of two nets,
    // or a wire and an instance, are none.
    click(&mut editor, 18.0, 8.0);
    assert_eq!(editor.selected_signal().as_deref(), Some("n_next"));
    editor.pointer_down(10.0 * 16.0, 8.0 * 16.0, Button::Left, true);
    editor.pointer_up(10.0 * 16.0, 8.0 * 16.0);
    assert_eq!(chosen(&editor), ["w_next", "w_one"]);
    assert_eq!(editor.selected_signal(), None);
    assert_eq!(editor.properties().title, "2 selected");
    click(&mut editor, 24.0, 9.5);
    assert_eq!(editor.selected_signal(), None);
    // Two wires of one net, picked one by one.
    click(&mut editor, 33.5, 8.0);
    editor.pointer_down(28.0 * 16.0, 12.0 * 16.0, Button::Left, true);
    editor.pointer_up(28.0 * 16.0, 12.0 * 16.0);
    assert_eq!(chosen(&editor), ["w_q", "w_qall"]);
    assert_eq!(editor.selected_signal().as_deref(), Some("p_q"));
    // And a probe put on them is on the net.
    assert!(editor.key("p", false, false));
    assert_eq!(editor.module().probes[0].of, "p_q");
}

#[test]
fn a_probe_follows_its_net_and_goes_with_its_port() {
    let mut editor = counter();
    assert!(editor.set("n_one", "probe", "decimal"));
    assert!(editor.set("p_en", "probe", "hex"));
    // What has a probe cannot be taken away from under it.
    let refused = editor.run(&[Command::MergeNets {
        keep: "n_next".into(),
        absorb: "n_one".into(),
    }]);
    assert!(!refused);
    assert_eq!(editor.message(), Some("`n_one` still has a probe"));

    // A wire from `one` to `next` makes them one net; the probe is then
    // on what is left, in the same place in the order, written as it was.
    editor.set_tool(Tool::Wire);
    // Below the adder, clear of its carry in, and across the clock.
    click(&mut editor, 10.0, 8.0);
    click(&mut editor, 10.0, 11.0);
    click(&mut editor, 18.0, 11.0);
    click(&mut editor, 18.0, 9.0);
    assert_eq!(editor.message(), None);
    assert_eq!(editor.module().nets.len(), 1);
    let kept = editor.module().nets[0].id.clone();
    let probes: Vec<(&str, Radix)> = editor
        .module()
        .probes
        .iter()
        .map(|p| (p.of.as_str(), p.radix))
        .collect();
    assert_eq!(probes, [(kept.as_str(), Radix::Dec), ("p_en", Radix::Hex)]);
    assert_eq!(editor.module().problems(), Vec::<String>::new());
    assert!(editor.undo());
    assert_eq!(editor.module().probes[0].of, "n_one");

    // The other way about: the probe is on the net that goes. It moves
    // to the one that stays, in its row, written as it was.
    assert!(editor.set("n_one", "probe", "none"));
    assert!(editor.set("n_next", "probe", "binary"));
    assert!(editor.run(&[Command::MoveProbe {
        id: editor.module().probes[1].id.clone(),
        index: 0
    }]));
    assert_eq!(editor.module().probes[0].of, "n_next");
    let join = |editor: &mut Editor| {
        editor.set_tool(Tool::Wire);
        click(editor, 10.0, 8.0);
        click(editor, 10.0, 11.0);
        click(editor, 18.0, 11.0);
        click(editor, 18.0, 9.0);
        assert_eq!(editor.message(), None);
    };
    join(&mut editor);
    let probes: Vec<(&str, Radix)> = editor
        .module()
        .probes
        .iter()
        .map(|p| (p.of.as_str(), p.radix))
        .collect();
    assert_eq!(probes, [("n_one", Radix::Bin), ("p_en", Radix::Hex)]);
    assert!(editor.undo());
    // Both probed: the one that stays keeps its own, and the other's goes.
    assert!(editor.set("n_one", "probe", "decimal"));
    join(&mut editor);
    let probes: Vec<(&str, Radix)> = editor
        .module()
        .probes
        .iter()
        .map(|p| (p.of.as_str(), p.radix))
        .collect();
    assert_eq!(probes, [("p_en", Radix::Hex), ("n_one", Radix::Dec)]);
    assert!(editor.undo());
    // A port or net cannot be taken away from under its probe.
    assert!(!editor.run(&[Command::RemoveNet {
        id: "n_next".into()
    }]));
    assert_eq!(
        editor.message(),
        Some("`n_next` is still connected to instance `inc`")
    );
    let mut bare = empty("m", Parts::library());
    bare.set_tool(Tool::Port(Dir::In));
    click(&mut bare, 4.0, 4.0);
    assert!(bare.key("p", false, false));
    let port = bare.module().ports[0].id.clone();
    assert!(!bare.run(&[
        Command::SetPlace {
            of: port.clone(),
            place: None
        },
        Command::RemovePort { id: port.clone() },
    ]));
    assert_eq!(
        bare.message(),
        Some(format!("`{port}` still has a probe").as_str())
    );

    // A port deleted takes its probe with it, in the one step.
    let mut editor = empty("m", Parts::library());
    editor.set_tool(Tool::Port(Dir::In));
    click(&mut editor, 4.0, 4.0);
    assert!(editor.key("p", false, false));
    assert_eq!(editor.module().probes.len(), 1);
    assert!(editor.key("Delete", false, false));
    assert_eq!(editor.message(), None);
    assert!(editor.module().probes.is_empty() && editor.module().ports.is_empty());
    assert!(editor.undo());
    assert_eq!(
        (editor.module().probes.len(), editor.module().ports.len()),
        (1, 1)
    );

    // A file whose probes make no sense does not open.
    for (bad, reason) in [
        (
            r#"Probe(id: "b_a", of: "n_gone", radix: Hex)"#,
            "probe `b_a` is on `n_gone`, which is not a port or net",
        ),
        (
            r#"Probe(id: "x_a", of: "p_q")"#,
            "a probe has the ID `x_a`, which should be `b_` and lower case letters or digits",
        ),
        (
            r#"Probe(id: "b_a", of: "p_q"), Probe(id: "b_b", of: "p_q", radix: Bin)"#,
            "`p_q` has more than one probe",
        ),
    ] {
        let text = COUNTER.replace(
            "  geometry: Geometry(",
            &format!("  probes: [{bad}],\n  geometry: Geometry("),
        );
        let error = Editor::open(
            read_module(&text).unwrap(),
            Parts::library(),
            640.0,
            400.0,
            1,
        );
        assert_eq!(error.err().unwrap(), reason);
    }
}
