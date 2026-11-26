//! Building a kernel for a cell: decoding its parameters, checking them
//! against the widths of what is connected, and fixing the input order.

use std::collections::BTreeMap;
use std::fmt;

use creda_core::cell::CellKind;
use creda_core::ir::Param;
use creda_core::netlist::{Cell, Netlist};
use creda_core::{Bit, Value};

use crate::comb::{Binary, CombOp, Unary};
use crate::mem::{self, MemOp, MemState};
use crate::state::{Control, FlopOp, LatchOp};

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct KernelError {
    pub kind: CellKind,
    pub what: String,
}

impl fmt::Display for KernelError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} cell: {}", self.kind, self.what)
    }
}

impl std::error::Error for KernelError {}

#[derive(Clone, PartialEq, Eq, Debug)]
enum Op {
    Comb(CombOp),
    Flop(FlopOp),
    Latch(LatchOp),
    Memory(Box<MemOp>),
}

/// What a cell remembers between steps.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum State {
    None,
    Q(Value),
    Memory(MemState),
}

impl State {
    /// Replaces every X with 0, for simulations that power up to zero.
    pub fn zero_unknowns(&mut self) {
        let zero = |value: &mut Value| {
            for bit in 0..value.width() {
                if value.bit(bit) == Bit::X {
                    value.set_bit(bit, Bit::Zero);
                }
            }
        };
        match self {
            State::None => {}
            State::Q(q) => zero(q),
            State::Memory(memory) => {
                memory.words.iter_mut().for_each(zero);
                zero(&mut memory.rd_data);
            }
        }
    }
}

/// The behavior of one cell. Every cell has exactly one output.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Kernel {
    op: Op,
    inputs: Vec<String>,
    output: &'static str,
    output_width: u32,
}

impl Kernel {
    /// Builds the kernel for a cell of `kind` with `params`, where
    /// `width_of` gives the width of what is connected to a port, or `None`
    /// if the port is not connected.
    pub fn new(
        kind: CellKind,
        params: &BTreeMap<String, Param>,
        width_of: &dyn Fn(&str) -> Option<u32>,
    ) -> Result<Kernel, KernelError> {
        Shape {
            kind,
            params,
            width_of,
        }
        .build()
    }

    pub fn for_cell(netlist: &Netlist, cell: &Cell) -> Result<Kernel, KernelError> {
        let width_of = |port: &str| {
            let pin = cell
                .inputs
                .iter()
                .chain(&cell.outputs)
                .find(|pin| pin.port == port)?;
            Some(netlist.signal(pin.signal).width)
        };
        Kernel::new(cell.kind, &cell.params, &width_of)
    }

    /// The input ports, in the order [`Kernel::step`] takes their values.
    pub fn inputs(&self) -> &[String] {
        &self.inputs
    }

    pub fn output(&self) -> &'static str {
        self.output
    }

    pub fn output_width(&self) -> u32 {
        self.output_width
    }

    pub fn is_comb(&self) -> bool {
        matches!(self.op, Op::Comb(_))
    }

    /// The state at power-up: X for flops and latches, and for a memory
    /// whatever its `INIT` parameter says.
    pub fn init(&self) -> State {
        match &self.op {
            Op::Comb(_) => State::None,
            Op::Flop(_) | Op::Latch(_) => State::Q(Value::filled(self.output_width, Bit::X)),
            Op::Memory(memory) => State::Memory(memory.init()),
        }
    }

    /// Applies a change of inputs from `prev` to `now`, updates `state`, and
    /// returns the output. Combinational cells ignore `prev` and `state`.
    pub fn step(&self, prev: &[&Value], now: &[&Value], state: &mut State) -> Value {
        match (&self.op, state) {
            (Op::Comb(op), _) => op.eval(now),
            (Op::Flop(op), State::Q(q)) => {
                op.step(prev, now, q);
                q.clone()
            }
            (Op::Latch(op), State::Q(q)) => {
                op.step(now, q);
                q.clone()
            }
            (Op::Memory(op), State::Memory(memory)) => {
                op.step(prev, now, memory);
                memory.rd_data.clone()
            }
            _ => panic!("state does not belong to this kernel"),
        }
    }
}

