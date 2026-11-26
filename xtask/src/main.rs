//! Project automation.
//!
//! `cargo xtask ci` is the single definition of a green tree.
//! `cargo xtask ref <design>` builds the reference a design is checked
//! against: the Yosys netlist CReda loads, and the Icarus Verilog run of that
//! same netlist using Yosys's own cell models.

use std::env;
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

type Result<T> = std::result::Result<T, String>;

const USAGE: &str = "\
usage: cargo xtask <command>

  ci             format, lint, test, WASM build, all references
  ref [design]   build the reference for one design, or for all of them
";

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let result = match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["ci"] => ci(),
        ["ref"] => reference_all(),
        ["ref", design] => reference(design),
        _ => {
            eprint!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("xtask: {message}");
            ExitCode::FAILURE
        }
    }
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("xtask lives one level below the workspace root")
        .to_path_buf()
}

fn ci() -> Result<()> {
    let cargo = env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    let steps: [&[&str]; 4] = [
        &["fmt", "--all", "--check"],
        &[
            "clippy",
            "--workspace",
            "--all-targets",
            "--",
            "-D",
            "warnings",
        ],
        &["test", "--workspace"],
        // The simulator has to run in the browser, so it must always build there.
        &[
            "build",
            "--target",
            "wasm32-unknown-unknown",
            "-p",
            "creda_core",
            "-p",
            "creda_sim",
        ],
    ];
    for step in steps {
        run(Command::new(&cargo).args(step).current_dir(root()))?;
    }
    reference_all()
}

fn reference_all() -> Result<()> {
    let designs = root().join("tests/designs");
    let mut names: Vec<String> = read_dir(&designs)?
        .into_iter()
        .filter(|path| path.join("tb.v").is_file())
        .filter_map(|path| Some(path.file_name()?.to_str()?.to_owned()))
        .collect();
    names.sort();
    if names.is_empty() {
        return Err(format!("no designs found in {}", designs.display()));
    }
    for name in &names {
        reference(name)?;
    }
    Ok(())
}

/// Builds `target/ref/<name>/`:
///
/// - `design.json`  the netlist CReda loads
/// - `netlist.v`    the same netlist as instances of Yosys cells
/// - `stat.txt`     Yosys cell statistics
/// - `ref.vcd`, `ref.log`  Icarus run of `netlist.v` with `simlib.v`
/// - `rtl.vcd`, `rtl.log`  Icarus run of the original sources
///
/// Fails if the netlist run and the RTL run print different output, or if
/// either differs from the design's `expect.log`.
fn reference(name: &str) -> Result<()> {
    let root = root();
    let dir = root.join("tests/designs").join(name);
    let tb = dir.join("tb.v");
    if !tb.is_file() {
        return Err(format!("{} not found", tb.display()));
    }
    let mut sources: Vec<PathBuf> = read_dir(&dir)?
        .into_iter()
        .filter(|path| path.extension() == Some(OsStr::new("v")) && *path != tb)
        .collect();
    sources.sort();
    if sources.is_empty() {
        return Err(format!("no design sources in {}", dir.display()));
    }

    let out = root.join("target/ref").join(name);
    if out.exists() {
        fs::remove_dir_all(&out).map_err(|e| format!("{}: {e}", out.display()))?;
    }
    fs::create_dir_all(&out).map_err(|e| format!("{}: {e}", out.display()))?;

    println!("ref {name}: elaborate");
    let source_list: Vec<String> = sources.iter().map(|p| p.display().to_string()).collect();
    let script = format!(
        "read_verilog {sources}; hierarchy -check -top {name}; script {elab}; \
         write_json {out}/design.json; \
         write_verilog -noexpr -norename {out}/netlist.v; \
         tee -q -o {out}/stat.txt stat",
        sources = source_list.join(" "),
        elab = root.join("scripts/elab.ys").display(),
        out = out.display(),
    );
    run(Command::new("yosys").args(["-q", "-p", &script]))?;

    println!("ref {name}: simulate netlist");
    let netlist = out.join("netlist.v");
    let simlib = simlib()?;
    let netlist_log = icarus(&out, "ref", &[&tb, &netlist, &simlib])?;

    println!("ref {name}: simulate rtl");
    let mut rtl_inputs: Vec<&Path> = vec![&tb];
    rtl_inputs.extend(sources.iter().map(PathBuf::as_path));
    let rtl_log = icarus(&out, "rtl", &rtl_inputs)?;

    if netlist_log != rtl_log {
        return Err(format!(
            "{name}: the netlist and the RTL behave differently\n\
             --- netlist\n{netlist_log}--- rtl\n{rtl_log}"
        ));
    }
    let expect = dir.join("expect.log");
    if expect.is_file() {
        let expected =
            fs::read_to_string(&expect).map_err(|e| format!("{}: {e}", expect.display()))?;
        if netlist_log.trim_end() != expected.trim_end() {
            return Err(format!(
                "{name}: output differs from expect.log\n\
                 --- expected\n{expected}--- got\n{netlist_log}"
            ));
        }
    }
    println!("ref {name}: ok, {}", out.display());
    Ok(())
}

/// Compiles and runs one Icarus simulation, leaving `<stem>.vcd` and
/// `<stem>.log` in `out`. Returns the testbench's own output lines.
fn icarus(out: &Path, stem: &str, inputs: &[&Path]) -> Result<String> {
    let vvp = out.join(format!("{stem}.vvp"));
    run(Command::new("iverilog")
        .args(["-g2012", "-s", "tb", "-o"])
        .arg(&vvp)
        .args(inputs))?;

    let mut command = Command::new("vvp");
    command.arg("-n").arg(&vvp).arg(format!(
        "+vcd={}",
        out.join(format!("{stem}.vcd")).display()
    ));
    let output = command
        .output()
        .map_err(|e| format!("cannot run {command:?}: {e}"))?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    if !output.status.success() {
        return Err(format!(
            "{command:?} failed with {}\n{stdout}",
            output.status
        ));
    }
    // Keep only what the testbench printed, not simulator chatter.
    let log: String = stdout
        .lines()
        .filter(|line| !line.starts_with("VCD ") && !line.contains("$finish called"))
        .map(|line| format!("{line}\n"))
        .collect();
    let path = out.join(format!("{stem}.log"));
    fs::write(&path, &log).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(log)
}

/// Yosys's Verilog models of its internal cells: the executable definition
/// of every cell's behavior.
fn simlib() -> Result<PathBuf> {
    let datdir = Command::new("yosys-config")
        .arg("--datdir")
        .output()
        .ok()
        .filter(|output| output.status.success())
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_owned())
        .unwrap_or_else(|| "/usr/share/yosys".into());
    let path = Path::new(&datdir).join("simlib.v");
    if path.is_file() {
        Ok(path)
    } else {
        Err(format!("{} not found; is Yosys installed?", path.display()))
    }
}

fn read_dir(dir: &Path) -> Result<Vec<PathBuf>> {
    let entries = fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    Ok(entries
        .filter_map(|entry| Some(entry.ok()?.path()))
        .collect())
}

fn run(command: &mut Command) -> Result<()> {
    let status = command
        .status()
        .map_err(|e| format!("cannot run {command:?}: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("{command:?} failed with {status}"))
    }
}
