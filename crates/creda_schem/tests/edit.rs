//! Editing: the commands, the checks that keep a drawing and its netlist
//! in agreement, and undo.

use std::collections::BTreeMap;

use creda_schem::file::{read_module, write_module};
use creda_schem::geometry::{Dangling, dangling_ends, disagreements, unrouted};
use creda_schem::model::{
    Dir, Instance, Module, Net, ParamDef, Port, Probe, Radix, Show, Side, Wire, fresh_id,
};
use creda_schem::symbol::{LibrarySymbols, pin_points};
use creda_schem::{Command, Document, Expr};

const COUNTER: &str = include_str!("../../../tests/projects/counter/modules/counter.ron");

/// The counter project with its wires taken off, to draw them here.
fn counter() -> Module {
    let mut module = read_module(COUNTER).unwrap();
    module.geometry.wires.clear();
    module
}

fn document() -> Document {
    Document::new(counter(), &LibrarySymbols).unwrap()
}

fn wire(id: &str, net: &str, path: &[(i32, i32)]) -> Wire {
    Wire {
        id: id.into(),
        net: net.into(),
        path: path.to_vec(),
        hand: false,
    }
}

/// Where a pin of the counter is on the sheet.
fn at(module: &Module, label: &str) -> (i32, i32) {
    let points = pin_points(module, &LibrarySymbols);
    points
        .iter()
        .find(|point| point.label == label)
        .unwrap_or_else(|| panic!("no pin {label}"))
        .at
}

#[test]
fn the_counter_starts_sound_and_unrouted() {
    let module = counter();
    assert_eq!(
        disagreements(&module, &LibrarySymbols),
        Vec::<String>::new()
    );
    assert_eq!(
        dangling_ends(&module, &LibrarySymbols),
        Vec::<Dangling>::new()
    );
    // It has connections and no wires at all, so every net with two or
    // more pins is waiting to be drawn.
    let waiting: Vec<String> = unrouted(&module, &LibrarySymbols)
        .into_iter()
        .map(|net| net.signal)
        .collect();
    assert_eq!(
        waiting,
        ["n_next", "n_one", "p_clk", "p_en", "p_q", "p_rst", "p_wrap"]
    );
    // Where things are: `step` is at (4, 7) and its output is on the right.
    assert_eq!(at(&module, "step.Y"), (8, 8));
    assert_eq!(at(&module, "inc.B"), (12, 8));
    assert_eq!(at(&module, "port clk"), (2, 10));
}

#[test]
fn a_wire_between_pins_of_its_net_routes_it() {
    let mut doc = document();
    let (from, to) = (at(doc.module(), "step.Y"), at(doc.module(), "inc.B"));
    doc.apply(
        &[Command::AddWire {
            wire: wire("w_one", "n_one", &[from, to]),
        }],
        &LibrarySymbols,
    )
    .unwrap();
    let waiting: Vec<String> = unrouted(doc.module(), &LibrarySymbols)
        .into_iter()
        .map(|net| net.signal)
        .collect();
    assert!(!waiting.contains(&"n_one".to_owned()), "{waiting:?}");
    assert_eq!(dangling_ends(doc.module(), &LibrarySymbols), []);

    // A wire with one end in the open is allowed, and is listed.
    let stub = wire(
        "w_stub",
        "n_next",
        &[at(doc.module(), "inc.Y"), (18, 7), (18, 2)],
    );
    doc.apply(&[Command::AddWire { wire: stub }], &LibrarySymbols)
        .unwrap();
    assert_eq!(
        dangling_ends(doc.module(), &LibrarySymbols),
        [Dangling {
            wire: "w_stub".into(),
            at: (18, 2)
        }]
    );
    // A second wire ending on the first joins it: nothing new dangles.
    let branch = wire("w_branch", "n_next", &[(18, 4), (20, 4)]);
    doc.apply(&[Command::AddWire { wire: branch }], &LibrarySymbols)
        .unwrap();
    let ends: Vec<(i32, i32)> = dangling_ends(doc.module(), &LibrarySymbols)
        .into_iter()
        .map(|end| end.at)
        .collect();
    assert_eq!(ends, [(20, 4), (18, 2)]);
}

