//! A serial console on a simulation: bytes read off a line out as a
//! UART sends them, and bytes typed sent to a line in. On a design that
//! gives back what comes in, a clock later: what is sent is read.

use creda_live::Session;
use creda_live::console::{Console, Decoder, levels};
use creda_schem::Project;
use creda_sim::PowerUp;

/// `tx` is `rx` a clock later, through a register; `other` is an output
/// tied low, and `wide` two bits.
fn echo() -> Project {
    let text = r#"Module(
  name: "echo",
  note: "",
  params: [],
  ports: [
    Port(id: "p_clk", name: "clk", dir: In, width: 1),
    Port(id: "p_rx", name: "rx", dir: In, width: 1),
    Port(id: "p_wide", name: "wide", dir: In, width: 2),
    Port(id: "p_tx", name: "tx", dir: Out, width: 1),
  ],
  instances: [
    Inst(id: "u_back", name: "back", of: "reg", params: {"WIDTH": 1}, conn: {"CLK": "p_clk", "D": "p_rx", "Q": "p_tx"}),
  ],
  nets: [],
)"#;
    let module = creda_schem::file::read_module(text).unwrap();
    Project {
        name: "echo".into(),
        top: "echo".into(),
        modules: [("echo".to_owned(), module)].into(),
    }
}

#[test]
fn a_line_is_read_at_the_middle_of_each_bit() {
    // "Hi" at 10 units a bit, from 100: the line's levels, fed as they
    // change, read back.
    let mut decoder = Decoder::new(10);
    decoder.feed(0, true);
    let mut level = true;
    for (time, next) in levels(b"Hi", 100, 10) {
        if next != level {
            decoder.feed(time, next);
            level = next;
        }
    }
    decoder.reach(1000);
    assert_eq!((decoder.bytes.as_slice(), decoder.broken), (&b"Hi"[..], 0));
    // A low pulse shorter than half a bit is not a start bit.
    let mut glitch = Decoder::new(10);
    glitch.feed(0, true);
    glitch.feed(50, false);
    glitch.feed(53, true);
    glitch.reach(1000);
    assert!(glitch.bytes.is_empty());
    // A stop bit low: no byte, and counted.
    let mut broken = Decoder::new(10);
    broken.feed(0, true);
    broken.feed(100, false);
    broken.reach(1000);
    assert_eq!((broken.bytes.len(), broken.broken), (0, 1));
}

#[test]
fn what_is_sent_on_the_line_in_comes_back_on_the_line_out() {
    let mut session = Session::new(&echo(), PowerUp::Zero).unwrap();
    session.set_clock("clk", 10).unwrap();
    // 16 cycles a bit; the line in set idle, high, as the console is made.
    let mut console = Console::new(&mut session, Some("tx"), Some("rx"), 16).unwrap();
    assert_eq!(session.value_of("rx").unwrap().to_u64(), Some(1));
    console.send(&session, b"hello\n").unwrap();
    console.send(&session, &[0x00, 0xff, 0xa5]).unwrap();
    assert_eq!(console.queued(), 9);
    // In pieces, as the page runs it: a byte is 10 bits of 160 units,
    // nine of them 14400.
    for _ in 0..250 {
        console.wait(&mut session, 70).unwrap();
    }
    assert_eq!(console.queued(), 0);
    assert_eq!(console.take(), "hello\n\u{0}\u{ff}\u{a5}");
    assert_eq!(console.take(), "", "taken once");
    assert_eq!((console.text().chars().count(), console.broken()), (9, 0));
    // The line in's levels are steps of the run, as a bench has them.
    assert!(
        session
            .steps()
            .iter()
            .filter(|step| step.input == "rx")
            .count()
            > 20
    );
}

#[test]
fn a_console_wants_a_clock_and_lines_of_one_bit() {
    let mut session = Session::new(&echo(), PowerUp::Zero).unwrap();
    let no_clock = Console::new(&mut session, Some("tx"), None, 4).err();
    assert_eq!(
        no_clock.as_deref(),
        Some("the console needs a clock: make an input one")
    );
    session.set_clock("clk", 10).unwrap();
    let said = |tx: Option<&str>, rx: Option<&str>, cycles: u64, session: &mut Session| {
        Console::new(session, tx, rx, cycles).err()
    };
    assert_eq!(
        said(Some("nothing"), None, 4, &mut session).as_deref(),
        Some("the top module has no `nothing`")
    );
    assert_eq!(
        said(None, Some("tx"), 4, &mut session).as_deref(),
        Some("the top module has no input `tx`")
    );
    assert_eq!(
        said(None, Some("wide"), 4, &mut session).as_deref(),
        Some("`wide` is 2 bits wide; a serial line is one bit")
    );
    assert_eq!(
        said(Some("tx"), None, 0, &mut session).as_deref(),
        Some("a bit is at least one cycle")
    );
    let mut reading = Console::new(&mut session, Some("tx"), None, 4).unwrap();
    assert_eq!(
        reading.send(&session, b"x").err().as_deref(),
        Some("the console has no line in")
    );
}
