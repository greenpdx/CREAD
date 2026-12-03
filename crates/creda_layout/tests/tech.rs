//! A process read from its files: GF180MCU's KLayout layer properties and
//! its stack, as the page has them; and a process nothing is known of.

use creda_layout::Tech;

const FOLDER: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../web/public/tech/");

fn file(name: &str) -> String {
    std::fs::read_to_string(format!("{FOLDER}{name}"))
        .unwrap_or_else(|error| panic!("{name}: {error}"))
}

fn gf180() -> Tech {
    let mut tech = Tech::for_pdk("gf180mcuD");
    assert!(!tech.is_known());
    tech.read_lyp(&file("gf180mcu.lyp")).unwrap();
    tech.read_stack(&file("gf180mcuD.stack")).unwrap();
    tech
}

#[test]
fn gf180_named_and_coloured_as_its_lyp_has_it() {
    let tech = gf180();
    assert_eq!(tech.pdk, "gf180mcuD");
    let name = |spec| tech.layer(spec).map(|look| look.name.as_str());
    // With no name of their own, as their source names them.
    assert_eq!(name((34, 0)), Some("Metal1"));
    assert_eq!(name((34, 10)), Some("Metal1_Label"));
    assert_eq!(name((22, 0)), Some("COMP"));
    assert_eq!(name((81, 0)), Some("Metal5"));
    // And with no name at all: the source a number alone.
    assert_eq!(name((1, 222)), Some(""));
    assert_eq!(tech.named("Poly2"), Some((30, 0)));
    let metal1 = tech.layer((34, 0)).unwrap();
    assert!(metal1.fill != 0x808080);
    // Its pattern KLayout's own: 16 rows of 16, some drawn, not all.
    let rows = tech.pattern(metal1.pattern);
    assert_eq!(rows.len(), 16);
    assert!(rows.iter().all(|row| row.len() == 16));
    let drawn = rows
        .iter()
        .map(|row| row.matches('*').count())
        .sum::<usize>();
    assert!(drawn > 0 && drawn < 256, "{drawn}");
}

#[test]
fn gf180_stacked_as_magic_extracts_it() {
    let tech = gf180();
    assert!(tech.has_stack());
    assert_eq!(tech.cell_area, Some((0, 0)));
    assert_eq!(tech.height((34, 0)), Some((1.23, 0.55)));
    assert_eq!(tech.height((81, 0)), Some((5.83, 1.0025)));
    // Each metal on the via under it, each via on the metal under it.
    let order = [
        (34, 0),
        (35, 0),
        (36, 0),
        (38, 0),
        (42, 0),
        (40, 0),
        (46, 0),
        (41, 0),
        (81, 0),
    ];
    for pair in order.windows(2) {
        let (low, high) = (tech.height(pair[0]).unwrap(), tech.height(pair[1]).unwrap());
        assert!((low.0 + low.1 - high.0).abs() < 1e-9, "{pair:?}");
    }
    // A label a sheet on its metal's top; a dummy fill or a blockage none.
    assert_eq!(tech.height((34, 10)), Some((1.78, 0.0)));
    assert_eq!(tech.height((81, 10)), Some((5.83 + 1.0025, 0.0)));
    assert_eq!(tech.height((34, 4)), None);
    assert_eq!(tech.height((34, 5)), None);
    assert_eq!(tech.height((999, 0)), None);
}

#[test]
fn sky130_is_built_in() {
    for pdk in ["sky130A", "sky130B", ""] {
        let tech = Tech::for_pdk(pdk);
        assert!(tech.is_known() && tech.has_stack(), "{pdk}");
        assert_eq!(tech.cell_area, Some((81, 4)));
        assert_eq!(tech.layer((68, 20)).unwrap().name, "met1.drawing");
    }
    // Pins and labels on their drawing, by name: a via's label on the via.
    let tech = Tech::sky130("sky130A");
    assert_eq!(tech.height((68, 16)), Some((1.3761 + 0.36, 0.0)));
    let via_label = tech.named("via.label").unwrap();
    assert_eq!(tech.height(via_label), Some((1.7361 + 0.27, 0.0)));
}

