//! A Verilog block: a module of a project that is a netlist Yosys made,
//! kept with the Verilog it was made from. The project of
//! `tests/projects/vblock` has one, a small memory, placed twice.

use std::path::{Path, PathBuf};

use creda_core::elab::elaborate;
use creda_schem::file::{format_of, read_project_with};
use creda_schem::model::{Dir, Project};
use creda_schem::verilog::{self, mark};
use creda_schem::{Expr, lower};

fn text(file: &str) -> String {
    let path: PathBuf = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/projects/vblock")
        .join(file);
    std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

fn project_with(source: &str, netlist: &str) -> Result<Project, String> {
    read_project_with(
        &text("creda.toml"),
        &[("vblock.ron".to_owned(), text("modules/vblock.ron"))],
        &[("store".to_owned(), source.to_owned(), netlist.to_owned())],
    )
}

fn project() -> Project {
    project_with(&text("verilog/store.v"), &text("verilog/store.json")).unwrap()
}

#[test]
fn a_verilog_block_is_a_module_with_the_ports_of_its_verilog() {
    let project = project();
    let store = &project.modules["store"];
    // The ports of the Verilog's top module, in the order declared,
    // with the widths the parameter it was imported with gives them.
    let ports: Vec<String> = store
        .ports
        .iter()
        .map(|port| format!("{} {} {:?} {}", port.id, port.name, port.dir, port.width))
        .collect();
    assert_eq!(
        ports,
        [
            "p_0 clk In 1",
            "p_1 we In 1",
            "p_2 waddr In 2",
            "p_3 wdata In 8",
            "p_4 raddr In 2",
            "p_5 rdata Out 8"
        ]
    );
    assert_eq!(store.ports[5].dir, Dir::Out);
    assert_eq!(store.note, "imported from Verilog: the module `store`");
    // And nothing else: there is no drawing of it.
    assert!(store.instances.is_empty() && store.nets.is_empty() && store.params.is_empty());
    assert_eq!(store.problems(), Vec::<String>::new());
    let imported = store.verilog.as_ref().unwrap();
    assert_eq!(imported.source, text("verilog/store.v"));
    assert_eq!(imported.netlist, text("verilog/store.json"));
    // A project with one is format 3.
    assert_eq!(format_of(project.modules.values()), 3);
    assert_eq!(format_of([&project.modules["vblock"]]), 1);
}

#[test]
fn it_is_lowered_as_the_netlist_it_is_once_however_often_it_is_placed() {
    let project = project();
    let design = lower(&project).unwrap();
    let names: Vec<&str> = design
        .modules
        .iter()
        .map(|module| module.name.as_str())
        .collect();
    // Its module under its own name, once for the two instances.
    assert_eq!(names, ["store/store", "vblock"]);
    let netlist = elaborate(&design).unwrap();
    // Six cells in each memory, and the inverter.
    assert_eq!(netlist.cells.len(), 13);
    let named = |name: &str| {
        netlist
            .nets
            .iter()
            .any(|net| net.public && net.name == name)
    };
    assert!(named("a.rdata") && named("b.wdata") && named("inverted"));

    // Its parameters were fixed when it was imported: an instance
    // cannot give it one.
    let mut given = project.clone();
    let top = given.modules.get_mut("vblock").unwrap();
    top.instances[0].params.insert("W".into(), Expr::Int(4));
    assert_eq!(
        lower(&given).unwrap_err().to_string(),
        "module `vblock`: `store` is Verilog, and its parameters were fixed when it was imported: it cannot be given `W` here"
    );
    // A pin connected to a net of another width is found as for any
    // part.
    let mut narrow = project.clone();
    narrow.modules.get_mut("vblock").unwrap().nets[0].width = Expr::Int(4);
    let error = lower(&narrow).unwrap_err().to_string();
    assert!(
        error.contains("is 8 bits wide and `inverted` is 4"),
        "{error}"
    );
}

#[test]
fn the_netlist_knows_the_verilog_it_was_made_from() {
    let (source, netlist) = (text("verilog/store.v"), text("verilog/store.json"));
    let stale = |source: &str, netlist: &str| {
        let project = project_with(source, netlist).unwrap();
        project.modules["store"].verilog.as_ref().unwrap().stale()
    };
    assert!(!stale(&source, &netlist));
    // A character changed, or the Verilog gone, and it is noticed.
    assert!(stale(&source.replace("posedge", "negedge"), &netlist));
    assert!(stale(&format!("{source}\n"), &netlist));
    assert!(stale("", &netlist));
    // A netlist straight from Yosys, with no note of what it was made
    // from, is never known to be of its Verilog.
    let plain = netlist.replacen("\"creda\"", "\"other\"", 1);
    assert!(stale(&source, &plain));
    // The mark is of the text and nothing else.
    assert_eq!(mark(""), "fnv1a64:cbf29ce484222325");
    assert_eq!(mark("a"), "fnv1a64:af63dc4c8601ec8c");
    assert!(netlist.contains(&format!("\"source\": \"{}\"", mark(&source))));
}

#[test]
fn what_is_not_a_netlist_or_has_a_drawn_modules_name_is_refused() {
    let source = text("verilog/store.v");
    assert!(
        project_with(&source, "not json")
            .unwrap_err()
            .starts_with("verilog/store.json: ")
    );
    assert!(
        project_with(&source, "{\"modules\": {}}")
            .unwrap_err()
            .starts_with("verilog/store.json: ")
    );
    let clash = read_project_with(
        &text("creda.toml"),
        &[("vblock.ron".to_owned(), text("modules/vblock.ron"))],
        &[("vblock".to_owned(), source, text("verilog/store.json"))],
    );
    assert_eq!(
        clash.unwrap_err(),
        "verilog/vblock.json: there is a module `vblock` drawn as well"
    );
    // Two blocks may each have a module of one name inside: each is
    // under its block's name.
    let (modules, top) = verilog::modules(
        "second",
        project().modules["store"].verilog.as_ref().unwrap(),
    );
    assert_eq!(
        (modules[0].name.as_str(), top.as_str()),
        ("second/store", "second/store")
    );
}
