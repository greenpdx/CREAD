//! Value change dump files: reading the ones Icarus Verilog writes, and
//! writing ones GTKWave and Surfer read.

use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::io::{self, Write};

use creda_core::{Bit, Value};

/// A named signal in the file. Several names may share one `code` when
/// they are the same wire.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Var {
    /// Scopes and name joined with dots, such as `tb.dut.count`.
    pub path: String,
    pub width: u32,
    /// Index into the values that [`Change::code`] refers to.
    pub code: u32,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Change {
    pub time: u64,
    pub code: u32,
    pub value: Value,
}

#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Vcd {
    /// As written, such as `1ps`.
    pub timescale: String,
    pub vars: Vec<Var>,
    /// Width of each code.
    pub widths: Vec<u32>,
    /// In file order, which is time order.
    pub changes: Vec<Change>,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct VcdError {
    /// The token the problem was found at, counted from 1.
    pub token: usize,
    pub what: String,
}

impl fmt::Display for VcdError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "not a readable VCD file (token {}): {}",
            self.token, self.what
        )
    }
}

impl std::error::Error for VcdError {}

/// A value as written in the file, widened to the signal's width. A short
/// value is extended with 0, or with X or Z if that is its leading digit.
fn widen(digits: &str, width: u32) -> Option<Value> {
    let value = Value::from_binary_str(digits)?;
    if value.width() >= width {
        return Some(value.slice(0, width));
    }
    let fill = match value.bits().next_back() {
        Some(top) if !top.is_known() => top,
        _ => Bit::Zero,
    };
    Some(Value::from_bits(value.bits().chain(std::iter::repeat_n(
        fill,
        (width - value.width()) as usize,
    ))))
}

/// Verilog writes names with unusual characters with a leading backslash,
/// which is not part of the name.
fn plain(name: &str) -> &str {
    name.strip_prefix('\\').unwrap_or(name)
}

impl Vcd {
    pub fn parse(text: &str) -> Result<Vcd, VcdError> {
        let mut vcd = Vcd::default();
        let mut codes: HashMap<&str, u32> = HashMap::new();
        let mut scopes: Vec<&str> = Vec::new();
        let mut time = 0u64;
        let mut tokens = text.split_ascii_whitespace().enumerate();
        let error = |token: usize, what: String| VcdError {
            token: token + 1,
            what,
        };

        while let Some((at, token)) = tokens.next() {
            if let Some(keyword) = token.strip_prefix('$') {
                // Simulation keywords such as $dumpvars only bracket value
                // changes; $end closes them.
                if matches!(
                    keyword,
                    "end" | "dumpvars" | "dumpall" | "dumpon" | "dumpoff"
                ) {
                    continue;
                }
                let body: Vec<&str> = tokens
                    .by_ref()
                    .map(|(_, token)| token)
                    .take_while(|&token| token != "$end")
                    .collect();
                match (keyword, &body[..]) {
                    ("scope", [_, name, ..]) => scopes.push(plain(name)),
                    ("upscope", _) => {
                        scopes.pop();
                    }
                    ("timescale", _) => vcd.timescale = body.concat(),
                    ("var", [_, width, id, name, ..]) => {
                        let width: u32 = width
                            .parse()
                            .map_err(|_| error(at, format!("variable width `{width}`")))?;
                        let next = vcd.widths.len() as u32;
                        let code = *codes.entry(id).or_insert(next);
                        if code == next {
                            vcd.widths.push(width);
                        }
                        let mut path = scopes.join(".");
                        if !path.is_empty() {
                            path.push('.');
                        }
                        path.push_str(plain(name));
                        vcd.vars.push(Var { path, width, code });
                    }
                    ("var" | "scope", _) => {
                        return Err(error(at, format!("incomplete ${keyword}")));
                    }
                    _ => {}
                }
                continue;
            }

            if let Some(number) = token.strip_prefix('#') {
                time = number
                    .parse()
                    .map_err(|_| error(at, format!("time `{token}`")))?;
                continue;
            }
            // A vector or real is followed by its code; a scalar has the
            // code attached.
            let (digits, id) = match token.as_bytes()[0] {
                b'b' | b'B' | b'r' | b'R' => match tokens.next() {
                    Some((_, id)) => (&token[1..], id),
                    None => return Err(error(at, "value with no signal".into())),
                },
                _ => token.split_at(1),
            };
            if matches!(token.as_bytes()[0], b'r' | b'R') {
                continue;
            }
            let Some(&code) = codes.get(id) else {
                return Err(error(at, format!("value for undeclared signal `{id}`")));
            };
            let value = widen(digits, vcd.widths[code as usize])
                .ok_or_else(|| error(at, format!("value `{token}`")))?;
            vcd.changes.push(Change { time, code, value });
        }
        Ok(vcd)
    }

