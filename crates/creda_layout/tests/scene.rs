//! A view of a layout through its scene: zoomed in on all of it, exactly
//! what flattening it gives; zoomed out, its cells boxes and its work
//! bounded. On the adder LibreLane hardened (`tests/flow/adder4`).

use std::collections::BTreeMap;

use creda_layout::{Library, Scene};

fn library() -> Library {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/flow/adder4/top.gds"
    );
    Library::read(&std::fs::read(path).unwrap()).unwrap()
}

/// Polygons by layer, each as its points, in an order of their own.
type Polygons = BTreeMap<(u16, u16), Vec<Vec<(i32, i32)>>>;

fn unpacked(scene: &Scene, layers: &[Vec<i32>]) -> Polygons {
    let mut out = Polygons::new();
    for (at, packed) in layers.iter().enumerate() {
        let mut polygons = Vec::new();
        let mut i = 0;
        while i < packed.len() {
            let count = packed[i] as usize;
            polygons.push(
                packed[i + 1..i + 1 + 2 * count]
                    .chunks(2)
                    .map(|xy| (xy[0], xy[1]))
                    .collect::<Vec<_>>(),
            );
            i += 1 + 2 * count;
        }
        polygons.sort();
        if !polygons.is_empty() {
            out.insert(scene.specs[at], polygons);
        }
    }
    out
}

#[test]
fn zoomed_in_on_all_of_it_it_is_what_flattening_gives() {
    let library = library();
    let scene = Scene::new(&library).unwrap();
    let flat = library.flatten().unwrap();
    assert_eq!(scene.top(), flat.top);
    let bounds = scene.bounds().unwrap();
    // A thousandth of a unit a pixel: everything larger than nothing, every
    // cell gone into.
    let drawn = scene.draw(bounds, 1e-3, true);
    assert!(drawn.boxes.is_empty());
    let mut expected = Polygons::new();
    for (spec, shapes) in &flat.shapes {
        let mut polygons: Vec<Vec<(i32, i32)>> = (0..shapes.len())
            .map(|at| shapes.polygon(at).to_vec())
            .collect();
        polygons.sort();
        expected.insert(*spec, polygons);
    }
    assert_eq!(unpacked(&scene, &drawn.layers), expected);
    // The whole chip's counts, layer by layer, without flattening it.
    for (at, spec) in scene.specs.iter().enumerate() {
        assert_eq!(
            scene.polygons[at],
            flat.shapes.get(spec).map_or(0, |shapes| shapes.len()) as u64,
            "{spec:?}"
        );
    }
    assert_eq!(drawn.labels.len(), flat.texts.len());
    assert_eq!(scene.labels.iter().sum::<u64>(), flat.texts.len() as u64);
}

#[test]
fn zoomed_out_its_cells_are_boxes_and_its_work_bounded() {
    let library = library();
    let scene = Scene::new(&library).unwrap();
    let bounds = scene.bounds().unwrap();
    let all: u64 = scene.polygons.iter().sum();
    // All of it in 100 pixels: its cells, some 3 microns tall with their
    // wells, a few pixels each, boxes.
    let per_pixel = (bounds[2] - bounds[0]).max(bounds[3] - bounds[1]) / 100.0;
    let drawn = scene.draw(bounds, per_pixel, false);
    assert!(!drawn.boxes.is_empty() && drawn.boxes.len().is_multiple_of(4));
    assert!(
        (drawn.polygons as u64) < all / 4,
        "{} of {all}",
        drawn.polygons
    );
    assert!(drawn.labels.is_empty(), "labels only when asked for");
    // A corner of it: only what is there.
    let corner = [
        bounds[0],
        bounds[1],
        (bounds[0] + bounds[2]) / 4.0,
        (bounds[1] + bounds[3]) / 4.0,
    ];
    let some = scene.draw(corner, 1e-3, false);
    let everything = scene.draw(bounds, 1e-3, false);
    assert!(some.polygons > 0 && some.polygons < everything.polygons);
    for packed in &some.layers {
        let mut i = 0;
        while i < packed.len() {
            let count = packed[i] as usize;
            let xs = packed[i + 1..i + 1 + 2 * count].iter().step_by(2);
            assert!(
                xs.clone().any(|&x| f64::from(x) <= corner[2] + 1.0),
                "a polygon nowhere near the corner"
            );
            i += 1 + 2 * count;
        }
    }
    // Nowhere: nothing.
    let nowhere = scene.draw([-1e9, -1e9, -1e9 + 10.0, -1e9 + 10.0], 1.0, true);
    assert_eq!(
        (nowhere.polygons, nowhere.boxes.len(), nowhere.labels.len()),
        (0, 0, 0)
    );
}
