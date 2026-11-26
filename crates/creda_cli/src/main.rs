//! The `creda` command line tool.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use creda_core::analyze::{Analysis, analyze};
use creda_core::elab::elaborate;
use creda_core::ir::Dir;
use creda_core::netlist::{Driver, Netlist};
use creda_sim::Kernel;

#[derive(Parser)]
#[command(name = "creda", version, about = "CReda digital design tool")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Load a Yosys JSON netlist and describe it.
    Info {
        /// Netlist written by Yosys `write_json`.
        netlist: PathBuf,
        /// Top module, if the netlist does not mark one.
        #[arg(long)]
        top: Option<String>,
        /// Print only `<cell type> <count>` lines, for comparing with Yosys.
        #[arg(long)]
        cells: bool,
    },
}

fn main() -> ExitCode {
    let result = match Cli::parse().command {
        Command::Info {
            netlist,
            top,
            cells,
        } => info(&netlist, top.as_deref(), cells),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("creda: {message}");
            ExitCode::FAILURE
        }
    }
}

fn info(path: &PathBuf, top: Option<&str>, cells_only: bool) -> Result<(), String> {
    let text = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let design =
        creda_hdl::yosys_json::read(&text, top).map_err(|e| format!("{}: {e}", path.display()))?;
    let netlist = elaborate(&design).map_err(|e| format!("{}: {e}", path.display()))?;

    // Every cell must have a kernel that accepts its parameters and widths.
    let mut refused = 0;
    for cell in &netlist.cells {
        if let Err(error) = Kernel::for_cell(&netlist, cell) {
            refused += 1;
            let at = cell
                .src
                .as_ref()
                .map(|src| format!(" ({src})"))
                .unwrap_or_default();
            eprintln!("creda: cell `{}`{at}: {error}", cell.name);
        }
    }
    if refused > 0 {
        return Err(format!(
            "{refused} of {} cells cannot be simulated",
            netlist.cells.len()
        ));
    }

    // Cells that came from the design, as opposed to wiring that
    // elaboration inserted.
    let mut design_cells: BTreeMap<&str, u32> = BTreeMap::new();
    let mut wiring: BTreeMap<&str, u32> = BTreeMap::new();
    for cell in &netlist.cells {
        let inserted = cell.name.starts_with("$creda$");
        *(if inserted {
            &mut wiring
        } else {
            &mut design_cells
        })
        .entry(cell.kind.name())
        .or_default() += 1;
    }
    if cells_only {
        for (kind, count) in &design_cells {
            println!("{kind} {count}");
        }
        return Ok(());
    }
    print_report(&netlist, &analyze(&netlist), &design_cells, &wiring);

    println!(
        "\nkernels: all {} cells can be simulated",
        netlist.cells.len()
    );
    Ok(())
}

fn print_report(
    netlist: &Netlist,
    analysis: &Analysis,
    design_cells: &BTreeMap<&str, u32>,
    wiring: &BTreeMap<&str, u32>,
) {
    println!("module: {}", netlist.name);

    println!("\nports: {}", netlist.ports.len());
    for port in &netlist.ports {
        let dir = match port.dir {
            Dir::In => "in",
            Dir::Out => "out",
            Dir::InOut => "inout",
        };
        println!("  {dir:<5} {:>4}  {}", port.width, port.name);
    }

    println!("\ncells: {}", design_cells.values().sum::<u32>());
    for (kind, count) in design_cells {
        println!("  {kind:<16} {count:>6}");
    }

    println!("\nwiring inserted: {}", wiring.values().sum::<u32>());
    for (kind, count) in wiring {
        println!("  {kind:<16} {count:>6}");
    }

    let constants = netlist
        .signals
        .iter()
        .filter(|signal| matches!(signal.driver, Driver::Const(_)))
        .count();
    let wide = netlist
        .signals
        .iter()
        .filter(|signal| signal.width > 64)
        .count();
    let widest = netlist
        .signals
        .iter()
        .map(|signal| signal.width)
        .max()
        .unwrap_or(0);
    let bits: u64 = netlist
        .signals
        .iter()
        .map(|signal| u64::from(signal.width))
        .sum();
    println!("\nsignals: {}", netlist.signals.len());
    println!("  total bits: {bits}");
    println!("  constants: {constants}");
    println!("  wider than 64 bits: {wide}");
    println!("  widest: {widest}");
    println!("  named nets: {}", netlist.nets.len());
    println!("undriven bits: {}", netlist.undriven_bits);
    println!("multi-driven bits: {}", netlist.multi_driven_bits);

    println!("\nstate:");
    println!("  flop bits: {}", analysis.flop_bits);
    println!("  latch bits: {}", analysis.latch_bits);
    println!(
        "  memories: {} ({} bits)",
        analysis.memories, analysis.memory_bits
    );

    println!("\nclock domains: {}", analysis.domains.len());
    for domain in &analysis.domains {
        println!(
            "  {} {}: {} flops, {} bits",
            if domain.rising { "posedge" } else { "negedge" },
            netlist.signal_name(domain.clock),
            domain.flops,
            domain.bits
        );
    }

    println!("\ncombinational cells: {}", analysis.comb_cells);
    println!("combinational depth: {}", analysis.depth);
    println!("combinational loops: {}", analysis.loops.len());
    for cells in &analysis.loops {
        let names: Vec<&str> = cells
            .iter()
            .take(4)
            .map(|&id| netlist.cell(id).name.as_str())
            .collect();
        let more = if cells.len() > names.len() {
            ", ..."
        } else {
            ""
        };
        println!("  {} cells: {}{more}", cells.len(), names.join(", "));
    }

    let largest = analysis.partitions.first().copied().unwrap_or(0);
    let share = if analysis.comb_cells == 0 {
        0.0
    } else {
        100.0 * f64::from(largest) / f64::from(analysis.comb_cells)
    };
    println!("\npartitions: {}", analysis.partitions.len());
    println!("  largest: {largest} cells ({share:.1}% of combinational cells)");
    let sizes: Vec<String> = analysis
        .partitions
        .iter()
        .take(10)
        .map(u32::to_string)
        .collect();
    let more = if analysis.partitions.len() > sizes.len() {
        " ..."
    } else {
        ""
    };
    println!("  sizes: {}{more}", sizes.join(" "));
}