#[test]
fn a_drawing_may_not_show_a_connection_the_netlist_lacks() {
    let mut doc = document();
    let before = doc.module().clone();
    let refused =
        |doc: &mut Document, command: Command| doc.apply(&[command], &LibrarySymbols).unwrap_err();

    // A wire of one net reaching a pin of another.
    let (step, inc_a) = (at(doc.module(), "step.Y"), at(doc.module(), "inc.A"));
    let error = refused(
        &mut doc,
        Command::AddWire {
            wire: wire("w_x", "n_one", &[step, (10, 8), (10, 7), inc_a]),
        },
    );
    assert_eq!(
        error,
        "a wire of `one` reaches inc.A at (12, 7), which is connected to `q`"
    );

    // A wire ending on a wire of another net. Crossing one is fine.
    doc.apply(
        &[Command::AddWire {
            wire: wire("w_one", "n_one", &[step, (12, 8)]),
        }],
        &LibrarySymbols,
    )
    .unwrap();
    let error = refused(
        &mut doc,
        Command::AddWire {
            wire: wire("w_t", "n_next", &[(10, 2), (10, 8)]),
        },
    );
    assert_eq!(error, "a wire of `next` ends on a wire of `one` at (10, 8)");
    doc.apply(
        &[Command::AddWire {
            wire: wire("w_cross", "n_next", &[(10, 2), (10, 12)]),
        }],
        &LibrarySymbols,
    )
    .unwrap();

    // Moving something so that a pin lands on a wire end of another net.
    let error = refused(
        &mut doc,
        Command::SetPlace {
            of: "u_all".into(),
            place: Some((10, 1, 0)),
        },
    );
    assert_eq!(
        error,
        "a wire of `next` reaches all_ones.A at (10, 2), which is connected to `q`"
    );
    // Two pins on one spot.
    let error = refused(
        &mut doc,
        Command::SetPlace {
            of: "p_en".into(),
            place: Some((2, 10, 0)),
        },
    );
    assert_eq!(
        error,
        "port clk and port en are on the same spot, (2, 10), and are not connected to each other"
    );
    // Disconnecting a pin that a wire still reaches.
    let error = refused(
        &mut doc,
        Command::Disconnect {
            instance: "u_one".into(),
            pin: "Y".into(),
        },
    );
    assert_eq!(
        error,
        "a wire of `one` reaches step.Y at (8, 8), which is not connected"
    );

    // Nothing that was refused left a mark.
    doc.undo();
    doc.undo();
    assert_eq!(doc.module(), &before);
    assert!(!doc.can_undo());
}

#[test]
fn a_group_is_all_or_nothing() {
    let mut doc = document();
    let before = doc.module().clone();
    let net = Net {
        id: "n_new".into(),
        name: "fresh".into(),
        width: 8.into(),
        note: String::new(),
    };
    // The second command cannot be applied: the first must be undone.
    let error = doc
        .apply(
            &[
                Command::AddNet { net: net.clone() },
                Command::RemoveNet {
                    id: "n_gone".into(),
                },
            ],
            &LibrarySymbols,
        )
        .unwrap_err();
    assert_eq!(error, "there is no net `n_gone`");
    assert_eq!(doc.module(), &before);
    // Both can be applied, but the result has two nets called `one`.
    let rename = Command::Rename {
        id: "n_new".into(),
        name: "one".into(),
    };
    let error = doc
        .apply(&[Command::AddNet { net }, rename], &LibrarySymbols)
        .unwrap_err();
    assert_eq!(error, "the port or net name `one` is used more than once");
    assert_eq!(doc.module(), &before);
    assert!(!doc.can_undo());
}

