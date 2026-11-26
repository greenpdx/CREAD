//! The supported cell set.
//!
//! Cell types and their behavior follow the Yosys internal cell library;
//! `simlib.v` from Yosys is the executable definition of each one. The set
//! here is what the pinned passes in `scripts/elab.ys` can emit.

use std::fmt;

/// How a cell relates to time.
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum Class {
    /// Outputs are a function of the current inputs.
    Comb,
    /// Edge triggered storage.
    Flop,
    /// Level sensitive storage; transparent, so it sits in the
    /// combinational graph.
    Latch,
    Memory,
}

macro_rules! cells {
    ($( $class:ident { $( $variant:ident = $name:literal, )* } )*) => {
        /// A supported cell type.
        #[derive(Copy, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
        pub enum CellKind {
            $( $( $variant, )* )*
        }

        impl CellKind {
            /// Looks up a Yosys cell type name such as `$add`.
            pub fn from_yosys(name: &str) -> Option<CellKind> {
                match name {
                    $( $( $name => Some(CellKind::$variant), )* )*
                    _ => None,
                }
            }

            pub const fn name(self) -> &'static str {
                match self {
                    $( $( CellKind::$variant => $name, )* )*
                }
            }

            pub const fn class(self) -> Class {
                match self {
                    $( $( CellKind::$variant => Class::$class, )* )*
                }
            }
        }
    };
}

cells! {
    Comb {
        Not = "$not",
        Pos = "$pos",
        Neg = "$neg",
        Buf = "$buf",
        And = "$and",
        Or = "$or",
        Xor = "$xor",
        Xnor = "$xnor",
        ReduceAnd = "$reduce_and",
        ReduceOr = "$reduce_or",
        ReduceXor = "$reduce_xor",
        ReduceXnor = "$reduce_xnor",
        ReduceBool = "$reduce_bool",
        LogicNot = "$logic_not",
        LogicAnd = "$logic_and",
        LogicOr = "$logic_or",
        Shl = "$shl",
        Shr = "$shr",
        Sshl = "$sshl",
        Sshr = "$sshr",
        Shift = "$shift",
        Shiftx = "$shiftx",
        Lt = "$lt",
        Le = "$le",
        Eq = "$eq",
        Ne = "$ne",
        Eqx = "$eqx",
        Nex = "$nex",
        Ge = "$ge",
        Gt = "$gt",
        Add = "$add",
        Sub = "$sub",
        Mul = "$mul",
        Div = "$div",
        Mod = "$mod",
        DivFloor = "$divfloor",
        ModFloor = "$modfloor",
        Pow = "$pow",
        Slice = "$slice",
        Concat = "$concat",
        Mux = "$mux",
        Pmux = "$pmux",
        Bmux = "$bmux",
        Demux = "$demux",
        Tribuf = "$tribuf",
        // Inserted by elaboration, never read from a netlist.
        // Joins its inputs into one signal, input 0 least significant.
        Join = "$creda_join",
        // Resolves several drivers of the same bits, with tristate rules.
        Resolve = "$creda_resolve",
    }
    Flop {
        Dff = "$dff",
        Dffe = "$dffe",
        Adff = "$adff",
        Adffe = "$adffe",
        Aldff = "$aldff",
        Aldffe = "$aldffe",
        Sdff = "$sdff",
        Sdffe = "$sdffe",
        Sdffce = "$sdffce",
        Dffsr = "$dffsr",
        Dffsre = "$dffsre",
    }
    Latch {
        Sr = "$sr",
        Dlatch = "$dlatch",
        Adlatch = "$adlatch",
        Dlatchsr = "$dlatchsr",
    }
    Memory {
        MemV2 = "$mem_v2",
    }
}

impl CellKind {
    /// True for the wiring nodes elaboration inserts.
    pub const fn is_inserted(self) -> bool {
        matches!(self, CellKind::Join | CellKind::Resolve)
    }
}

impl fmt::Display for CellKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// Why a Yosys cell type that is known but unsupported is refused.
/// Returns `None` for supported types and for names never heard of.
pub fn rejection(name: &str) -> Option<&'static str> {
    Some(match name {
        "$print" | "$check" => {
            "it comes from $display or an assertion in clocked code; \
             only synthesizable Verilog is accepted"
        }
        "$assert" | "$assume" | "$live" | "$fair" | "$cover" | "$anyconst" | "$anyseq"
        | "$anyinit" | "$allconst" | "$allseq" | "$equiv" | "$initstate" => {
            "formal verification cells are not simulated"
        }
        "$specify2" | "$specify3" | "$specrule" => "specify timing is not supported",
        "$memrd" | "$memwr" | "$meminit" | "$memrd_v2" | "$memwr_v2" | "$meminit_v2" | "$mem" => {
            "memories must be collected into $mem_v2; run the passes in scripts/elab.ys"
        }
        "$alu" | "$macc" | "$macc_v2" | "$lut" | "$sop" | "$fa" | "$lcu" | "$fsm" => {
            "it is produced by synthesis passes that are not part of scripts/elab.ys"
        }
        "$ff" | "$future_ff" | "$bweqx" | "$bwmux" | "$set_tag" | "$get_tag" | "$overwrite_tag"
        | "$original_tag" | "$scopeinfo" => {
            "it is an internal Yosys cell that scripts/elab.ys does not produce"
        }
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_round_trip() {
        for name in ["$add", "$pmux", "$sdffce", "$mem_v2", "$dlatch"] {
            assert_eq!(CellKind::from_yosys(name).unwrap().name(), name);
        }
        assert_eq!(CellKind::from_yosys("$nope"), None);
    }

    #[test]
    fn rejected_cells_are_not_supported() {
        for name in ["$print", "$assert", "$memrd_v2", "$alu", "$scopeinfo"] {
            assert!(rejection(name).is_some(), "{name}");
            assert_eq!(CellKind::from_yosys(name), None, "{name}");
        }
        assert_eq!(rejection("$add"), None);
    }

    #[test]
    fn classes() {
        assert_eq!(CellKind::Add.class(), Class::Comb);
        assert_eq!(CellKind::Sdffe.class(), Class::Flop);
        assert_eq!(CellKind::Dlatch.class(), Class::Latch);
        assert_eq!(CellKind::MemV2.class(), Class::Memory);
    }
}
