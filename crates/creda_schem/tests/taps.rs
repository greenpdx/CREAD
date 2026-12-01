//! Taps and joins: some of the bits of a bus taken by a tap, and wires
//! joined into a bus, each put down by the editor from a field of the
//! properties of what is selected.

use std::collections::BTreeMap;

use creda_schem::editor::Editor;
use creda_schem::file::read_module;
use creda_schem::lower;
use creda_schem::model::{Module, Project};

const COUNTER: &str = include_str!("../../../tests/projects/counter/modules/counter.ron");

fn editor() -> Editor {
    Editor::new(read_module(COUNTER).unwrap(), 800.0, 600.0, 1).unwrap()
}

fn lowered(module: &Module) -> Result<usize, String> {
    let project = Project {
        name: module.name.clone(),
        top: module.name.clone(),
        modules: BTreeMap::from([(module.name.clone(), module.clone())]),
    };
    let design = lower(&project).map_err(|error| error.to_string())?;
    Ok(design.modules[design.top].instances.len())
}

/// Whether a field is among the properties of what is selected.
fn offered(editor: &Editor, key: &str) -> bool {
    let fields = editor.properties().fields;
    fields.iter().any(|field| field.key == key)
}

#[test]
fn a_tap_takes_some_of_the_bits_of_a_bus() {
    let mut editor = editor();
    // Offered for what is more than a bit wide.
    editor.select_signal("p_q");
    assert!(offered(&editor, "tap"));
    editor.select_signal("n_next");
    assert!(offered(&editor, "tap"));
    editor.select_signal("p_clk");
    assert!(!offered(&editor, "tap"));

    editor.select_signal("p_q");
    assert!(editor.set("p_q", "tap", "7:4"), "{:?}", editor.message());
    let module = editor.module().clone();
    let tap = module
        .instances
        .iter()
        .find(|each| each.of == "slice")
        .unwrap();
    assert_eq!(tap.name, "slice_0");
    let params: Vec<String> = tap
        .params
        .iter()
        .map(|(name, value)| format!("{name}={value}"))
        .collect();
    assert_eq!(params, ["IN_WIDTH=WIDTH", "OFFSET=4", "WIDTH=4"]);
    let net = module.nets.iter().find(|net| net.name == "q_7_4").unwrap();
    assert_eq!(net.width.to_string(), "4");
    assert_eq!(
        tap.conn,
        BTreeMap::from([
            ("A".to_owned(), "p_q".to_owned()),
            ("Y".to_owned(), net.id.clone())
        ])
    );
    // It is drawn: joined to the bus, with a short wire out to take on
    // from, whose far end is all that is unfinished.
    assert_eq!(module.geometry.wires.len(), 11);
    let problems: Vec<String> = editor
        .problems()
        .into_iter()
        .map(|problem| problem.text)
        .collect();
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0].contains("q_7_4"), "{problems:?}");
    // The tap is what is selected, and one undo takes it all away.
    assert_eq!(editor.selection().collect::<Vec<_>>(), [tap.id.as_str()]);
    assert_eq!(lowered(&module), Ok(5));
    assert!(editor.undo());
    assert_eq!(*editor.module(), read_module(COUNTER).unwrap());
    assert!(editor.redo());

    // One bit, written alone or in brackets. It goes below the first.
    assert!(editor.set("p_q", "tap", " [0] "));
    let module = editor.module();
    let bit = module.nets.iter().find(|net| net.name == "q_0").unwrap();
    assert_eq!(bit.width.to_string(), "1");
    let place = |name: &str| {
        let instance = module
            .instances
            .iter()
            .find(|each| each.name == name)
            .unwrap();
        let place = module
            .geometry
            .places
            .iter()
            .find(|place| place.of == instance.id);
        place.map(|place| (place.x, place.y)).unwrap()
    };
    assert_eq!(place("slice_0").0, place("slice_1").0);
    assert!(place("slice_1").1 > place("slice_0").1);
    assert_eq!(lowered(module), Ok(6));
    // The same bits again are another tap and another net.
    assert!(editor.set("p_q", "tap", "7:4"));
    assert!(editor.module().nets.iter().any(|net| net.name == "q_7_4_1"));
}

