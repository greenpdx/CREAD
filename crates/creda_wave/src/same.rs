//! Whether two VCD files say the same of the signals they share.
//!
//! The two may count time in different units and name the design by
//! different scopes. Signals are paired by name, and compared at every
//! instant at which either file has a change to any of them.

use std::collections::BTreeMap;

use creda_core::Value;

use crate::vcd::Vcd;

/// What a comparison found.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Same {
    /// Signals compared.
    pub signals: usize,
    /// Instants at which any of them changed in either file, or as many
    /// as there were up to the first difference.
    pub instants: usize,
    /// The time of the last instant, in the reference's units.
    pub last_time: u64,
    /// The first difference, as a sentence, if there is one.
    pub difference: Option<String>,
}

/// How many femtoseconds a timescale such as `1ns` or `10 ps` is.
pub fn femtoseconds(timescale: &str) -> Result<u64, String> {
    let text = timescale.trim();
    let digits = text.chars().take_while(char::is_ascii_digit).count();
    let unit = match text[digits..].trim() {
        "fs" => 1,
        "ps" => 1_000,
        "ns" => 1_000_000,
        "us" => 1_000_000_000,
        "ms" => 1_000_000_000_000,
        "s" => 1_000_000_000_000_000,
        _ => return Err(format!("`{timescale}` is not a timescale")),
    };
    let count: u64 = text[..digits]
        .parse()
        .map_err(|_| format!("`{timescale}` is not a timescale"))?;
    Ok(count * unit)
}

