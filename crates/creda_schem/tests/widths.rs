//! A module's symbol is as wide as the names of its pins need; a drawing
//! made when every symbol was 4 units wide is brought up to that when it
//! is read. `tests/old_widths` is the library's `spi_master` as it was
//! drawn then: its `spi_master_control` has long names on both sides.

use std::path::Path;

use creda_schem::file::{read_module, read_project, write_module};
use creda_schem::geometry::disagreements;
use creda_schem::symbol::{AtFixedWidth, Symbols, WIDTH, width_for};

fn text(file: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/old_widths")
        .join(file);
    std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

const MODULES: [&str; 4] = ["spi_master", "spi_master_control", "counter", "counter_mod"];

fn files() -> Vec<(String, String)> {
    MODULES
        .iter()
        .map(|name| (format!("{name}.ron"), text(&format!("modules/{name}.ron"))))
        .collect()
}

#[test]
fn a_symbol_is_as_wide_as_its_rows_names_need() {
    // Short names, or none: the 4 units every symbol had.
    assert_eq!(width_for([("a", true), ("y", false)].into_iter()), WIDTH);
    assert_eq!(width_for(std::iter::empty()), WIDTH);
    // Two long names on one row: wider.
    let wide = width_for(
        [
            ("a_rather_long_input", true),
            ("an_even_longer_output", false),
        ]
        .into_iter(),
    );
    assert!(wide > WIDTH, "{wide}");
    // The same names on rows of their own need less: each row is measured
    // alone.
    let apart = width_for(
        [
            ("a_rather_long_input", true),
            ("x", true),
            ("y", false),
            ("an_even_longer_output", false),
        ]
        .into_iter(),
    );
    let together = width_for(
        [
            ("x", true),
            ("a_rather_long_input", true),
            ("y", false),
            ("an_even_longer_output", false),
        ]
        .into_iter(),
    );
    assert!(apart < together, "{apart} {together}");
}

#[test]
fn a_drawing_made_for_the_old_widths_is_brought_up_to_the_new() {
    let toml = text("creda.toml");
    let kept = read_module(&text("modules/spi_master.ron")).unwrap();
    let project = read_project(&toml, &files()).unwrap();

    // The control's symbol is wider now than the 4 units it was drawn at.
    let control = project.symbol("spi_master_control").unwrap();
    assert!(control.width > WIDTH, "{}", control.width);

    // As kept, the drawing agreed with the old widths, and its wires on
    // the control's right side started where those pins were: inside the
    // body now.
    let mut as_kept = project.clone();
    as_kept.modules.insert("spi_master".into(), kept.clone());
    assert_eq!(
        disagreements(&kept, &AtFixedWidth(&as_kept)),
        Vec::<String>::new()
    );
    let control_at = kept
        .geometry
        .places
        .iter()
        .find(|place| place.of == "u_control")
        .unwrap()
        .clone();
    let inside = |module: &creda_schem::model::Module| {
        module
            .geometry
            .wires
            .iter()
            .filter(|wire| {
                [wire.path[0], wire.path[wire.path.len() - 1]]
                    .iter()
                    .any(|end| {
                        end.0 > control_at.x
                            && end.0 < control_at.x + control.width
                            && end.1 > control_at.y
                            && end.1 < control_at.y + control.height
                    })
            })
            .count()
    };
    assert!(inside(&kept) > 0);

    // Read, those wires start at the pins where they are now: none inside
    // the body, nothing disagrees, and only wires changed.
    let read = &project.modules["spi_master"];
    assert_eq!(inside(read), 0);
    assert_eq!(disagreements(read, &project), Vec::<String>::new());
    assert_ne!(read.geometry.wires, kept.geometry.wires);
    assert_eq!(read.geometry.places, kept.geometry.places);
    assert_eq!(
        (&read.instances, &read.nets, &read.ports),
        (&kept.instances, &kept.nets, &kept.ports)
    );

    // Saved and read again, the same: it is done once.
    let mut saved = files();
    saved[0].1 = write_module(read);
    let again = read_project(&toml, &saved).unwrap();
    assert_eq!(again.modules["spi_master"], *read);
}

#[test]
fn the_layout_leaves_room_for_wide_symbols() {
    let mut project = read_project(&text("creda.toml"), &files()).unwrap();
    let mut module = project.modules["spi_master"].clone();
    module.geometry = Default::default();
    creda_schem::layout::lay_out(&mut module, &project).unwrap();
    assert_eq!(disagreements(&module, &project), Vec::<String>::new());
    // No two symbols overlap.
    let boxes: Vec<(i32, i32, i32, i32)> = module
        .instances
        .iter()
        .filter_map(|instance| {
            let place = module
                .geometry
                .places
                .iter()
                .find(|place| place.of == instance.id)?;
            let symbol = project.symbol_of(instance)?;
            Some((
                place.x,
                place.y,
                place.x + symbol.width,
                place.y + symbol.height,
            ))
        })
        .collect();
    for (at, a) in boxes.iter().enumerate() {
        for b in &boxes[at + 1..] {
            let apart = a.2 < b.0 || b.2 < a.0 || a.3 < b.1 || b.3 < a.1;
            assert!(apart, "{a:?} and {b:?} overlap");
        }
    }
    project.modules.insert("spi_master".into(), module);
}
