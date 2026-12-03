//! The four-bit adder as LibreLane hardened it on the server: its GDS as
//! magic wrote it and as KLayout wrote it, its DEF, and the log of
//! KLayout's XOR of the two, which counts each layer's polygons in each.

use std::collections::BTreeMap;

use creda_layout::gds::covered_area;
use creda_layout::{Def, Layout, Spec, Tech};

const FOLDER: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/flow/adder4/");

fn read(name: &str) -> Vec<u8> {
    std::fs::read(format!("{FOLDER}{name}")).unwrap_or_else(|error| panic!("{name}: {error}"))
}

/// Each layer, with the polygons KLayout counted in each file, flat: the
/// magic file first.
fn klayout_counts() -> BTreeMap<Spec, (usize, usize)> {
    let log = String::from_utf8(read("klayout-xor.log")).unwrap();
    let mut counts = BTreeMap::new();
    for block in log.split("--- Running XOR for layer ").skip(1) {
        let name = block.split_whitespace().next().unwrap();
        let (layer, datatype) = name.split_once('/').unwrap();
        let flat: Vec<usize> = block
            .lines()
            .filter_map(|line| line.trim().strip_prefix("Polygons (raw): "))
            .map(|rest| rest.split_whitespace().next().unwrap().parse().unwrap())
            .collect();
        counts.insert(
            (layer.parse().unwrap(), datatype.parse().unwrap()),
            (flat[0], flat[1]),
        );
    }
    counts
}

#[test]
fn polygons_by_layer_as_klayout_counts_them_in_both_files() {
    let counts = klayout_counts();
    assert!(counts.len() > 30, "the log read: {} layers", counts.len());
    for (file, which) in [("top.gds", 0), ("top.klayout.gds", 1)] {
        let layout = Layout::read(&read(file), Tech::sky130("sky130A")).unwrap();
        let layout_flat = layout.library.flatten().unwrap();
        assert_eq!(layout_flat.top, "top", "{file}");
        for (spec, both) in &counts {
            let ours = layout_flat
                .shapes
                .get(spec)
                .map_or(0, |shapes| shapes.len());
            let theirs = if which == 0 { both.0 } else { both.1 };
            assert_eq!(ours, theirs, "{file}: layer {}/{}", spec.0, spec.1);
        }
        for spec in layout_flat.shapes.keys() {
            assert!(
                counts.contains_key(spec),
                "{file}: {}/{} not in KLayout's log",
                spec.0,
                spec.1
            );
        }
    }
}

#[test]
fn both_files_cover_the_same_on_every_layer() {
    // KLayout found no difference between them: shapes split differently,
    // the same chip.
    let magic = Layout::read(&read("top.gds"), Tech::sky130("sky130A")).unwrap();
    let magic_flat = magic.library.flatten().unwrap();
    let klayout = Layout::read(&read("top.klayout.gds"), Tech::sky130("sky130A")).unwrap();
    let klayout_flat = klayout.library.flatten().unwrap();
    let specs: Vec<Spec> = magic_flat
        .shapes
        .keys()
        .chain(klayout_flat.shapes.keys())
        .copied()
        .collect();
    let mut compared = 0;
    for spec in specs {
        let area = |flat: &creda_layout::Flat| {
            flat.shapes
                .get(&spec)
                .map(|shapes| covered_area(shapes).expect("only edges across and up"))
        };
        let (one, two) = (area(&magic_flat), area(&klayout_flat));
        assert_eq!(one, two, "layer {}/{}", spec.0, spec.1);
        assert!(
            one.unwrap_or(0) > 0,
            "layer {}/{} covers nothing",
            spec.0,
            spec.1
        );
        compared += 1;
    }
    assert!(compared > 50);
    // met1 more than a few cells' worth: the routing is there.
    let met1 = covered_area(&magic_flat.shapes[&(68, 20)]).unwrap();
    assert!(met1 > 1_000_000_000, "met1 covers {met1} nm²");
}