#[test]
fn a_process_nothing_is_known_of_is_still_drawn() {
    let tech = Tech::for_pdk("ihp-sg13g2");
    assert!(!tech.is_known() && !tech.has_stack());
    assert_eq!(tech.layer((8, 0)), None);
    let look = tech.look((8, 0));
    assert_eq!(look.name, "");
    assert_eq!(look.fill & 0x40_40_40, 0x40_40_40);
    assert_ne!(tech.look((8, 0)).fill, tech.look((10, 0)).fill);
    assert_eq!(tech.pattern(look.pattern).len(), 16);
    // Out of range, solid.
    assert!(
        tech.pattern(999)
            .iter()
            .all(|row| row == "****************")
    );
    assert_eq!(tech.height((8, 0)), None);
    assert_eq!(tech.cell_area, None);
}

#[test]
fn a_stack_by_name_or_number_and_what_is_wrong_with_one() {
    let mut tech = Tech::generic("mine");
    tech.read_lyp(
        r#"<?xml version="1.0"?><layer-properties>
        <properties><fill-color>#0000ff</fill-color><dither-pattern>C0</dither-pattern><name>M1 - 8/0</name><source>8/0@1</source></properties>
        <properties><fill-color>#00ff00</fill-color><dither-pattern>I9</dither-pattern><name/><source>M1pin 8/2@1</source></properties>
        <properties><frame-color>#ff0000</frame-color><source>V1 &amp; more 19/0@1</source></properties>
        <custom-dither-pattern><pattern><line>*.</line><line>.*</line></pattern><order>1</order><name>mine</name></custom-dither-pattern>
        </layer-properties>"#,
    )
    .unwrap();
    assert_eq!(tech.layer((8, 0)).unwrap().name, "M1");
    assert_eq!(tech.layer((8, 2)).unwrap().name, "M1pin");
    assert_eq!(tech.layer((19, 0)).unwrap().name, "V1 & more");
    let m1 = tech.layer((8, 0)).unwrap();
    assert_eq!((m1.fill, m1.frame), (0x0000ff, 0x0000ff));
    assert_eq!(tech.pattern(m1.pattern), ["*.", ".*"]);
    // No fill: grey; a frame of its own kept.
    let v1 = tech.layer((19, 0)).unwrap();
    assert_eq!((v1.fill, v1.frame), (0x808080, 0xff0000));

    tech.read_stack("# a note\nM1 1.0 0.5  # by name\n19/0 1.5 0.25\ncell-area 8/0\n")
        .unwrap();
    assert_eq!(tech.height((8, 0)), Some((1.0, 0.5)));
    assert_eq!(tech.height((19, 0)), Some((1.5, 0.25)));
    // M1pin shares no name with M1 but is the only solid on layer 8.
    assert_eq!(tech.height((8, 2)), Some((1.5, 0.0)));
    assert_eq!(tech.cell_area, Some((8, 0)));

    for (text, said) in [
        ("M9 1 1", "line 1: no layer `M9`"),
        ("M1 one 1", "`one` is not a number"),
        ("M1 1 -1", "a thickness below nought"),
        ("M1 1", "not a layer, its bottom and its thickness"),
        ("# nothing\n", "no layers in the stack"),
    ] {
        let wrong = tech.clone().read_stack(text).unwrap_err();
        assert!(wrong.contains(said), "{text}: {wrong}");
    }
    assert!(
        tech.clone()
            .read_lyp("<layer-properties>")
            .unwrap_err()
            .contains("not closed")
    );
    assert!(
        tech.clone()
            .read_lyp("<a></b>")
            .unwrap_err()
            .contains("closes nothing")
    );
    assert!(
        tech.clone()
            .read_lyp("<layer-properties/>")
            .unwrap_err()
            .contains("no layers")
    );
}