    /// The code of the signal with this exact path.
    pub fn code(&self, path: &str) -> Option<u32> {
        self.vars
            .iter()
            .find(|var| var.path == path)
            .map(|var| var.code)
    }
}

/// Writes a VCD file one change at a time.
pub struct Writer<W: Write> {
    out: W,
    time: Option<u64>,
}

/// The short printable name VCD gives each signal.
fn identifier(mut index: usize) -> String {
    let mut id = String::new();
    loop {
        id.push((b'!' + (index % 94) as u8) as char);
        index /= 94;
        if index == 0 {
            return id;
        }
    }
}

#[derive(Default)]
struct Scope<'a> {
    vars: Vec<(&'a str, u32, usize)>,
    scopes: BTreeMap<&'a str, Scope<'a>>,
}

impl Scope<'_> {
    fn write(&self, out: &mut impl Write) -> io::Result<()> {
        for &(name, width, index) in &self.vars {
            // Names must be one token.
            let name: String = name
                .chars()
                .map(|c| if c.is_whitespace() { '_' } else { c })
                .collect();
            let range = if width == 1 {
                String::new()
            } else {
                format!(" [{}:0]", width - 1)
            };
            writeln!(
                out,
                "$var wire {width} {} {name}{range} $end",
                identifier(index)
            )?;
        }
        for (name, scope) in &self.scopes {
            writeln!(out, "$scope module {name} $end")?;
            scope.write(out)?;
            writeln!(out, "$upscope $end")?;
        }
        Ok(())
    }
}

impl<W: Write> Writer<W> {
    /// Writes the header. `vars` are dotted paths and widths; a change
    /// later names a variable by its position here.
    pub fn new(mut out: W, timescale: &str, vars: &[(&str, u32)]) -> io::Result<Writer<W>> {
        let mut root = Scope::default();
        for (index, &(path, width)) in vars.iter().enumerate() {
            let mut scope = &mut root;
            let mut parts = path.split('.').peekable();
            while let Some(part) = parts.next() {
                if parts.peek().is_some() {
                    scope = scope.scopes.entry(part).or_default();
                } else {
                    scope.vars.push((part, width, index));
                }
            }
        }
        writeln!(out, "$version CReda $end")?;
        writeln!(out, "$timescale {timescale} $end")?;
        root.write(&mut out)?;
        writeln!(out, "$enddefinitions $end")?;
        Ok(Writer { out, time: None })
    }

    /// Records that variable `index` has `value` from `time` on. Times
    /// must not decrease.
    pub fn change(&mut self, time: u64, index: usize, value: &Value) -> io::Result<()> {
        if self.time != Some(time) {
            writeln!(self.out, "#{time}")?;
            self.time = Some(time);
        }
        if value.width() == 1 {
            writeln!(self.out, "{value}{}", identifier(index))
        } else {
            writeln!(self.out, "b{value} {}", identifier(index))
        }
    }