#[test]
fn a_tap_that_cannot_be_says_why() {
    let mut editor = editor();
    let before = editor.module().clone();
    for (range, why) in [
        (
            "8",
            "bits 8 to 8 are past the end of `q`, which is 8 bits wide",
        ),
        (
            "11:8",
            "bits 11 to 8 are past the end of `q`, which is 8 bits wide",
        ),
        (
            "4:7",
            "`4:7` is not a range of bits: write it as 7:4, or as 3 for one bit",
        ),
        (
            "top",
            "`top` is not a range of bits: write it as 7:4, or as 3 for one bit",
        ),
        (
            "",
            "`` is not a range of bits: write it as 7:4, or as 3 for one bit",
        ),
    ] {
        assert!(!editor.set("p_q", "tap", range));
        assert_eq!(editor.message(), Some(why));
    }
    assert_eq!(*editor.module(), before);

    // A bus made narrower under a tap: the tap is past its end, and
    // the project is not a circuit, with the widths named.
    assert!(editor.set("p_q", "tap", "7:4"));
    assert!(editor.set("", "default:WIDTH", "4"));
    assert_eq!(
        lowered(editor.module()).unwrap_err(),
        "module `counter`: instance `slice_0`: bits 7 to 4 are past the end of its input, which is 4 bits wide"
    );
}

#[test]
fn wires_are_joined_into_a_bus_the_upper_bits_at_the_top() {
    let mut editor = editor();
    // The low half of the count, tapped first and so higher on the
    // sheet, and the high half under it.
    assert!(editor.set("p_q", "tap", "3:0"));
    assert!(editor.set("p_q", "tap", "7:4"));
    let net = |editor: &Editor, name: &str| {
        let nets = &editor.module().nets;
        nets.iter().find(|net| net.name == name).unwrap().id.clone()
    };
    let (low_half, high_half) = (net(&editor, "q_3_0"), net(&editor, "q_7_4"));
    // One net selected is nothing to join.
    editor.select_signal(&low_half);
    assert!(!offered(&editor, "join"));
    assert!(!editor.set("", "join", "swapped"));
    assert_eq!(
        editor.message(),
        Some("select wires of two nets or more to join")
    );
    // Both: the wire out of each tap.
    let out_of = |editor: &Editor, net: &str| {
        let wires = &editor.module().geometry.wires;
        wires
            .iter()
            .find(|wire| wire.net == net)
            .unwrap()
            .id
            .clone()
    };
    let (first, second) = (out_of(&editor, &low_half), out_of(&editor, &high_half));
    editor.select(&first);
    editor.select_also(&second);
    assert!(offered(&editor, "join"));
    for (name, why) in [
        (
            "2nd",
            "`2nd` cannot name a bus: letters, digits and `_`, not starting with a digit",
        ),
        ("next", "there is already a port or net `next`"),
    ] {
        assert!(!editor.set("", "join", name));
        assert_eq!(editor.message(), Some(why));
    }
    let before = editor.module().clone();
    assert!(editor.set("", "join", "swapped"), "{:?}", editor.message());
    let module = editor.module().clone();
    let join = module
        .instances
        .iter()
        .find(|each| each.of == "join")
        .unwrap();
    // The one higher on the sheet is the upper bits: the count's two
    // halves change places.
    assert_eq!(
        (join.conn["A"].as_str(), join.conn["B"].as_str()),
        (low_half.as_str(), high_half.as_str())
    );
    let bus = module
        .nets
        .iter()
        .find(|net| net.name == "swapped")
        .unwrap();
    assert_eq!(
        (bus.width.to_string().as_str(), join.conn["Y"].as_str()),
        ("8", bus.id.as_str())
    );
    assert_eq!(editor.selection().collect::<Vec<_>>(), [join.id.as_str()]);
    // Drawn: a wire on to each pin from where each was picked up, and
    // one out. What is unfinished is the end of that one.
    let problems: Vec<String> = editor
        .problems()
        .into_iter()
        .map(|problem| problem.text)
        .collect();
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0].contains("swapped"), "{problems:?}");
    assert_eq!(lowered(&module), Ok(7));
    assert!(editor.undo());
    assert_eq!(*editor.module(), before);
}