struct Shape<'a> {
    kind: CellKind,
    params: &'a BTreeMap<String, Param>,
    width_of: &'a dyn Fn(&str) -> Option<u32>,
}

type Built<T> = Result<T, KernelError>;

impl Shape<'_> {
    fn error<T>(&self, what: String) -> Built<T> {
        Err(KernelError {
            kind: self.kind,
            what,
        })
    }

    fn bits(&self, name: &str) -> Built<&Value> {
        match self.params.get(name) {
            Some(Param::Bits(value)) => Ok(value),
            Some(Param::Str(_)) => self.error(format!("parameter {name} is text, not a number")),
            None => self.error(format!("parameter {name} is missing")),
        }
    }

    fn number(&self, name: &str) -> Built<u32> {
        let value = self.bits(name)?;
        match value.to_u64().and_then(|number| u32::try_from(number).ok()) {
            Some(number) => Ok(number),
            None => self.error(format!(
                "parameter {name} = {value:?} is not a usable number"
            )),
        }
    }

    /// A signed 32-bit parameter.
    fn signed(&self, name: &str) -> Built<i64> {
        let value = self.bits(name)?;
        match value.to_u64() {
            Some(number) if value.width() <= 32 => {
                let shift = 64 - value.width().max(1);
                Ok(((number << shift) as i64) >> shift)
            }
            _ => self.error(format!(
                "parameter {name} = {value:?} is not a usable number"
            )),
        }
    }

    fn flag(&self, name: &str) -> Built<bool> {
        Ok(self.number(name)? != 0)
    }

    /// The width of a port, which must be connected.
    fn port(&self, name: &str) -> Built<u32> {
        match (self.width_of)(name) {
            Some(width) => Ok(width),
            None => self.error(format!("port {name} is not connected")),
        }
    }

    /// Checks that a port is connected to exactly `width` bits.
    fn expect(&self, name: &str, width: u64) -> Built<()> {
        let connected = self.port(name)?;
        if u64::from(connected) == width {
            Ok(())
        } else {
            self.error(format!(
                "port {name} has {connected} bits connected, expected {width}"
            ))
        }
    }

    /// A value parameter that must be `width` bits, such as a reset value.
    fn value(&self, name: &str, width: u32) -> Built<Value> {
        let value = self.bits(name)?;
        if value.width() == width {
            Ok(value.clone())
        } else {
            self.error(format!(
                "parameter {name} is {} bits, expected {width}",
                value.width()
            ))
        }
    }

    fn kernel(&self, op: Op, inputs: &[&str], output: &'static str) -> Built<Kernel> {
        Ok(Kernel {
            op,
            inputs: inputs.iter().map(|&port| port.to_owned()).collect(),
            output,
            output_width: self.port(output)?,
        })
    }

    fn build(&self) -> Built<Kernel> {
        use CellKind as K;
        let unary = |op| -> Built<Kernel> {
            self.expect("A", self.number("A_WIDTH")?.into())?;
            let y = self.number("Y_WIDTH")?;
            self.expect("Y", y.into())?;
            let op = CombOp::Unary {
                op,
                signed: self.flag("A_SIGNED")?,
                y,
            };
            self.kernel(Op::Comb(op), &["A"], "Y")
        };
        let binary = |op| -> Built<Kernel> {
            self.expect("A", self.number("A_WIDTH")?.into())?;
            self.expect("B", self.number("B_WIDTH")?.into())?;
            let y = self.number("Y_WIDTH")?;
            self.expect("Y", y.into())?;
            let op = CombOp::Binary {
                op,
                a_signed: self.flag("A_SIGNED")?,
                b_signed: self.flag("B_SIGNED")?,
                y,
            };
            self.kernel(Op::Comb(op), &["A", "B"], "Y")
        };

        match self.kind {
            K::Not => unary(Unary::Not),
            K::Pos => unary(Unary::Pos),
            K::Neg => unary(Unary::Neg),
            K::ReduceAnd => unary(Unary::ReduceAnd),
            K::ReduceOr => unary(Unary::ReduceOr),
            K::ReduceXor => unary(Unary::ReduceXor),
            K::ReduceXnor => unary(Unary::ReduceXnor),
            K::ReduceBool => unary(Unary::ReduceBool),
            K::LogicNot => unary(Unary::LogicNot),

            K::And => binary(Binary::And),
            K::Or => binary(Binary::Or),
            K::Xor => binary(Binary::Xor),
            K::Xnor => binary(Binary::Xnor),
            K::Add => binary(Binary::Add),
            K::Sub => binary(Binary::Sub),
            K::Mul => binary(Binary::Mul),
            K::Div => binary(Binary::Div),
            K::Mod => binary(Binary::Mod),
            K::DivFloor => binary(Binary::DivFloor),
            K::ModFloor => binary(Binary::ModFloor),
            K::Pow => binary(Binary::Pow),
            K::Lt => binary(Binary::Lt),
            K::Le => binary(Binary::Le),
            K::Ge => binary(Binary::Ge),
            K::Gt => binary(Binary::Gt),
            K::Eq => binary(Binary::Eq),
            K::Ne => binary(Binary::Ne),
            K::Eqx => binary(Binary::Eqx),
            K::Nex => binary(Binary::Nex),
            K::LogicAnd => binary(Binary::LogicAnd),
            K::LogicOr => binary(Binary::LogicOr),
            K::Shl => binary(Binary::Shl),
            K::Shr => binary(Binary::Shr),
            K::Sshl => binary(Binary::Sshl),
            K::Sshr => binary(Binary::Sshr),
            K::Shift => binary(Binary::Shift),
            K::Shiftx => binary(Binary::Shiftx),

            K::Buf => {
                let width = self.number("WIDTH")?;
                self.expect("A", width.into())?;
                self.expect("Y", width.into())?;
                self.kernel(Op::Comb(CombOp::Buf), &["A"], "Y")
            }
            K::Slice => {
                self.expect("A", self.number("A_WIDTH")?.into())?;
                let y = self.number("Y_WIDTH")?;
                self.expect("Y", y.into())?;
                let op = CombOp::Slice {
                    offset: self.number("OFFSET")?,
                    y,
                };
                self.kernel(Op::Comb(op), &["A"], "Y")
            }
            K::Concat => {
                let (a, b) = (self.number("A_WIDTH")?, self.number("B_WIDTH")?);
                self.expect("A", a.into())?;
                self.expect("B", b.into())?;
                self.expect("Y", u64::from(a) + u64::from(b))?;
                self.kernel(Op::Comb(CombOp::Concat), &["A", "B"], "Y")
            }
            K::Mux => {
                let width = u64::from(self.number("WIDTH")?);
                self.expect("A", width)?;
                self.expect("B", width)?;
                self.expect("S", 1)?;
                self.expect("Y", width)?;
                self.kernel(Op::Comb(CombOp::Mux), &["A", "B", "S"], "Y")
            }
            K::Pmux => {
                let (width, selects) = (self.number("WIDTH")?, self.number("S_WIDTH")?);
                self.expect("A", width.into())?;
                self.expect("B", u64::from(width) * u64::from(selects))?;
                self.expect("S", selects.into())?;
                self.expect("Y", width.into())?;
                self.kernel(Op::Comb(CombOp::Pmux { width }), &["A", "B", "S"], "Y")
            }
            K::Bmux | K::Demux => {
                let (width, selects) = (self.number("WIDTH")?, self.number("S_WIDTH")?);
                if selects > 16 {
                    return self.error(format!("S_WIDTH = {selects} is too large"));
                }
                let (narrow, wide) = (u64::from(width), u64::from(width) << selects);
                self.expect("S", selects.into())?;
                if self.kind == K::Bmux {
                    self.expect("A", wide)?;
                    self.expect("Y", narrow)?;
                    self.kernel(Op::Comb(CombOp::Bmux { width }), &["A", "S"], "Y")
                } else {
                    self.expect("A", narrow)?;
                    self.expect("Y", wide)?;
                    self.kernel(Op::Comb(CombOp::Demux { width }), &["A", "S"], "Y")
                }
            }
            K::Tribuf => {
                let width = u64::from(self.number("WIDTH")?);
                self.expect("A", width)?;
                self.expect("EN", 1)?;
                self.expect("Y", width)?;
                self.kernel(Op::Comb(CombOp::Tribuf), &["A", "EN"], "Y")
            }
            K::Join | K::Resolve => {
                // Inputs are named 0, 1, 2 and so on.
                let names: Vec<String> = (0..)
                    .map(|index: u32| index.to_string())
                    .take_while(|name| (self.width_of)(name).is_some())
                    .collect();
                if names.is_empty() {
                    return self.error("no inputs are connected".into());
                }
                let widths: Vec<u64> = names
                    .iter()
                    .map(|name| self.port(name).map(u64::from))
                    .collect::<Built<_>>()?;
                let op = if self.kind == K::Join {
                    self.expect("Y", widths.iter().sum())?;
                    CombOp::Join
                } else {
                    for name in &names {
                        self.expect(name, self.port("Y")?.into())?;
                    }
                    CombOp::Resolve
                };
                let names: Vec<&str> = names.iter().map(String::as_str).collect();
                self.kernel(Op::Comb(op), &names, "Y")
            }

            K::Dff | K::Dffe => self.flop(Control::None, &[]),
            K::Adff | K::Adffe => {
                let control = Control::AsyncReset {
                    active: self.flag("ARST_POLARITY")?,
                    value: self.value("ARST_VALUE", self.number("WIDTH")?)?,
                };
                self.flop(control, &[("ARST", false)])
            }
            K::Sdff | K::Sdffe | K::Sdffce => {
                let control = Control::SyncReset {
                    active: self.flag("SRST_POLARITY")?,
                    value: self.value("SRST_VALUE", self.number("WIDTH")?)?,
                    enable_gates_reset: self.kind == K::Sdffce,
                };
                self.flop(control, &[("SRST", false)])
            }
            K::Aldff | K::Aldffe => {
                let control = Control::AsyncLoad {
                    active: self.flag("ALOAD_POLARITY")?,
                };
                self.flop(control, &[("ALOAD", false), ("AD", true)])
            }
            K::Dffsr | K::Dffsre => {
                let control = Control::SetClear {
                    set_active: self.flag("SET_POLARITY")?,
                    clear_active: self.flag("CLR_POLARITY")?,
                };
                self.flop(control, &[("SET", true), ("CLR", true)])
            }

            K::Sr | K::Dlatch | K::Adlatch | K::Dlatchsr => self.latch(),
            K::MemV2 => self.memory(),
        }
    }

    /// A flop with the given control inputs; `true` marks one that is as
    /// wide as the data, `false` one that is a single bit.
    fn flop(&self, control: Control, controls: &[(&str, bool)]) -> Built<Kernel> {
        use CellKind as K;
        let width = u64::from(self.number("WIDTH")?);
        let has_enable = matches!(
            self.kind,
            K::Dffe | K::Adffe | K::Sdffe | K::Sdffce | K::Aldffe | K::Dffsre
        );
        let mut inputs = vec!["CLK"];
        self.expect("CLK", 1)?;
        for &(port, wide) in controls {
            self.expect(port, if wide { width } else { 1 })?;
            inputs.push(port);
        }
        if has_enable {
            self.expect("EN", 1)?;
            inputs.push("EN");
        }
        self.expect("D", width)?;
        inputs.push("D");
        self.expect("Q", width)?;
        let op = FlopOp {
            clock_rising: self.flag("CLK_POLARITY")?,
            enable: if has_enable {
                Some(self.flag("EN_POLARITY")?)
            } else {
                None
            },
            control,
        };
        self.kernel(Op::Flop(op), &inputs, "Q")
    }

    fn latch(&self) -> Built<Kernel> {
        use CellKind as K;
        let width = u64::from(self.number("WIDTH")?);
        self.expect("Q", width)?;
        let enable = || self.flag("EN_POLARITY");
        let set_clear = || Ok((self.flag("SET_POLARITY")?, self.flag("CLR_POLARITY")?));
        let (op, inputs): (LatchOp, &[(&str, u64)]) = match self.kind {
            K::Dlatch => (
                LatchOp::Data {
                    enable_active: enable()?,
                },
                &[("EN", 1), ("D", width)],
            ),
            K::Adlatch => (
                LatchOp::AsyncReset {
                    enable_active: enable()?,
                    reset_active: self.flag("ARST_POLARITY")?,
                    value: self.value("ARST_VALUE", width as u32)?,
                },
                &[("EN", 1), ("ARST", 1), ("D", width)],
            ),
            K::Sr => {
                let (set_active, clear_active) = set_clear()?;
                (
                    LatchOp::SetClear {
                        set_active,
                        clear_active,
                    },
                    &[("SET", width), ("CLR", width)],
                )
            }
            _ => {
                let (set_active, clear_active) = set_clear()?;
                (
                    LatchOp::DataSetClear {
                        enable_active: enable()?,
                        set_active,
                        clear_active,
                    },
                    &[("EN", 1), ("SET", width), ("CLR", width), ("D", width)],
                )
            }
        };
        for &(port, port_width) in inputs {
            self.expect(port, port_width)?;
        }
        let names: Vec<&str> = inputs.iter().map(|&(port, _)| port).collect();
        self.kernel(Op::Latch(op), &names, "Q")
    }

    fn memory(&self) -> Built<Kernel> {
        let op = MemOp {
            size: self.number("SIZE")?,
            offset: self.signed("OFFSET")?,
            abits: self.number("ABITS")?,
            width: self.number("WIDTH")?,
            init: self.bits("INIT")?.clone(),
            rd_ports: self.number("RD_PORTS")?,
            wr_ports: self.number("WR_PORTS")?,
            rd_clk_enable: self.bits("RD_CLK_ENABLE")?.clone(),
            rd_clk_polarity: self.bits("RD_CLK_POLARITY")?.clone(),
            rd_ce_over_srst: self.bits("RD_CE_OVER_SRST")?.clone(),
            rd_transparency: self.bits("RD_TRANSPARENCY_MASK")?.clone(),
            rd_collision_x: self.bits("RD_COLLISION_X_MASK")?.clone(),
            rd_arst_value: self.bits("RD_ARST_VALUE")?.clone(),
            rd_srst_value: self.bits("RD_SRST_VALUE")?.clone(),
            rd_init_value: self.bits("RD_INIT_VALUE")?.clone(),
            wr_clk_enable: self.bits("WR_CLK_ENABLE")?.clone(),
            wr_clk_polarity: self.bits("WR_CLK_POLARITY")?.clone(),
        };
        if op.abits > 32 {
            return self.error(format!("ABITS = {} is too large", op.abits));
        }
        let (rd, wr) = (u64::from(op.rd_ports), u64::from(op.wr_ports));
        let (abits, width) = (u64::from(op.abits), u64::from(op.width));
        for (port, port_width) in [
            ("RD_CLK", rd),
            ("RD_EN", rd),
            ("RD_ARST", rd),
            ("RD_SRST", rd),
            ("RD_ADDR", rd * abits),
            ("RD_DATA", rd * width),
            ("WR_CLK", wr),
            ("WR_EN", wr * width),
            ("WR_ADDR", wr * abits),
            ("WR_DATA", wr * width),
        ] {
            self.expect(port, port_width)?;
        }
        self.kernel(Op::Memory(Box::new(op)), &mem::INPUTS, "RD_DATA")
    }
}