/// Compares the signals `names` of `ours`, under the scope `our_scope`,
/// with those of the same names in `reference` under `their_scope`.
/// Fails if a name is missing from either, or is not the same width in
/// both.
pub fn compare(
    ours: &Vcd,
    our_scope: &str,
    reference: &Vcd,
    their_scope: &str,
    names: &[String],
) -> Result<Same, String> {
    let (our_unit, their_unit) = (
        femtoseconds(&ours.timescale)?,
        femtoseconds(&reference.timescale)?,
    );
    // For each file: which name a code is, and its changes by time.
    let mut sides = Vec::new();
    for (what, vcd, scope, unit) in [
        ("the file", ours, our_scope, our_unit),
        ("the reference", reference, their_scope, their_unit),
    ] {
        let mut of_code: BTreeMap<u32, Vec<usize>> = BTreeMap::new();
        let mut widths = Vec::new();
        for (number, name) in names.iter().enumerate() {
            let path = format!("{scope}.{name}");
            let code = vcd
                .code(&path)
                .ok_or_else(|| format!("`{path}` is not in {what}"))?;
            of_code.entry(code).or_default().push(number);
            widths.push(vcd.widths[code as usize]);
        }
        let changes: Vec<(u64, usize, &Value)> = vcd
            .changes
            .iter()
            .filter_map(|change| Some((change, of_code.get(&change.code)?)))
            .flat_map(|(change, numbers)| {
                let each = numbers.iter();
                each.map(move |number| (change.time * unit, *number, &change.value))
            })
            .collect();
        sides.push((widths, changes));
    }
    let (their_widths, theirs) = sides.pop().expect("two sides");
    let (our_widths, mine) = sides.pop().expect("two sides");
    for (number, name) in names.iter().enumerate() {
        if our_widths[number] != their_widths[number] {
            return Err(format!(
                "`{name}` is {} bits wide in the file and {} in the reference",
                our_widths[number], their_widths[number]
            ));
        }
    }

    let mut now: [Vec<Option<&Value>>; 2] = [vec![None; names.len()], vec![None; names.len()]];
    let mut next = [0, 0];
    let lists = [&mine, &theirs];
    let mut same = Same {
        signals: names.len(),
        instants: 0,
        last_time: 0,
        difference: None,
    };
    loop {
        let heads = [0, 1].map(|side| lists[side].get(next[side]).map(|change| change.0));
        let Some(time) = heads.into_iter().flatten().min() else {
            return Ok(same);
        };
        for side in [0, 1] {
            while let Some((_, number, value)) = lists[side]
                .get(next[side])
                .filter(|change| change.0 == time)
            {
                now[side][*number] = Some(value);
                next[side] += 1;
            }
        }
        same.last_time = time / their_unit;
        let differs = (0..names.len()).find(|number| now[0][*number] != now[1][*number]);
        if let Some(number) = differs {
            let written = |value: Option<&Value>| match value {
                Some(value) => value.to_string(),
                None => "nothing yet".to_owned(),
            };
            same.difference = Some(format!(
                "at time {} {}, `{}` is {} in the file and {} in the reference",
                same.last_time,
                reference.timescale,
                names[number],
                written(now[0][number]),
                written(now[1][number])
            ));
            return Ok(same);
        }
        same.instants += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const OURS: &str = "$timescale 1ns $end
$scope module counter $end
$var wire 1 ! clk $end
$var wire 2 \" q $end
$upscope $end
$enddefinitions $end
#0
0!
bxx \"
#5
1!
b01 \"
#10
0!
#15
1!
b10 \"
#20
";

    fn reference(last: &str) -> String {
        format!(
            "$timescale 1ps $end
$scope module tb $end
$scope module dut $end
$var wire 1 # clk $end
$var wire 2 $ q [1:0] $end
$var wire 1 % other $end
$upscope $end
$upscope $end
$enddefinitions $end
#0
0#
bx $
0%
#5000
1#
b1 $
#7000
1%
#10000
0#
#15000
1#
{last}
"
        )
    }

    fn names() -> Vec<String> {
        vec!["clk".to_owned(), "q".to_owned()]
    }

    #[test]
    fn two_files_in_different_units_and_scopes_are_the_same() {
        let ours = Vcd::parse(OURS).unwrap();
        let theirs = Vcd::parse(&reference("b10 $")).unwrap();
        let same = compare(&ours, "counter", &theirs, "tb.dut", &names()).unwrap();
        // A change to a signal that is not compared is not an instant.
        assert_eq!(
            same,
            Same {
                signals: 2,
                instants: 4,
                last_time: 15000,
                difference: None
            }
        );
    }

    #[test]
    fn the_first_difference_is_told() {
        let ours = Vcd::parse(OURS).unwrap();
        let theirs = Vcd::parse(&reference("b11 $")).unwrap();
        let same = compare(&ours, "counter", &theirs, "tb.dut", &names()).unwrap();
        assert_eq!(same.instants, 3);
        assert_eq!(
            same.difference.as_deref(),
            Some("at time 15000 1ps, `q` is 10 in the file and 11 in the reference")
        );
        // A change that one file has an instant late is a difference at
        // the instant it should have been at.
        let late = reference("b10 $").replace("#5000\n1#\nb1 $", "#5000\n1#\n#6000\nb1 $");
        let same = compare(
            &ours,
            "counter",
            &Vcd::parse(&late).unwrap(),
            "tb.dut",
            &names(),
        );
        let difference = same.unwrap().difference.unwrap();
        assert!(
            difference.starts_with("at time 5000 1ps, `q`"),
            "{difference}"
        );
    }

    #[test]
    fn a_signal_must_be_in_both_and_as_wide() {
        let ours = Vcd::parse(OURS).unwrap();
        let theirs = Vcd::parse(&reference("b10 $")).unwrap();
        let missing = compare(&ours, "counter", &theirs, "tb.dut", &["other".to_owned()]);
        assert_eq!(missing, Err("`counter.other` is not in the file".into()));
        let missing = compare(&ours, "counter", &theirs, "tb", &names());
        assert_eq!(missing, Err("`tb.clk` is not in the reference".into()));
        let narrow = reference("b10 $").replace("wire 2 $", "wire 3 $");
        let narrow = compare(
            &ours,
            "counter",
            &Vcd::parse(&narrow).unwrap(),
            "tb.dut",
            &names(),
        );
        assert_eq!(
            narrow,
            Err("`q` is 2 bits wide in the file and 3 in the reference".into())
        );
    }

    #[test]
    fn timescales_are_read() {
        assert_eq!(femtoseconds("1ns"), Ok(1_000_000));
        assert_eq!(femtoseconds("10 ps"), Ok(10_000));
        assert_eq!(femtoseconds(" 100fs "), Ok(100));
        assert!(femtoseconds("ns").is_err());
        assert!(femtoseconds("1 parsec").is_err());
    }
}