    pub fn finish(mut self) -> io::Result<W> {
        self.out.flush()?;
        Ok(self.out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(text: &str) -> Value {
        Value::from_binary_str(text).unwrap()
    }

    const ICARUS: &str = "$date\n\tThu Nov 26 2026\n$end\n$version\n\tIcarus Verilog\n$end\n\
        $timescale\n\t1ps\n$end\n\
        $scope module tb $end\n\
        $var reg 1 ! clk $end\n\
        $var wire 8 \" q [7:0] $end\n\
        $scope module dut $end\n\
        $var wire 1 ! clk $end\n\
        $var wire 8 \" q [7:0] $end\n\
        $var wire 4 # \\$odd$name [3:0] $end\n\
        $upscope $end\n\
        $upscope $end\n\
        $enddefinitions $end\n\
        $comment anything $end\n\
        #0\n$dumpvars\nbx \"\nb1z #\n0!\n$end\n\
        #5000\n1!\nb101 \"\n\
        #10000\n0!\nb11111111 \"\nx!\n";

    #[test]
    fn reads_an_icarus_file() {
        let vcd = Vcd::parse(ICARUS).unwrap();
        assert_eq!(vcd.timescale, "1ps");
        let paths: Vec<&str> = vcd.vars.iter().map(|var| var.path.as_str()).collect();
        assert_eq!(
            paths,
            [
                "tb.clk",
                "tb.q",
                "tb.dut.clk",
                "tb.dut.q",
                "tb.dut.$odd$name"
            ]
        );
        // The same wire seen from two scopes shares a code.
        assert_eq!(vcd.code("tb.clk"), vcd.code("tb.dut.clk"));
        assert_eq!(vcd.widths, [1, 8, 4]);
        assert_eq!(vcd.code("tb.nope"), None);

        let q = vcd.code("tb.dut.q").unwrap();
        let of = |code| -> Vec<(u64, Value)> {
            let changes = vcd.changes.iter().filter(|change| change.code == code);
            changes
                .map(|change| (change.time, change.value.clone()))
                .collect()
        };
        // Short values are extended: X stays X, a number gets zeros.
        assert_eq!(
            of(q),
            [
                (0, v("xxxxxxxx")),
                (5000, v("00000101")),
                (10000, v("11111111"))
            ]
        );
        assert_eq!(of(2), [(0, v("001z"))]);
        assert_eq!(
            of(0),
            [
                (0, v("0")),
                (5000, v("1")),
                (10000, v("0")),
                (10000, v("x"))
            ]
        );
    }

    #[test]
    fn reports_what_it_cannot_read() {
        let error = Vcd::parse("$enddefinitions $end #0 1!").unwrap_err();
        assert!(
            error.to_string().contains("undeclared signal `!`"),
            "{error}"
        );
        let error = Vcd::parse("$var wire wide ! a $end").unwrap_err();
        assert!(error.to_string().contains("variable width"), "{error}");
        let error = Vcd::parse("$var wire 2 ! a $end $enddefinitions $end #zero").unwrap_err();
        assert!(error.to_string().contains("time `#zero`"), "{error}");
        let error = Vcd::parse("$var wire 2 ! a $end $enddefinitions $end #0 b1q !").unwrap_err();
        assert!(error.to_string().contains("value `b1q`"), "{error}");
    }

    #[test]
    fn writes_what_it_reads() {
        let vars = [
            ("top.clk", 1),
            ("top.cpu.pc", 32),
            ("top.cpu.alu.flag", 1),
            ("loose", 3),
        ];
        let mut writer = Writer::new(Vec::new(), "1ps", &vars).unwrap();
        let steps = [
            (0, 0, v("0")),
            (0, 1, Value::filled(32, Bit::X)),
            (0, 3, v("z01")),
            (5, 0, v("1")),
            (5, 1, Value::from_u64(32, 0x8000_0010)),
            (5, 2, v("x")),
        ];
        for (time, index, value) in &steps {
            writer.change(*time, *index, value).unwrap();
        }
        let text = String::from_utf8(writer.finish().unwrap()).unwrap();

        let vcd = Vcd::parse(&text).unwrap();
        assert_eq!(vcd.timescale, "1ps");
        for (path, width) in vars {
            let var = vcd.vars.iter().find(|var| var.path == path).unwrap();
            assert_eq!(var.width, width, "{path}");
        }
        let read: Vec<(u64, u32, Value)> = vcd
            .changes
            .iter()
            .map(|change| (change.time, change.code, change.value.clone()))
            .collect();
        let written: Vec<(u64, u32, Value)> = steps
            .iter()
            .map(|(time, index, value)| (*time, vcd.code(vars[*index].0).unwrap(), value.clone()))
            .collect();
        assert_eq!(read, written);
    }

    #[test]
    fn identifiers_are_distinct_and_printable() {
        let ids: std::collections::HashSet<String> = (0..20_000).map(identifier).collect();
        assert_eq!(ids.len(), 20_000);
        assert!(
            ids.iter()
                .all(|id| id.bytes().all(|byte| (b'!'..=b'~').contains(&byte)))
        );
    }
}
