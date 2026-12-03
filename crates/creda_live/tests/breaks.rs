//! Breakpoints on the counter of `tests/projects/counter`: a run stops on
//! the cycle a condition comes true, and only then.

use std::path::{Path, PathBuf};

use creda_core::value::{Bit, Value};
use creda_live::Session;
use creda_live::breaks::{Breakpoints, When, hex, parse, value_of};
use creda_schem::Project;
use creda_schem::file::read_project;
use creda_sim::PowerUp;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn project(name: &str) -> Project {
    let dir = root().join("tests/projects").join(name);
    let read = |path: PathBuf| std::fs::read_to_string(path).unwrap();
    let module = format!("{name}.ron");
    read_project(
        &read(dir.join("creda.toml")),
        &[(module.clone(), read(dir.join("modules").join(&module)))],
    )
    .unwrap()
}

/// The counter, a clock of period 10, out of reset and counting: q is 0.
fn counting() -> Session {
    let mut session = Session::new(&project("counter"), PowerUp::Zero).unwrap();
    session.set_clock("clk", 10).unwrap();
    session.set_text("rst", "1").unwrap();
    session.set_text("en", "0").unwrap();
    session.wait(20).unwrap();
    session.set_text("rst", "0").unwrap();
    session.set_text("en", "1").unwrap();
    assert_eq!(session.value_of("q"), Some(Value::from_u64(8, 0)));
    session
}

/// Runs up to `most` cycles as a run does, looking after each: how many
/// ran, and the breakpoint that stopped it, if one did.
fn run(session: &mut Session, breaks: &mut Breakpoints, most: u32) -> (u32, Option<u32>) {
    breaks.prime(session);
    for cycle in 1..=most {
        session.wait(10).unwrap();
        if let Some(hit) = breaks.check(session) {
            return (cycle, Some(hit.id));
        }
    }
    (most, None)
}

fn q(session: &Session) -> u64 {
    session.value_of("q").unwrap().to_u64().unwrap()
}

#[test]
fn a_value_stops_the_run_where_it_comes_to_be() {
    let mut session = counting();
    let mut breaks = Breakpoints::default();
    let id = breaks.add(&session, "q", "== 0x10").unwrap();
    assert_eq!(run(&mut session, &mut breaks, 100), (16, Some(id)));
    assert_eq!(q(&session), 16);
    assert_eq!(breaks.list()[0].hits, 1);
    // Run on: it holds where it starts, so it stops only when it comes
    // to hold again, a lap of 256 later.
    assert_eq!(run(&mut session, &mut breaks, 1000), (256, Some(id)));
    assert_eq!(q(&session), 16);
    assert_eq!(breaks.list()[0].hits, 2);
}

#[test]
fn changes_rises_and_comparisons() {
    let mut session = counting();
    let mut breaks = Breakpoints::default();
    let changes = breaks.add(&session, "q", "changes").unwrap();
    assert_eq!(run(&mut session, &mut breaks, 10), (1, Some(changes)));
    assert!(breaks.remove(changes));
    assert!(!breaks.remove(changes));

    let above = breaks.add(&session, "q", "> 200").unwrap();
    assert_eq!(run(&mut session, &mut breaks, 1000).1, Some(above));
    assert_eq!(q(&session), 201);
    breaks.enable(above, false);

    let wrap = breaks.add(&session, "wrap", "rises").unwrap();
    assert_eq!(run(&mut session, &mut breaks, 1000).1, Some(wrap));
    assert_eq!(q(&session), 255);
    let falls = breaks.add(&session, "wrap", "falls").unwrap();
    assert_eq!(run(&mut session, &mut breaks, 1000), (1, Some(falls)));
    assert_eq!(q(&session), 0);
}

#[test]
fn nothing_on_runs_through() {
    let mut session = counting();
    let mut breaks = Breakpoints::default();
    let id = breaks.add(&session, "q", "3").unwrap();
    breaks.enable(id, false);
    assert!(!breaks.any());
    assert_eq!(run(&mut session, &mut breaks, 50), (50, None));
    breaks.enable(id, true);
    assert_eq!(run(&mut session, &mut breaks, 300).1, Some(id));
    assert_eq!(q(&session), 3);
}

#[test]
fn what_cannot_be_a_breakpoint_says_why() {
    let session = counting();
    let mut breaks = Breakpoints::default();
    assert_eq!(
        breaks.add(&session, "nothing", "== 1"),
        Err("there is no signal `nothing`".to_owned())
    );
    assert_eq!(
        breaks.add(&session, "q", "rises"),
        Err("rises and falls are for a one-bit signal; this one is 8 bits: use changes, or == a value".to_owned())
    );
    assert_eq!(
        breaks.add(&session, "q", "== 0x1FF"),
        Err("`0x1FF` does not fit in 8 bits".to_owned())
    );
    assert_eq!(
        breaks.add(&session, "q", "== twelve"),
        Err("`twelve` is not a number".to_owned())
    );
    assert!(breaks.add(&session, "q", "").is_err());
    assert!(breaks.list().is_empty());
}

#[test]
fn conditions_and_numbers_as_written() {
    let byte = |number| Value::from_u64(8, number);
    assert_eq!(parse("== 0x1f", 8), Ok(When::Is(byte(31))));
    assert_eq!(parse("8'hFF", 8), Ok(When::Is(byte(255))));
    assert_eq!(parse("= 0b1010", 8), Ok(When::Is(byte(10))));
    assert_eq!(parse("!= 'd1_0", 8), Ok(When::IsNot(byte(10))));
    assert_eq!(parse(">= 7", 8), Ok(When::AtLeast(7)));
    assert_eq!(parse("<= 7", 8), Ok(When::AtMost(7)));
    assert_eq!(parse("< 7", 8), Ok(When::Below(7)));
    assert_eq!(parse("Unknown", 8), Ok(When::Unknown));
    assert_eq!(parse("posedge", 1), Ok(When::Rises));
    // wider than a machine word
    let wide = value_of("0x1_0000_0000_0000_0000", 72).unwrap();
    assert_eq!(wide.bit(64), Bit::One);
    assert_eq!((0..72).filter(|bit| wide.bit(*bit) == Bit::One).count(), 1);
    assert_eq!(hex(&Value::from_u64(12, 0xAB3)), "AB3");
    assert_eq!(
        hex(&Value::from_bits([
            Bit::One,
            Bit::X,
            Bit::Zero,
            Bit::Zero,
            Bit::Z,
            Bit::Z,
            Bit::Z,
            Bit::Z
        ])),
        "ZX"
    );
}
