//! Making a block of part of a module: the circuit is the same after as
//! before, whatever is chosen, and one undo takes it all back.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use creda_core::elab::elaborate;
use creda_core::netlist::{Driver, Netlist, Part};
use creda_schem::file::read_project;
use creda_schem::generate::{grid, registers};
use creda_schem::geometry::disagreements;
use creda_schem::model::{Module, Project};
use creda_schem::{Workspace, lower};

/// The name every block made here is given: no instance has it, so it
/// can be taken out of the names of a netlist again.
const BLOCK: &str = "blk_made";

fn kept(name: &str, modules: &[&str]) -> Project {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/projects")
        .join(name);
    let read = |path: PathBuf| std::fs::read_to_string(path).unwrap();
    let modules: Vec<(String, String)> = modules
        .iter()
        .map(|name| {
            let file = format!("{name}.ron");
            (file.clone(), read(dir.join("modules").join(file)))
        })
        .collect();
    read_project(&read(dir.join("creda.toml")), &modules).unwrap()
}

fn alone(module: Module) -> Project {
    Project {
        name: module.name.clone(),
        top: module.name.clone(),
        modules: BTreeMap::from([(module.name.clone(), module)]),
    }
}

/// A name of the netlist with the made block's step taken out of it.
fn plain(name: &str) -> String {
    let made = |step: &&str| [BLOCK, "core", "incr", "both", "wrap"].contains(step);
    let steps: Vec<&str> = name.split('.').filter(|step| !made(step)).collect();
    steps.join(".")
}

/// A flat netlist as text that does not depend on the order things are
/// in or on the made block being a step of their names: every cell with
/// what drives each of its inputs, and what each port and named net of
/// the top is made of.
fn circuit(project: &Project) -> Vec<String> {
    let netlist: Netlist = elaborate(&lower(project).unwrap()).unwrap();
    let driven_by = |signal: creda_core::netlist::SignalId| match &netlist.signal(signal).driver {
        Driver::Input { port } => format!("input {}", netlist.ports[*port].name),
        Driver::Cell { cell, pin } => format!("{} out {pin}", plain(&netlist.cell(*cell).name)),
        Driver::Const(value) => format!("const {value}"),
    };
    let mut lines = Vec::new();
    for cell in &netlist.cells {
        let inputs: Vec<String> = cell
            .inputs
            .iter()
            .map(|pin| format!("{}={}", pin.port, driven_by(pin.signal)))
            .collect();
        lines.push(format!(
            "cell {} {} {:?} [{}] outs {}",
            plain(&cell.name),
            cell.kind,
            cell.params,
            inputs.join(", "),
            cell.outputs.len()
        ));
    }
    let top = &project.modules[&project.top];
    for port in &top.ports {
        let net = netlist
            .nets
            .iter()
            .find(|net| net.name == port.name)
            .unwrap();
        let parts: Vec<String> = net
            .parts
            .iter()
            .map(|part| match part {
                Part::Const(value) => format!("const {value}"),
                Part::Signal {
                    signal,
                    offset,
                    width,
                } => format!("{} {offset}+{width}", driven_by(*signal)),
            })
            .collect();
        lines.push(format!(
            "port {} {:?} = {}",
            port.name,
            port.dir,
            parts.join(" ")
        ));
    }
    lines.sort();
    lines
}

/// A small generator of numbers, the same each run.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
}

/// What is wrong between each module's drawing and its netlist.
fn wrong(work: &Workspace) -> BTreeSet<String> {
    let project = work.project();
    let mut all = BTreeSet::new();
    for (name, module) in &project.modules {
        for problem in module.problems() {
            all.insert(format!("{name}: {problem}"));
        }
        for problem in disagreements(module, &project) {
            all.insert(format!("{name}: {problem}"));
        }
    }
    all
}