#[test]
fn nets_merge_and_split_back() {
    let mut doc = document();
    let step = at(doc.module(), "step.Y");
    doc.apply(
        &[Command::AddWire {
            wire: wire("w_one", "n_one", &[step, (12, 8)]),
        }],
        &LibrarySymbols,
    )
    .unwrap();
    let before = doc.module().clone();

    doc.apply(
        &[Command::MergeNets {
            keep: "n_next".into(),
            absorb: "n_one".into(),
        }],
        &LibrarySymbols,
    )
    .unwrap();
    let module = doc.module();
    assert!(module.nets.iter().all(|net| net.id != "n_one"));
    assert_eq!(
        module
            .instances
            .iter()
            .find(|i| i.id == "u_one")
            .unwrap()
            .conn["Y"],
        "n_next"
    );
    assert_eq!(module.geometry.wires[0].net, "n_next");
    assert!(doc.undo());
    assert_eq!(doc.module(), &before);
    assert!(doc.redo());
    assert!(doc.undo());
    assert_eq!(doc.module(), &before);

    // A port is a signal too: a net can be merged into one, not the
    // other way about.
    doc.apply(
        &[Command::MergeNets {
            keep: "p_q".into(),
            absorb: "n_next".into(),
        }],
        &LibrarySymbols,
    )
    .unwrap();
    let error = doc.apply(
        &[Command::MergeNets {
            keep: "n_one".into(),
            absorb: "p_q".into(),
        }],
        &LibrarySymbols,
    );
    assert_eq!(error.unwrap_err(), "there is no net `p_q`");
}

#[test]
fn commands_say_why_they_cannot_be_applied() {
    let mut module = counter();
    let before = module.clone();
    let cases: Vec<(Command, &str)> = vec![
        (
            Command::RemoveNet { id: "n_one".into() },
            "`n_one` is still connected to instance `inc`",
        ),
        (
            Command::RemovePort { id: "p_clk".into() },
            "`p_clk` is still connected to instance `count`",
        ),
        (
            Command::RemoveInstance { id: "u_inc".into() },
            "instance `u_inc` is still on the sheet",
        ),
        (
            Command::RemoveInstance { id: "u_no".into() },
            "there is no instance `u_no`",
        ),
        (
            Command::Connect {
                instance: "u_inc".into(),
                pin: "A".into(),
                signal: "n_one".into(),
            },
            "pin `A` of `inc` is already connected",
        ),
        (
            Command::Connect {
                instance: "u_inc".into(),
                pin: "Z".into(),
                signal: "n_gone".into(),
            },
            "there is no port or net `n_gone`",
        ),
        (
            Command::Disconnect {
                instance: "u_inc".into(),
                pin: "Z".into(),
            },
            "pin `Z` of `inc` is not connected",
        ),
        (
            Command::SetPlace {
                of: "n_one".into(),
                place: None,
            },
            "there is no port or instance `n_one`",
        ),
        (
            Command::AddWire {
                wire: wire("w_1", "n_gone", &[(0, 0), (1, 0)]),
            },
            "there is no port or net `n_gone`",
        ),
        (
            Command::AddNet {
                net: Net {
                    id: "u_inc".into(),
                    name: "x".into(),
                    width: 1.into(),
                    note: String::new(),
                },
            },
            "the ID `u_inc` is already in use",
        ),
        (
            Command::MergeNets {
                keep: "n_one".into(),
                absorb: "n_one".into(),
            },
            "a net cannot be merged with itself",
        ),
        (
            Command::RemoveWire { id: "w_no".into() },
            "there is no wire `w_no`",
        ),
        (
            Command::Rename {
                id: "x_1".into(),
                name: "y".into(),
            },
            "there is nothing with the ID `x_1` to rename",
        ),
        (
            Command::SetDir {
                port: "n_one".into(),
                dir: Dir::In,
            },
            "there is no port `n_one`",
        ),
        (
            Command::SplitNet {
                from: "n_one".into(),
                net: Net {
                    id: "n_two".into(),
                    name: "two".into(),
                    width: 8.into(),
                    note: String::new(),
                },
                pins: vec![("u_inc".into(), "A".into())],
                wires: vec![],
            },
            "pin `A` of `u_inc` is not on `n_one`",
        ),
    ];
    for (command, expected) in cases {
        assert_eq!(module.apply(&command).unwrap_err(), expected, "{command:?}");
        assert_eq!(module, before, "{command:?} left a mark");
    }
}

