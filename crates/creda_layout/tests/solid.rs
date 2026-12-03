//! The stack, and polygons raised into solids: cut into triangles of
//! exactly their area, walled on every edge.

use creda_layout::gds::twice_area;
use creda_layout::{Layout, Tech, solid, triangles};

const FOLDER: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/flow/adder4/");

/// Twice the area the triangles cover, and every one anticlockwise.
fn cut(points: &[(i32, i32)]) -> i64 {
    triangles(points)
        .iter()
        .map(|&[a, b, c]| {
            let area = twice_area(&[points[a], points[b], points[c]]);
            assert!(
                area > 0,
                "{points:?}: a triangle {a} {b} {c} turned or flat"
            );
            area
        })
        .sum()
}

#[test]
fn shapes_cut_into_triangles_of_their_area() {
    let square = [(0, 0), (10, 0), (10, 10), (0, 10)];
    assert_eq!(triangles(&square).len(), 2);
    assert_eq!(cut(&square), 200);
    // An L, a U (its middle dent is not an ear), and points in a line.
    let l = [(0, 0), (30, 0), (30, 10), (10, 10), (10, 30), (0, 30)];
    assert_eq!(cut(&l), twice_area(&l));
    let u = [
        (0, 0),
        (30, 0),
        (30, 30),
        (20, 30),
        (20, 10),
        (10, 10),
        (10, 30),
        (0, 30),
    ];
    assert_eq!(cut(&u), twice_area(&u));
    let lined = [(0, 0), (5, 0), (10, 0), (10, 10), (0, 10), (0, 5)];
    assert_eq!(cut(&lined), 200);
    assert_eq!(triangles(&lined).len(), 2);
    // A square with a square hole, joined to it by a cut out and back.
    let holed = [
        (0, 0),
        (30, 0),
        (30, 30),
        (0, 30),
        (0, 10),
        (10, 10),
        (10, 20),
        (20, 20),
        (20, 10),
        (10, 10),
        (0, 10),
    ];
    assert_eq!(twice_area(&holed), 2 * (900 - 100));
    assert_eq!(cut(&holed), twice_area(&holed));
    // A comb, many dents.
    let mut comb = vec![(0, 0), (100, 0)];
    for tooth in (0..5).rev() {
        let x = tooth * 20;
        comb.extend([(x + 20, 50), (x + 10, 50), (x + 10, 10), (x, 10)]);
    }
    comb.pop();
    comb.push((0, 50));
    assert_eq!(cut(&comb), twice_area(&comb));
}

#[test]
fn every_polygon_of_the_adder_cut_into_its_area() {
    // KLayout's file has its vias as cells, so more polygons flat.
    for (file, count) in [("top.gds", 61_175), ("top.klayout.gds", 61_645)] {
        let layout = Layout::read(
            &std::fs::read(format!("{FOLDER}{file}")).unwrap(),
            Tech::sky130("sky130A"),
        )
        .unwrap();
        let layout_flat = layout.library.flatten().unwrap();
        let mut polygons = 0;
        for shapes in layout_flat.shapes.values() {
            for at in 0..shapes.len() {
                let points = shapes.polygon(at);
                assert_eq!(cut(points), twice_area(points), "{file}: {points:?}");
                polygons += 1;
            }
        }
        assert_eq!(polygons, count, "{file}");
    }
}

#[test]
fn a_solid_a_top_a_bottom_and_a_wall_on_each_edge() {
    let layout = Layout::read(
        &std::fs::read(format!("{FOLDER}top.gds")).unwrap(),
        Tech::sky130("sky130A"),
    )
    .unwrap();
    let layout_flat = layout.library.flatten().unwrap();
    let met1 = &layout_flat.shapes[&(68, 20)];
    let (mut cut_into, mut edges) = (0, 0);
    for at in 0..met1.len() {
        cut_into += triangles(met1.polygon(at)).len();
        edges += met1.polygon(at).len();
    }
    let raised = solid(met1, false);
    // Three numbers a point, three points a triangle.
    assert_eq!(raised.len(), 9 * (2 * cut_into + 2 * edges));
    // A top at 1, a bottom at 0, as many points of each.
    let tops = raised.chunks(3).filter(|p| p[2] == 1.0).count();
    assert_eq!(tops * 2, raised.len() / 3);
    let sheet = solid(&layout_flat.shapes[&(68, 16)], true);
    assert!(sheet.chunks(3).all(|p| p[2] == 1.0));
    assert_eq!(
        sheet.len() / 9,
        (0..layout_flat.shapes[&(68, 16)].len())
            .map(|at| triangles(layout_flat.shapes[&(68, 16)].polygon(at)).len())
            .sum::<usize>()
    );
}

#[test]
fn the_stack_as_magic_extracts_it() {
    let tech = Tech::sky130("sky130A");
    let height = |spec| tech.height(spec);
    let by_name = |name: &str| {
        let spec = tech.named(name).unwrap_or_else(|| panic!("{name}"));
        height(spec)
    };
    for (name, z, thickness) in [
        ("nwell.drawing", 0.0, 0.2062),
        ("diff.drawing", 0.2062, 0.12),
        ("tap.drawing", 0.2062, 0.12),
        ("poly.drawing", 0.3262, 0.18),
        ("licon1.drawing", 0.3262, 0.61),
        ("li1.drawing", 0.9361, 0.1),
        ("mcon.drawing", 1.0361, 0.34),
        ("met1.drawing", 1.3761, 0.36),
        ("via.drawing", 1.7361, 0.27),
        ("met2.drawing", 2.0061, 0.36),
        ("via2.drawing", 2.3661, 0.42),
        ("met3.drawing", 2.7861, 0.845),
        ("via3.drawing", 3.6311, 0.39),
        ("met4.drawing", 4.0211, 0.845),
        ("via4.drawing", 4.8661, 0.505),
        ("met5.drawing", 5.3711, 1.26),
        // Pins and labels: a sheet on their drawing.
        ("met1.pin", 1.7361, 0.0),
        ("li1.pin", 1.0361, 0.0),
        ("pwell.pin", 0.2062, 0.0),
        ("tap.label", 0.3262, 0.0),
        ("met5.pin", 6.6311, 0.0),
    ] {
        let (found_z, found_t) = by_name(name).unwrap_or_else(|| panic!("{name}: no height"));
        assert!(
            (found_z - z).abs() < 1e-9 && (found_t - thickness).abs() < 1e-9,
            "{name}: {found_z} + {found_t}, not {z} + {thickness}"
        );
    }
    // Each metal and via on the one below it, cut or not.
    for pair in [
        ("li1.drawing", "mcon.drawing"),
        ("mcon.drawing", "met1.drawing"),
        ("met1.drawing", "via.drawing"),
        ("via.drawing", "met2.drawing"),
        ("met2.drawing", "via2.drawing"),
        ("via2.drawing", "met3.drawing"),
        ("met3.drawing", "via3.drawing"),
        ("via3.drawing", "met4.drawing"),
        ("met4.drawing", "via4.drawing"),
        ("via4.drawing", "met5.drawing"),
    ] {
        let (low, high) = (by_name(pair.0).unwrap(), by_name(pair.1).unwrap());
        assert!((low.0 + low.1 - high.0).abs() < 1e-9, "{pair:?}");
    }
    for name in [
        "nsdm.drawing",
        "areaid.standardc",
        "OUTLINE",
        "prBoundary.boundary",
        "npc.drawing",
    ] {
        assert_eq!(by_name(name), None, "{name}");
    }
    assert_eq!(height((999, 0)), None);
    assert!(tech.layer((68, 20)).is_some());
}