#[test]
fn a_block_made_of_any_selection_leaves_the_circuit_as_it_was() {
    let designs: Vec<(Project, Vec<&str>)> = vec![
        (kept("counter", &["counter"]), vec!["counter"]),
        (kept("mini_alu", &["mini_alu"]), vec!["mini_alu"]),
        (
            kept("levels", &["acc", "levels", "step"]),
            vec!["levels", "acc", "step"],
        ),
        (alone(grid("made", 4, 3)), vec!["made"]),
        (alone(registers("made", 6, 2)), vec!["made"]),
    ];
    let mut rng = Rng(7);
    let (mut made, mut refused, mut drawn_whole) = (0, 0, 0);
    for (project, modules) in &designs {
        let before = circuit(project);
        for module in modules {
            let instances: Vec<String> = project.modules[*module]
                .instances
                .iter()
                .map(|instance| instance.id.clone())
                .collect();
            for round in 0..30 {
                let mut work = Workspace::open(project, 800.0, 600.0, round + 1).unwrap();
                work.show(module).unwrap();
                // Each instance in or out; mostly a few of them.
                let share = 1 + rng.next() % 4;
                let chosen: Vec<&String> = instances
                    .iter()
                    .filter(|_| rng.next() % 5 < share)
                    .collect();
                work.edit(|editor| {
                    editor.select("nothing");
                    for id in &chosen {
                        editor.select_also(id);
                    }
                });
                let was_wrong = wrong(&work);
                let what = format!(
                    "{} of `{module}` in `{}`, round {round}: {chosen:?}",
                    chosen.len(),
                    project.name
                );
                match work.make_block(BLOCK) {
                    Err(why) => {
                        assert!(
                            chosen.is_empty() || why.contains("everything in the module"),
                            "{what}: {why}"
                        );
                        refused += 1;
                        assert_eq!(
                            work.project(),
                            *project,
                            "{what}: refused, and nothing changed"
                        );
                    }
                    Ok(()) => {
                        made += 1;
                        let after = work.project();
                        // The same circuit, but for the name of the
                        // block on the way to what is inside it.
                        assert_eq!(circuit(&after), before, "{what}");
                        // The new module holds what was chosen and the
                        // old one does not.
                        let child = &after.modules[BLOCK];
                        let inside: BTreeSet<&str> = child
                            .instances
                            .iter()
                            .map(|each| each.id.as_str())
                            .collect();
                        assert_eq!(
                            inside,
                            chosen.iter().map(|id| id.as_str()).collect(),
                            "{what}"
                        );
                        let parent = &after.modules[*module];
                        assert!(
                            parent
                                .instances
                                .iter()
                                .all(|each| !inside.contains(each.id.as_str())),
                            "{what}"
                        );
                        assert_eq!(
                            parent
                                .instances
                                .iter()
                                .filter(|each| each.of == BLOCK)
                                .count(),
                            1
                        );
                        // Nothing is wrong that was not: no wire is on
                        // a pin it is not connected to, in either.
                        let now_wrong = wrong(&work);
                        assert!(now_wrong.is_subset(&was_wrong), "{what}: {now_wrong:?}");
                        if work.editor().problems().is_empty() {
                            drawn_whole += 1;
                        }
                        // The instance made is what is selected.
                        let selected: Vec<&str> = work.editor().selection().collect();
                        assert_eq!(selected.len(), 1, "{what}");
                        // One undo, and every module is as it was;
                        // redo, as it was made.
                        assert!(work.undo(), "{what}");
                        assert_eq!(work.project(), *project, "{what}: undone");
                        assert!(!work.undo(), "{what}: it was one step");
                        assert!(work.redo(), "{what}");
                        assert_eq!(work.project(), after, "{what}: redone");
                    }
                }
            }
        }
    }
    println!(
        "blocks made: {made}; refused: {refused}; with every connection still drawn outside: {drawn_whole}"
    );
    assert!(
        made > 150 && refused > 3 && drawn_whole > 20,
        "{made} {refused} {drawn_whole}"
    );
}

