//! The `alu` block, its cells simulated, against the ALU as a function of
//! numbers, `creda_sim::alu`: every code at many widths, on random words,
//! with every operation kept and with some left out.

use std::collections::BTreeMap;

use creda_live::Session;
use creda_schem::expr::Expr;
use creda_schem::model::{Dir, Instance, Module, Port, Project};
use creda_sim::PowerUp;
use creda_sim::alu::{Out, eval};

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

/// A module that is one `alu`, its pins on ports.
fn project(width: u64, ops: u64, carry_in: bool) -> Project {
    let mut pins = vec![
        ("A", Dir::In, width),
        ("B", Dir::In, width),
        ("OP", Dir::In, 4),
        ("Y", Dir::Out, width),
        ("ZERO", Dir::Out, 1),
        ("NEG", Dir::Out, 1),
        ("CARRY", Dir::Out, 1),
        ("OVERFLOW", Dir::Out, 1),
    ];
    if carry_in {
        pins.push(("CIN", Dir::In, 1));
    }
    let mut module = Module {
        name: "one".into(),
        ..Module::default()
    };
    let mut conn = BTreeMap::new();
    for (pin, dir, width) in pins {
        let name = pin.to_lowercase();
        conn.insert(pin.to_owned(), format!("p_{name}"));
        module.ports.push(Port {
            id: format!("p_{name}"),
            name,
            dir,
            width: Expr::Int(width),
            side: Default::default(),
            show: Default::default(),
            note: String::new(),
            start: None,
        });
    }
    module.instances.push(Instance {
        id: "u_alu".into(),
        name: "alu".into(),
        of: "alu".into(),
        params: [
            ("WIDTH".to_owned(), Expr::Int(width)),
            ("OPS".to_owned(), Expr::Int(ops)),
        ]
        .into(),
        conn,
        note: String::new(),
    });
    Project {
        name: "one".into(),
        top: "one".into(),
        modules: [("one".to_owned(), module)].into(),
    }
}

#[test]
fn the_cells_are_the_alu_at_every_width() {
    let mut rng = Rng(3);
    let mut compared = 0;
    for width in [1u32, 2, 3, 5, 8, 13, 16, 31, 32, 33, 63, 64] {
        for (ops, carry_in) in [65535u64, 1023, 0b10_0000_0001, 0b1111_1101_1111_1110, 0]
            .into_iter()
            .flat_map(|ops| [(ops, false), (ops, true)])
        {
            let module = project(u64::from(width), ops, carry_in);
            let mut session = Session::new(&module, PowerUp::Zero).unwrap();
            let mask = if width == 64 {
                u64::MAX
            } else {
                (1 << width) - 1
            };
            for step in 0..64u64 {
                // Every code; words random, now and then all ones, the
                // top bit alone, or equal.
                let op = step % 16;
                let word = |rng: &mut Rng| match rng.next() % 6 {
                    0 => mask,
                    1 => 1 << (width - 1),
                    _ => rng.next() & mask,
                };
                let a = word(&mut rng);
                let b = if rng.next().is_multiple_of(8) {
                    a
                } else {
                    word(&mut rng)
                };
                session.set_text("a", &format!("0x{a:x}")).unwrap();
                session.set_text("b", &format!("0x{b:x}")).unwrap();
                session.set_text("op", &op.to_string()).unwrap();
                // Without a pin, the carry in is 0.
                let cin = carry_in && rng.next() % 2 == 1;
                if carry_in {
                    session
                        .set_text("cin", &u64::from(cin).to_string())
                        .unwrap();
                }
                let bit = |name: &str| session.value_of(name).unwrap().to_u64() == Some(1);
                let got = Out {
                    y: session.value_of("y").unwrap().to_u64().expect("known"),
                    zero: bit("zero"),
                    neg: bit("neg"),
                    carry: bit("carry"),
                    overflow: bit("overflow"),
                };
                assert_eq!(
                    got,
                    eval(width, ops, op, a, b, cin),
                    "{width} bits, ops {ops:#b}, op {op}, a {a:#x}, b {b:#x}, carry in {cin}"
                );
                compared += 1;
            }
        }
    }
    assert_eq!(compared, 12 * 5 * 2 * 64);
}