/// SplitMix64.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn below(&mut self, bound: usize) -> usize {
        (self.next() % bound.max(1) as u64) as usize
    }

    fn pick<'a, T>(&mut self, list: &'a [T]) -> Option<&'a T> {
        if list.is_empty() {
            None
        } else {
            Some(&list[self.below(list.len())])
        }
    }

    fn chance(&mut self, percent: usize) -> bool {
        self.below(100) < percent
    }

    fn spot(&mut self) -> (i32, i32) {
        (self.below(48) as i32, self.below(32) as i32)
    }
}

/// A path between two points with one or two corners, without the points
/// repeated. `None` if the two are the same point.
fn path(rng: &mut Rng, from: (i32, i32), to: (i32, i32)) -> Option<Vec<(i32, i32)>> {
    let mut path = match rng.below(3) {
        0 => vec![from, (to.0, from.1), to],
        1 => vec![from, (from.0, to.1), to],
        _ => {
            let middle = rng.below(48) as i32;
            vec![from, (middle, from.1), (middle, to.1), to]
        }
    };
    path.dedup();
    // Two points in a row on a line the next carries on are fine; a path
    // that doubles back on itself is still orthogonal.
    (path.len() >= 2).then_some(path)
}

/// One thing a user might do, as a group of commands, with a name for
/// counting. It may well be refused.
fn random_step(rng: &mut Rng, module: &Module, seed: &mut u64) -> (&'static str, Vec<Command>) {
    let taken = |id: &str| module.ids().any(|each| each == id);
    let signals: Vec<String> = module
        .ports
        .iter()
        .map(|p| p.id.clone())
        .chain(module.nets.iter().map(|n| n.id.clone()))
        .collect();
    let pins = pin_points(module, &LibrarySymbols);
    let placed: Vec<&str> = module
        .geometry
        .places
        .iter()
        .map(|place| place.of.as_str())
        .collect();
    let widths = [Expr::Int(1), Expr::Int(8), Expr::name("WIDTH")];
    let text = |rng: &mut Rng| {
        ["a", "one", "next", "sum", "x \"y\"", "count"][rng.below(6)].to_owned()
            + &rng.below(40).to_string()
    };

    match rng.below(22) {
        0 | 1 => {
            let block = [
                "const",
                "not",
                "and",
                "add",
                "eq",
                "mux2",
                "reg",
                "slice",
                "join",
                "reduce_or",
            ][rng.below(10)];
            let id = fresh_id('u', seed, &taken);
            let instance = Instance {
                id: id.clone(),
                name: text(rng),
                of: block.into(),
                params: BTreeMap::new(),
                conn: BTreeMap::new(),
                note: String::new(),
            };
            let (x, y) = rng.spot();
            let rot = [0, 90, 180, 270][rng.below(4)];
            (
                "place an instance",
                vec![
                    Command::AddInstance { instance },
                    Command::SetPlace {
                        of: id,
                        place: Some((x, y, rot)),
                    },
                ],
            )
        }
        2 | 3 => match rng.pick(&placed) {
            Some(of) => {
                let (x, y) = rng.spot();
                let rot = if of.starts_with('p') {
                    0
                } else {
                    [0, 90, 180, 270][rng.below(4)]
                };
                (
                    "move something",
                    vec![Command::SetPlace {
                        of: (*of).into(),
                        place: Some((x, y, rot)),
                    }],
                )
            }
            None => ("move something", vec![]),
        },
        4 => match rng.pick(&module.instances) {
            Some(instance) => (
                "remove an instance",
                vec![
                    Command::SetPlace {
                        of: instance.id.clone(),
                        place: None,
                    },
                    Command::RemoveInstance {
                        id: instance.id.clone(),
                    },
                ],
            ),
            None => ("remove an instance", vec![]),
        },
        5 => {
            let net = Net {
                id: fresh_id('n', seed, &taken),
                name: text(rng),
                width: widths[rng.below(3)].clone(),
                note: String::new(),
            };
            ("add a net", vec![Command::AddNet { net }])
        }
        6 => match rng.pick(&module.nets) {
            Some(net) => (
                "remove a net",
                vec![Command::RemoveNet { id: net.id.clone() }],
            ),
            None => ("remove a net", vec![]),
        },
        7 | 8 => {
            // Connect an open pin and draw the wire to another pin of the net.
            let open: Vec<_> = pins
                .iter()
                .filter(|pin| pin.signal.is_none() && pin.pin.is_some())
                .collect();
            let (Some(pin), Some(signal)) = (rng.pick(&open), rng.pick(&signals)) else {
                return ("connect and wire", vec![]);
            };
            let (instance, name) = pin.pin.as_ref().unwrap();
            let connect = Command::Connect {
                instance: instance.id.clone(),
                pin: name.clone(),
                signal: signal.clone(),
            };
            let others: Vec<_> = pins
                .iter()
                .filter(|other| other.signal == Some(signal.as_str()))
                .collect();
            let target = rng
                .pick(&others)
                .map(|other| other.at)
                .unwrap_or_else(|| rng.spot());
            match path(rng, pin.at, target).filter(|_| rng.chance(80)) {
                Some(path) => {
                    let wire = Wire {
                        id: fresh_id('w', seed, &taken),
                        net: signal.clone(),
                        path,
                        hand: rng.chance(30),
                    };
                    ("connect and wire", vec![connect, Command::AddWire { wire }])
                }
                None => ("connect", vec![connect]),
            }
        }
        9 => {
            let connected: Vec<_> = pins
                .iter()
                .filter(|pin| pin.signal.is_some() && pin.pin.is_some())
                .collect();
            match rng.pick(&connected) {
                Some(pin) => {
                    let (instance, name) = pin.pin.as_ref().unwrap();
                    (
                        "disconnect",
                        vec![Command::Disconnect {
                            instance: instance.id.clone(),
                            pin: name.clone(),
                        }],
                    )
                }
                None => ("disconnect", vec![]),
            }
        }
        10 | 11 => {
            // A wire between two pins of a net, or from one into the open.
            let Some(signal) = rng.pick(&signals) else {
                return ("draw a wire", vec![]);
            };
            let on: Vec<_> = pins
                .iter()
                .filter(|pin| pin.signal == Some(signal.as_str()))
                .collect();
            let from = rng
                .pick(&on)
                .map(|pin| pin.at)
                .unwrap_or_else(|| rng.spot());
            let to = if rng.chance(60) {
                rng.pick(&on)
                    .map(|pin| pin.at)
                    .unwrap_or_else(|| rng.spot())
            } else {
                rng.spot()
            };
            match path(rng, from, to) {
                Some(path) => {
                    let wire = Wire {
                        id: fresh_id('w', seed, &taken),
                        net: signal.clone(),
                        path,
                        hand: rng.chance(30),
                    };
                    ("draw a wire", vec![Command::AddWire { wire }])
                }
                None => ("draw a wire", vec![]),
            }
        }
        12 => match rng.pick(&module.geometry.wires) {
            Some(wire) => (
                "remove a wire",
                vec![Command::RemoveWire {
                    id: wire.id.clone(),
                }],
            ),
            None => ("remove a wire", vec![]),
        },
        13 => match rng.pick(&module.geometry.wires) {
            Some(wire) => {
                let (from, to) = (wire.path[0], *wire.path.last().unwrap());
                match path(rng, from, to) {
                    Some(path) => (
                        "reshape a wire",
                        vec![Command::SetPath {
                            id: wire.id.clone(),
                            path,
                            hand: true,
                        }],
                    ),
                    None => ("reshape a wire", vec![]),
                }
            }
            None => ("reshape a wire", vec![]),
        },
        14 => match (rng.pick(&signals), rng.pick(&module.nets)) {
            (Some(keep), Some(absorb)) => (
                "merge nets",
                vec![Command::MergeNets {
                    keep: keep.clone(),
                    absorb: absorb.id.clone(),
                }],
            ),
            _ => ("merge nets", vec![]),
        },
        15 => {
            let Some(from) = rng.pick(&signals) else {
                return ("split a net", vec![]);
            };
            let mut moved_pins = Vec::new();
            for instance in &module.instances {
                for (pin, signal) in &instance.conn {
                    if signal == from && rng.chance(50) {
                        moved_pins.push((instance.id.clone(), pin.clone()));
                    }
                }
            }
            let wires = module
                .geometry
                .wires
                .iter()
                .filter(|wire| wire.net == *from && rng.chance(50))
                .map(|wire| wire.id.clone())
                .collect();
            let net = Net {
                id: fresh_id('n', seed, &taken),
                name: text(rng),
                width: module.signal_width(from).unwrap(),
                note: String::new(),
            };
            (
                "split a net",
                vec![Command::SplitNet {
                    from: from.clone(),
                    net,
                    pins: moved_pins,
                    wires,
                }],
            )
        }
        16 => {
            let ids: Vec<&str> = module.ids().filter(|id| !id.starts_with('w')).collect();
            match rng.pick(&ids) {
                Some(id) => (
                    "rename",
                    vec![Command::Rename {
                        id: (*id).into(),
                        name: text(rng),
                    }],
                ),
                None => ("rename", vec![]),
            }
        }
        17 => match (rng.pick(&signals), rng.pick(&module.instances)) {
            (Some(signal), Some(instance)) => (
                "set a width, a parameter and a note",
                vec![
                    Command::SetWidth {
                        id: signal.clone(),
                        width: widths[rng.below(3)].clone(),
                    },
                    Command::SetParam {
                        instance: instance.id.clone(),
                        name: "WIDTH".into(),
                        value: rng.chance(70).then(|| widths[rng.below(3)].clone()),
                    },
                    Command::SetNote {
                        id: rng.chance(70).then(|| instance.id.clone()),
                        note: text(rng),
                    },
                    Command::SetModuleParams {
                        params: (0..rng.below(3))
                            .map(|number| ParamDef {
                                name: format!("P{number}"),
                                default: widths[rng.below(3)].clone(),
                            })
                            .collect(),
                    },
                ],
            ),
            _ => ("set a width, a parameter and a note", vec![]),
        },
        18 => {
            let id = fresh_id('p', seed, &taken);
            let port = Port {
                id: id.clone(),
                name: text(rng),
                dir: [Dir::In, Dir::Out, Dir::InOut][rng.below(3)],
                width: widths[rng.below(3)].clone(),
                side: Default::default(),
                show: Default::default(),
                note: String::new(),
                start: None,
            };
            let (x, y) = rng.spot();
            let index = rng.below(module.ports.len() + 1);
            (
                "add a port",
                vec![
                    Command::AddPort { index, port },
                    Command::SetPlace {
                        of: id.clone(),
                        place: Some((x, y, 0)),
                    },
                    Command::MovePort {
                        id: id.clone(),
                        index: rng.below(module.ports.len() + 1),
                    },
                    Command::SetSide {
                        port: id.clone(),
                        side: [Side::Auto, Side::Left, Side::Right][rng.below(3)],
                    },
                    Command::SetShow {
                        port: id,
                        show: Show::ALL[rng.below(Show::ALL.len())],
                    },
                    Command::SetModuleName {
                        name: format!("m{}", rng.below(3)),
                    },
                ],
            )
        }
        20 => match rng.pick(&signals) {
            // A probe on any signal, anywhere in the order. One that is
            // already probed is refused, which is right.
            Some(signal) => {
                let probe = Probe {
                    id: fresh_id('b', seed, &taken),
                    of: signal.clone(),
                    radix: [Radix::Hex, Radix::Bin, Radix::Dec, Radix::Signed][rng.below(4)],
                    via: Vec::new(),
                    names: None,
                };
                let index = rng.below(module.probes.len() + 1);
                ("add a probe", vec![Command::AddProbe { index, probe }])
            }
            None => ("add a probe", vec![]),
        },
        21 => match rng.pick(&module.probes) {
            Some(probe) => (
                "move, rewrite or remove a probe",
                match rng.below(3) {
                    0 => vec![Command::RemoveProbe {
                        id: probe.id.clone(),
                    }],
                    1 => vec![Command::MoveProbe {
                        id: probe.id.clone(),
                        index: rng.below(module.probes.len()),
                    }],
                    _ => vec![Command::SetRadix {
                        probe: probe.id.clone(),
                        radix: [Radix::Hex, Radix::Signed][rng.below(2)],
                    }],
                },
            ),
            None => ("move, rewrite or remove a probe", vec![]),
        },
        _ => match rng.pick(&module.ports) {
            Some(port) => (
                "remove or turn a port",
                match rng.chance(50) {
                    true => vec![
                        Command::SetPlace {
                            of: port.id.clone(),
                            place: None,
                        },
                        Command::RemovePort {
                            id: port.id.clone(),
                        },
                    ],
                    false => vec![Command::SetDir {
                        port: port.id.clone(),
                        dir: Dir::InOut,
                    }],
                },
            ),
            None => ("remove or turn a port", vec![]),
        },
    }
}

