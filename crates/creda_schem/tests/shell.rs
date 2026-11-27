//! What the page around the canvas asks of the editor: ports from the
//! palette, the properties of what is selected, the list of problems,
//! and modules of the project used as parts.

use creda_schem::draw::{Item, Style, Values, written};
use creda_schem::editor::{Button, Editor, Field, Tool};
use creda_schem::file::{read_module, write_module};
use creda_schem::model::{Dir, Module};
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
    assert!(field(fields, "CLK").fixed);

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
        ("counter1", "counter")
    );
    let id = instance.id.clone();

    // Its parameters and pins are those of the module.
    editor.set_tool(Tool::Select);
    click(&mut editor, 10.0, 11.5);
    let fields = editor.properties().fields;
    assert_eq!(field(&fields, "WIDTH").hint, "8");
    for pin in ["clk", "rst", "en", "q", "wrap"] {
        assert_eq!(field(&fields, pin).value, "not connected");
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
            &"instance `counter1` is of `counter`, which is not a block or a module of the project"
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
