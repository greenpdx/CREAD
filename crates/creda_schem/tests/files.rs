//! The file format on random modules: whatever a module holds, writing it
//! and reading it back gives the same module, and writing it again gives
//! the same bytes.

use std::collections::BTreeMap;

use creda_schem::Expr;
use creda_schem::file::{has_comments, read_module, write_module};
use creda_schem::model::{
    Dir, Geometry, Instance, Module, Net, ParamDef, Place, Port, Probe, Radix, Side, Wire,
};
use proptest::prelude::*;

/// Any text, with the characters that need care well represented.
fn text() -> impl Strategy<Value = String> {
    prop_oneof![
        "[a-z_][a-z0-9_]{0,8}",
        "\\PC{0,12}",
        "[\"\\\\/*\n\t\r ,(){}\\[\\]:#]{0,8}",
    ]
}

fn expr() -> impl Strategy<Value = Expr> {
    let leaf = prop_oneof![
        any::<u64>().prop_map(Expr::Int),
        "[A-Z][A-Z0-9_]{0,5}".prop_map(Expr::Name),
    ];
    leaf.prop_recursive(3, 12, 2, |inner| {
        let pair = (inner.clone(), inner.clone());
        prop_oneof![
            pair.clone()
                .prop_map(|(a, b)| Expr::Add(Box::new(a), Box::new(b))),
            pair.clone()
                .prop_map(|(a, b)| Expr::Sub(Box::new(a), Box::new(b))),
            pair.clone()
                .prop_map(|(a, b)| Expr::Mul(Box::new(a), Box::new(b))),
            pair.prop_map(|(a, b)| Expr::Div(Box::new(a), Box::new(b))),
            inner.prop_map(|a| Expr::Clog2(Box::new(a))),
        ]
    })
}

fn dir() -> impl Strategy<Value = Dir> {
    prop_oneof![Just(Dir::In), Just(Dir::Out), Just(Dir::InOut)]
}

fn module() -> impl Strategy<Value = Module> {
    let params = prop::collection::vec(
        (text(), expr()).prop_map(|(name, default)| ParamDef { name, default }),
        0..4,
    );
    let ports = prop::collection::vec(
        (text(), text(), dir(), expr(), 0..3usize).prop_map(|(id, name, dir, width, side)| Port {
            id,
            name,
            dir,
            width,
            side: [Side::Auto, Side::Left, Side::Right][side],
            show: Default::default(),
            note: String::new(),
            start: None,
        }),
        0..5,
    );
    let instances = prop::collection::vec(
        (
            text(),
            text(),
            text(),
            prop::collection::btree_map(text(), expr(), 0..3),
            prop::collection::btree_map(text(), text(), 0..4),
            text(),
        )
            .prop_map(|(id, name, of, params, conn, note)| Instance {
                id,
                name,
                of,
                params,
                conn,
                note,
            }),
        0..5,
    );
    let nets = prop::collection::vec(
        (text(), text(), expr(), text()).prop_map(|(id, name, width, note)| Net {
            id,
            name,
            width,
            note,
        }),
        0..5,
    );
    let places = prop::collection::vec(
        (text(), any::<i32>(), any::<i32>(), any::<u16>()).prop_map(|(of, x, y, rot)| Place {
            of,
            x,
            y,
            rot,
        }),
        0..5,
    );
    let wires = prop::collection::vec(
        (
            text(),
            text(),
            prop::collection::vec(any::<(i32, i32)>(), 0..5),
            any::<bool>(),
        )
            .prop_map(|(id, net, path, hand)| Wire {
                id,
                net,
                path,
                hand,
            }),
        0..5,
    );
    let radix = prop_oneof![
        Just(Radix::Hex),
        Just(Radix::Bin),
        Just(Radix::Dec),
        Just(Radix::Signed)
    ];
    let probes = prop::collection::vec(
        (text(), text(), radix, prop::collection::vec(text(), 0..3)).prop_map(
            |(id, of, radix, via)| Probe {
                id,
                of,
                radix,
                via,
                names: None,
            },
        ),
        0..4,
    );
    (
        text(),
        text(),
        params,
        ports,
        instances,
        nets,
        probes,
        places,
        wires,
    )
        .prop_map(
            |(name, note, params, ports, instances, nets, probes, places, wires)| Module {
                name,
                note,
                params,
                ports,
                instances,
                nets,
                probes,
                names: Vec::new(),
                geometry: Geometry { places, wires },
                verilog: None,
                memories: Default::default(),
                fsm: None,
            },
        )
}

/// The module as a file holds it: the lists that are written in order of
/// ID, in that order. The sort is stable, as the writer's is.
fn in_file_order(mut module: Module) -> Module {
    module.instances.sort_by(|a, b| a.id.cmp(&b.id));
    module.nets.sort_by(|a, b| a.id.cmp(&b.id));
    module.geometry.places.sort_by(|a, b| a.of.cmp(&b.of));
    module.geometry.wires.sort_by(|a, b| a.id.cmp(&b.id));
    module
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2000))]

    #[test]
    fn a_module_survives_its_file(module in module()) {
        let written = write_module(&module);
        let read = read_module(&written);
        prop_assert!(read.is_ok(), "{}\n{}", read.unwrap_err(), written);
        let read = read.unwrap();
        prop_assert_eq!(&read, &in_file_order(module));
        // Saving what was loaded changes nothing.
        prop_assert_eq!(write_module(&read), written);
    }

    #[test]
    fn a_written_file_has_no_comments(module in module()) {
        prop_assert!(!has_comments(&write_module(&module)));
    }

    #[test]
    fn one_change_is_one_line(module in module(), name in text()) {
        prop_assume!(!module.nets.is_empty());
        let mut renamed = in_file_order(module.clone());
        prop_assume!(renamed.nets[0].name != name);
        renamed.nets[0].name = name;
        let (before, after) = (write_module(&module), write_module(&renamed));
        let changed = before.lines().zip(after.lines()).filter(|(a, b)| a != b).count();
        prop_assert_eq!(before.lines().count(), after.lines().count());
        prop_assert_eq!(changed, 1);
    }
}

#[test]
fn every_block_of_the_library_has_distinct_pins_and_parameters() {
    let mut names = BTreeMap::new();
    for block in creda_schem::library::blocks() {
        assert!(
            names.insert(block.name, ()).is_none(),
            "{} twice",
            block.name
        );
        let mut pins: Vec<&str> = block.pins.iter().map(|pin| pin.name).collect();
        let mut params: Vec<&str> = block.params.iter().map(|(name, _)| *name).collect();
        let (pin_count, param_count) = (pins.len(), params.len());
        pins.sort_unstable();
        pins.dedup();
        params.sort_unstable();
        params.dedup();
        assert_eq!(
            (pins.len(), params.len()),
            (pin_count, param_count),
            "{}",
            block.name
        );
        // Every pin width is in terms of the block's own parameters.
        let defaults: BTreeMap<String, u64> = block
            .params
            .iter()
            .map(|&(name, value)| (name.to_owned(), value))
            .collect();
        for pin in &block.pins {
            assert!(
                pin.width.eval(&defaults).is_ok(),
                "{} pin {}",
                block.name,
                pin.name
            );
        }
    }
    assert!(creda_schem::library::block("reg").is_some());
    assert!(creda_schem::library::block("nope").is_none());
}
