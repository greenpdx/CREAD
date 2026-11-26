//! Structural analysis of a netlist: combinational depth and loops, clock
//! domains, state size, and how the combinational logic partitions.

use crate::cell::Class;
use crate::netlist::{Cell, CellId, Driver, Netlist, SignalId};

/// Flops that share a clock signal and edge.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Domain {
    pub clock: SignalId,
    pub rising: bool,
    pub flops: u32,
    pub bits: u64,
}

#[derive(Clone, Debug, Default)]
pub struct Analysis {
    /// Cells in the combinational graph: logic, latches, and memories with
    /// an asynchronous read port.
    pub comb_cells: u32,
    /// Position of each such cell in evaluation order, starting at 1. Cells
    /// in a loop share a level. `None` for cells outside the graph.
    pub level: Vec<Option<u32>>,
    /// The longest chain of combinational cells.
    pub depth: u32,
    /// Groups of cells that feed back into themselves.
    pub loops: Vec<Vec<CellId>>,
    pub domains: Vec<Domain>,
    /// Sizes of the connected groups of combinational cells, largest first.
    /// Two cells are in one group when a combinational signal links them.
    pub partitions: Vec<u32>,
    pub flop_bits: u64,
    pub latch_bits: u64,
    pub memories: u32,
    pub memory_bits: u64,
}

/// True if a memory has a read port that is not clocked.
fn has_async_read(cell: &Cell) -> bool {
    let ports = cell.param_u64("RD_PORTS").unwrap_or(0) as u32;
    cell.param_bits("RD_CLK_ENABLE").is_some_and(|clocked| {
        (0..ports.min(clocked.width())).any(|port| clocked.bit(port) != crate::value::Bit::One)
    })
}

/// True if the cell's outputs follow some of its inputs without a clock.
fn in_comb_graph(cell: &Cell) -> bool {
    match cell.kind.class() {
        Class::Comb | Class::Latch => true,
        Class::Flop => false,
        Class::Memory => has_async_read(cell),
    }
}

/// True if a change on this input can reach the outputs without a clock.
/// For a memory that is only the read address: a write needs a clock edge.
fn is_comb_input(cell: &Cell, port: &str) -> bool {
    match cell.kind.class() {
        Class::Comb | Class::Latch => true,
        Class::Flop => false,
        Class::Memory => port == "RD_ADDR" && has_async_read(cell),
    }
}

pub fn analyze(netlist: &Netlist) -> Analysis {
    let count = netlist.cells.len();
    let comb: Vec<bool> = netlist.cells.iter().map(in_comb_graph).collect();

    // Edges of the combinational graph, driver to reader.
    let mut readers: Vec<Vec<u32>> = vec![Vec::new(); count];
    let mut feeders: Vec<Vec<u32>> = vec![Vec::new(); count];
    for (reader, cell) in netlist.cells.iter().enumerate() {
        for pin in &cell.inputs {
            if !is_comb_input(cell, &pin.port) {
                continue;
            }
            if let Driver::Cell { cell: driver, .. } = netlist.signal(pin.signal).driver
                && comb[driver.index()]
            {
                readers[driver.index()].push(reader as u32);
                feeders[reader].push(driver.0);
            }
        }
    }

    let mut analysis = Analysis {
        comb_cells: comb.iter().filter(|&&is| is).count() as u32,
        level: vec![None; count],
        ..Analysis::default()
    };

    // Strongly connected components come out with every component after
    // the ones it feeds, so walking them backwards visits feeders first.
    let components = components(&readers, &comb);
    for component in components.iter().rev() {
        let level = 1 + component
            .iter()
            .flat_map(|&cell| &feeders[cell as usize])
            .filter_map(|&feeder| analysis.level[feeder as usize])
            .max()
            .unwrap_or(0);
        for &cell in component {
            analysis.level[cell as usize] = Some(level);
        }
        analysis.depth = analysis.depth.max(level);
        let is_loop = component.len() > 1 || readers[component[0] as usize].contains(&component[0]);
        if is_loop {
            let mut cells: Vec<CellId> = component.iter().map(|&cell| CellId(cell)).collect();
            cells.sort();
            analysis.loops.push(cells);
        }
    }
    analysis.loops.sort();

    // Partitions: union the two ends of every combinational edge.
    let mut group: Vec<u32> = (0..count as u32).collect();
    fn find(group: &mut [u32], mut cell: u32) -> u32 {
        while group[cell as usize] != cell {
            group[cell as usize] = group[group[cell as usize] as usize];
            cell = group[cell as usize];
        }
        cell
    }
    for (driver, readers) in readers.iter().enumerate() {
        for &reader in readers {
            let (a, b) = (find(&mut group, driver as u32), find(&mut group, reader));
            group[b as usize] = a;
        }
    }
    let mut sizes = vec![0u32; count];
    for cell in (0..count as u32).filter(|&cell| comb[cell as usize]) {
        sizes[find(&mut group, cell) as usize] += 1;
    }
    analysis.partitions = sizes.into_iter().filter(|&size| size > 0).collect();
    analysis.partitions.sort_unstable_by(|a, b| b.cmp(a));

    for cell in &netlist.cells {
        let state_bits = || -> u64 {
            cell.outputs
                .iter()
                .map(|pin| u64::from(netlist.signal(pin.signal).width))
                .sum()
        };
        match cell.kind.class() {
            Class::Comb => {}
            Class::Latch => analysis.latch_bits += state_bits(),
            Class::Memory => {
                analysis.memories += 1;
                analysis.memory_bits +=
                    cell.param_u64("SIZE").unwrap_or(0) * cell.param_u64("WIDTH").unwrap_or(0);
            }
            Class::Flop => {
                analysis.flop_bits += state_bits();
                let Some(clock) = cell.input("CLK") else {
                    continue;
                };
                let rising = cell.param_u64("CLK_POLARITY") != Some(0);
                let domain = match analysis
                    .domains
                    .iter_mut()
                    .find(|domain| domain.clock == clock && domain.rising == rising)
                {
                    Some(domain) => domain,
                    None => {
                        analysis.domains.push(Domain {
                            clock,
                            rising,
                            flops: 0,
                            bits: 0,
                        });
                        analysis.domains.last_mut().expect("just pushed")
                    }
                };
                domain.flops += 1;
                domain.bits += state_bits();
            }
        }
    }
    analysis
}