#[test]
fn the_increment_of_the_counter_made_a_block() {
    let project = kept("counter", &["counter"]);
    let mut work = Workspace::open(&project, 800.0, 600.0, 1).unwrap();
    work.edit(|editor| {
        editor.select("u_inc");
        editor.select_also("u_one");
    });
    work.make_block("incr").unwrap();
    let after = work.project();
    let child = &after.modules["incr"];
    // The count comes in and the next count goes out; the constant one
    // is nobody else's, and went inside whole.
    let ports: Vec<String> = child
        .ports
        .iter()
        .map(|port| format!("{} {:?} {}", port.name, port.dir, port.width))
        .collect();
    assert_eq!(ports, ["q In WIDTH", "next Out WIDTH"]);
    assert_eq!(
        child
            .nets
            .iter()
            .map(|net| net.name.as_str())
            .collect::<Vec<_>>(),
        ["one"]
    );
    assert_eq!(child.params, project.modules["counter"].params);
    assert_eq!(child.note, "made from part of `counter`");
    // Outside, an instance of it, given the width the counter has.
    let parent = &after.modules["counter"];
    let instance = parent
        .instances
        .iter()
        .find(|each| each.of == "incr")
        .unwrap();
    assert_eq!(instance.name, "incr");
    assert_eq!(
        instance.conn,
        BTreeMap::from([
            ("next".to_owned(), "n_next".to_owned()),
            ("q".to_owned(), "p_q".to_owned())
        ])
    );
    assert_eq!(instance.params.keys().collect::<Vec<_>>(), ["WIDTH"]);
    assert!(parent.nets.iter().all(|net| net.name != "one"));
    assert_eq!(
        work.editor().selection().collect::<Vec<_>>(),
        [instance.id.as_str()]
    );
    // The wire that ran between the two inside is inside; the wires
    // that reached them from outside reach the new instance.
    assert_eq!(
        child
            .geometry
            .wires
            .iter()
            .filter(|wire| wire.net == "n_one")
            .count(),
        1
    );
    assert!(
        work.editor().problems().is_empty(),
        "{:?}",
        work.editor().problems()
    );
    work.enter(&instance.id.clone()).unwrap();
    assert!(
        work.editor().problems().is_empty(),
        "{:?}",
        work.editor().problems()
    );
    // Entered, it has the counter's width.
    assert_eq!(work.editor().params()["WIDTH"], 8);
    assert_eq!(circuit(&after), circuit(&project));
}

#[test]
fn what_cannot_be_made_a_block_says_why() {
    let project = kept("counter", &["counter"]);
    let mut work = Workspace::open(&project, 800.0, 600.0, 1).unwrap();
    assert_eq!(
        work.make_block("incr").unwrap_err(),
        "select the blocks to make a block of"
    );
    work.edit(|editor| editor.select("w_q"));
    assert_eq!(
        work.make_block("incr").unwrap_err(),
        "select the blocks to make a block of"
    );
    work.edit(|editor| editor.select("u_inc"));
    for (name, why) in [
        ("counter", "there is already a module `counter`"),
        ("add", "`add` is a block of the library"),
        (
            "2",
            "`2` cannot name a module: letters, digits and `_`, not starting with a digit",
        ),
    ] {
        assert_eq!(work.make_block(name).unwrap_err(), why);
    }
    assert_eq!(work.project(), project);
    assert!(!work.can_undo());
}

