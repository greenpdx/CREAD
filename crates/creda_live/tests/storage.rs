//! Storage as a project has it: two tristate buffers on one net, and a
//! memory whose contents come from a file of the project.

use std::collections::BTreeMap;

use creda_live::Session;
use creda_schem::expr::Expr;
use creda_schem::model::{Dir, Instance, Module, Net, Port, Project};
use creda_sim::PowerUp;

fn port(name: &str, dir: Dir, width: u64) -> Port {
    Port {
        id: format!("p_{name}"),
        name: name.into(),
        dir,
        width: Expr::Int(width),
        side: Default::default(),
        show: Default::default(),
        note: String::new(),
        start: None,
    }
}

fn instance(name: &str, of: &str, params: &[(&str, u64)], conn: &[(&str, &str)]) -> Instance {
    Instance {
        id: format!("u_{name}"),
        name: name.into(),
        of: of.into(),
        params: params
            .iter()
            .map(|(name, value)| ((*name).to_owned(), Expr::Int(*value)))
            .collect(),
        conn: conn
            .iter()
            .map(|(pin, signal)| ((*pin).to_owned(), (*signal).to_owned()))
            .collect(),
        note: String::new(),
    }
}

fn project(module: Module) -> Project {
    Project {
        name: "one".into(),
        top: module.name.clone(),
        modules: BTreeMap::from([(module.name.clone(), module)]),
    }
}

#[test]
fn two_tristates_on_one_net_carry_whichever_is_enabled() {
    let module = Module {
        name: "shared".into(),
        ports: vec![
            port("a", Dir::In, 8),
            port("b", Dir::In, 8),
            port("usea", Dir::In, 1),
            port("useb", Dir::In, 1),
            port("y", Dir::Out, 8),
        ],
        nets: vec![Net {
            id: "n_bus".into(),
            name: "bus".into(),
            width: Expr::Int(8),
            note: String::new(),
        }],
        instances: vec![
            instance(
                "ta",
                "tristate",
                &[("WIDTH", 8)],
                &[("A", "p_a"), ("EN", "p_usea"), ("Y", "n_bus")],
            ),
            instance(
                "tb",
                "tristate",
                &[("WIDTH", 8)],
                &[("A", "p_b"), ("EN", "p_useb"), ("Y", "n_bus")],
            ),
            instance(
                "out",
                "buf",
                &[("WIDTH", 8)],
                &[("A", "n_bus"), ("Y", "p_y")],
            ),
        ],
        ..Module::default()
    };
    let mut session = Session::new(&project(module), PowerUp::Zero).unwrap();
    session.set_text("a", "0x5a").unwrap();
    session.set_text("b", "0xc3").unwrap();
    let mut seen = Vec::new();
    for (usea, useb) in [(1, 0), (0, 1), (0, 0), (1, 0)] {
        session.set_text("usea", &usea.to_string()).unwrap();
        session.set_text("useb", &useb.to_string()).unwrap();
        seen.push(session.value_of("y").unwrap().to_string());
    }
    assert_eq!(
        seen,
        ["01011010", "11000011", "zzzzzzzz", "01011010"],
        "a, then b, then nothing driving the net, then a again"
    );
}

/// A memory of 16 words of 8 bits, written and read at two addresses in
/// the same cycle, its first words from its file.
fn memory() -> Module {
    Module {
        name: "store".into(),
        ports: vec![
            port("clk", Dir::In, 1),
            port("we", Dir::In, 1),
            port("waddr", Dir::In, 4),
            port("wdata", Dir::In, 8),
            port("raddr", Dir::In, 4),
            port("raddr2", Dir::In, 4),
            port("rdata", Dir::Out, 8),
            port("rdata2", Dir::Out, 8),
        ],
        instances: vec![instance(
            "mem",
            "ram",
            &[("WIDTH", 8), ("ADDR_WIDTH", 4)],
            &[
                ("CLK", "p_clk"),
                ("WE", "p_we"),
                ("WADDR", "p_waddr"),
                ("WDATA", "p_wdata"),
                ("RADDR", "p_raddr"),
                ("RADDR2", "p_raddr2"),
                ("RDATA", "p_rdata"),
                ("RDATA2", "p_rdata2"),
            ],
        )],
        ..Module::default()
    }
}

#[test]
fn a_ram_is_written_and_read_twice_in_one_cycle_from_its_file() {
    let mut module = memory();
    module
        .memories
        .insert("u_mem".into(), "// the first two\n11 22\n".into());
    let mut session = Session::new(&project(module), PowerUp::Zero).unwrap();
    let read = |session: &Session| {
        [
            session.value_of("rdata").unwrap().to_u64(),
            session.value_of("rdata2").unwrap().to_u64(),
        ]
    };
    // From the file, at once; and a word it does not give, as power-up
    // says.
    session.set_text("raddr", "0").unwrap();
    session.set_text("raddr2", "1").unwrap();
    assert_eq!(read(&session), [Some(0x11), Some(0x22)]);
    session.set_text("raddr2", "5").unwrap();
    assert_eq!(read(&session), [Some(0x11), Some(0)]);
    // In one cycle: 0x99 written at 5 while 0 and 5 are read.
    session.set_text("we", "1").unwrap();
    session.set_text("waddr", "5").unwrap();
    session.set_text("wdata", "0x99").unwrap();
    assert_eq!(read(&session), [Some(0x11), Some(0)], "not before the edge");
    session.set_text("clk", "1").unwrap();
    assert_eq!(read(&session), [Some(0x11), Some(0x99)], "and after it");
    // With power-up unknown, a word not given is unknown.
    let mut module = memory();
    module.memories.insert("u_mem".into(), "11 22".into());
    let mut session = Session::new(&project(module), PowerUp::X).unwrap();
    session.set_text("raddr", "1").unwrap();
    session.set_text("raddr2", "2").unwrap();
    let shown = |name| session.value_of(name).unwrap().to_string();
    assert_eq!([shown("rdata"), shown("rdata2")], ["00100010", "xxxxxxxx"]);
}

#[test]
fn a_memory_file_that_is_wrong_is_refused_with_where() {
    for (text, wanted) in [
        ("11 2222", "line 1: `2222` is not a word of 8 bits in hex"),
        (
            "1\n2\n3\n4\n5\n6\n7\n8\n9\na\nb\nc\nd\ne\nf\n10\n11",
            "line 17: more than the 16 words it holds",
        ),
        ("zz", "line 1: `zz` is not a word of 8 bits in hex"),
    ] {
        let mut module = memory();
        module.memories.insert("u_mem".into(), text.into());
        let error = Session::new(&project(module), PowerUp::Zero).err().unwrap();
        assert!(error.ends_with(wanted), "{error}");
        assert!(error.contains("instance `mem`: its contents"), "{error}");
    }
}
