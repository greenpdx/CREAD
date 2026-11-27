//! `creda power-up`: Verilog that gives a reference simulation the same
//! power-up state as CReda.
//!
//! The reference simulates the Yosys netlist with flops as instances of
//! the `simlib.v` cells, whose state is the register `Q`, and memories as
//! Verilog arrays named after the memory. Those cells know nothing of the
//! initial values a design declares, so this writes a module that sets
//! them just after time zero begins, and, for a zero power-up, sets every
//! bit that is still unknown to zero.

use std::fmt::Write as _;

use creda_core::cell::Class;
use creda_core::ir::Param;
use creda_core::netlist::Netlist;

/// A Verilog hierarchical path from a design instance and a dotted name.
/// Yosys's own names start with `$` and may contain dots, so the name is
/// split only up to the first such part; unusual names are escaped.
fn verilog_path(scope: &str, name: &str) -> String {
    let mut path = scope.to_owned();
    let mut rest = name;
    loop {
        let (part, after) = match rest.split_once('.') {
            Some((part, after)) if !part.starts_with('$') => (part, Some(after)),
            _ => (rest, None),
        };
        let plain = part.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
            && !part.starts_with(|c: char| c.is_ascii_digit())
            && !KEYWORDS.contains(&part);
        if plain {
            write!(path, ".{part}").unwrap();
        } else {
            // An escaped identifier ends at the space.
            write!(path, ".\\{part} ").unwrap();
        }
        match after {
            Some(after) => rest = after,
            None => return path,
        }
    }
}

/// The words Verilog keeps for itself. A name that is one of them, which
/// a design can only have by escaping it, must be escaped here too.
const KEYWORDS: [&str; 124] = [
    "always",
    "and",
    "assign",
    "automatic",
    "begin",
    "buf",
    "bufif0",
    "bufif1",
    "case",
    "casex",
    "casez",
    "cell",
    "cmos",
    "config",
    "deassign",
    "default",
    "defparam",
    "design",
    "disable",
    "edge",
    "else",
    "end",
    "endcase",
    "endconfig",
    "endfunction",
    "endgenerate",
    "endmodule",
    "endprimitive",
    "endspecify",
    "endtable",
    "endtask",
    "event",
    "for",
    "force",
    "forever",
    "fork",
    "function",
    "generate",
    "genvar",
    "highz0",
    "highz1",
    "if",
    "ifnone",
    "incdir",
    "include",
    "initial",
    "inout",
    "input",
    "instance",
    "integer",
    "join",
    "large",
    "liblist",
    "library",
    "localparam",
    "macromodule",
    "medium",
    "module",
    "nand",
    "negedge",
    "nmos",
    "nor",
    "noshowcancelled",
    "not",
    "notif0",
    "notif1",
    "or",
    "output",
    "parameter",
    "pmos",
    "posedge",
    "primitive",
    "pull0",
    "pull1",
    "pulldown",
    "pullup",
    "pulsestyle_ondetect",
    "pulsestyle_onevent",
    "rcmos",
    "real",
    "realtime",
    "reg",
    "release",
    "repeat",
    "rnmos",
    "rpmos",
    "rtran",
    "rtranif0",
    "rtranif1",
    "scalared",
    "showcancelled",
    "signed",
    "small",
    "specify",
    "specparam",
    "strong0",
    "strong1",
    "supply0",
    "supply1",
    "table",
    "task",
    "time",
    "tran",
    "tranif0",
    "tranif1",
    "tri",
    "tri0",
    "tri1",
    "triand",
    "trior",
    "trireg",
    "unsigned",
    "use",
    "uwire",
    "vectored",
    "wait",
    "wand",
    "weak0",
    "weak1",
    "while",
    "wire",
    "wor",
    "xnor",
    "xor",
];

pub fn power_up(netlist: &Netlist, scope: &str, zero: bool) -> String {
    let mut declarations = String::new();
    let mut body = String::new();
    for (index, cell) in netlist.cells.iter().enumerate() {
        match cell.kind.class() {
            Class::Flop | Class::Latch => {
                let q = format!("{}.Q", verilog_path(scope, &cell.name));
                let signal = netlist.signal(cell.outputs[0].signal);
                if let Some(init) = &signal.init {
                    for bit in (0..signal.width).filter(|&bit| init.bit(bit).is_known()) {
                        writeln!(body, "  {q}[{bit}] = 1'b{};", init.bit(bit).to_char()).unwrap();
                    }
                }
                if zero {
                    let width = signal.width;
                    writeln!(
                        body,
                        "  for (k = 0; k < {width}; k = k + 1) if ({q}[k] === 1'bx) {q}[k] = 1'b0;"
                    )
                    .unwrap();
                }
            }
            Class::Memory if zero => {
                // The array is named by MEMID, inside the cell's module.
                let Some(Param::Str(id)) = cell.params.get("MEMID") else {
                    continue;
                };
                let id = id.trim_start_matches('\\');
                let name = match cell.name.rsplit_once('.') {
                    Some((module, _)) if !module.contains('$') => format!("{module}.{id}"),
                    _ => id.to_owned(),
                };
                let array = verilog_path(scope, &name);
                let size = cell.param_u64("SIZE").unwrap_or(0);
                let width = cell.param_u64("WIDTH").unwrap_or(0);
                writeln!(declarations, "  reg [{}:0] word{index};", width.max(1) - 1).unwrap();
                writeln!(body, "  for (i = 0; i < {size}; i = i + 1) begin").unwrap();
                writeln!(body, "    word{index} = {array}[i];").unwrap();
                writeln!(body, "    for (k = 0; k < {width}; k = k + 1) if (word{index}[k] === 1'bx) word{index}[k] = 1'b0;").unwrap();
                writeln!(body, "    {array}[i] = word{index};").unwrap();
                writeln!(body, "  end").unwrap();
            }
            Class::Memory | Class::Comb => {}
        }
    }
    format!(
        "// Written by `creda power-up`. Sets the power-up state of {}.\n\
         module power_up;\n  integer i, k;\n{declarations}  initial begin\n  #0;\n{body}  end\nendmodule\n",
        netlist.name
    )
}

#[cfg(test)]
mod tests {
    use super::verilog_path;

    #[test]
    fn paths_are_split_and_escaped() {
        assert_eq!(verilog_path("tb.dut", "count"), "tb.dut.count");
        assert_eq!(verilog_path("tb.dut", "u8.y"), "tb.dut.u8.y");
        assert_eq!(
            verilog_path("tb.dut", "$procdff$12"),
            "tb.dut.\\$procdff$12 "
        );
        // A name that is a word of Verilog's own is escaped.
        assert_eq!(
            verilog_path("tb.dut", "small.count"),
            "tb.dut.\\small .count"
        );
        // A Yosys name keeps its dots.
        assert_eq!(
            verilog_path("tb.dut", "u8.$add$hier.v:10$3"),
            "tb.dut.u8.\\$add$hier.v:10$3 "
        );
    }
}