#[test]
fn three_are_joined_by_one_joiner_and_widths_add_up() {
    let mut editor = editor();
    // A wire of each: a bus whose width is the module's parameter, and
    // two single bits.
    editor.select("w_next");
    editor.select_also("w_clk");
    editor.select_also("w_rst");
    assert!(editor.set("", "join", "all"), "{:?}", editor.message());
    let module = editor.module().clone();
    let joins: Vec<_> = module
        .instances
        .iter()
        .filter(|each| each.of == "join")
        .collect();
    // One joiner, of three.
    assert_eq!(joins.len(), 1);
    let join = joins[0];
    assert_eq!(join.params["INPUTS"].to_string(), "3");
    let all = module.nets.iter().find(|net| net.name == "all").unwrap();
    // In terms of the parameter still, so that it follows it.
    assert!(all.width.to_string().contains("WIDTH"), "{}", all.width);
    assert_eq!(all.width.eval(&module.default_params()), Ok(10));
    assert_eq!(lowered(&module), Ok(6), "two cells for a join of three");
    // The top of the three on the sheet is the top bits. Each is taken
    // where its wire ends furthest right: `clk` at the register's
    // first pin, `next` at its second, `rst` at its fourth.
    assert_eq!(
        [
            join.conn["A"].as_str(),
            join.conn["B"].as_str(),
            join.conn["C"].as_str()
        ],
        ["p_clk", "n_next", "p_rst"]
    );
    assert_eq!(join.params["B_WIDTH"].to_string(), "WIDTH");
    // Its properties have a width for each input it has, and no more.
    editor.select(&join.id.clone());
    let widths: Vec<String> = editor
        .properties()
        .fields
        .into_iter()
        .filter(|field| field.label.ends_with("_WIDTH"))
        .map(|field| field.label)
        .collect();
    assert_eq!(widths, ["A_WIDTH", "B_WIDTH", "C_WIDTH"]);
}

#[test]
fn the_upper_bits_are_the_higher_on_the_sheet_wherever_along_it() {
    let mut editor = editor();
    // The count's wire ends far to the right, at its port, and above
    // the reset's, which ends at the register. Higher is what counts,
    // not further along.
    editor.select("w_q");
    editor.select_also("w_rst");
    assert!(editor.set("", "join", "both"), "{:?}", editor.message());
    let module = editor.module();
    let join = module
        .instances
        .iter()
        .find(|each| each.of == "join")
        .unwrap();
    assert_eq!(
        (join.conn["A"].as_str(), join.conn["B"].as_str()),
        ("p_q", "p_rst")
    );
}

#[test]
fn a_tap_is_put_down_clear_of_what_is_there() {
    // A constant sits just under the bus, where a tap would first go.
    // Nothing of the two would touch, so nothing would refuse it: the
    // tap would lie half across the constant.
    let module = read_module(
        r#"Module(
  name: "near",
  ports: [
    Port(id: "p_q", name: "q", dir: In, width: 8),
    Port(id: "p_k", name: "k", dir: Out, width: 1),
  ],
  instances: [
    Inst(id: "u_k", name: "k1", of: "const", conn: {"Y": "p_k"}),
  ],
  geometry: Geometry(
    places: [
      Place(of: "p_k", x: 20, y: 8, rot: 0),
      Place(of: "p_q", x: 2, y: 4, rot: 0),
      Place(of: "u_k", x: 6, y: 7, rot: 0),
    ],
    wires: [
      Wire(id: "w_k", net: "p_k", path: [(10, 8), (20, 8)]),
      Wire(id: "w_q", net: "p_q", path: [(2, 4), (16, 4)]),
    ],
  ),
)"#,
    )
    .unwrap();
    let mut editor = Editor::new(module, 800.0, 600.0, 1).unwrap();
    assert!(editor.set("p_q", "tap", "0"), "{:?}", editor.message());
    let module = editor.module();
    let tap = module
        .instances
        .iter()
        .find(|each| each.of == "slice")
        .unwrap();
    let place = |id: &str| {
        let found = module.geometry.places.iter().find(|place| place.of == id);
        found.map(|place| (place.x, place.y)).unwrap()
    };
    let at = place(&tap.id);
    for other in module
        .geometry
        .places
        .iter()
        .filter(|place| place.of != tap.id)
    {
        let apart = (other.x - at.0).abs() >= 6 || (other.y - at.1).abs() >= 3;
        assert!(
            apart,
            "the tap at {at:?} is on `{}` at {:?}",
            other.of,
            (other.x, other.y)
        );
    }
    assert!(at.1 >= place("u_k").1 + 3, "{at:?}");
    // And it is still joined to the bus.
    assert_eq!(module.geometry.wires.len(), 4);
}