/// What the drawing alone says is connected, worked out here in another
/// way than the code under test does it: wires and pins are gathered into
/// pieces that touch, and every piece must be of one net, with no pin in
/// it that the netlist leaves unconnected or puts on another net.
fn drawing_contradicts_netlist(module: &Module) -> Option<String> {
    let pins = pin_points(module, &LibrarySymbols);
    let wires = &module.geometry.wires;
    let on_path = |point: (i32, i32), path: &[(i32, i32)]| {
        path.windows(2).any(|pair| {
            let ((x0, y0), (x1, y1)) = (pair[0], pair[1]);
            let (xs, ys) = (x0.min(x1)..=x0.max(x1), y0.min(y1)..=y0.max(y1));
            xs.contains(&point.0) && ys.contains(&point.1)
        })
    };
    // Nodes: wires, then pins. `piece[n]` is the piece node n is in.
    let count = wires.len() + pins.len();
    let mut piece: Vec<usize> = (0..count).collect();
    let mut changed = true;
    let touching = |a: usize, b: usize| -> bool {
        match (a < wires.len(), b < wires.len()) {
            (true, true) => {
                let (first, second) = (&wires[a].path, &wires[b].path);
                let ends = |path: &[(i32, i32)]| [path[0], path[path.len() - 1]];
                ends(first).iter().any(|end| on_path(*end, second))
                    || ends(second).iter().any(|end| on_path(*end, first))
            }
            (true, false) => wires[a].path.contains(&pins[b - wires.len()].at),
            (false, true) => wires[b].path.contains(&pins[a - wires.len()].at),
            (false, false) => pins[a - wires.len()].at == pins[b - wires.len()].at,
        }
    };
    while changed {
        changed = false;
        for a in 0..count {
            for b in a + 1..count {
                if piece[a] != piece[b] && touching(a, b) {
                    let (low, high) = (piece[a].min(piece[b]), piece[a].max(piece[b]));
                    piece
                        .iter_mut()
                        .filter(|each| **each == high)
                        .for_each(|each| *each = low);
                    changed = true;
                }
            }
        }
    }
    for root in 0..count {
        let members: Vec<usize> = (0..count).filter(|&node| piece[node] == root).collect();
        if members.len() < 2 {
            continue;
        }
        // The net each member says it is of; `None` for an open pin.
        let mut nets: Vec<Option<&str>> = members
            .iter()
            .map(|&node| match node < wires.len() {
                true => Some(wires[node].net.as_str()),
                false => pins[node - wires.len()].signal,
            })
            .collect();
        nets.sort_unstable();
        nets.dedup();
        if nets.len() != 1 || nets[0].is_none() {
            return Some(format!("one piece of the drawing is of {nets:?}"));
        }
    }
    None
}

