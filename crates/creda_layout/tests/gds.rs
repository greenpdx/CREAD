//! GDS read from files written here, one record at a time: every way a
//! cell is placed, paths of each kind, boxes and texts.

use creda_layout::def::{orientation, placed};
use creda_layout::gds::{covered_area, path_outline, real, twice_area};
use creda_layout::{Def, Layout, Library, Tech};

/// A GDS real, as eight bytes.
fn encode(value: f64) -> [u8; 8] {
    if value == 0.0 {
        return [0; 8];
    }
    let mut bytes = [0u8; 8];
    let (sign, mut fraction) = (value < 0.0, value.abs());
    let mut exponent = 64i32;
    while fraction >= 1.0 {
        fraction /= 16.0;
        exponent += 1;
    }
    while fraction < 1.0 / 16.0 {
        fraction *= 16.0;
        exponent -= 1;
    }
    let mantissa = (fraction * 2f64.powi(56)).round() as u64;
    bytes[0] = (exponent as u8) | if sign { 0x80 } else { 0 };
    bytes[1..].copy_from_slice(&mantissa.to_be_bytes()[1..]);
    bytes
}

#[derive(Default)]
struct Writer(Vec<u8>);

impl Writer {
    fn record(&mut self, kind: u8, datatype: u8, data: &[u8]) -> &mut Self {
        let mut data = data.to_vec();
        if data.len() % 2 == 1 {
            data.push(0);
        }
        self.0.extend(((data.len() + 4) as u16).to_be_bytes());
        self.0.extend([kind, datatype]);
        self.0.extend(data);
        self
    }
    fn int2(&mut self, kind: u8, values: &[i16]) -> &mut Self {
        let data: Vec<u8> = values
            .iter()
            .flat_map(|value| value.to_be_bytes())
            .collect();
        self.record(kind, 2, &data)
    }
    fn int4(&mut self, kind: u8, values: &[i32]) -> &mut Self {
        let data: Vec<u8> = values
            .iter()
            .flat_map(|value| value.to_be_bytes())
            .collect();
        self.record(kind, 3, &data)
    }
    fn text(&mut self, kind: u8, text: &str) -> &mut Self {
        self.record(kind, 6, text.as_bytes())
    }
    fn reals(&mut self, kind: u8, values: &[f64]) -> &mut Self {
        let data: Vec<u8> = values.iter().flat_map(|value| encode(*value)).collect();
        self.record(kind, 5, &data)
    }
    fn begin(&mut self) -> &mut Self {
        self.int2(0x00, &[600])
            .int2(0x01, &[0; 12])
            .text(0x02, "LIB")
            .reals(0x03, &[0.001, 1e-9])
    }
    fn cell(&mut self, name: &str) -> &mut Self {
        self.int2(0x05, &[0; 12]).text(0x06, name)
    }
    fn end_cell(&mut self) -> &mut Self {
        self.record(0x07, 0, &[])
    }
    fn boundary(&mut self, layer: i16, datatype: i16, points: &[(i32, i32)]) -> &mut Self {
        let xy: Vec<i32> = points
            .iter()
            .chain(points.first())
            .flat_map(|&(x, y)| [x, y])
            .collect();
        self.record(0x08, 0, &[])
            .int2(0x0D, &[layer])
            .int2(0x0E, &[datatype])
            .int4(0x10, &xy)
            .record(0x11, 0, &[])
    }
    fn end(&mut self) -> Vec<u8> {
        self.record(0x04, 0, &[]);
        std::mem::take(&mut self.0)
    }
}

const SQUARE: [(i32, i32); 4] = [(0, 0), (10, 0), (10, 10), (0, 10)];

#[test]
fn reals_as_gds_writes_them() {
    for value in [1e-9, 0.001, 1.0, 2.5, 90.0, 270.0, -0.5, 1e-6] {
        let read = real(&encode(value));
        assert!(
            (read - value).abs() <= value.abs() * 1e-15,
            "{value}: {read}"
        );
    }
    // A nanometre, as magic and KLayout each wrote it for the adder.
    for file in ["top.gds", "top.klayout.gds"] {
        let bytes = std::fs::read(
            concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/flow/adder4/").to_owned() + file,
        )
        .unwrap();
        let unit = Library::read(&bytes).unwrap().unit;
        assert!((unit - 1e-9).abs() < 1e-21, "{file}: {unit}");
    }
}