#[test]
fn probes_on_what_goes_inside_are_led_there() {
    // At the top: one on a net that goes inside whole, and one on a net
    // that stays.
    let project = kept("counter", &["counter"]);
    let mut work = Workspace::open(&project, 800.0, 600.0, 1).unwrap();
    for signal in ["n_one", "n_next"] {
        work.edit(|editor| editor.select_signal(signal));
        assert!(work.key("p", false, false));
    }
    let names =
        |work: &Workspace| -> Vec<String> { work.rows().into_iter().map(|row| row.2).collect() };
    assert_eq!(names(&work), ["one", "next"]);
    work.edit(|editor| {
        editor.select("u_inc");
        editor.select_also("u_one");
    });
    let before = work.project();
    work.make_block("incr").unwrap();
    assert_eq!(names(&work), ["incr.one", "next"]);
    assert!(work.undo());
    assert_eq!(work.project(), before);

    // Below the top: `acc` is in the design twice, and the top has a
    // probe through each. A block made inside `acc` is a step on the
    // way of both, and of one that ends on a net that went inside.
    let mut work =
        Workspace::open(&kept("levels", &["acc", "levels", "step"]), 800.0, 600.0, 1).unwrap();
    for (path, signal) in [
        (vec!["u_big", "u_calc"], "n_sum"),
        (vec!["u_small", "u_calc"], "n_diff"),
        (vec!["u_big"], "n_next"),
        (vec!["u_small"], "n_any"),
        (vec![], "p_wide"),
    ] {
        let path: Vec<String> = path.into_iter().map(str::to_owned).collect();
        work.go(&path).unwrap();
        assert!(work.set_probe(signal, "hex"));
    }
    let all = [
        "big.calc.sum",
        "little.calc.diff",
        "big.next",
        "little.any",
        "wide",
    ];
    assert_eq!(names(&work), all);
    let before = work.project();
    // The step and the register of `acc`: `next` runs between them
    // and goes inside; `any` is outside still.
    work.go(&["u_big".to_owned()]).unwrap();
    work.edit(|editor| {
        editor.select("u_calc");
        editor.select_also("u_hold");
    });
    work.make_block("core").unwrap();
    assert_eq!(
        names(&work),
        [
            "big.core.calc.sum",
            "little.core.calc.diff",
            "big.core.next",
            "little.any",
            "wide"
        ]
    );
    assert_eq!(
        work.path(),
        Some(&["u_big".to_owned()][..]),
        "still inside big"
    );
    assert_eq!(circuit(&work.project()), circuit(&before));
    // One undo: the block is gone, and the probes are where they were,
    // though they are kept in another module than the one changed.
    assert!(work.undo());
    assert_eq!(work.project(), before);
    assert_eq!(names(&work), all);
    assert!(work.redo());
    assert_eq!(names(&work)[0], "big.core.calc.sum");
}

/// A module of ports, instances and wires, written out.
fn written(text: &str) -> Module {
    creda_schem::file::read_module(text).unwrap()
}

#[test]
fn a_wire_between_two_chosen_pins_goes_inside_though_its_net_does_not() {
    // `a` drives two inverters: one wire from the port to the first,
    // and one on from the first's pin to the second's.
    let module = written(
        r#"Module(
  name: "pair",
  ports: [
    Port(id: "p_a", name: "a", dir: In, width: 1),
    Port(id: "p_x", name: "x", dir: Out, width: 1),
    Port(id: "p_y", name: "y", dir: Out, width: 1),
  ],
  instances: [
    Inst(id: "u_1", name: "one", of: "not", conn: {"A": "p_a", "Y": "p_x"}),
    Inst(id: "u_2", name: "two", of: "not", conn: {"A": "p_a", "Y": "p_y"}),
  ],
  geometry: Geometry(
    places: [
      Place(of: "p_a", x: 2, y: 5, rot: 0),
      Place(of: "p_x", x: 20, y: 5, rot: 0),
      Place(of: "p_y", x: 20, y: 11, rot: 0),
      Place(of: "u_1", x: 10, y: 4, rot: 0),
      Place(of: "u_2", x: 10, y: 10, rot: 0),
    ],
    wires: [
      Wire(id: "w_a", net: "p_a", path: [(2, 5), (10, 5)]),
      Wire(id: "w_on", net: "p_a", path: [(10, 5), (8, 5), (8, 11), (10, 11)]),
      Wire(id: "w_x", net: "p_x", path: [(14, 5), (20, 5)]),
      Wire(id: "w_y", net: "p_y", path: [(14, 11), (20, 11)]),
    ],
  ),
)"#,
    );
    let project = alone(module);
    let mut work = Workspace::open(&project, 800.0, 600.0, 1).unwrap();
    assert!(work.editor().problems().is_empty());
    work.edit(|editor| {
        editor.select("u_1");
        editor.select_also("u_2");
    });
    work.make_block("both").unwrap();
    let after = work.project();
    let (child, parent) = (&after.modules["both"], &after.modules["pair"]);
    // The net is a port of the module, so it is a port of the block;
    // the wire that ran between the two inverters is inside, on that
    // port, as it was drawn.
    let port = child.ports.iter().find(|port| port.name == "a").unwrap();
    let on = child
        .geometry
        .wires
        .iter()
        .find(|wire| wire.id == "w_on")
        .unwrap();
    assert_eq!(on.net, port.id);
    assert_eq!(on.path, [(10, 5), (8, 5), (8, 11), (10, 11)]);
    assert!(parent.geometry.wires.iter().all(|wire| wire.id != "w_on"));
    assert_eq!(circuit(&after), circuit(&project));
}