/// Cells that are evaluated together: a single cell, or a set of cells
/// that feed back into each other.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Group {
    pub cells: Vec<CellId>,
    /// True if the cells form a loop and must be evaluated until stable.
    pub looped: bool,
}

/// Logic and latches in evaluation order: every group comes after all the
/// groups that feed it, so one pass in this order settles the logic, apart
/// from the looped groups, which each need evaluating until stable.
///
/// Flops and memories are left out. Their outputs are the starting points
/// of the order, even for a memory whose read port has no clock.
pub fn comb_order(netlist: &Netlist) -> Vec<Group> {
    let include: Vec<bool> = netlist
        .cells
        .iter()
        .map(|cell| matches!(cell.kind.class(), Class::Comb | Class::Latch))
        .collect();
    let mut readers: Vec<Vec<u32>> = vec![Vec::new(); netlist.cells.len()];
    for (reader, cell) in netlist
        .cells
        .iter()
        .enumerate()
        .filter(|(reader, _)| include[*reader])
    {
        for pin in &cell.inputs {
            if let Driver::Cell { cell: driver, .. } = netlist.signal(pin.signal).driver
                && include[driver.index()]
            {
                readers[driver.index()].push(reader as u32);
            }
        }
    }
    let mut groups: Vec<Group> = components(&readers, &include)
        .into_iter()
        .map(|mut component| {
            component.sort_unstable();
            let looped =
                component.len() > 1 || readers[component[0] as usize].contains(&component[0]);
            Group {
                cells: component.into_iter().map(CellId).collect(),
                looped,
            }
        })
        .collect();
    groups.reverse();
    groups
}

/// Tarjan's strongly connected components over the cells marked in
/// `include`, written with an explicit stack so deep logic cannot overflow
/// the call stack. A component is listed after every component it feeds.
fn components(readers: &[Vec<u32>], include: &[bool]) -> Vec<Vec<u32>> {
    const UNVISITED: u32 = u32::MAX;
    let count = readers.len();
    let mut index = vec![UNVISITED; count];
    let mut low = vec![0u32; count];
    let mut on_stack = vec![false; count];
    let mut stack: Vec<u32> = Vec::new();
    let mut result = Vec::new();
    let mut next = 0u32;
    // (cell, how many of its readers have been followed)
    let mut work: Vec<(u32, usize)> = Vec::new();

    for root in (0..count as u32).filter(|&cell| include[cell as usize]) {
        if index[root as usize] != UNVISITED {
            continue;
        }
        work.push((root, 0));
        while let Some(&mut (cell, ref mut followed)) = work.last_mut() {
            let at = cell as usize;
            if *followed == 0 {
                index[at] = next;
                low[at] = next;
                next += 1;
                stack.push(cell);
                on_stack[at] = true;
            }
            if let Some(&reader) = readers[at].get(*followed) {
                *followed += 1;
                if index[reader as usize] == UNVISITED {
                    work.push((reader, 0));
                } else if on_stack[reader as usize] {
                    low[at] = low[at].min(index[reader as usize]);
                }
                continue;
            }
            work.pop();
            if let Some(&(parent, _)) = work.last() {
                low[parent as usize] = low[parent as usize].min(low[at]);
            }
            if low[at] == index[at] {
                let mut component = Vec::new();
                loop {
                    let member = stack.pop().expect("component root is on the stack");
                    on_stack[member as usize] = false;
                    component.push(member);
                    if member == cell {
                        break;
                    }
                }
                result.push(component);
            }
        }
    }
    result
}