/// Random edits, checked after each, then undone and redone.
#[test]
fn random_edits_keep_the_module_sound_and_undo_exactly() {
    const STEPS: usize = 300;
    let start = write_module(&counter());
    let mut accepted: BTreeMap<&str, usize> = BTreeMap::new();
    let (mut most_wires, mut most_dangling, mut tried) = (0, 0, 0);

    for seed in 0..60u64 {
        let mut rng = Rng(seed);
        let mut id_seed = seed.wrapping_mul(977) + 1;
        let mut doc = document();
        // The file after each accepted step, the start first.
        let mut files = vec![start.clone()];

        for _ in 0..STEPS {
            let (kind, group) = random_step(&mut rng, doc.module(), &mut id_seed);
            if group.is_empty() {
                continue;
            }
            tried += 1;
            let before = doc.module().clone();
            if doc.apply(&group, &LibrarySymbols).is_err() {
                assert_eq!(
                    doc.module(),
                    &before,
                    "seed {seed}: a refused {kind} left a mark"
                );
                continue;
            }
            *accepted.entry(kind).or_default() += 1;
            let module = doc.module();
            let what = format!("seed {seed}, after {kind}: {group:?}");

            // The three invariants.
            assert_eq!(module.problems(), Vec::<String>::new(), "{what}");
            assert_eq!(
                disagreements(module, &LibrarySymbols),
                Vec::<String>::new(),
                "{what}"
            );
            let dangling = dangling_ends(module, &LibrarySymbols);
            for end in &dangling {
                let wire = module
                    .geometry
                    .wires
                    .iter()
                    .find(|wire| wire.id == end.wire)
                    .expect(&what);
                assert!(
                    end.at == wire.path[0] || end.at == *wire.path.last().unwrap(),
                    "{what}"
                );
            }
            unrouted(module, &LibrarySymbols);
            assert_eq!(drawing_contradicts_netlist(module), None, "{what}");
            most_wires = most_wires.max(module.geometry.wires.len());
            most_dangling = most_dangling.max(dangling.len());

            // The lists stay in file order, and the file reads back.
            let mut sorted = module.clone();
            sorted.normalize();
            assert_eq!(&sorted, module, "{what}");
            let file = write_module(module);
            assert_eq!(&read_module(&file).expect(&what), module, "{what}");
            files.push(file);
        }

        // Undo to the start, checking every step on the way, then redo to
        // the end, then wander.
        let last = files.len() - 1;
        let mut at = last;
        while at > 0 {
            assert!(doc.undo(), "seed {seed}");
            at -= 1;
            assert_eq!(
                write_module(doc.module()),
                files[at],
                "seed {seed}: undo to step {at}"
            );
        }
        assert!(!doc.undo() && !doc.can_undo(), "seed {seed}");
        assert_eq!(
            write_module(doc.module()),
            start,
            "seed {seed}: back to the starting file, byte for byte"
        );
        while at < last {
            assert!(doc.redo(), "seed {seed}");
            at += 1;
            assert_eq!(
                write_module(doc.module()),
                files[at],
                "seed {seed}: redo to step {at}"
            );
        }
        assert!(!doc.redo() && !doc.can_redo(), "seed {seed}");
        for _ in 0..200 {
            let back = rng.chance(55);
            let moved = if back { doc.undo() } else { doc.redo() };
            assert_eq!(moved, if back { at > 0 } else { at < last }, "seed {seed}");
            if moved {
                at = if back { at - 1 } else { at + 1 };
            }
            assert_eq!(
                write_module(doc.module()),
                files[at],
                "seed {seed}: wandering at step {at}"
            );
        }
        // A new edit after undoing forgets what was undone.
        if at < last
            && doc
                .apply(
                    &[Command::SetNote {
                        id: None,
                        note: "edited".into(),
                    }],
                    &LibrarySymbols,
                )
                .is_ok()
        {
            assert!(!doc.can_redo(), "seed {seed}");
        }
    }

    // The test means something only if the edits mostly happen.
    let total: usize = accepted.values().sum();
    println!(
        "random edits: {total} of {tried} accepted; most wires at once {most_wires}, most dangling ends {most_dangling}"
    );
    println!("{accepted:#?}");
    let kinds = [
        "place an instance",
        "move something",
        "remove an instance",
        "add a net",
        "remove a net",
        "connect and wire",
        "connect",
        "disconnect",
        "draw a wire",
        "remove a wire",
        "reshape a wire",
        "merge nets",
        "split a net",
        "rename",
        "set a width, a parameter and a note",
        "add a port",
        "remove or turn a port",
    ];
    for kind in kinds {
        assert!(
            accepted.get(kind).copied().unwrap_or(0) >= 20,
            "too few of `{kind}` were accepted: {accepted:?}"
        );
    }
    assert!(total * 3 > tried, "too few edits were accepted");
    assert!(most_wires >= 10 && most_dangling >= 3);
}
