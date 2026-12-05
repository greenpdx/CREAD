//! What the flat netlist keeps of a hierarchy: phase 4 puts values on the
//! wires inside an instance, and for that every port and net of every
//! instance, at every level, must have a name in the netlist that can be
//! worked out by rule from the drawing.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use creda_core::elab::elaborate;
use creda_core::netlist::Netlist;
use creda_schem::file::read_project;
use creda_schem::model::Project;
use creda_schem::{library, lower};

fn project(name: &str) -> Project {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/projects")
        .join(name);
    let read = |path: PathBuf| std::fs::read_to_string(path).unwrap();
    let mut modules = Vec::new();
    let mut names: Vec<PathBuf> = std::fs::read_dir(dir.join("modules"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    names.sort();
    for path in names {
        let name = path.file_name().unwrap().to_str().unwrap().to_owned();
        modules.push((name, read(path)));
    }
    read_project(&read(dir.join("creda.toml")), &modules).unwrap()
}

/// Every port and net seen through every instance: its name by rule,
/// the names of the instances from the top joined by dots and then its
/// own, and its width with that instance's parameters.
fn expected(project: &Project) -> Vec<(String, u32)> {
    fn walk(
        project: &Project,
        module: &str,
        given: &BTreeMap<String, u64>,
        prefix: &str,
        out: &mut Vec<(String, u32)>,
    ) {
        let module = &project.modules[module];
        let mut values = BTreeMap::new();
        for param in &module.params {
            let value = match given.get(&param.name) {
                Some(value) => *value,
                None => param.default.eval(&values).unwrap(),
            };
            values.insert(param.name.clone(), value);
        }
        let ports = module.ports.iter().map(|port| (&port.name, &port.width));
        let nets = module.nets.iter().map(|net| (&net.name, &net.width));
        for (name, width) in ports.chain(nets) {
            out.push((
                format!("{prefix}{name}"),
                width.eval(&values).unwrap() as u32,
            ));
        }
        for instance in &module.instances {
            if library::block(&instance.of).is_some() {
                continue;
            }
            let given = instance
                .params
                .iter()
                .map(|(name, value)| (name.clone(), value.eval(&values).unwrap()))
                .collect();
            let prefix = format!("{prefix}{}.", instance.name);
            walk(project, &instance.of, &given, &prefix, out);
        }
    }
    let mut out = Vec::new();
    walk(project, &project.top, &BTreeMap::new(), "", &mut out);
    out
}

fn netlist(project: &Project) -> Netlist {
    elaborate(&lower(project).unwrap()).unwrap()
}

#[test]
fn every_net_of_every_instance_is_named_in_the_flat_netlist() {
    for (name, signals) in [("counter", 7), ("mini_alu", 0), ("levels", 38)] {
        let project = project(name);
        let netlist = netlist(&project);
        let expected = expected(&project);
        if signals > 0 {
            assert_eq!(expected.len(), signals, "{name}");
        }
        for (path, width) in &expected {
            let found: Vec<_> = netlist
                .nets
                .iter()
                .filter(|net| net.name == *path)
                .collect();
            assert_eq!(found.len(), 1, "{name}: `{path}` once in the netlist");
            assert!(found[0].public, "{name}: `{path}` is public");
            assert_eq!(found[0].width, *width, "{name}: the width of `{path}`");
        }
        // And nothing public is there that the drawing does not account
        // for: the map is the whole of it.
        let public = netlist.nets.iter().filter(|net| net.public).count();
        assert_eq!(public, expected.len(), "{name}");
    }
}

#[test]
fn a_port_of_a_child_is_the_net_it_is_on_in_the_parent() {
    let project = project("levels");
    let netlist = netlist(&project);
    let parts = |name: &str| {
        let net = netlist.nets.iter().find(|net| net.name == name);
        net.unwrap_or_else(|| panic!("`{name}`")).parts.clone()
    };
    // One signal, three names: the top's port, the port of the
    // accumulator that drives it, and the input of the step inside.
    assert_eq!(parts("wide"), parts("big.q"));
    assert_eq!(parts("wide"), parts("big.calc.a"));
    assert_eq!(parts("narrow"), parts("little.q"));
    assert_eq!(parts("low"), parts("little.d"));
    assert_eq!(parts("big.next"), parts("big.calc.y"));
    // Two instances of one module are two sets of signals, of the
    // widths each was given.
    assert_ne!(parts("big.calc.sum"), parts("little.calc.sum"));
    let width = |name: &str| {
        netlist
            .nets
            .iter()
            .find(|net| net.name == name)
            .unwrap()
            .width
    };
    assert_eq!((width("big.calc.sum"), width("little.calc.sum")), (8, 4));
    // How many signals of the simulator all the names come to.
    let mut distinct: Vec<_> = netlist
        .nets
        .iter()
        .filter(|net| net.public)
        .map(|net| format!("{:?}", net.parts))
        .collect();
    distinct.sort();
    distinct.dedup();
    assert_eq!(
        (
            netlist.nets.iter().filter(|net| net.public).count(),
            distinct.len()
        ),
        (38, 18)
    );
}

/// The modules a Verilog text defines, by name.
fn defined(text: &str) -> Vec<String> {
    text.lines()
        .filter_map(|line| line.strip_prefix("module "))
        .filter_map(|rest| {
            rest.split(|c: char| !(c.is_alphanumeric() || c == '_'))
                .next()
        })
        .map(str::to_owned)
        .collect()
}

#[test]
fn a_module_alone_as_verilog() {
    let project = project("levels");
    let whole = defined(&creda_schem::hdl::write(&project).unwrap());
    let ours = ["acc", "levels", "step"];
    for name in ours {
        let alone = defined(&creda_schem::hdl::write_alone(&project, name).unwrap());
        // It, and of the project's modules only it: those it places are
        // named, not written. The library's blocks it places come with it.
        let of_project: Vec<&str> = alone
            .iter()
            .map(String::as_str)
            .filter(|each| ours.contains(each))
            .collect();
        assert_eq!(of_project, [name], "{name}: {alone:?}");
        assert!(
            alone.iter().all(|each| whole.contains(each)),
            "{name}: {alone:?} not all in {whole:?}"
        );
    }
    assert!(
        ours.iter()
            .all(|name| whole.iter().any(|each| each == name)),
        "{whole:?}"
    );
}