#[test]
fn every_layer_has_its_sky130_name() {
    let layout = Layout::read(&read("top.gds"), Tech::sky130("sky130A")).unwrap();
    let layout_flat = layout.library.flatten().unwrap();
    let mut specs: Vec<Spec> = layout_flat.shapes.keys().copied().collect();
    specs.extend(layout_flat.texts.iter().map(|text| text.spec));
    let tech = layout.tech();
    for spec in specs {
        assert!(
            tech.layer(spec).is_some(),
            "{}/{} has no name",
            spec.0,
            spec.1
        );
    }
    let name = |spec: Spec| tech.layer(spec).map(|found| found.name.as_str());
    assert_eq!(name((68, 20)), Some("met1.drawing"));
    assert_eq!(name((64, 44)), Some("pwell.drawing"));
    assert_eq!(name((65, 48)), Some("tap.pin"));
    assert_eq!(name((236, 0)), Some("OUTLINE"));
    assert_eq!(name((68, 99)), None);
}

#[test]
fn every_def_component_is_where_the_gds_places_it() {
    let def = Def::read(&String::from_utf8(read("top.def")).unwrap()).unwrap();
    assert_eq!(def.design, "top");
    assert_eq!(def.per_micron, 1000.0);
    assert_eq!(def.die, Some([0, 0, 100_000, 100_000]));
    assert!(
        def.components.len() > 1000,
        "{} components",
        def.components.len()
    );
    for file in ["top.gds", "top.klayout.gds"] {
        let mut layout = Layout::read(&read(file), Tech::sky130("sky130A")).unwrap();
        let layout_flat = layout.library.flatten().unwrap();
        let (named, missing) = layout.named(&def);
        assert_eq!(
            missing,
            Vec::<String>::new(),
            "{file}: components not found"
        );
        assert_eq!(
            named.iter().filter(|each| each.kind == "component").count(),
            def.components.len()
        );
        // Each standard cell placed is one the DEF has (KLayout's file
        // also places its vias, as cells of their own).
        let cells: std::collections::HashSet<&str> = def
            .components
            .iter()
            .map(|each| each.cell.as_str())
            .collect();
        let placed = layout_flat
            .instances
            .iter()
            .filter(|each| cells.contains(each.cell.as_str()))
            .count();
        assert_eq!(placed, def.components.len(), "{file}");
        let others: std::collections::BTreeSet<&str> = layout_flat
            .instances
            .iter()
            .map(|each| each.cell.as_str())
            .filter(|cell| !cells.contains(cell))
            .collect();
        assert!(
            others
                .iter()
                .all(|cell| cell.to_lowercase().contains("via")),
            "{file}: {others:?}"
        );
    }
    // The adder's ports, each a pin, on the die's edge; and its power.
    let mut names: Vec<&str> = def.pins.iter().map(|pin| pin.name.as_str()).collect();
    names.sort_unstable();
    names.dedup();
    assert_eq!(
        names,
        [
            "VGND", "VPWR", "a0", "a1", "a2", "a3", "b0", "b1", "b2", "b3", "cin", "cout", "sum0",
            "sum1", "sum2", "sum3"
        ]
    );
    for pin in def.pins.iter().filter(|pin| !pin.name.starts_with('V')) {
        let [x0, y0, x1, y1] = pin.area;
        assert!(x0 < x1 && y0 < y1, "{pin:?}");
        assert!(
            x0 <= 0 || y0 <= 0 || x1 >= 100_000 || y1 >= 100_000,
            "{pin:?} not on the edge"
        );
    }
}

#[test]
fn a_component_found_by_where_it_is() {
    let def = Def::read(&String::from_utf8(read("top.def")).unwrap()).unwrap();
    let mut layout = Layout::read(&read("top.gds"), Tech::sky130("sky130A")).unwrap();
    let (named, _) = layout.named(&def);
    // A component's box: the DEF's place, its cell's size.
    let first = def
        .components
        .iter()
        .find(|each| each.cell.contains("__xor2_1") || each.cell.contains("__fa_"))
        .or(def.components.first())
        .unwrap();
    let found = named.iter().find(|each| each.name == first.name).unwrap();
    assert_eq!((found.area[0], found.area[1]), first.at);
    let size = layout.cell_box(&first.cell).unwrap();
    let (width, height) = (size[2] - size[0], size[3] - size[1]);
    let turned = matches!(first.orient.as_str(), "E" | "W" | "FE" | "FW");
    let (width, height) = if turned {
        (height, width)
    } else {
        (width, height)
    };
    assert_eq!(
        (found.area[2] - found.area[0], found.area[3] - found.area[1]),
        (width, height)
    );
    // sky130's standard cells: 2.72 µm high.
    assert_eq!(height, 2720, "{}", first.cell);
}
