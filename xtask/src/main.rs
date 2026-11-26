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

  ci               format, lint, test, WASM build, check every design
  ref [design]     build the reference for one design, or for all of them
  check [design]   build the reference, then check that creda loads it
  conform [cell]   check cell kernels against the Yosys models under Icarus
";

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let result = match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["ci"] => ci(),
        ["ref"] => for_each_design(reference),
        ["ref", design] => reference(design),
        ["check"] => for_each_design(check),
        ["check", design] => check(design),
        ["conform"] => conform(None),
        ["conform", cell] => conform(Some(cell)),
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
        run(cargo().args(step))?;
    }
    conform(None)?;
    for_each_design(check)
}

/// Runs the cell conformance tests, which need Icarus Verilog and so are
/// not part of a plain `cargo test`. `cell` is a name such as `add` or
/// `mem_v2`.
fn conform(cell: Option<&str>) -> Result<()> {
    let mut command = cargo();
    command.args([
        "test",
        "--quiet",
        "--package",
        "creda_sim",
        "--test",
        "conform",
        "--",
    ]);
    command.args(
        ["--include-ignored", "--exact"]
            .iter()
            .take(if cell.is_some() { 2 } else { 1 }),
    );
    command.args(cell);
    run(&mut command)
}

fn cargo() -> Command {
    let mut command = Command::new(env::var("CARGO").unwrap_or_else(|_| "cargo".into()));
    command.current_dir(root());
    command
}

fn for_each_design(action: fn(&str) -> Result<()>) -> Result<()> {
    let designs = root().join("tests/designs");
    let mut names: Vec<String> = read_dir(&designs)?
        .into_iter()
        .filter(|path| path.is_dir())
        .filter_map(|path| Some(path.file_name()?.to_str()?.to_owned()))
        .collect();
    names.sort();
    if names.is_empty() {
        return Err(format!("no designs found in {}", designs.display()));
    }
    names.iter().try_for_each(|name| action(name))
}

/// Builds the reference for a design, then checks that `creda info` loads
/// it and counts the same cells as Yosys, or fails the way the design says
/// it must.
fn check(name: &str) -> Result<()> {
    reference(name)?;
    let root = root();
    let dir = root.join("tests/designs").join(name);
    let out = root.join("target/ref").join(name);
    let info = |cells_only: bool| -> Result<std::process::Output> {
        let mut command = cargo();
        command.args(["run", "--quiet", "--package", "creda_cli", "--", "info"]);
        if cells_only {
            command.arg("--cells");
        }
        command.arg(out.join("design.json"));
        command
            .output()
            .map_err(|e| format!("cannot run {command:?}: {e}"))
    };
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    let squeeze = |line: &str| line.split_whitespace().collect::<Vec<_>>().join(" ");

    let expect_error = dir.join("expect-load-error.txt");
    if expect_error.is_file() {
        let output = info(false)?;
        if output.status.success() {
            return Err(format!(
                "{name}: creda loaded a design that must be refused"
            ));
        }
        let stderr = text(&output.stderr);
        for wanted in read(&expect_error)?.lines().filter(|line| !line.is_empty()) {
            if !stderr.contains(wanted) {
                return Err(format!("{name}: the load error lacks `{wanted}`\n{stderr}"));
            }
        }
        println!("check {name}: ok, refused as expected");
        return Ok(());
    }

    let output = info(true)?;
    if !output.status.success() {
        return Err(format!(
            "{name}: creda info failed\n{}",
            text(&output.stderr)
        ));
    }
    let ours: Vec<String> = text(&output.stdout).lines().map(squeeze).collect();
    // Yosys prints one `<type> <count>` line per cell type after the totals.
    let mut yosys: Vec<String> = read(&out.join("stat_flat.txt"))?
        .lines()
        .map(squeeze)
        .filter(|line| {
            let mut words = line.split(' ');
            matches!(
                (words.next(), words.next(), words.next()),
                (Some(_), Some(count), None) if count.parse::<u32>().is_ok()
            )
        })
        .collect();
    yosys.sort();
    let mut sorted = ours.clone();
    sorted.sort();
    if sorted != yosys {
        return Err(format!(
            "{name}: cell counts differ from Yosys\n--- yosys\n{}\n--- creda\n{}",
            yosys.join("\n"),
            sorted.join("\n")
        ));
    }

    let expect_info = dir.join("expect-info.txt");
    if expect_info.is_file() {
        let output = info(false)?;
        let report: Vec<String> = text(&output.stdout).lines().map(squeeze).collect();
        for wanted in read(&expect_info)?
            .lines()
            .map(squeeze)
            .filter(|line| !line.is_empty())
        {
            if !report.contains(&wanted) {
                return Err(format!(
                    "{name}: creda info lacks the line `{wanted}`\n{}",
                    report.join("\n")
                ));
            }
        }
    }
    println!("check {name}: ok, {} cell types match Yosys", ours.len());
    Ok(())
}

fn read(path: &Path) -> Result<String> {
    fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))
}

/// Builds `target/ref/<name>/`:
///
/// - `design.json`  the netlist CReda loads
/// - `netlist.v`    the same netlist as instances of Yosys cells
/// - `stat.txt`     Yosys cell statistics per module
/// - `stat_flat.txt`  the same for the flattened design
/// - `ref.vcd`, `ref.log`  Icarus run of `netlist.v` with `simlib.v`
/// - `rtl.vcd`, `rtl.log`  Icarus run of the original sources
///
/// A design with no `tb.v` is elaborated but not simulated. Otherwise this
/// fails if the netlist run and the RTL run print different output, or if
/// either differs from the design's `expect.log`.
fn reference(name: &str) -> Result<()> {
    let root = root();
    let dir = root.join("tests/designs").join(name);
    let tb = dir.join("tb.v");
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
         tee -q -o {out}/stat.txt stat; \
         flatten -noscopeinfo; tee -q -o {out}/stat_flat.txt stat",
        sources = source_list.join(" "),
        elab = root.join("scripts/elab.ys").display(),
        out = out.display(),
    );
    run(Command::new("yosys").args(["-q", "-p", &script]))?;

    if !tb.is_file() {
        println!("ref {name}: ok, no testbench, {}", out.display());
        return Ok(());
    }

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