#[test]
fn every_way_a_cell_is_placed() {
    let mut gds = Writer::default();
    gds.begin().cell("unit").boundary(1, 0, &SQUARE).end_cell();
    gds.cell("top");
    // As it is, at (100, 0).
    gds.record(0x0A, 0, &[])
        .text(0x12, "unit")
        .int4(0x10, &[100, 0])
        .record(0x11, 0, &[]);
    // Mirrored in x, then turned a quarter, at (200, 0): (x, y) to (y, x).
    gds.record(0x0A, 0, &[])
        .text(0x12, "unit")
        .int2(0x1A, &[i16::MIN])
        .reals(0x1C, &[90.0])
        .int4(0x10, &[200, 0])
        .record(0x11, 0, &[]);
    // Twice the size, turned half round, at (300, 0).
    gds.record(0x0A, 0, &[])
        .text(0x12, "unit")
        .int2(0x1A, &[0])
        .reals(0x1B, &[2.0])
        .reals(0x1C, &[180.0])
        .int4(0x10, &[300, 0])
        .record(0x11, 0, &[]);
    // Three columns 20 apart and two rows 50 apart, from (0, 100).
    gds.record(0x0B, 0, &[])
        .text(0x12, "unit")
        .int2(0x13, &[3, 2])
        .int4(0x10, &[0, 100, 60, 100, 0, 200])
        .record(0x11, 0, &[]);
    gds.end_cell();
    let bytes = gds.end();
    let library = Library::read(&bytes).unwrap();
    assert_eq!(library.unit, 1e-9);
    assert_eq!(library.top(), Some("top"));
    let flat = library.flatten().unwrap();
    assert_eq!(flat.instances.len(), 3 + 6);
    let mut boxes: Vec<[i32; 4]> = (0..flat.shapes[&(1, 0)].len())
        .map(|at| {
            let polygon = flat.shapes[&(1, 0)].polygon(at);
            assert!(twice_area(polygon) > 0, "anticlockwise: {polygon:?}");
            let xs = polygon.iter().map(|point| point.0);
            let ys = polygon.iter().map(|point| point.1);
            [
                xs.clone().min().unwrap(),
                ys.clone().min().unwrap(),
                xs.max().unwrap(),
                ys.max().unwrap(),
            ]
        })
        .collect();
    boxes.sort_unstable();
    assert_eq!(
        boxes,
        vec![
            [0, 100, 10, 110],
            [0, 150, 10, 160],
            [20, 100, 30, 110],
            [20, 150, 30, 160],
            [40, 100, 50, 110],
            [40, 150, 50, 160],
            [100, 0, 110, 10],
            [200, 0, 210, 10],
            [280, -20, 300, 0],
        ]
    );
    // The mirrored one: its (10, 0) corner at (200, 10).
    let mirrored = flat
        .instances
        .iter()
        .find(|each| each.transform.e == 200.0)
        .unwrap()
        .transform;
    assert_eq!(mirrored.apply((10.0, 0.0)), (200.0, 10.0));
    assert_eq!(mirrored.apply((0.0, 3.0)), (203.0, 0.0));
    assert_eq!(covered_area(&flat.shapes[&(1, 0)]), Some(8 * 100 + 400));
}

