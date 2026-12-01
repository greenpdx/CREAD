//! The FPGA's stand-in: a design wrapped as for the FPGA and simulated by
//! CReda, driven over AXI4-Lite as the shell drives it, a [`Bus`] like the
//! FPGA's. `creda fpga serve` serves it with the line protocol, so that all
//! that drives an FPGA can be checked, and used, without one.

use creda_core::elab::elaborate;
use creda_core::ir::Dir;
use creda_core::netlist::Netlist;
use creda_core::value::{Bit, Value};
use creda_sim::{Options, Sim};

use crate::drive::{Access, Bus};
use crate::{Port, map, ports_of, wrapper};

/// The cycles of the shell's clock a wait may take, at most.
pub const WAIT_LIMIT: u64 = 1_000_000;

pub struct Stand {
    netlist: Netlist,
    sim: Sim,
    /// The design's map, as the build sends it.
    pub map: serde_json::Value,
    pub ports: Vec<Port>,
}

impl Stand {
    /// The design of `sources` (its top `top`, if more than one could be),
    /// wrapped and reset.
    pub fn new(sources: &[(String, String)], top: Option<&str>) -> Result<Stand, String> {
        let design =
            creda_synth::synthesize(sources, top).map_err(|problems| problems.join("\n"))?;
        let name = design.modules[design.top].name.clone();
        let ports = ports_of(&design)?;
        let mut all = sources.to_vec();
        all.push(("creda_axil.v".to_owned(), wrapper(&name, &ports)?));
        let wrapped = creda_synth::synthesize(&all, Some("creda_axil"))
            .map_err(|problems| problems.join("\n"))?;
        let netlist = elaborate(&wrapped).map_err(|error| format!("{error:?}"))?;
        let mut sim =
            Sim::new(&netlist, Options::default()).map_err(|error| format!("{error:?}"))?;
        for port in netlist.ports.iter().filter(|port| port.dir == Dir::In) {
            sim.poke(
                port.signal.expect("an input's signal"),
                Value::zeros(port.width),
            );
        }
        let mut stand = Stand {
            netlist,
            sim,
            map: map(&name, &ports)?,
            ports,
        };
        stand.set("wstrb", 0xf, 4);
        stand.set("bready", 1, 1);
        stand.set("rready", 1, 1);
        stand.settle();
        for _ in 0..3 {
            stand.cycle();
        }
        stand.set("rst_n", 1, 1);
        stand.settle();
        Ok(stand)
    }

    fn set(&mut self, name: &str, value: u64, width: u32) {
        let port = self
            .netlist
            .ports
            .iter()
            .find(|port| port.name == name)
            .expect("a port of the wrapper");
        self.sim.poke(
            port.signal.expect("an input's signal"),
            Value::from_u64(width, value),
        );
    }

    fn settle(&mut self) {
        self.sim.settle().expect("the wrapper settles");
    }

    fn get(&self, name: &str) -> Value {
        let net = self
            .netlist
            .nets
            .iter()
            .find(|net| net.name == name)
            .expect("a net of the wrapper");
        self.sim.read(&net.parts)
    }

    fn bit(&self, name: &str) -> bool {
        self.get(name).bit(0) == Bit::One
    }

    fn cycle(&mut self) {
        self.set("clk", 1, 1);
        self.settle();
        self.set("clk", 0, 1);
        self.settle();
    }

    /// A write as the shell makes it: address and data together, held
    /// until taken; then the answer.
    pub fn write(&mut self, address: u32, data: u32) {
        self.set("awaddr", u64::from(address), 32);
        self.set("wdata", u64::from(data), 32);
        self.set("awvalid", 1, 1);
        self.set("wvalid", 1, 1);
        self.settle();
        while !(self.bit("awready") && self.bit("wready")) {
            self.cycle();
        }
        self.set("clk", 1, 1);
        self.settle();
        self.set("awvalid", 0, 1);
        self.set("wvalid", 0, 1);
        self.set("clk", 0, 1);
        self.settle();
        while !self.bit("bvalid") {
            self.cycle();
        }
        self.cycle();
    }

    /// A read as the shell makes it. A bit the simulation does not know
    /// reads 0, as the FPGA's would read something.
    pub fn read(&mut self, address: u32) -> u32 {
        self.set("araddr", u64::from(address), 32);
        self.set("arvalid", 1, 1);
        self.settle();
        while !self.bit("arready") {
            self.cycle();
        }
        self.set("clk", 1, 1);
        self.settle();
        self.set("arvalid", 0, 1);
        self.set("clk", 0, 1);
        self.settle();
        while !self.bit("rvalid") {
            self.cycle();
        }
        let data = self.get("rdata");
        self.cycle();
        data.bits().enumerate().fold(0, |word, (at, bit)| {
            if bit == Bit::One {
                word | 1 << at
            } else {
                word
            }
        })
    }
}

impl Bus for Stand {
    fn batch(&mut self, accesses: &[Access]) -> Result<Vec<u32>, String> {
        let mut answers = Vec::new();
        for access in accesses {
            answers.push(match *access {
                Access::Read(address) => self.read(address),
                Access::Write(address, value) => {
                    self.write(address, value);
                    0
                }
                Access::Wait {
                    address,
                    mask,
                    value,
                } => {
                    let mut tries = 0;
                    loop {
                        let got = self.read(address);
                        if got & mask == value {
                            break got;
                        }
                        tries += 1;
                        if tries > WAIT_LIMIT {
                            return Err(format!(
                                "waited {WAIT_LIMIT} reads for {address:x}: it is {got:x}"
                            ));
                        }
                    }
                }
            });
        }
        Ok(answers)
    }
}