/// What the ALU's cells cost in a simulation, and what the same work
/// costs as a function: whether a fast model is worth having. Prints the
/// numbers; run with `cargo test --release -p creda_live --test alu --
/// --ignored --nocapture`.
#[test]
#[ignore = "a measurement, not a check"]
fn what_the_cells_cost() {
    use std::time::Instant;
    // A register of 32 bits that each clock takes what an ALU makes of it
    // and a count, the operation chosen by the count's low bits; and the
    // same register given the count's sum with it, by an `add`.
    let design = |with_alu: bool| -> Project {
        let text = format!(
            r#"Module(
  name: "acc",
  note: "",
  params: [],
  ports: [
    Port(id: "p_clk", name: "clk", dir: In, width: 1),
    Port(id: "p_q", name: "q", dir: Out, width: 32),
  ],
  instances: [
    Inst(id: "u_count", name: "count", of: "reg", params: {{"WIDTH": 32}}, conn: {{"CLK": "p_clk", "D": "n_next", "Q": "n_count"}}),
    Inst(id: "u_one", name: "one", of: "const", params: {{"WIDTH": 32, "VALUE": 1}}, conn: {{"Y": "n_one"}}),
    Inst(id: "u_inc", name: "inc", of: "add", params: {{"WIDTH": 32}}, conn: {{"A": "n_count", "B": "n_one", "Y": "n_next"}}),
    Inst(id: "u_op", name: "op", of: "slice", params: {{"IN_WIDTH": 32, "OFFSET": 0, "WIDTH": 4}}, conn: {{"A": "n_count", "Y": "n_op"}}),
    {work}
    Inst(id: "u_acc", name: "acc", of: "reg", params: {{"WIDTH": 32}}, conn: {{"CLK": "p_clk", "D": "n_made", "Q": "p_q"}}),
  ],
  nets: [
    Net(id: "n_count", name: "count", width: 32),
    Net(id: "n_next", name: "next", width: 32),
    Net(id: "n_one", name: "one", width: 32),
    Net(id: "n_op", name: "op", width: 4),
    Net(id: "n_made", name: "made", width: 32),
  ],
)"#,
            work = if with_alu {
                r#"Inst(id: "u_alu", name: "alu", of: "alu", params: {"WIDTH": 32}, conn: {"A": "p_q", "B": "n_count", "OP": "n_op", "Y": "n_made"}),"#
            } else {
                r#"Inst(id: "u_add", name: "add", of: "add", params: {"WIDTH": 32}, conn: {"A": "p_q", "B": "n_count", "Y": "n_made"}),"#
            }
        );
        let module = creda_schem::file::read_module(&text).unwrap();
        Project {
            name: "acc".into(),
            top: "acc".into(),
            modules: [("acc".to_owned(), module)].into(),
        }
    };
    let cycles = 200_000;
    let mut rates = Vec::new();
    for with_alu in [false, true] {
        let mut session = Session::new(&design(with_alu), PowerUp::Zero).unwrap();
        session.set_history_cap(0);
        session.set_clock("clk", 10).unwrap();
        let start = Instant::now();
        session.run(cycles).unwrap();
        let seconds = start.elapsed().as_secs_f64();
        rates.push(cycles as f64 / seconds);
        println!(
            "{}: {:.0} cycles a second",
            if with_alu {
                "with the alu"
            } else {
                "with an add"
            },
            cycles as f64 / seconds
        );
    }
    let cells = 1.0 / rates[1] - 1.0 / rates[0];
    let start = Instant::now();
    let mut keep = 0u64;
    let calls = 10_000_000u64;
    for step in 0..calls {
        keep = keep.wrapping_add(eval(32, 1023, step & 15, keep, step, false).y);
    }
    let model = start.elapsed().as_secs_f64() / calls as f64;
    println!(
        "the alu's cells cost {:.0} ns a cycle more than an add; the alu as a function {:.1} ns a call ({keep})",
        cells * 1e9,
        model * 1e9
    );
}

#[test]
fn a_row_of_an_alus_operation_shows_it_by_name() {
    use creda_live::wave::shown;
    use creda_schem::model::Radix;
    for (bits, name) in [
        ("0000", "ADD"),
        ("1000", "SUB"),
        ("0001", "SLL"),
        ("0010", "SLT"),
        ("0011", "SLTU"),
        ("0100", "XOR"),
        ("0101", "SRL"),
        ("1101", "SRA"),
        ("0110", "OR"),
        ("0111", "AND"),
        ("1001", "ROL"),
        ("1010", "MIN"),
        ("1011", "MAX"),
        ("1100", "XNOR"),
        ("1110", "ORN"),
        ("1111", "ANDN"),
        // An unknown code, and one of another width: as hex.
        ("xxxx", "x"),
        ("00001000", "08"),
    ] {
        assert_eq!(shown(bits, Radix::Op), name, "{bits}");
    }
}

#[test]
fn a_probe_of_what_chooses_an_alus_operation_names_it() {
    use creda_schem::editor::Editor;
    use creda_schem::file::{format_of, write_module};
    let mut module = project(8, 1023, false).modules["one"].clone();
    module.geometry.places = module
        .ports
        .iter()
        .enumerate()
        .map(|(row, port)| creda_schem::model::Place {
            of: port.id.clone(),
            x: if port.dir == Dir::In { 2 } else { 30 },
            y: 2 + 2 * row as i32,
            rot: 0,
        })
        .chain([creda_schem::model::Place {
            of: "u_alu".into(),
            x: 14,
            y: 2,
            rot: 0,
        }])
        .collect();
    let mut editor = Editor::new(module, 800.0, 600.0, 1).unwrap();
    assert_eq!(editor.first_radix("p_op"), "operation");
    let offered = |editor: &mut Editor, id: &str| {
        editor.select(id);
        let properties = editor.properties();
        let field = properties
            .fields
            .iter()
            .find(|field| field.key == "probe")
            .unwrap();
        field.choices.contains(&"operation".to_owned())
    };
    assert!(offered(&mut editor, "p_op"), "four bits");
    assert!(!offered(&mut editor, "p_a"), "eight bits");
    assert_eq!(editor.first_radix("p_a"), "hex");
    assert!(editor.set("p_op", "probe", "operation"));
    let text = write_module(editor.module());
    assert!(text.contains("radix: Op"), "{text}");
    assert_eq!(format_of([editor.module()]), 4);
    assert_eq!(
        creda_schem::file::read_module(&text).unwrap(),
        *editor.module()
    );
}