#[test]
fn paths_of_each_kind_boxes_and_texts() {
    let mut gds = Writer::default();
    gds.begin().cell("top");
    // An L, 10 wide: flush, out by half its width, and out as it says.
    for (kind, layer) in [(0i16, 1i16), (2, 2), (4, 3)] {
        gds.record(0x09, 0, &[])
            .int2(0x0D, &[layer])
            .int2(0x0E, &[20])
            .int2(0x21, &[kind])
            .int4(0x0F, &[10]);
        if kind == 4 {
            gds.int4(0x30, &[3]).int4(0x31, &[7]);
        }
        gds.int4(0x10, &[0, 0, 100, 0, 100, 50])
            .record(0x11, 0, &[]);
    }
    gds.record(0x2D, 0, &[])
        .int2(0x0D, &[4])
        .int2(0x2E, &[0])
        .int4(0x10, &[0, 0, 5, 0, 5, 5, 0, 5, 0, 0])
        .record(0x11, 0, &[]);
    gds.record(0x0C, 0, &[])
        .int2(0x0D, &[68])
        .int2(0x16, &[5])
        .int4(0x10, &[7, 8])
        .text(0x19, "VPWR")
        .record(0x11, 0, &[]);
    gds.end_cell();
    let flat = Library::read(&gds.end()).unwrap().flatten().unwrap();
    let bounds = |layer: u16| {
        let shapes = &flat.shapes[&(layer, if layer == 4 { 0 } else { 20 })];
        assert_eq!(shapes.len(), 1, "one polygon, however many corners");
        let polygon = shapes.polygon(0);
        let xs = polygon.iter().map(|point| point.0);
        let ys = polygon.iter().map(|point| point.1);
        (
            [
                xs.clone().min().unwrap(),
                ys.clone().min().unwrap(),
                xs.max().unwrap(),
                ys.max().unwrap(),
            ],
            covered_area(shapes).unwrap(),
        )
    };
    // Along, 105 by 10 to the outside of the corner; up, 10 by 45 above it.
    assert_eq!(bounds(1), ([0, -5, 105, 50], 105 * 10 + 10 * 45));
    assert_eq!(bounds(2), ([-5, -5, 105, 55], 110 * 10 + 10 * 50));
    assert_eq!(bounds(3).0, [-3, -5, 105, 57]);
    assert_eq!(bounds(4), ([0, 0, 5, 5], 25));
    assert_eq!(flat.texts.len(), 1);
    assert_eq!(
        (
            flat.texts[0].spec,
            flat.texts[0].text.as_str(),
            flat.texts[0].at
        ),
        ((68, 5), "VPWR", (7, 8))
    );
    // A path turned 45 degrees: a quadrilateral of its area.
    let slanted = path_outline(&[(0, 0), (100, 100)], 20, 0, 0, 0);
    assert_eq!(slanted.len(), 4);
    let area = twice_area(&slanted).abs() as f64 / 2.0;
    assert!((area - 20.0 * 100.0 * 2f64.sqrt()).abs() < 50.0, "{area}");
}

#[test]
fn what_is_not_gds_is_said() {
    assert!(Library::read(b"").is_err());
    assert!(Library::read(b"not a GDS at all").is_err());
    let mut gds = Writer::default();
    gds.begin().cell("a");
    gds.record(0x0A, 0, &[])
        .text(0x12, "a")
        .int4(0x10, &[0, 0])
        .record(0x11, 0, &[]);
    gds.end_cell();
    let looped = Library::read(&gds.end()).unwrap();
    assert!(
        looped
            .flatten_cell("a")
            .unwrap_err()
            .contains("places itself")
    );
    assert!(Layout::read(&Writer::default().begin().end(), Tech::generic("")).is_err());
}

#[test]
fn def_orientations_as_the_standard_has_them() {
    // A cell 10 wide and 4 high.
    let cell = [0, 0, 10, 4];
    for (orient, area, corner) in [
        ("N", [100, 200, 110, 204], (100.0, 200.0)),
        ("S", [100, 200, 110, 204], (110.0, 204.0)),
        ("FS", [100, 200, 110, 204], (100.0, 204.0)),
        ("FN", [100, 200, 110, 204], (110.0, 200.0)),
        ("W", [100, 200, 104, 210], (104.0, 200.0)),
        ("E", [100, 200, 104, 210], (100.0, 210.0)),
    ] {
        let (transform, placed_area) = placed(cell, (100, 200), orient).unwrap();
        assert_eq!(placed_area, area, "{orient}");
        // Where the cell's own lower left goes.
        assert_eq!(transform.apply((0.0, 0.0)), corner, "{orient}");
    }
    assert!(orientation("X").is_none());
    let def = Def::read(
        "VERSION 5.8 ;\nDESIGN top ;\nUNITS DISTANCE MICRONS 1000 ;\nDIEAREA ( 0 0 ) ( 50000 40000 ) ;\n\
         COMPONENTS 2 ;\n - u1 sky130_fd_sc_hd__inv_1 + PLACED ( 5520 10880 ) FS ;\n - u2 cell + FIXED ( 0 0 ) N ;\nEND COMPONENTS\n\
         PINS 1 ;\n - clk + NET clk + DIRECTION INPUT + USE SIGNAL\n  + PORT\n   + LAYER met2 ( -140 -2000 ) ( 140 2000 )\n   + PLACED ( 3000 2000 ) N ;\nEND PINS\nEND DESIGN\n",
    )
    .unwrap();
    assert_eq!(def.die, Some([0, 0, 50000, 40000]));
    assert_eq!(def.components.len(), 2);
    assert_eq!(
        (def.components[0].at, def.components[0].orient.as_str()),
        ((5520, 10880), "FS")
    );
    assert_eq!(def.pins.len(), 1);
    assert_eq!(
        (
            def.pins[0].layer.as_str(),
            def.pins[0].area,
            def.pins[0].direction.as_str()
        ),
        ("met2", [2860, 0, 3140, 4000], "INPUT")
    );
}
