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

/// The pins of a Verilog block as its symbol has them: on the left, then
/// on the right, each in the order shown.
fn sides(project: &creda_schem::model::Project) -> (Vec<String>, Vec<String>) {
    let symbol = creda_schem::symbol::Part::of_module(&project.modules["store"]).symbol();
    let mut pins = symbol.pins.clone();
    pins.sort_by_key(|pin| pin.dy);
    let (left, right): (Vec<_>, Vec<_>) = pins.into_iter().partition(|pin| pin.dx <= 0);
    let names =
        |pins: Vec<creda_schem::symbol::Pin>| pins.into_iter().map(|pin| pin.name).collect();
    (names(left), names(right))
}

#[test]
fn a_verilog_blocks_pins_are_put_where_the_designer_says_and_kept() {
    use creda_schem::Workspace;
    use creda_schem::model::Side;
    let project = project();
    let before = (lower(&project).unwrap(), sides(&project));
    assert_eq!(
        before.1,
        (
            vec![
                "clk".into(),
                "we".into(),
                "waddr".into(),
                "wdata".into(),
                "raddr".into()
            ],
            vec!["rdata".to_owned()]
        )
    );
    let mut work = Workspace::open(&project, 800.0, 600.0, 1).unwrap();
    let put = |names: &[(&str, Side)]| -> Vec<(String, Side)> {
        names
            .iter()
            .map(|(name, side)| (name.to_string(), *side))
            .collect()
    };
    let wanted = put(&[
        ("wdata", Side::Left),
        ("we", Side::Left),
        ("clk", Side::Left),
        ("rdata", Side::Right),
        ("waddr", Side::Right),
        ("raddr", Side::Right),
    ]);
    let problems = |work: &Workspace| -> Vec<String> {
        work.editor_of("vblock")
            .unwrap()
            .problems()
            .into_iter()
            .map(|problem| problem.text)
            .collect()
    };
    assert_eq!(problems(&work), Vec::<String>::new());
    // Two inputs swapped where the block is placed twice: their wires
    // follow them, and nothing is left to draw.
    let swapped = put(&[
        ("we", Side::Left),
        ("clk", Side::Left),
        ("waddr", Side::Left),
        ("wdata", Side::Left),
        ("raddr", Side::Left),
        ("rdata", Side::Right),
    ]);
    let wires = |work: &Workspace| work.project().modules["vblock"].geometry.wires.clone();
    let drawn = wires(&work);
    assert_eq!(work.arrange_verilog("store", &swapped).unwrap(), None);
    assert_eq!(problems(&work), Vec::<String>::new(), "the wires followed");
    assert_ne!(wires(&work), drawn);
    assert!(work.undo());
    assert_eq!(
        wires(&work),
        drawn,
        "one undo takes back the pins and the wires"
    );
    let left = work.arrange_verilog("store", &wanted).unwrap();
    // Turned about this much where it is placed, its wires cannot all
    // follow without running into each other: the pins are put, and the
    // wires left to be drawn again, as said and marked.
    let left = left.unwrap();
    assert!(
        left.starts_with(
            "the pins of `store` are put, but not all the wires on them in `vblock` could follow ("
        ) && left.ends_with("): draw those again where they are marked"),
        "{left}"
    );
    assert!(!problems(&work).is_empty());
    let after = work.project();
    assert_eq!(
        sides(&after),
        (
            vec!["wdata".into(), "we".into(), "clk".into()],
            vec!["rdata".into(), "waddr".into(), "raddr".into()]
        )
    );
    // Each pin keeps its ID: what was wired to it, is.
    let store = &after.modules["store"];
    assert_eq!(
        store
            .ports
            .iter()
            .map(|port| port.id.as_str())
            .collect::<Vec<_>>(),
        ["p_3", "p_1", "p_0", "p_5", "p_2", "p_4"]
    );
    assert_eq!(
        format!("{:?}", lower(&after).unwrap()),
        format!("{:?}", before.0),
        "the same circuit"
    );
    // Kept in the netlist's note, and nothing else of it changed: read
    // again, the same.
    let imported = store.verilog.as_ref().unwrap();
    assert!(
        imported.netlist.contains("\"pins\": ["),
        "{}",
        &imported.netlist[..400]
    );
    let old = text("verilog/store.json");
    let tail = |netlist: &str| netlist[netlist.find("\"creator\"").unwrap()..].to_owned();
    assert_eq!(tail(&imported.netlist), tail(&old));
    assert!(!imported.stale(), "still known to be of its Verilog");
    let again = project_with(&imported.source, &imported.netlist).unwrap();
    assert_eq!(sides(&again), sides(&after));
    // Put again, the note is replaced, not added to.
    let netlist = verilog::arrange(&imported.netlist, &wanted).unwrap();
    assert_eq!(netlist, imported.netlist);
    // One step: undone, as it was.
    assert!(work.undo());
    assert_eq!(sides(&work.project()), before.1);
    assert_eq!(
        problems(&work),
        Vec::<String>::new(),
        "and its wires as they were"
    );

    // A netlist with no note gets one.
    let plain = old.replacen("\"creda\"", "\"other\"", 1);
    let noted = verilog::arrange(&plain, &wanted).unwrap();
    assert!(
        noted.starts_with("{\n  \"creda\": {\n    \"pins\": ["),
        "{}",
        &noted[..200]
    );
    serde_json::from_str::<serde_json::Value>(&noted).unwrap();

    // Refused: a pin missing or twice, a side not said, a drawn module.
    let missing = put(&[("clk", Side::Left)]);
    assert_eq!(
        work.arrange_verilog("store", &missing).unwrap_err(),
        "the pins of `store` are clk, raddr, rdata, waddr, wdata, we: each of them, once"
    );
    let mut twice = wanted.clone();
    twice[5].0 = "clk".into();
    assert!(work.arrange_verilog("store", &twice).is_err());
    let mut auto = wanted.clone();
    auto[0].1 = Side::Auto;
    assert_eq!(
        work.arrange_verilog("store", &auto).unwrap_err(),
        "each pin goes on the left or the right"
    );
    assert!(
        work.arrange_verilog("vblock", &wanted)
            .unwrap_err()
            .contains("is not a Verilog block")
    );
    assert_eq!(
        work.arrange_verilog("nothing", &wanted).unwrap_err(),
        "there is no module `nothing`"
    );
    // As they are already: no step to undo.
    let unchanged = put(&[
        ("clk", Side::Left),
        ("we", Side::Left),
        ("waddr", Side::Left),
        ("wdata", Side::Left),
        ("raddr", Side::Left),
        ("rdata", Side::Right),
    ]);
    let (done, _) = (work.project(), ());
    assert_eq!(work.arrange_verilog("store", &unchanged).unwrap(), None);
    assert_eq!(
        work.project().modules["store"].verilog,
        done.modules["store"].verilog
    );
}
