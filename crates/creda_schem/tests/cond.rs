//! The conditions and values of a state machine: read, sized, checked
//! and worked out.

use std::collections::BTreeMap;

use creda_schem::cond::{Binary, Cond, Unary, bits_for, condition, parse, value};

fn widths() -> BTreeMap<String, u32> {
    [
        ("din", 1),
        ("go", 1),
        ("stop", 1),
        ("count", 4),
        ("mode", 3),
        ("data", 8),
        ("clk", 1),
    ]
    .into_iter()
    .map(|(name, width)| (name.to_owned(), width))
    .collect()
}

fn input(name: &str) -> Box<Cond> {
    Box::new(Cond::Input(name.into()))
}

fn binary(op: Binary, left: Box<Cond>, right: Box<Cond>) -> Box<Cond> {
    Box::new(Cond::Binary(op, left, right))
}

/// The error of reading `text`, as said.
fn error(text: &str) -> String {
    parse(text).unwrap_err().to_string()
}

#[test]
fn operators_bind_as_in_verilog() {
    // `|` below `^` below `&` below `==`.
    assert_eq!(
        parse("go | stop ^ din & count == 3").unwrap(),
        *binary(
            Binary::Or,
            input("go"),
            binary(
                Binary::Xor,
                input("stop"),
                binary(
                    Binary::And,
                    input("din"),
                    binary(Binary::Eq, input("count"), Box::new(Cond::Number(3, 2)))
                )
            )
        )
    );
    // `||` below `&&` below the bitwise ones; left to right within one.
    assert_eq!(
        parse("go || stop && din").unwrap(),
        *binary(
            Binary::LogicOr,
            input("go"),
            binary(Binary::LogicAnd, input("stop"), input("din"))
        )
    );
    assert_eq!(
        parse("data - 1 - 2").unwrap(),
        *binary(
            Binary::Sub,
            binary(Binary::Sub, input("data"), Box::new(Cond::Number(1, 1))),
            Box::new(Cond::Number(2, 2))
        )
    );
    // `+` binds tighter than `<<`, which binds tighter than `<`.
    assert_eq!(
        parse("count < 1 << mode + 1").unwrap(),
        *binary(
            Binary::Lt,
            input("count"),
            binary(
                Binary::Shl,
                Box::new(Cond::Number(1, 1)),
                binary(Binary::Add, input("mode"), Box::new(Cond::Number(1, 1)))
            )
        )
    );
    // Two characters before one: `!=` is not `!`, `<=` not `<`, `&&`
    // not `&`.
    assert_eq!(
        parse("!go != !stop").unwrap(),
        *binary(
            Binary::Ne,
            Box::new(Cond::Unary(Unary::Not, input("go"))),
            Box::new(Cond::Unary(Unary::Not, input("stop")))
        )
    );
    assert_eq!(
        parse("count<=3").unwrap(),
        *binary(Binary::Le, input("count"), Box::new(Cond::Number(3, 2)))
    );
    assert_eq!(parse("(go)").unwrap(), Cond::Input("go".into()));
    assert_eq!(
        parse("~-count").unwrap(),
        Cond::Unary(
            Unary::Invert,
            Box::new(Cond::Unary(Unary::Negate, input("count")))
        )
    );
}

#[test]
fn numbers_and_bits_are_read() {
    assert_eq!(parse("12").unwrap(), Cond::Number(12, 4));
    assert_eq!(parse("0x1f").unwrap(), Cond::Number(31, 5));
    assert_eq!(parse("0b0101").unwrap(), Cond::Number(5, 3));
    assert_eq!(parse("1_000").unwrap(), Cond::Number(1000, 10));
    assert_eq!(parse("0").unwrap(), Cond::Number(0, 1));
    assert_eq!(parse("mode[1]").unwrap(), Cond::Bits("mode".into(), 1, 1));
    assert_eq!(
        parse("data[ 7 : 4 ]").unwrap(),
        Cond::Bits("data".into(), 7, 4)
    );
    assert_eq!(
        (bits_for(0), bits_for(1), bits_for(255), bits_for(256)),
        (1, 1, 8, 9)
    );
}

#[test]
fn what_is_wrong_is_said_where_it_is() {
    assert_eq!(error(""), "nothing is written at character 1");
    assert_eq!(error("   "), "nothing is written at character 4");
    assert_eq!(error("go &"), "the expression ends too soon at character 5");
    assert_eq!(
        error("go $ stop"),
        "`$` is not expected here at character 4"
    );
    assert_eq!(
        error("go stop"),
        "`stop` is not expected here at character 4"
    );
    assert_eq!(error("(go"), "a `)` is missing at character 4");
    assert_eq!(error("data[3"), "a `]` is missing at character 7");
    assert_eq!(error("0x"), "a number has no digits at character 1");
    assert_eq!(error("12ab"), "`12ab` is not a number at character 1");
    assert_eq!(
        error("99999999999999999999"),
        "`99999999999999999999` is not a number at character 1"
    );
    assert_eq!(error("go & )"), "`)` is not expected here at character 6");
}

