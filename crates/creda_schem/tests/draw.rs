//! Drawing: the display list of a module through a view.
//!
//! The lists for the starter blocks and for the counter are kept in
//! `tests/golden`. After a deliberate change to how things are drawn, run
//! the tests with `CREDA_BLESS=1` to write them again, and read the
//! difference before committing it.

use std::collections::BTreeMap;
use std::path::PathBuf;

use creda_schem::draw::{Item, SMALLEST_TEXT, Scene, Style, dump};
use creda_schem::file::read_module;
use creda_schem::geometry::{dangling_ends, disagreements, unrouted};
use creda_schem::library;
use creda_schem::model::{Instance, Module, Net, Place, Wire};
use creda_schem::symbol::LibrarySymbols;
use creda_schem::view::{Rect, View};

const COUNTER: &str = include_str!("../../../tests/projects/counter/modules/counter.ron");

fn counter() -> Module {
    read_module(COUNTER).unwrap()
}

fn scene(module: &Module) -> Scene {
    Scene::new(module, &LibrarySymbols)
}

fn empty() -> Module {
    read_module(r#"Module(name: "m", params: [], ports: [], instances: [], nets: [], geometry: Geometry(places: [], wires: []))"#)
        .unwrap()
}

fn instance(id: &str, name: &str, of: &str) -> Instance {
    Instance {
        id: id.into(),
        name: name.into(),
        of: of.into(),
        params: BTreeMap::new(),
        conn: BTreeMap::new(),
        note: String::new(),
    }
}

/// A module of one instance of a block, at (2, 2).
fn one(block: &str, rot: u16) -> Module {
    let mut module = empty();
    module.instances.push(instance("u_x", "u1", block));
    module.geometry.places.push(Place {
        of: "u_x".into(),
        x: 2,
        y: 2,
        rot,
    });
    module
}

/// A view with the sheet's origin at the top left of a 640 by 400 screen.
fn view(zoom: f64) -> View {
    View {
        origin: (0.0, 0.0),
        zoom,
        size: (640.0, 400.0),
    }
}

/// Compares text with a file of `tests/golden`, or writes the file if
/// `CREDA_BLESS` is set.
fn golden(name: &str, text: &str) {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/golden")
        .join(name);
    if std::env::var_os("CREDA_BLESS").is_some() {
        std::fs::write(&path, text).unwrap();
        return;
    }
    let kept = std::fs::read_to_string(&path).unwrap_or_default();
    if kept != text {
        let line = kept
            .lines()
            .zip(text.lines())
            .position(|(a, b)| a != b)
            .unwrap_or(kept.lines().count().min(text.lines().count()));
        panic!(
            "{name} differs from line {}:\n  kept: {:?}\n  now:  {:?}\nrun with CREDA_BLESS=1 if the change is meant",
            line + 1,
            kept.lines().nth(line),
            text.lines().nth(line)
        );
    }
}

#[test]
fn starter_blocks_draw_as_kept() {
    let mut text = String::new();
    for block in library::blocks() {
        for zoom in [2.0, 8.0, 16.0, 40.0] {
            text += &format!("== {} at {zoom} pixels a unit\n", block.name);
            text += &dump(&scene(&one(block.name, 0)).draw(&view(zoom)));
        }
    }
    for rot in [90, 180, 270] {
        text += &format!("== reg turned {rot} at 40 pixels a unit\n");
        let mut view = view(40.0);
        view.origin = (-6.0, -6.0);
        text += &dump(&scene(&one("reg", rot)).draw(&view));
    }
    golden("blocks.txt", &text);
}

#[test]
fn the_counter_draws_as_kept() {
    let scene = scene(&counter());
    let mut view = view(1.0);
    view.fit(scene.bounds().unwrap());
    golden("counter.txt", &dump(&scene.draw(&view)));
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

/// The first of the ChipInventor problems: components huge compared to
/// the workspace. A symbol is as small as its pins allow, and a bus is
/// one line however wide it is.
#[test]
fn symbols_are_small_and_a_bus_is_one_line() {
    // Every starter block, at the zoom a new view opens with, is at most
    // 64 pixels wide and 16 pixels tall for each pin row and one more.
    for block in library::blocks() {
        let items = scene(&one(block.name, 0)).draw(&View::new(1280.0, 720.0));
        let rows = block
            .pins
            .iter()
            .filter(|pin| pin.dir == creda_schem::model::Dir::In)
            .count();
        let rows = rows.max(block.pins.len() - rows) as f64;
        let bodies: Vec<(f64, f64)> = items
            .iter()
            .filter_map(|item| match item {
                Item::Rect {
                    width,
                    height,
                    style: Style::Body,
                    ..
                } => Some((*width, *height)),
                _ => None,
            })
            .collect();
        assert_eq!(bodies.len(), 1, "{}", block.name);
        assert!(
            bodies[0].0 <= 64.0 && bodies[0].1 <= 16.0 * (rows + 1.0),
            "{}: {:?}",
            block.name,
            bodies[0]
        );
    }

    // The whole counter fits a laptop screen with every name readable,
    // and no symbol takes even a fiftieth of it.
    let module = counter();
    let scene_8 = scene(&module);
    let mut view = View::new(1280.0, 720.0);
    view.fit(scene_8.bounds().unwrap());
    let items = scene_8.draw(&view);
    for item in &items {
        match item {
            Item::Rect { width, height, .. } => {
                assert!(width * height < 1280.0 * 720.0 / 50.0, "{item:?}")
            }
            Item::Text { size, .. } => assert!(*size >= SMALLEST_TEXT),
            _ => {}
        }
    }
    assert_eq!(count(&items, Style::Name), 4);
    assert_eq!(count(&items, Style::PinName), 5 + 2 + 1 + 5);

    // The counter's `q`, `next` and `one` are WIDTH bits wide. They are
    // drawn as buses, a line a segment, and the drawing is the same at
    // 8 bits and at 64.
    assert_eq!(count(&items, Style::Bus), 3 + 1 + 1 + 2 + 4);
    assert_eq!(count(&items, Style::Wire), 3 + 3 + 3 + 1);
    let mut wide = module.clone();
    wide.params[0].default = 64.into();
    assert_eq!(scene(&wide).draw(&view), items);
    // At one bit they are plain wires.
    wide.params[0].default = 1.into();
    let narrow = scene(&wide).draw(&view);
    assert_eq!(
        (count(&narrow, Style::Bus), count(&narrow, Style::Wire)),
        (0, 21)
    );
}

#[test]
fn the_counter_is_fully_drawn() {
    let module = counter();
    assert_eq!(
        disagreements(&module, &LibrarySymbols),
        Vec::<String>::new()
    );
    assert_eq!(dangling_ends(&module, &LibrarySymbols), []);
    assert_eq!(unrouted(&module, &LibrarySymbols), []);
    let items = scene(&module).draw(&view(16.0));
    assert_eq!(count(&items, Style::Unrouted), 0);
    assert_eq!(count(&items, Style::Dangling), 0);
    assert_eq!(count(&items, Style::PinOpen), 0);
    // `q` leaves the register and branches to the adder and the reduce.
    let junctions: Vec<&Item> = items
        .iter()
        .filter(|item| matches!(item, Item::Marker { .. }))
        .collect();
    assert_eq!(
        junctions,
        [&Item::Marker {
            at: (28.0 * 16.0, 8.0 * 16.0),
            radius: 2.4,
            style: Style::Junction
        }]
    );
}

#[test]
fn what_is_left_to_draw_is_shown() {
    // With its wires taken off, each net is shown by thin lines that
    // join its pins: one fewer than it has pins.
    let mut module = counter();
    module.geometry.wires.clear();
    let items = scene(&module).draw(&view(16.0));
    let pins: usize = module
        .instances
        .iter()
        .map(|instance| instance.conn.len())
        .sum::<usize>()
        + module.ports.len();
    let signals = module.ports.len() + module.nets.len();
    assert_eq!(count(&items, Style::Unrouted), pins - signals);
    assert_eq!(count(&items, Style::Wire) + count(&items, Style::Bus), 0);

    // A wire into the open ends in a mark, and a pin that must be
    // connected and is not is drawn differently. Optional pins are not.
    let mut module = counter();
    module.geometry.wires.push(Wire {
        id: "w_stub".into(),
        net: "p_clk".into(),
        path: vec![(2, 10), (2, 20)],
        hand: false,
    });
    module.instances.push(instance("u_new", "fresh", "reg"));
    module.geometry.places.push(Place {
        of: "u_new".into(),
        x: 30,
        y: 2,
        rot: 0,
    });
    module.normalize();
    let items = scene(&module).draw(&view(16.0));
    let dangling: Vec<&Item> = items
        .iter()
        .filter(|item| {
            matches!(
                item,
                Item::Marker {
                    style: Style::Dangling,
                    ..
                }
            )
        })
        .collect();
    assert_eq!(
        dangling,
        [&Item::Marker {
            at: (32.0, 320.0),
            radius: 3.2,
            style: Style::Dangling
        }]
    );
    // CLK, D and Q; not EN and RST.
    assert_eq!(count(&items, Style::PinOpen), 3);
}

#[test]
fn detail_follows_the_zoom() {
    let scene = scene(&counter());
    let at = |zoom: f64| {
        let items = scene.draw(&View {
            origin: (-2.0, -2.0),
            zoom,
            size: (4000.0, 3000.0),
        });
        let texts = [Style::Name, Style::Kind, Style::PinName, Style::PortName]
            .map(|style| count(&items, style));
        (texts, count(&items, Style::Pin), count(&items, Style::Body))
    };
    // Close in, everything. Further out the labels stay big enough to
    // read while they fit, so they go one by one; the pins' names and
    // the ports' when pins are too close for them; then the pins. The
    // bodies and wires are always there. The adder's carry in and out
    // are two of the pins.
    assert_eq!(at(40.0), ([4, 4, 13, 5], 13, 4));
    assert_eq!(at(16.0), ([4, 4, 13, 5], 13, 4));
    assert_eq!(at(12.0), ([4, 4, 12, 5], 13, 4));
    assert_eq!(at(8.0), ([3, 3, 11, 5], 13, 4));
    assert_eq!(at(6.0), ([3, 3, 0, 0], 13, 4));
    assert_eq!(at(4.0), ([1, 2, 0, 0], 13, 4));
    assert_eq!(at(2.0), ([0, 0, 0, 0], 0, 4));
    assert_eq!(at(0.5), ([0, 0, 0, 0], 0, 4));

    // Grid dots are on every unit, then every 8th, then every 64th, and
    // start at the first one on screen.
    let grid = |zoom: f64, origin: (f64, f64)| match scene.draw(&View {
        origin,
        zoom,
        size: (640.0, 400.0),
    })[0]
    {
        Item::Grid { at, step } => (at, step),
        _ => panic!("the grid comes first"),
    };
    assert_eq!(grid(16.0, (0.0, 0.0)), ((0.0, 0.0), 16.0));
    assert_eq!(grid(16.0, (0.25, -3.5)), ((12.0, 8.0), 16.0));
    assert_eq!(grid(8.0, (0.0, 0.0)), ((0.0, 0.0), 8.0));
    assert_eq!(grid(4.0, (1.0, 9.0)), ((28.0, 28.0), 32.0));
    assert_eq!(grid(0.5, (-1.0, 0.0)), ((0.5, 0.0), 32.0));
}

/// A sheet of `side` by `side` registers, each wired to the next.
fn sheet(side: i32) -> Module {
    let mut module = empty();
    module.nets.push(Net {
        id: "n_a".into(),
        name: "a".into(),
        width: 1.into(),
        note: String::new(),
    });
    for row in 0..side {
        for column in 0..side {
            let id = format!("u_{row}x{column}");
            let mut each = instance(&id, &format!("r{row}_{column}"), "reg");
            each.conn.insert("D".into(), "n_a".into());
            module.instances.push(each);
            let (x, y) = (column * 10, row * 8);
            module.geometry.places.push(Place {
                of: id.clone(),
                x,
                y,
                rot: [0, 90, 180, 270][((row + column) % 4) as usize],
            });
            let wire = Wire {
                id: format!("w_{row}x{column}"),
                net: "n_a".into(),
                path: vec![(x + 5, y + 6), (x + 9, y + 6), (x + 9, y + 7)],
                hand: false,
            };
            module.geometry.wires.push(wire);
        }
    }
    module.normalize();
    assert_eq!(module.problems(), Vec::<String>::new());
    module
}

#[test]
fn what_is_off_screen_is_left_out() {
    let module = sheet(30);
    let scene = scene(&module);
    let everything = scene.bounds().unwrap();
    assert!(scene.len() > 30 * 30 * 3);

    // A view of everything has every instance in it.
    let mut whole = View::new(1280.0, 720.0);
    whole.fit(everything);
    assert_eq!(count(&scene.draw(&whole), Style::Body), 900);

    // Views of parts have what a look at every thing says they should,
    // and nothing in them is far off the screen.
    let mut seed = 1u64;
    let mut random = |bound: f64| {
        seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (seed >> 33) as f64 / (1u64 << 31) as f64 * bound
    };
    let (mut fewest, mut most) = (usize::MAX, 0);
    for _ in 0..300 {
        let zoom = 0.5 + random(40.0);
        let origin = (
            everything.x0 - 20.0 + random(340.0),
            everything.y0 - 20.0 + random(280.0),
        );
        let view = View {
            origin,
            zoom,
            size: (1280.0, 720.0),
        };
        let items = scene.draw(&view);

        let near = view.visible().grown(8.0);
        let expected = (0..scene.len())
            .filter(|&number| scene.index().bounds(number).intersects(&near))
            .count();
        // Bodies and wire segments and marks are an item for each thing.
        let things = count(&items, Style::Body)
            + count(&items, Style::Wire)
            + count(&items, Style::Unrouted)
            + count(&items, Style::Dangling)
            + count(&items, Style::Junction);
        assert_eq!(things, expected, "{view:?}");

        let reach = 8.0 * zoom + 6.0 * zoom;
        let screen = Rect {
            x0: -reach,
            y0: -reach,
            x1: 1280.0 + reach,
            y1: 720.0 + reach,
        };
        for item in &items {
            let at = match item {
                Item::Rect { x, y, .. } => (*x, *y),
                Item::Text { at, .. } | Item::Marker { at, .. } | Item::Circle { at, .. } => *at,
                Item::Line { .. } | Item::Grid { .. } => continue,
            };
            assert!(
                screen.contains(at),
                "{item:?} is far off screen in {view:?}"
            );
        }
        fewest = fewest.min(items.len());
        most = most.max(items.len());
    }
    // Close views draw a handful of things, far ones thousands.
    assert!(fewest < 60 && most > 3000, "{fewest} to {most}");
}

#[test]
fn junctions_are_where_wires_join_and_not_where_they_carry_on() {
    let marks = |paths: &[&[(i32, i32)]]| -> Vec<(f64, f64)> {
        let mut module = empty();
        module.nets.push(Net {
            id: "n_a".into(),
            name: "a".into(),
            width: 1.into(),
            note: String::new(),
        });
        module.nets.push(Net {
            id: "n_b".into(),
            name: "b".into(),
            width: 1.into(),
            note: String::new(),
        });
        for (number, path) in paths.iter().enumerate() {
            // The last wire of four is of another net.
            let net = if number == 3 { "n_b" } else { "n_a" };
            module.geometry.wires.push(Wire {
                id: format!("w_{number}"),
                net: net.into(),
                path: path.to_vec(),
                hand: false,
            });
        }
        let items = scene(&module).draw(&view(1.0));
        let junction = |item: &Item| match item {
            Item::Marker {
                at,
                style: Style::Junction,
                ..
            } => Some(*at),
            _ => None,
        };
        items.iter().filter_map(junction).collect()
    };
    // Two wires end to end carry on: no mark. A third makes a join.
    assert_eq!(marks(&[&[(0, 5), (10, 5)], &[(10, 5), (20, 5)]]), []);
    assert_eq!(
        marks(&[&[(0, 5), (10, 5)], &[(10, 5), (20, 5)], &[(10, 5), (10, 9)]]),
        [(10.0, 5.0)]
    );
    // An end on the middle of a wire, and on a corner of one.
    assert_eq!(
        marks(&[&[(0, 5), (20, 5)], &[(7, 5), (7, 9)]]),
        [(7.0, 5.0)]
    );
    assert_eq!(
        marks(&[&[(0, 5), (10, 5), (10, 0)], &[(10, 5), (15, 5)]]),
        [(10.0, 5.0)]
    );
    // Wires that cross in the middle of both are not joined, and a wire
    // of another net makes no join.
    assert_eq!(marks(&[&[(0, 5), (20, 5)], &[(7, 0), (7, 9)]]), []);
    assert_eq!(
        marks(&[
            &[(0, 5), (10, 5)],
            &[(10, 5), (20, 5)],
            &[(30, 0), (30, 9)],
            &[(40, 0), (40, 9)]
        ]),
        []
    );
}

/// Taps and a joiner, as the editor puts them down: four bits of the
/// count, one bit of it, and the two joined the other way up.
const TAPS: &str = r#"Module(
  name: "taps",
  params: [
    Param(name: "W", default: 8),
  ],
  ports: [
    Port(id: "p_q", name: "q", dir: In, width: "W"),
    Port(id: "p_y", name: "y", dir: Out, width: 5),
  ],
  instances: [
    Inst(id: "u_bit", name: "slice_1", of: "slice", params: {"IN_WIDTH": "W", "OFFSET": 3, "WIDTH": 1}, conn: {"A": "p_q", "Y": "n_bit"}),
    Inst(id: "u_high", name: "slice_0", of: "slice", params: {"IN_WIDTH": "W", "OFFSET": "W - 4", "WIDTH": 4}, conn: {"A": "p_q", "Y": "n_high"}),
    Inst(id: "u_join", name: "join_0", of: "join", params: {"HIGH_WIDTH": 1, "LOW_WIDTH": 4}, conn: {"HIGH": "n_bit", "LOW": "n_high", "Y": "p_y"}),
  ],
  nets: [
    Net(id: "n_bit", name: "q_3", width: 1),
    Net(id: "n_high", name: "q_7_4", width: 4),
  ],
  geometry: Geometry(
    places: [
      Place(of: "p_q", x: 2, y: 4, rot: 0),
      Place(of: "p_y", x: 30, y: 5, rot: 0),
      Place(of: "u_bit", x: 8, y: 3, rot: 0),
      Place(of: "u_high", x: 8, y: 7, rot: 0),
      Place(of: "u_join", x: 20, y: 4, rot: 0),
    ],
    wires: [
      Wire(id: "w_1", net: "p_q", path: [(2, 4), (8, 4)]),
      Wire(id: "w_2", net: "p_q", path: [(5, 4), (5, 8), (8, 8)]),
      Wire(id: "w_3", net: "n_bit", path: [(12, 4), (16, 4), (16, 5), (20, 5)]),
      Wire(id: "w_4", net: "n_high", path: [(12, 8), (16, 8), (16, 6), (20, 6)]),
      Wire(id: "w_5", net: "p_y", path: [(24, 5), (30, 5)]),
    ],
  ),
)"#;

#[test]
fn taps_and_a_joiner_draw_as_kept() {
    let module = read_module(TAPS).unwrap();
    assert_eq!(
        disagreements(&module, &LibrarySymbols),
        Vec::<String>::new()
    );
    assert_eq!(unrouted(&module, &LibrarySymbols), []);
    let scene = scene(&module);
    let mut view = view(1.0);
    view.fit(scene.bounds().unwrap());
    let text = dump(&scene.draw(&view));
    golden("taps.txt", &text);
    // Each is known by its bits, written in it: the range a tap takes,
    // worked out from the module's parameters, and the bus a joiner
    // makes. Neither has its kind written under it.
    let values: Vec<&str> = text
        .lines()
        .filter(|line| line.contains(" value "))
        .map(|line| line.rsplit(' ').next().unwrap())
        .collect();
    assert_eq!(values, ["\"[3]\"", "\"[7:4]\"", "\"[4:0]\""], "{text}");
    assert!(
        !text.contains("\"slice\"") && !text.contains("\"join\""),
        "{text}"
    );
    // A joiner's inputs are named, the upper bits at the top, `A`; a
    // tap's two pins are not, nor a joiner's output. The text here was
    // written when a joiner had `HIGH` and `LOW`, and is read as it is
    // now.
    let named: Vec<&str> = text
        .lines()
        .filter(|line| line.contains(" pin-name "))
        .map(|line| line.rsplit(' ').next().unwrap())
        .collect();
    assert_eq!(named, ["\"A\"", "\"B\""], "{text}");
    assert_eq!(module.instances[2].conn["A"], "n_bit");
    assert_eq!(module.instances[2].conn["B"], "n_high");
    let at = |name: &str| {
        let symbol = creda_schem::symbol::Symbols::symbol(&LibrarySymbols, "join").unwrap();
        let pin = symbol
            .pins
            .into_iter()
            .find(|pin| pin.name == name)
            .unwrap();
        (pin.dx, pin.dy)
    };
    assert_eq!([at("A"), at("B"), at("Y")], [(0, 1), (0, 2), (4, 1)]);
}

#[test]
fn gates_of_two_three_and_eight_inputs_draw_as_kept() {
    let mut text = String::new();
    for of in ["and", "or", "xor", "nand", "nor", "xnor"] {
        for inputs in [2, 3, 8] {
            let mut module = one(of, 0);
            module.instances[0]
                .params
                .insert("INPUTS".into(), creda_schem::Expr::Int(inputs));
            text += &format!("== {of} of {inputs} at 16 pixels a unit\n");
            text += &dump(&scene(&module).draw(&view(16.0)));
        }
    }
    golden("gates.txt", &text);
    // One that inverts has a bubble, and one that does not has none; a
    // gate of eight has eight names down its side.
    let part = |title: &str| {
        let from = text.find(title).unwrap();
        let rest = &text[from + title.len()..];
        rest[..rest.find("==").unwrap_or(rest.len())].to_owned()
    };
    assert_eq!(part("== nand of 3 ").matches("marker bubble").count(), 1);
    assert_eq!(part("== and of 3 ").matches("marker bubble").count(), 0);
    assert_eq!(part("== nor of 8 ").matches("text pin-name").count(), 9);
    assert_eq!(part("== nor of 2 ").matches("text pin-name").count(), 3);
}