#[test]
fn a_probe_is_led_only_where_its_way_is_in_the_module_the_block_was_made_in() {
    // An instance has the ID its own module gives it, so the same ID
    // may be at two steps of one way: here `u_x` in the top is a
    // `mid`, and `u_x` in `mid` is a `leaf`.
    let leaf = written(
        r#"Module(
  name: "leaf",
  ports: [
    Port(id: "p_a", name: "a", dir: In, width: 1),
    Port(id: "p_y", name: "y", dir: Out, width: 1),
  ],
  instances: [
    Inst(id: "u_n", name: "n", of: "not", conn: {"A": "p_a", "Y": "n_m"}),
    Inst(id: "u_o", name: "o", of: "not", conn: {"A": "n_m", "Y": "p_y"}),
  ],
  nets: [
    Net(id: "n_m", name: "m", width: 1),
  ],
)"#,
    );
    let mid = written(
        r#"Module(
  name: "mid",
  ports: [
    Port(id: "p_a", name: "a", dir: In, width: 1),
    Port(id: "p_y", name: "y", dir: Out, width: 1),
  ],
  instances: [
    Inst(id: "u_x", name: "in_mid", of: "leaf", conn: {"a": "p_a", "y": "n_t"}),
    Inst(id: "u_z", name: "last", of: "not", conn: {"A": "n_t", "Y": "p_y"}),
  ],
  nets: [
    Net(id: "n_t", name: "t", width: 1),
  ],
)"#,
    );
    let top = written(
        r#"Module(
  name: "top",
  ports: [
    Port(id: "p_a", name: "a", dir: In, width: 1),
    Port(id: "p_y", name: "y", dir: Out, width: 1),
  ],
  instances: [
    Inst(id: "u_x", name: "in_top", of: "mid", conn: {"a": "p_a", "y": "p_y"}),
  ],
  probes: [
    Probe(id: "b_1", of: "n_m", radix: Hex, via: ["u_x", "u_x"]),
  ],
)"#,
    );
    let project = Project {
        name: "same".into(),
        top: "top".into(),
        modules: [leaf, mid, top]
            .into_iter()
            .map(|module| (module.name.clone(), module))
            .collect(),
    };
    let mut work = Workspace::open(&project, 800.0, 600.0, 1).unwrap();
    assert_eq!(work.rows()[0].2, "in_top.in_mid.m");
    // A block made in `mid` of its `u_x`: a step on the way after the
    // first `u_x`, which is the top's, and not before it.
    work.show("mid").unwrap();
    work.edit(|editor| editor.select("u_x"));
    work.make_block("wrap").unwrap();
    assert_eq!(work.rows()[0].2, "in_top.wrap.in_mid.m");
    let probe = &work.module("top").unwrap().probes[0];
    assert_eq!(probe.via.len(), 3);
    assert_eq!(
        (probe.via[0].as_str(), probe.via[2].as_str()),
        ("u_x", "u_x")
    );
    assert_eq!(circuit(&work.project()), circuit(&project));
}