#[test]
fn every_part_has_its_own_width() {
    let w = |text: &str| parse(text).unwrap().width(&widths());
    assert_eq!(w("count == 3"), Ok(1));
    assert_eq!(w("count + data"), Ok(8));
    assert_eq!(w("count + 1"), Ok(4));
    assert_eq!(w("count + 100"), Ok(7));
    assert_eq!(w("data << 2"), Ok(8));
    assert_eq!(w("1 << count"), Ok(1));
    assert_eq!(w("~count"), Ok(4));
    assert_eq!(w("!count"), Ok(1));
    assert_eq!(w("data[7:4]"), Ok(4));
    assert_eq!(w("count && data"), Ok(1));
    assert_eq!(w("nothing"), Err("`nothing` is not an input".into()));
    assert_eq!(
        w("data[8]"),
        Err("`data` has bits 7 to 0, not bit 8".into())
    );
    assert_eq!(
        w("data[2:5]"),
        Err("`data[2:5]`: the high bit comes first".into())
    );
}

#[test]
fn a_condition_is_one_bit_of_the_inputs_and_not_the_clock() {
    let check = |text: &str| condition(text, &widths(), "clk").map(|_| ());
    assert_eq!(check("go & !stop"), Ok(()));
    assert_eq!(check("count == 3"), Ok(()));
    assert_eq!(check("mode[2]"), Ok(()));
    assert_eq!(
        check("count"),
        Err("a condition is one bit, and this is 4: compare it, as `count != 0`".into())
    );
    assert_eq!(
        check("clk & go"),
        Err("`clk` is the clock, which moves the machine on and is not read".into())
    );
    assert_eq!(
        check("go &"),
        Err("the expression ends too soon at character 5".into())
    );
    assert_eq!(check("gone"), Err("`gone` is not an input".into()));
}

#[test]
fn a_value_fits_its_output() {
    let check = |text: &str, width: u32| value(text, width, &widths(), "clk").map(|_| ());
    assert_eq!(check("1", 1), Ok(()));
    assert_eq!(check("15", 4), Ok(()));
    assert_eq!(check("count", 8), Ok(()), "widened with zeros");
    assert_eq!(
        check("16", 4),
        Err("this is 5 bits, and the output is 4".into())
    );
    assert_eq!(
        check("data", 4),
        Err("this is 8 bits, and the output is 4".into())
    );
    assert_eq!(
        check("clk", 1),
        Err("`clk` is the clock, which moves the machine on and is not read".into())
    );
}

#[test]
fn values_are_worked_out_unsigned_in_their_widths() {
    let values: BTreeMap<String, u64> = [
        ("count", 9),
        ("data", 0xa5),
        ("mode", 6),
        ("go", 1),
        ("stop", 0),
    ]
    .into_iter()
    .map(|(name, value)| (name.to_owned(), value))
    .collect();
    let at = |text: &str| parse(text).unwrap().eval(&widths(), &values);
    assert_eq!(at("count + 8"), 1, "four bits: 17 drops its top");
    assert_eq!(at("count - 10"), 15);
    assert_eq!(at("-count"), 7);
    assert_eq!(at("~count"), 6);
    assert_eq!(at("!count"), 0);
    assert_eq!(at("!stop"), 1);
    assert_eq!(at("data[7:4]"), 0xa);
    assert_eq!(at("data[0]"), 1);
    assert_eq!(at("mode[0]"), 0);
    assert_eq!(at("data << 4"), 0x50);
    assert_eq!(at("data >> 4"), 0xa);
    assert_eq!(at("data << 9"), 0, "shifted out");
    assert_eq!(at("count == 9 && go"), 1);
    assert_eq!(at("count < 3 || stop"), 0);
    assert_eq!(at("count >= 9"), 1);
    assert_eq!(at("count > 9"), 0);
    assert_eq!(at("count <= 8"), 0);
    assert_eq!(at("data & 0x0f | mode ^ 1"), 0x5 | 7);
    assert_eq!(at("0b1111 + 1"), 0, "a number's own width");
}

#[test]
fn a_machine_says_what_is_wrong_with_its_conditions_and_values() {
    let mut module = creda_schem::file::read_module(include_str!("fsm_detector.ron")).unwrap();
    assert_eq!(module.problems(), Vec::<String>::new());
    let fsm = module.fsm.as_mut().unwrap();
    fsm.transitions[0].when = "din &".into();
    fsm.transitions[1].when = "din2".into();
    fsm.transitions[2].when = "clk".into();
    fsm.states[0].outputs.insert("p_found".into(), "2".into());
    fsm.defaults.insert("p_found".into(), "din + ".into());
    assert_eq!(
        module.problems(),
        [
            "the machine by default sets `found` to `din + `: the expression ends too soon at character 7",
            "state `none` sets `found` to `2`: this is 2 bits, and the output is 1",
            "the transition from `none` to `one`, when `din &`: the expression ends too soon at character 6",
            "the transition from `one` to `one_zero`, when `din2`: `din2` is not an input",
            "the transition from `one_zero` to `one_zero_one`, when `clk`: `clk` is the clock, which moves the machine on and is not read",
        ]
    );
}
