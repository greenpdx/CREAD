//! Project automation.
//!
//! `cargo xtask ci` is the single definition of a green tree.
//!
//! `cargo xtask ref <design>` builds the references a design is checked
//! against: the Yosys netlist CReda loads, and Icarus Verilog runs of that
//! same netlist using Yosys's own cell models.
//!
//! `cargo xtask check <design>` then requires CReda to load the netlist,
//! count the same cells as Yosys, and match the reference waveforms.

use std::env;
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Output};

type Result<T> = std::result::Result<T, String>;

const USAGE: &str = "\
usage: cargo xtask <command>

  ci               everything below, plus format, lint and unit tests
  ref [design]     build the references for one design, or for all of them
  check [design]   build the references, then check creda against them
  project [name]   check a schematic project, or all of them
  conform [cell]   check cell kernels against the Yosys models under Icarus
  blocks           check the blocks of the library against Verilog under Icarus
  flow             send the four-bit adder to the LibreLane server; clean, as it was
  import           check `creda import` on the project that has a Verilog block
  fuzz [count]     run random netlists on both engines and under Icarus
  wasm             build for WebAssembly and check it against the native build
  bench [loops]    time every simulator on the PicoRV32 benchmark program
  web              build the web application, test it in a headless browser,
                   and simulate what the browser drew against its Verilog
  perf             time the editor on a schematic of 2,000 instances
";

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let result = match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["ci"] => ci(),
        ["ref"] => for_each_design(|name| reference(name).map(drop)),
        ["ref", design] => reference(design).map(drop),
        ["check"] => for_each_design(check),
        ["check", design] => check(design),
        ["project"] => for_each_in("tests/projects", project),
        ["project", name] => project(name),
        ["library"] => library(),
        ["import"] => imports(),
        ["blocks"] => blocks(),
        ["flow"] => flow(),
        ["conform"] => conform(None),
        ["conform", cell] => conform(Some(cell)),
        ["wasm"] => wasm(),
        ["web"] => web(),
        ["perf"] => perf(),
        ["bench"] => bench(20_000),
        ["bench", loops] => match loops.parse() {
            Ok(loops) => bench(loops),
            Err(_) => Err(format!("`{loops}` is not a loop count")),
        },
        ["fuzz"] => fuzz("1000"),
        ["fuzz", count] => fuzz(count),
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

fn cargo() -> Command {
    let mut command = Command::new(env::var("CARGO").unwrap_or_else(|_| "cargo".into()));
    command.current_dir(root());
    command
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
            "-p",
            "creda_schem",
            "-p",
            "creda_verilog",
            "-p",
            "creda_synth",
        ],
    ];
    for step in steps {
        run(cargo().args(step))?;
    }
    conform(None)?;
    fuzz("1000")?;
    for_each_design(check)?;
    for_each_in("tests/projects", project)?;
    library()?;
    imports()?;
    blocks()?;
    verilog()?;
    wasm()?;
    // A short run: that the simulators agree, not how fast they are.
    bench(400)?;
    web()
}

/// CReda's Verilog reader and writer on every Verilog file installed, and
/// the designs it writes still the same under Icarus and Yosys.
fn verilog() -> Result<()> {
    run(cargo().args([
        "test",
        "--quiet",
        "--package",
        "creda_verilog",
        "--",
        "--include-ignored",
        "--nocapture",
    ]))?;
    // And designs made into netlists by CReda, against Yosys's.
    run(cargo().args([
        "test",
        "--quiet",
        "--package",
        "creda_synth",
        "--",
        "--include-ignored",
        "--nocapture",
    ]))?;
    // And designs behind AXI4-Lite, as for an FPGA on AWS, against
    // themselves bare; and the HDK's CL folder made of one, from the HDK's
    // template as a build makes it: the HDK's f2 branch, as the build
    // machines take it, so a change to its template is seen here first.
    let hdk = std::path::Path::new("target/ext/aws-fpga");
    if !hdk.join("hdk/cl/examples/CL_TEMPLATE").is_dir() {
        let _ = std::fs::remove_dir_all(hdk);
        run(Command::new("git")
            .args([
                "clone",
                "--quiet",
                "--depth",
                "1",
                "--branch",
                "f2",
                "https://github.com/aws/aws-fpga.git",
            ])
            .arg(hdk))?;
    }
    run(cargo().args([
        "test",
        "--quiet",
        "--package",
        "creda_fpga",
        "--",
        "--include-ignored",
        "--nocapture",
    ]))
}

/// The blocks of the library against Verilog under Icarus: every block,
/// drawn, on random inputs, at every number of inputs it may have and
/// at several widths.
fn blocks() -> Result<()> {
    // The blocks; the conditions and values of state machines, and the
    // machines; and the protocols of the library, put to work.
    for test in ["blocks", "conditions", "fsm", "protocols", "testbench"] {
        run(cargo().args([
            "test",
            "--quiet",
            "--package",
            "creda_live",
            "--test",
            test,
            "--",
            "--include-ignored",
            "--nocapture",
        ]))?;
    }
    Ok(())
}

/// The LibreLane server: `creda flow doctor`, then the four-bit adder of
/// `tests/flow/adder4` sent as its job file has it, and taken back: clean
/// (no DRC, LVS or antenna errors, timing met), with the GDS, the netlist,
/// the picture and the metrics, and as many cells as it has always had.
/// Needs the server, so not in `ci`.
fn flow() -> Result<()> {
    let root = root();
    let doctor = creda(&[OsStr::new("flow"), OsStr::new("doctor")])?;
    print!("{}", String::from_utf8_lossy(&doctor.stdout));
    if !doctor.status.success() {
        return Err(format!(
            "flow: the server: {}",
            String::from_utf8_lossy(&doctor.stderr).trim()
        ));
    }
    let out = root.join("target/flow");
    let job = root.join("tests/flow/adder4/job.json");
    let output = creda(&[
        OsStr::new("flow"),
        OsStr::new("run"),
        OsStr::new("--job"),
        job.as_os_str(),
        OsStr::new("--quiet"),
        OsStr::new("--out"),
        out.as_os_str(),
    ])?;
    let text = String::from_utf8_lossy(&output.stdout);
    print!("{text}");
    if !output.status.success() {
        return Err(format!(
            "flow: the adder: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    let id = text
        .lines()
        .next()
        .and_then(|line| line.strip_prefix("run "))
        .and_then(|rest| rest.split(':').next())
        .ok_or("flow: no run id")?;
    let folder = out.join(id);
    for wanted in [
        "project/runs/run/final/gds/top.gds",
        "project/runs/run/final/nl/top.nl.v",
        "project/runs/run/final/render/top.png",
        "project/runs/run/final/metrics.json",
        "reports/synthesis/stat.rpt",
        "reports/timing/summary.rpt",
    ] {
        if !folder.join(wanted).is_file() {
            return Err(format!("flow: the adder's results have no {wanted}"));
        }
    }
    if !text
        .lines()
        .any(|line| line.split_whitespace().collect::<Vec<_>>() == ["cells", "124"])
    {
        return Err("flow: the adder is not 124 cells, as it was".to_owned());
    }
    // The run in the server's list, and one file read the one way, the
    // same as the one taken back with the rest.
    let runs = creda(&[
        OsStr::new("flow"),
        OsStr::new("runs"),
        OsStr::new("--limit"),
        OsStr::new("20"),
    ])?;
    if !String::from_utf8_lossy(&runs.stdout)
        .lines()
        .any(|line| line.starts_with(id))
    {
        return Err(format!("flow: run {id} is not in the server's list"));
    }
    let report = "reports/synthesis/stat.rpt";
    let got = creda(&[
        OsStr::new("flow"),
        OsStr::new("get"),
        OsStr::new(id),
        OsStr::new(report),
    ])?;
    if !got.status.success() || got.stdout != std::fs::read(folder.join(report)).unwrap_or_default()
    {
        return Err(format!(
            "flow: `{report}` read alone is not the one taken back"
        ));
    }
    println!(
        "flow: the adder hardened, clean, 124 cells, its results in {}",
        folder.display()
    );
    Ok(())
}

/// `creda import`, on a copy of the project that has a Verilog block:
/// importing the kept Verilog again writes the kept netlist, byte for
/// byte; what is not something the simulator runs is refused and
/// nothing written; and Verilog changed after it was imported is
/// reported.
fn imports() -> Result<()> {
    let root = root();
    let kept = root.join("tests/projects/vblock");
    let work = root.join("target/import");
    if work.exists() {
        fs::remove_dir_all(&work).map_err(|e| format!("{}: {e}", work.display()))?;
    }
    let copy = work.join("vblock");
    for folder in ["modules", "verilog"] {
        fs::create_dir_all(copy.join(folder)).map_err(|e| format!("{}: {e}", copy.display()))?;
        for path in read_dir(&kept.join(folder))? {
            let to = copy.join(folder).join(path.file_name().expect("a file"));
            fs::copy(&path, &to).map_err(|e| format!("{}: {e}", to.display()))?;
        }
    }
    let toml = copy.join("creda.toml");
    fs::copy(kept.join("creda.toml"), &toml).map_err(|e| format!("{}: {e}", toml.display()))?;
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    let read = |path: &Path| fs::read(path).map_err(|e| format!("{}: {e}", path.display()));
    // Runs `creda import` on the copy with these arguments after it.
    let import = |args: &[&OsStr]| -> Result<(bool, String)> {
        let mut all: Vec<&OsStr> = vec!["import".as_ref(), copy.as_os_str()];
        all.extend(args);
        let output = creda(&all)?;
        Ok((output.status.success(), text(&output.stderr)))
    };
    let netlist = copy.join("verilog/store.json");
    let before = read(&netlist)?;

    // The same Verilog, the same module, the same value: the same file.
    let source = root.join("tests/designs/vblock/store.v");
    let again = [
        source.as_os_str(),
        "--top".as_ref(),
        "store".as_ref(),
        "--param".as_ref(),
        "W=8".as_ref(),
    ];
    let (done, said) = import(&again)?;
    if !done {
        return Err(format!("import: the kept Verilog should import\n{said}"));
    }
    if read(&netlist)? != before {
        return Err(format!(
            "import: importing tests/designs/vblock/store.v again does not write the netlist kept in {}",
            kept.display()
        ));
    }
    println!("import: the kept Verilog imported again writes the kept netlist");

    // Refused, each with its reason, and nothing written.
    let print = root.join("tests/designs/reject_print/reject_print.v");
    let missing = work.join("missing.v");
    fs::write(
        &missing,
        "module missing(input a, output y);\n  absent u (.a(a), .y(y));\nendmodule\n",
    )
    .map_err(|e| format!("{}: {e}", missing.display()))?;
    let refusals: [(&str, Vec<&OsStr>, &str); 4] = [
        (
            "a cell the simulator has no model of",
            vec![print.as_os_str()],
            "has unsupported type `$print`",
        ),
        (
            "a module that is not there",
            vec![missing.as_os_str()],
            "Yosys refused it:",
        ),
        (
            "the name of a block of the library",
            vec![source.as_os_str(), "--as".as_ref(), "add".as_ref()],
            "`add` is a block of the library",
        ),
        (
            "the name of a module that is drawn",
            vec![source.as_os_str(), "--as".as_ref(), "vblock".as_ref()],
            "the project has a module `vblock` drawn already",
        ),
    ];
    for (what, args, reason) in refusals {
        let (done, said) = import(&args)?;
        if done || !said.contains(reason) {
            return Err(format!(
                "import: {what} should be refused with `{reason}`\n{said}"
            ));
        }
    }
    let mut left: Vec<String> = read_dir(&copy.join("verilog"))?
        .iter()
        .filter_map(|path| Some(path.file_name()?.to_str()?.to_owned()))
        .collect();
    left.sort();
    if left != ["store.json", "store.v"] || read(&netlist)? != before {
        return Err(format!("import: a refusal wrote something: {left:?}"));
    }
    println!("import: four that cannot be are refused, each with why, and nothing is written");

    // Verilog of more than one module, one inside the other at two
    // widths: all of them come in as the one block, and the project is
    // still something the simulator runs.
    let nested = root.join("tests/designs/hier/hier.v");
    let (done, said) = import(&[nested.as_os_str(), "--top".as_ref(), "hier".as_ref()])?;
    if !done {
        return Err(format!(
            "import: Verilog of several modules should import\n{said}"
        ));
    }
    let checked = creda(&["check".as_ref(), copy.as_os_str()])?;
    if !checked.status.success() {
        return Err(format!(
            "import: the project should still check with a second block in it\n{}",
            text(&checked.stderr)
        ));
    }
    // And it lowers when placed: a module that holds one, written here.
    let holder = "Module(\n  name: \"holds\",\n  ports: [\n    Port(id: \"p_clk\", name: \"clk\", dir: In, width: 1),\n    Port(id: \"p_a\", name: \"a\", dir: In, width: 8),\n    Port(id: \"p_b\", name: \"b\", dir: In, width: 8),\n    Port(id: \"p_sub\", name: \"sub\", dir: In, width: 1),\n    Port(id: \"p_r\", name: \"r\", dir: Out, width: 8),\n  ],\n  instances: [\n    Inst(id: \"u_h\", name: \"h\", of: \"hier\", conn: {\"a\": \"p_a\", \"b\": \"p_b\", \"clk\": \"p_clk\", \"r8\": \"p_r\", \"sub\": \"p_sub\"}),\n  ],\n)\n";
    let path = copy.join("modules/holds.ron");
    fs::write(&path, holder).map_err(|e| format!("{}: {e}", path.display()))?;
    let toml =
        text(&read(&copy.join("creda.toml"))?).replace("top = \"vblock\"", "top = \"holds\"");
    fs::write(copy.join("creda.toml"), toml).map_err(|e| e.to_string())?;
    let checked = creda(&["check".as_ref(), copy.as_os_str()])?;
    let summary = text(&checked.stdout);
    if !checked.status.success() || !summary.contains("top `holds`") {
        return Err(format!(
            "import: a module that places the block of several modules should be a circuit\n{}{summary}",
            text(&checked.stderr)
        ));
    }
    println!(
        "import: Verilog of several modules is one block: {}",
        summary.lines().next().unwrap_or_default()
    );

    // The Verilog changed under its netlist.
    let verilog = copy.join("verilog/store.v");
    let changed = text(&read(&verilog)?).replace("rdata <= mem[raddr];", "rdata <= ~mem[raddr];");
    fs::write(&verilog, changed).map_err(|e| format!("{}: {e}", verilog.display()))?;
    let checked = creda(&["check".as_ref(), copy.as_os_str()])?;
    let said = text(&checked.stderr);
    if checked.status.success()
        || !said.contains("is not the Verilog that verilog/store.json was made from")
    {
        return Err(format!(
            "import: Verilog changed after it was imported should fail `creda check`\n{said}"
        ));
    }
    println!("import: Verilog changed after it was imported is reported by `creda check`");

    // Without Yosys: the block made by CReda runs the project's
    // testbench to what it printed with Yosys's.
    let fresh = work.join("vblock_creda");
    for folder in ["modules", "verilog"] {
        fs::create_dir_all(fresh.join(folder)).map_err(|e| format!("{}: {e}", fresh.display()))?;
        for path in read_dir(&kept.join(folder))? {
            let to = fresh.join(folder).join(path.file_name().expect("a file"));
            fs::copy(&path, &to).map_err(|e| format!("{}: {e}", to.display()))?;
        }
    }
    fs::copy(kept.join("creda.toml"), fresh.join("creda.toml")).map_err(|e| e.to_string())?;
    let bench = root.join("tests/designs/vblock/tb.v");
    let expected = text(&read(&root.join("tests/designs/vblock/expect.log"))?);
    let play = || -> Result<String> {
        let output = creda(&["play".as_ref(), fresh.as_os_str(), bench.as_os_str()])?;
        if !output.status.success() {
            return Err(format!(
                "import: `creda play` failed\n{}",
                text(&output.stderr)
            ));
        }
        Ok(text(&output.stdout))
    };
    let printed = |said: &str| -> Vec<String> {
        said.lines()
            .filter(|line| line.starts_with("word "))
            .map(str::to_owned)
            .collect()
    };
    let with_yosys = play()?;
    let output = creda(&[
        "import".as_ref(),
        fresh.as_os_str(),
        source.as_os_str(),
        "--top".as_ref(),
        "store".as_ref(),
        "--param".as_ref(),
        "W=8".as_ref(),
        "--creda".as_ref(),
    ])?;
    if !output.status.success() || !text(&output.stdout).contains("the netlist CReda made of it") {
        return Err(format!(
            "import: `--creda` should import the block\n{}{}",
            text(&output.stdout),
            text(&output.stderr)
        ));
    }
    let kept_json = text(&read(&fresh.join("verilog/store.json"))?);
    if !kept_json.contains("\"creator\": \"CReda\"") {
        return Err("import: `--creda` should keep CReda's netlist".into());
    }
    let with_creda = play()?;
    if printed(&with_creda) != printed(&with_yosys)
        || printed(&with_creda) != printed(&expected)
        || printed(&expected).is_empty()
    {
        return Err(format!(
            "import: the block CReda made should print what Yosys's did\nYosys's:\n{with_yosys}\nCReda's:\n{with_creda}"
        ));
    }
    let checked = creda(&["check".as_ref(), fresh.as_os_str()])?;
    if !checked.status.success() {
        return Err(format!(
            "import: a block CReda made should check\n{}",
            text(&checked.stderr)
        ));
    }
    println!(
        "import: made by CReda, not Yosys, the block runs the testbench to what it printed with Yosys's: {} lines",
        printed(&expected).len()
    );
    Ok(())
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
    command.arg("--include-ignored");
    if let Some(cell) = cell {
        command.args(["--exact", cell]);
    }
    run(&mut command)
}

/// Runs `count` random netlists of each kind: loose ones on both engines,
/// strict ones on both engines and under Icarus Verilog. `FUZZ_SEED` sets
/// the first seed.
fn fuzz(count: &str) -> Result<()> {
    let mut command = cargo();
    command.args([
        "test",
        "--quiet",
        "--release",
        "--package",
        "creda_sim",
        "--test",
        "fuzz",
        "--",
    ]);
    command
        .args(["--include-ignored", "--nocapture"])
        .env("FUZZ_COUNT", count);
    run(&mut command)
}

/// Builds CReda as a WebAssembly package and runs every testbench of
/// every design through it under Node. The waveforms it writes must be
/// byte for byte what the native `creda sim` writes, on both engines.
/// Needs the references, so run `cargo xtask check` or `ref` first.
fn wasm() -> Result<()> {
    let root = root();
    let package = root.join("target/wasm/pkg");
    run(Command::new("wasm-pack")
        .args(["--quiet", "build"])
        .arg(root.join("crates/creda_web"))
        .args(["--release", "--target", "nodejs", "--out-dir"])
        .arg(&package))?;
    let script = root.join("scripts/wasm_sim.mjs");
    let out = root.join("target/wasm/out");
    fs::create_dir_all(&out).map_err(|e| format!("{}: {e}", out.display()))?;
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();

    let mut names: Vec<PathBuf> = read_dir(&root.join("tests/designs"))?;
    names.sort();
    let (mut runs, mut native_ms, mut wasm_ms) = (0, 0.0, 0.0);
    for dir in names.iter().filter(|dir| dir.is_dir()) {
        let name = dir.file_name().and_then(OsStr::to_str).unwrap_or_default();
        let refs = root.join("target/ref").join(name);
        let design = refs.join("design.json");
        for bench in benches(dir)? {
            let reference = refs.join(format!("{}.vcd", bench.stem("ref")));
            if !reference.is_file() {
                return Err(format!(
                    "{} is missing; run `cargo xtask ref` first",
                    reference.display()
                ));
            }
            for engine in ["event", "level", "fast"] {
                let label = format!("{} {engine}", bench.label(name));
                let native = out.join(format!("{name}_{}_{engine}_native.vcd", bench.stem("tb")));
                let web =
                    native.with_file_name(format!("{name}_{}_{engine}_wasm.vcd", bench.stem("tb")));
                let args: [&OsStr; 8] = [
                    "sim".as_ref(),
                    design.as_os_str(),
                    "--ref".as_ref(),
                    reference.as_os_str(),
                    "--engine".as_ref(),
                    engine.as_ref(),
                    "--vcd".as_ref(),
                    native.as_os_str(),
                ];
                let output = creda(&args)?;
                if !output.status.success() {
                    return Err(format!(
                        "{label}: creda sim failed\n{}",
                        text(&output.stderr)
                    ));
                }
                // The last line is "took <n> ms".
                let took = |stdout: &str| -> f64 {
                    let word = stdout
                        .lines()
                        .last()
                        .and_then(|line| line.split_whitespace().nth(1));
                    word.and_then(|number| number.parse().ok()).unwrap_or(0.0)
                };
                let native_took = took(&text(&output.stdout));

                let mut node = Command::new("node");
                node.arg(&script)
                    .arg(&package)
                    .arg(&design)
                    .arg(&reference)
                    .arg(&web)
                    .arg(engine);
                let output = node
                    .output()
                    .map_err(|e| format!("cannot run {node:?}: {e}"))?;
                if !output.status.success() {
                    return Err(format!(
                        "{label}: the WebAssembly run failed\n{}",
                        text(&output.stderr)
                    ));
                }
                let wasm_took: f64 = text(&output.stdout).trim().parse().unwrap_or(0.0);

                let (ours, theirs) = (
                    fs::read(&native).map_err(|e| format!("{}: {e}", native.display()))?,
                    fs::read(&web).map_err(|e| format!("{}: {e}", web.display()))?,
                );
                if ours != theirs {
                    return Err(format!(
                        "{label}: native and WebAssembly waveforms differ: {} and {}",
                        native.display(),
                        web.display()
                    ));
                }
                println!(
                    "wasm {label}: identical, {} bytes; native {native_took:.1} ms, wasm {wasm_took:.1} ms",
                    ours.len()
                );
                runs += 1;
                native_ms += native_took;
                wasm_ms += wasm_took;
            }
        }
    }
    println!(
        "wasm: {runs} runs identical; native {native_ms:.0} ms in all, wasm {wasm_ms:.0} ms, {:.1} times as long",
        wasm_ms / native_ms.max(0.001)
    );
    Ok(())
}

/// Builds the web application in `web/` and runs its browser test: the
/// WebAssembly package for browsers, the exact npm packages the lock file
/// names, a type check and bundle, and then a headless Chromium opening
/// the result.
fn web() -> Result<()> {
    let root = root();
    let app = root.join("web");
    println!("web: build the WebAssembly package");
    run(Command::new("wasm-pack")
        .args(["--quiet", "build"])
        .arg(root.join("crates/creda_web"))
        .args(["--release", "--target", "web", "--out-dir"])
        .arg(app.join("pkg")))?;
    let npm = |what: &str, args: &[&str]| {
        println!("web: {what}");
        run(Command::new("npm").args(args).current_dir(&app))
    };
    npm(
        "install packages",
        &["ci", "--silent", "--no-audit", "--no-fund"],
    )?;
    npm("check types and bundle", &["run", "--silent", "build"])?;
    npm("test in a browser", &["run", "--silent", "test"])?;
    println!("web: hierarchy in a browser");
    run(Command::new("node")
        .arg("tests/levels.mjs")
        .current_dir(&app))?;
    println!("web: a block made in a browser");
    run(Command::new("node")
        .arg("tests/block.mjs")
        .current_dir(&app))?;
    println!("web: taps and joins in a browser");
    run(Command::new("node").arg("tests/taps.mjs").current_dir(&app))?;
    run(Command::new("node").arg("tests/join.mjs").current_dir(&app))?;
    println!("web: gates of several inputs in a browser");
    run(Command::new("node")
        .arg("tests/gates.mjs")
        .current_dir(&app))?;
    println!("web: a Verilog block in a browser");
    run(Command::new("node")
        .arg("tests/verilog.mjs")
        .current_dir(&app))?;
    println!("web: a module placed from the library in a browser");
    run(Command::new("node")
        .arg("tests/library.mjs")
        .current_dir(&app))?;
    println!("web: switches, buttons, clocks, lamps and digits in a browser");
    run(Command::new("node")
        .arg("tests/panel.mjs")
        .current_dir(&app))?;
    println!("web: inputs typed on the sheet, in a browser");
    run(Command::new("node")
        .arg("tests/sheet_field.mjs")
        .current_dir(&app))?;
    println!("web: an input set in the waveform, from a time");
    run(Command::new("node")
        .arg("tests/wave_set.mjs")
        .current_dir(&app))?;
    println!("web: Verilog imported in the page, made into a block without Yosys");
    run(Command::new("node")
        .arg("tests/import_verilog.mjs")
        .current_dir(&app))?;
    println!("web: the Verilog blocks, the project's and the library of this browser");
    run(Command::new("node")
        .arg("tests/blocks.mjs")
        .current_dir(&app))?;
    println!("web: the ALU demo the page opens with, in a browser");
    run(Command::new("node").arg("tests/demo.mjs").current_dir(&app))?;
    println!("web: the menu of a right click in a browser");
    run(Command::new("node").arg("tests/menu.mjs").current_dir(&app))?;
    println!("web: the page held to good practice: boxes, keys, trackpad, panels, focus");
    run(Command::new("node").arg("tests/ui.mjs").current_dir(&app))?;
    println!("web: the ALU in a browser");
    run(Command::new("node").arg("tests/alu.mjs").current_dir(&app))?;
    println!("web: breakpoints stopping runs at full speed and at 1000 a second, in a browser");
    run(Command::new("node")
        .arg("tests/breaks.mjs")
        .current_dir(&app))?;
    println!("web: the page put back as it was left on a reload, and Start fresh, in a browser");
    run(Command::new("node")
        .arg("tests/restore.mjs")
        .current_dir(&app))?;
    println!("web: the Flow view against a stand-in LibreLane server, in a browser");
    run(Command::new("node").arg("tests/flow.mjs").current_dir(&app))?;
    println!("web: the AWS FPGA view against the real agent, AWS and the F2 stood in for");
    run(cargo().args(["build", "--quiet", "--release", "--package", "creda_cli"]))?;
    run(Command::new("node")
        .arg("tests/aws.mjs")
        .env("CREDA_BIN", root.join("target/release/creda"))
        .current_dir(&app))?;
    println!("web: a memory and its file in a browser");
    run(Command::new("node")
        .arg("tests/memory.mjs")
        .current_dir(&app))?;
    // What is drawn is what is simulated: the browser draws two designs
    // and saves them, and each must then behave as its Verilog does.
    let drawn = root.join("target/drawn");
    println!("web: draw a counter and a small ALU in a browser");
    run(Command::new("node")
        .arg("tests/draw.mjs")
        .arg(&drawn)
        .current_dir(&app))?;
    for name in ["counter", "mini_alu"] {
        project_in(&drawn.join(name), name)?;
    }
    // A state machine drawn by hand: it must behave as the Verilog of
    // `detector` does, its state too.
    println!("web: draw the detector of 1011 as a state machine in a browser");
    run(Command::new("node")
        .arg("tests/fsm.mjs")
        .arg(&drawn)
        .current_dir(&app))?;
    project_in(&drawn.join("detector"), "detector")?;
    // A state machine of the library and its timer, placed and wired in
    // a blank project: it must behave as the Verilog of `crossing` does.
    println!("web: a crossing drawn from the library's state machine, in a browser");
    run(Command::new("node")
        .arg("tests/crossing.mjs")
        .arg(&drawn)
        .current_dir(&app))?;
    project_in(&drawn.join("crossing"), "crossing")?;
    println!("web: a state machine set out in tables and maps, in a browser");
    run(Command::new("node")
        .arg("tests/fsm_tables.mjs")
        .current_dir(&app))?;
    println!("web: a state machine simulated inside a schematic, in a browser");
    run(Command::new("node")
        .arg("tests/fsm_sim.mjs")
        .current_dir(&app))?;
    // A hierarchy drawn two ways: from the bottom up, and flat and then
    // made into blocks. Each must behave as the Verilog of `levels`
    // does; and the first, whose names are the Verilog's at every
    // level, must match on every signal of every instance.
    println!("web: draw a design of three levels in a browser, two ways, and measure");
    run(Command::new("node")
        .arg("tests/hier.mjs")
        .arg(&drawn)
        .current_dir(&app))?;
    for name in ["levels_up", "levels_blocks"] {
        project_in(&drawn.join(name), "levels")?;
    }
    let up = drawn.join("levels_up");
    let reference = root.join("target/ref/levels/ref.vcd");
    let compared = creda(&[
        "compare".as_ref(),
        up.as_os_str(),
        "--ref".as_ref(),
        reference.as_os_str(),
    ])?;
    let summary = String::from_utf8_lossy(&compared.stdout).into_owned();
    if !summary.starts_with("match: 38 signals ") {
        return Err(format!(
            "levels drawn from the bottom up: every one of its 38 signals should match, at all three levels\n{summary}"
        ));
    }
    println!(
        "drawn levels_up: every signal of every instance: {}",
        summary.lines().next().unwrap_or_default()
    );
    driven()?;
    benched()
}

/// The testbench in the page: a browser makes, marks, formats and runs
/// testbenches on the counter, its own among them, and saves the run's
/// VCD. That VCD must say of every port what Icarus Verilog's does, and
/// be what `creda play` writes of the same testbench, byte for byte.
fn benched() -> Result<()> {
    let root = root();
    let out = root.join("target/benched");
    println!("web: the testbench in a browser");
    run(Command::new("node")
        .arg("tests/bench.mjs")
        .arg(&out)
        .current_dir(root.join("web")))?;
    println!("web: the serial console in a browser");
    run(Command::new("node")
        .arg("tests/console.mjs")
        .current_dir(root.join("web")))?;
    let project = root.join("tests/projects/counter");
    let reference = root.join("target/ref/counter/ref.vcd");
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    let must = |what: &str, args: &[&OsStr]| -> Result<String> {
        let output = creda(args)?;
        match output.status.success() {
            true => Ok(text(&output.stdout)),
            false => Err(format!("benched: {what} failed\n{}", text(&output.stderr))),
        }
    };
    let (saved, played) = (out.join("bench.vcd"), out.join("played.vcd"));
    let same = must(
        "the testbench's VCD from the page against Icarus",
        &[
            "same".as_ref(),
            project.as_os_str(),
            saved.as_os_str(),
            "--ref".as_ref(),
            reference.as_os_str(),
        ],
    )?;
    println!(
        "benched: the testbench's run from the page and Icarus: {}",
        same.lines().next().unwrap_or_default()
    );
    let bench = root.join("tests/designs/counter/tb.v");
    must(
        "the testbench played from the command line",
        &[
            "play".as_ref(),
            project.as_os_str(),
            bench.as_os_str(),
            "--vcd".as_ref(),
            played.as_os_str(),
        ],
    )?;
    let read = |path: &Path| fs::read(path).map_err(|e| format!("{}: {e}", path.display()));
    if read(&saved)? != read(&played)? {
        return Err(format!(
            "benched: {} and {} differ: the page and `creda play` ran the same testbench to different VCDs",
            saved.display(),
            played.display()
        ));
    }
    println!(
        "benched: the page and `creda play` write the same VCD of it: {} bytes",
        read(&saved)?.len()
    );
    Ok(())
}

/// End to end: a browser drives the counter through its testbench's
/// sequence and saves the run from the page, as a VCD file and as a
/// bench file. The VCD must say of every port what Icarus Verilog's
/// does, at every instant; and the bench, played from the command line,
/// must write that same file, byte for byte. The browser then measures
/// the page while a simulation runs, and prints what it found.
fn driven() -> Result<()> {
    let root = root();
    let out = root.join("target/driven");
    println!("web: drive the counter in a browser, and measure");
    run(Command::new("node")
        .arg("tests/end.mjs")
        .arg(&out)
        .current_dir(root.join("web")))?;
    let project = root.join("tests/projects/counter");
    let reference = root.join("target/ref/counter/ref.vcd");
    if !reference.is_file() {
        return Err(format!(
            "{} is missing; run `cargo xtask ref counter` first",
            reference.display()
        ));
    }
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    let must = |what: &str, args: &[&OsStr]| -> Result<String> {
        let output = creda(args)?;
        match output.status.success() {
            true => Ok(text(&output.stdout)),
            false => Err(format!("driven: {what} failed\n{}", text(&output.stderr))),
        }
    };
    let (saved, played) = (out.join("counter.vcd"), out.join("played.vcd"));
    let same = must(
        "the VCD from the page against Icarus",
        &[
            "same".as_ref(),
            project.as_os_str(),
            saved.as_os_str(),
            "--ref".as_ref(),
            reference.as_os_str(),
        ],
    )?;
    println!(
        "driven: the VCD from the page and Icarus: {}",
        same.lines().next().unwrap_or_default()
    );
    must(
        "the bench from the page, played",
        &[
            "play".as_ref(),
            project.as_os_str(),
            out.join("bench.ron").as_os_str(),
            "--vcd".as_ref(),
            played.as_os_str(),
        ],
    )?;
    let read = |path: &Path| fs::read(path).map_err(|e| format!("{}: {e}", path.display()));
    if read(&saved)? != read(&played)? {
        return Err(format!(
            "driven: {} and {} differ: the bench saved from the page, played from the command line, does not write the VCD the page saved",
            saved.display(),
            played.display()
        ));
    }
    println!(
        "driven: the bench from the page, played from the command line, writes the same VCD: {} bytes",
        read(&saved)?.len()
    );
    Ok(())
}

/// Times the editor on a schematic of 2,000 instances made by rule,
/// natively, and a session running flat out; then panning and zooming
/// in a headless browser. Needs the application built, by `cargo xtask
/// web`, which also measures the page while a simulation runs.
fn perf() -> Result<()> {
    run(cargo().args([
        "run",
        "--quiet",
        "--release",
        "-p",
        "creda_schem",
        "--example",
        "perf",
    ]))?;
    run(cargo().args([
        "run",
        "--quiet",
        "--release",
        "-p",
        "creda_live",
        "--example",
        "perf",
    ]))?;
    run(Command::new("node")
        .arg("tests/perf.mjs")
        .current_dir(root().join("web")))
}

/// One simulator's run of the benchmark program.
struct Timing {
    name: &'static str,
    loops: u64,
    /// What the program wrote and how it ended.
    outcome: String,
    cycles: u64,
    seconds: f64,
}

/// Splits a benchmark report into its outcome, cycle count and, if the
/// simulator timed itself, seconds.
fn read_report(text: &str) -> Result<(String, u64, Option<f64>)> {
    let outcome: String = text
        .lines()
        .filter(|line| line.starts_with("OUT ") || *line == "TRAP")
        .map(|line| format!("{line} "))
        .collect();
    let cycles = text
        .lines()
        .find_map(|line| line.strip_prefix("CYCLES ")?.parse().ok());
    let seconds = text
        .lines()
        .find_map(|line| line.split_once(" s,")?.0.parse().ok());
    match cycles {
        Some(cycles) => Ok((outcome.trim_end().to_owned(), cycles, seconds)),
        None => Err(format!("no cycle count in:\n{text}")),
    }
}

/// Times every simulator on the PicoRV32 benchmark program: creda's three
/// engines natively and its fast engine as WebAssembly, Icarus Verilog on
/// the RTL and on the cell netlist, and Verilator. `loops` is the count
/// for creda's fast engine; slower and faster simulators get fewer or
/// more, so each runs for a comparable time. Every run must write the
/// same checksum, in the same number of clock cycles, as creda's fast
/// engine does for that loop count.
fn bench(loops: u64) -> Result<()> {
    reference("picorv32")?;
    let root = root();
    let dir = root.join("tests/designs/picorv32");
    let refs = root.join("target/ref/picorv32");
    let out = root.join("target/bench");
    fs::create_dir_all(&out).map_err(|e| format!("{}: {e}", out.display()))?;
    let (design, hex) = (refs.join("design.json"), refs.join("bench.hex"));
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    let finished = |command: &mut Command| -> Result<(String, f64)> {
        let started = std::time::Instant::now();
        let output = command
            .output()
            .map_err(|e| format!("cannot run {command:?}: {e}"))?;
        if !output.status.success() {
            return Err(format!("{command:?} failed\n{}", text(&output.stderr)));
        }
        Ok((text(&output.stdout), started.elapsed().as_secs_f64()))
    };

    let native = |name: &'static str, engine: &str, loops: u64| -> Result<Timing> {
        let loops_text = loops.to_string();
        let args: [&OsStr; 7] = [
            "bench".as_ref(),
            design.as_os_str(),
            "--hex".as_ref(),
            hex.as_os_str(),
            "--loops".as_ref(),
            loops_text.as_ref(),
            "--engine".as_ref(),
        ];
        let mut command = cargo();
        command
            .args([
                "run",
                "--quiet",
                "--release",
                "--package",
                "creda_cli",
                "--",
            ])
            .args(args)
            .arg(engine);
        let (report, _) = finished(&mut command)?;
        let (outcome, cycles, seconds) = read_report(&report)?;
        Ok(Timing {
            name,
            loops,
            outcome,
            cycles,
            seconds: seconds.unwrap_or(0.0),
        })
    };
    let slow = (loops / 20).max(20);
    println!("bench: creda, native");
    let mut timings = vec![
        native("creda fast", "fast", loops)?,
        native("creda level", "level", slow)?,
        native("creda event", "event", slow)?,
    ];

    println!("bench: creda, WebAssembly");
    let package = root.join("target/wasm/pkg");
    run(Command::new("wasm-pack")
        .args(["--quiet", "build"])
        .arg(root.join("crates/creda_web"))
        .args(["--release", "--target", "nodejs", "--out-dir"])
        .arg(&package))?;
    let mut node = Command::new("node");
    node.arg(root.join("scripts/wasm_bench.mjs"))
        .arg(&package)
        .arg(&design)
        .arg(&hex)
        .arg(loops.to_string());
    let (report, _) = finished(&mut node)?;
    let (outcome, cycles, seconds) = read_report(&report)?;
    timings.push(Timing {
        name: "creda fast, WebAssembly",
        loops,
        outcome,
        cycles,
        seconds: seconds.unwrap_or(0.0),
    });

    // Icarus times include starting the simulator, which is small beside
    // these runs.
    let icarus = |name: &'static str,
                  stem: &str,
                  loops: u64,
                  inputs: &[&Path],
                  tops: &[&str]|
     -> Result<Timing> {
        let vvp = out.join(format!("{stem}.vvp"));
        let mut compile = Command::new("iverilog");
        compile.args(["-g2012", "-s", "tb"]);
        for top in tops {
            compile.args(["-s", top]);
        }
        run(compile.arg("-o").arg(&vvp).args(inputs))?;
        let mut command = Command::new("vvp");
        command
            .arg("-n")
            .arg(&vvp)
            .arg(format!("+hex={}", hex.display()));
        command.arg(format!("+loops={loops}")).arg("+cycles");
        let (report, seconds) = finished(&mut command)?;
        let (outcome, cycles, _) = read_report(&report)?;
        Ok(Timing {
            name,
            loops,
            outcome,
            cycles,
            seconds,
        })
    };
    println!("bench: Icarus Verilog");
    let tb = dir.join("tb_bench.v");
    let (rtl, netlist) = (dir.join("picorv32.v"), refs.join("netlist.v"));
    let (cells, power_up) = (simlib()?, refs.join("power_up_x.v"));
    timings.push(icarus(
        "Icarus, RTL",
        "rtl",
        (loops / 2).max(20),
        &[&tb, &rtl],
        &[],
    )?);
    timings.push(icarus(
        "Icarus, cell netlist",
        "netlist",
        slow,
        &[&tb, &netlist, &cells, &power_up],
        &["power_up"],
    )?);

    println!("bench: Verilator");
    let model = out.join("verilator");
    run(Command::new("verilator")
        .args([
            "--cc",
            "--exe",
            "--build",
            "-O3",
            "--x-assign",
            "fast",
            "--x-initial",
            "fast",
            "-Wno-fatal",
        ])
        .args([
            "-CFLAGS",
            "-O3",
            "--top-module",
            "picorv32",
            "-o",
            "vpicorv32",
            "-Mdir",
        ])
        .arg(&model)
        .arg(&rtl)
        .arg(dir.join("bench/verilator_main.cpp"))
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null()))?;
    let many = loops * 20;
    let (report, _) = finished(
        Command::new(model.join("vpicorv32"))
            .arg(&hex)
            .arg(many.to_string()),
    )?;
    let (outcome, cycles, seconds) = read_report(&report)?;
    timings.push(Timing {
        name: "Verilator",
        loops: many,
        outcome,
        cycles,
        seconds: seconds.unwrap_or(0.0),
    });

    // Every simulator must agree with creda's fast engine at its own loop
    // count, in what the program wrote and in clock cycles.
    for timing in &timings[1..] {
        let ours = match timing.loops == loops {
            true => (timings[0].outcome.clone(), timings[0].cycles),
            false => {
                let check = native("creda fast", "fast", timing.loops)?;
                (check.outcome, check.cycles)
            }
        };
        if (timing.outcome.as_str(), timing.cycles) != (ours.0.as_str(), ours.1) {
            return Err(format!(
                "{} disagrees with creda fast at {} loops:\n  {}: {} in {} cycles\n  creda fast: {} in {} cycles",
                timing.name,
                timing.loops,
                timing.name,
                timing.outcome,
                timing.cycles,
                ours.0,
                ours.1
            ));
        }
    }

    let rate = |timing: &Timing| timing.cycles as f64 / timing.seconds.max(1e-9);
    let base = rate(&timings[0]);
    println!(
        "\n{:<26} {:>12} {:>9} {:>16} {:>12}",
        "simulator", "cycles", "seconds", "cycles/second", "creda fast=1"
    );
    for timing in &timings {
        println!(
            "{:<26} {:>12} {:>9.2} {:>16.0} {:>12.2}",
            timing.name,
            timing.cycles,
            timing.seconds,
            rate(timing),
            rate(timing) / base
        );
    }
    println!(
        "\nall {} runs wrote the same checksums in the same numbers of cycles",
        timings.len()
    );
    Ok(())
}

fn for_each_design(action: fn(&str) -> Result<()>) -> Result<()> {
    for_each_in("tests/designs", action)
}

/// Checks a schematic project in `tests/projects`: its files must be in
/// the form creda writes, it must make a circuit, and if a design of the
/// same name is in `tests/designs`, it must match that design's Icarus
/// references on every signal they share, as the Verilog does. Run
/// `cargo xtask ref <name>` first for those references.
fn project(name: &str) -> Result<()> {
    project_in(&root().join("tests/projects").join(name), name)
}

/// The library project, `library/`: the modules that come with the
/// tool. Its top places every one, and is checked against the design
/// `everything`, whose Verilog is written apart from the drawings.
fn library() -> Result<()> {
    project_in(&root().join("library"), "everything")
}

/// The same for a project in any folder, against the design `name`.
fn project_in(dir: &Path, name: &str) -> Result<()> {
    let root = root();
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    let must = |what: &str, args: &[&OsStr]| -> Result<String> {
        let output = creda(args)?;
        match output.status.success() {
            true => Ok(text(&output.stdout)),
            false => Err(format!(
                "project {name}: {what} failed\n{}",
                text(&output.stderr)
            )),
        }
    };
    must(
        "fmt --check",
        &["fmt".as_ref(), "--check".as_ref(), dir.as_os_str()],
    )?;
    let summary = must("check", &["check".as_ref(), dir.as_os_str()])?;
    println!(
        "project {name}: {}",
        summary.lines().next().unwrap_or_default()
    );

    // A bench kept with the project must play, from the command line.
    // What it writes must be what Icarus has, at every level: the
    // top's ports, and whatever inside the reference names by the same
    // path. A bench is of registers that power up as X.
    let bench = dir.join("bench.ron");
    if bench.is_file() {
        let out = root.join("target/played");
        fs::create_dir_all(&out).map_err(|e| format!("{}: {e}", out.display()))?;
        let vcd = out.join(format!("{name}.vcd"));
        let played = must(
            "play",
            &[
                "play".as_ref(),
                dir.as_os_str(),
                bench.as_os_str(),
                "--vcd".as_ref(),
                vcd.as_os_str(),
            ],
        )?;
        println!(
            "project {name}: {}",
            played.lines().next().unwrap_or_default()
        );
        let reference = root.join("target/ref").join(name).join("ref.vcd");
        if reference.is_file() {
            let same = must(
                "the bench played, against the reference",
                &[
                    "same".as_ref(),
                    dir.as_os_str(),
                    vcd.as_os_str(),
                    "--ref".as_ref(),
                    reference.as_os_str(),
                    "--inside".as_ref(),
                ],
            )?;
            println!(
                "project {name}: the bench played: {}",
                same.lines().next().unwrap_or_default()
            );
        }
    }

    let design = root.join("tests/designs").join(name);
    if !design.is_dir() {
        println!("project {name}: ok, no design of that name to compare with");
        return Ok(());
    }
    let refs = root.join("target/ref").join(name);
    for bench in benches(&design)? {
        for (power_up, stem) in [("x", "ref"), ("zero", "ref_zero")] {
            let vcd = refs.join(format!("{}.vcd", bench.stem(stem)));
            if !vcd.is_file() {
                return Err(format!(
                    "{} is missing; run `cargo xtask ref {name}` first",
                    vcd.display()
                ));
            }
            for engine in ["event", "fast"] {
                let args: [&OsStr; 8] = [
                    "compare".as_ref(),
                    dir.as_os_str(),
                    "--ref".as_ref(),
                    vcd.as_os_str(),
                    "--powerup".as_ref(),
                    power_up.as_ref(),
                    "--engine".as_ref(),
                    engine.as_ref(),
                ];
                let matched = must(
                    &format!("compare, power-up {power_up}, {engine} engine"),
                    &args,
                )?;
                println!(
                    "project {}: power-up {power_up}, {engine}: {}",
                    bench.label(name),
                    matched.lines().next().unwrap_or_default()
                );
            }
        }
    }
    println!("project {name}: ok");
    Ok(())
}

/// Runs `action` on the name of every folder in `folder`, in name order.
fn for_each_in(folder: &str, action: fn(&str) -> Result<()>) -> Result<()> {
    let designs = root().join(folder);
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

/// One testbench of a design and the files that go with it. `tb.v` has an
/// empty tag; `tb_boot.v` has the tag `boot`.
struct Bench {
    tag: String,
    source: PathBuf,
}

impl Bench {
    /// `ref`, or `ref_boot` for the tag `boot`.
    fn stem(&self, stem: &str) -> String {
        if self.tag.is_empty() {
            stem.to_owned()
        } else {
            format!("{stem}_{}", self.tag)
        }
    }

    /// The design name, with the tag if there is one.
    fn label(&self, design: &str) -> String {
        if self.tag.is_empty() {
            design.to_owned()
        } else {
            format!("{design} {}", self.tag)
        }
    }
}

fn benches(dir: &Path) -> Result<Vec<Bench>> {
    let mut benches: Vec<Bench> = read_dir(dir)?
        .into_iter()
        .filter(|source| source.extension() == Some(OsStr::new("v")))
        .filter_map(|source| {
            let tag = match source.file_stem()?.to_str()?.strip_prefix("tb")? {
                "" => "",
                rest => rest.strip_prefix('_')?,
            };
            Some(Bench {
                tag: tag.to_owned(),
                source: source.clone(),
            })
        })
        .collect();
    benches.sort_by(|a, b| a.tag.cmp(&b.tag));
    Ok(benches)
}

/// Builds `target/ref/<name>/` and returns the design's testbenches.
///
/// - `design.json`     the netlist CReda loads
/// - `netlist.v`       the same netlist as instances of Yosys cells
/// - `stat.txt`        Yosys cell statistics per module
/// - `stat_flat.txt`   the same for the flattened design
/// - `power_up_x.v`, `power_up_zero.v`   Verilog that sets the power-up
///   state of the netlist's cells, from `creda power-up`
///
/// and for each testbench, with its tag in the names:
///
/// - `ref.vcd`, `ref.log`    Icarus run of `netlist.v` with `simlib.v`
/// - `ref_zero.vcd`          the same, powering up to zero
/// - `rtl.vcd`, `rtl.log`    Icarus run of the original sources
///
/// A testbench `tb_<tag>.v` with a program `fw/<tag>.S` gets that program
/// built and passed as `+hex=<file>`.
///
/// Fails if a netlist run and its RTL run print different output, or if
/// either differs from the testbench's `expect.log`.
fn reference(name: &str) -> Result<Vec<Bench>> {
    let root = root();
    let dir = root.join("tests/designs").join(name);
    if !dir.is_dir() {
        return Err(format!("{} not found", dir.display()));
    }
    let benches = benches(&dir)?;
    let mut sources: Vec<PathBuf> = read_dir(&dir)?
        .into_iter()
        .filter(|path| path.extension() == Some(OsStr::new("v")))
        .filter(|path| benches.iter().all(|bench| bench.source != *path))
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
    if benches.is_empty() {
        println!("ref {name}: ok, no testbench");
        return Ok(benches);
    }

    let netlist = out.join("netlist.v");
    let simlib = simlib()?;
    // The cells in the reference netlist need telling what the design's
    // flops start as. One module for each power-up mode.
    let power_up = |mode: &str| -> Result<PathBuf> {
        let path = out.join(format!("power_up_{mode}.v"));
        let design = out.join("design.json");
        let args: [&OsStr; 4] = [
            "power-up".as_ref(),
            design.as_os_str(),
            "--powerup".as_ref(),
            mode.as_ref(),
        ];
        let output = creda(&args)?;
        if !output.status.success() {
            return Err(format!(
                "{name}: creda power-up failed\n{}",
                String::from_utf8_lossy(&output.stderr)
            ));
        }
        fs::write(&path, &output.stdout).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(path)
    };
    let (power_up_x, power_up_zero) = (power_up("x")?, power_up("zero")?);

    for bench in &benches {
        let label = bench.label(name);
        let mut plusargs = Vec::new();
        let program = dir.join("fw").join(format!("{}.S", bench.tag));
        if program.is_file() {
            println!("ref {label}: build program");
            let hex = firmware(&program, &out)?;
            plusargs.push(format!("+hex={}", hex.display()));
        }

        println!("ref {label}: simulate netlist");
        let cells = [bench.source.as_path(), &netlist, &simlib, &power_up_x];
        let netlist_log = icarus(&out, &bench.stem("ref"), &cells, &["power_up"], &plusargs)?;
        let zeroed = [bench.source.as_path(), &netlist, &simlib, &power_up_zero];
        icarus(
            &out,
            &bench.stem("ref_zero"),
            &zeroed,
            &["power_up"],
            &plusargs,
        )?;

        println!("ref {label}: simulate rtl");
        let mut rtl: Vec<&Path> = vec![&bench.source];
        rtl.extend(sources.iter().map(PathBuf::as_path));
        let rtl_log = icarus(&out, &bench.stem("rtl"), &rtl, &[], &plusargs)?;

        if netlist_log != rtl_log {
            return Err(format!(
                "{label}: the netlist and the RTL behave differently\n\
                 --- netlist\n{netlist_log}--- rtl\n{rtl_log}"
            ));
        }
        let expect = dir.join(format!("{}.log", bench.stem("expect")));
        if expect.is_file() {
            let expected = read(&expect)?;
            if netlist_log.trim_end() != expected.trim_end() {
                return Err(format!(
                    "{label}: output differs from {}\n--- expected\n{expected}--- got\n{netlist_log}",
                    expect.display()
                ));
            }
        }
    }
    println!("ref {name}: ok, {}", out.display());
    Ok(benches)
}

/// Assembles a bare metal RV32I program and writes it as one 32 bit word
/// per line, the form `$readmemh` takes. Returns the path of that file.
fn firmware(program: &Path, out: &Path) -> Result<PathBuf> {
    let stem = program
        .file_stem()
        .and_then(OsStr::to_str)
        .unwrap_or("program");
    let linker_script = program.with_file_name("link.ld");
    let file = |extension: &str| out.join(format!("{stem}.{extension}"));
    let (elf, binary, hex) = (file("elf"), file("bin"), file("hex"));
    run(Command::new("riscv64-unknown-elf-gcc")
        .args(["-march=rv32i", "-mabi=ilp32", "-nostdlib", "-nostartfiles"])
        .arg("-Wl,--no-warn-rwx-segments")
        .arg(format!("-Wl,-T,{}", linker_script.display()))
        .arg("-o")
        .arg(&elf)
        .arg(program))?;
    run(Command::new("riscv64-unknown-elf-objcopy")
        .args(["-O", "binary"])
        .arg(&elf)
        .arg(&binary))?;
    let bytes = fs::read(&binary).map_err(|e| format!("{}: {e}", binary.display()))?;
    let words: String = bytes
        .chunks(4)
        .map(|chunk| {
            let mut word = [0u8; 4];
            word[..chunk.len()].copy_from_slice(chunk);
            format!("{:08x}\n", u32::from_le_bytes(word))
        })
        .collect();
    fs::write(&hex, words).map_err(|e| format!("{}: {e}", hex.display()))?;
    Ok(hex)
}

/// Checks creda against a design: it must load the netlist and count the
/// same cells as Yosys, and match every reference waveform in both
/// power-up modes. A design with `expect-load-error.txt` must instead be
/// refused with that error.
fn check(name: &str) -> Result<()> {
    let root = root();
    let dir = root.join("tests/designs").join(name);
    let out = root.join("target/ref").join(name);
    let design = out.join("design.json");
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    let squeeze = |line: &str| line.split_whitespace().collect::<Vec<_>>().join(" ");

    let expect_error = dir.join("expect-load-error.txt");
    if expect_error.is_file() {
        // No references: they need a netlist creda can load.
        let refused = reference(name).err().unwrap_or_default();
        let output = creda(&["info".as_ref(), design.as_os_str()])?;
        if output.status.success() {
            return Err(format!(
                "{name}: creda loaded a design that must be refused"
            ));
        }
        let stderr = text(&output.stderr);
        for wanted in read(&expect_error)?.lines().filter(|line| !line.is_empty()) {
            if !stderr.contains(wanted) {
                return Err(format!(
                    "{name}: the load error lacks `{wanted}`\n{stderr}\n{refused}"
                ));
            }
        }
        println!("check {name}: ok, refused as expected");
        return Ok(());
    }
    let benches = reference(name)?;

    let output = creda(&["info".as_ref(), "--cells".as_ref(), design.as_os_str()])?;
    if !output.status.success() {
        return Err(format!(
            "{name}: creda info failed\n{}",
            text(&output.stderr)
        ));
    }
    let mut ours: Vec<String> = text(&output.stdout).lines().map(squeeze).collect();
    ours.sort();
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
    if ours != yosys {
        return Err(format!(
            "{name}: cell counts differ from Yosys\n--- yosys\n{}\n--- creda\n{}",
            yosys.join("\n"),
            ours.join("\n")
        ));
    }

    let expect_info = dir.join("expect-info.txt");
    if expect_info.is_file() {
        let output = creda(&["info".as_ref(), design.as_os_str()])?;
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
    println!("check {name}: {} cell types match Yosys", ours.len());

    for bench in &benches {
        let label = bench.label(name);
        // The zero power-up runs also rewind to snapshots along the way,
        // which must change nothing.
        for (power_up, stem, rewinds) in [("x", "ref", "0"), ("zero", "ref_zero", "100")] {
            let vcd = out.join(format!("{}.vcd", bench.stem(stem)));
            for engine in ["event", "level", "fast"] {
                let args: [&OsStr; 10] = [
                    "compare".as_ref(),
                    design.as_os_str(),
                    "--ref".as_ref(),
                    vcd.as_os_str(),
                    "--powerup".as_ref(),
                    power_up.as_ref(),
                    "--engine".as_ref(),
                    engine.as_ref(),
                    "--rewinds".as_ref(),
                    rewinds.as_ref(),
                ];
                let output = creda(&args)?;
                if !output.status.success() {
                    return Err(format!(
                        "{label}: power-up {power_up}, {engine} engine: creda differs from the reference\n{}",
                        text(&output.stderr)
                    ));
                }
                // "match: ..." and the work it took.
                let summary = text(&output.stdout);
                let mut lines = summary.lines();
                let matched = lines.next().unwrap_or_default();
                let work = lines
                    .find(|line| line.contains("evaluations"))
                    .unwrap_or_default()
                    .trim();
                println!("check {label}: power-up {power_up}, {engine}: {matched}; {work}");
            }
        }
    }
    println!("check {name}: ok");
    Ok(())
}

/// Runs the `creda` binary, building it first if need be.
fn creda(args: &[&OsStr]) -> Result<Output> {
    let mut command = cargo();
    command
        .args([
            "run",
            "--quiet",
            "--release",
            "--package",
            "creda_cli",
            "--",
        ])
        .args(args);
    command
        .output()
        .map_err(|e| format!("cannot run {command:?}: {e}"))
}

/// Compiles and runs one Icarus simulation, leaving `<stem>.vcd` and
/// `<stem>.log` in `out`. `tops` are top level modules besides `tb`.
/// Returns the testbench's own output lines.
fn icarus(
    out: &Path,
    stem: &str,
    inputs: &[&Path],
    tops: &[&str],
    plusargs: &[String],
) -> Result<String> {
    let vvp = out.join(format!("{stem}.vvp"));
    let mut compile = Command::new("iverilog");
    compile.args(["-g2012", "-s", "tb"]);
    for top in tops {
        compile.args(["-s", top]);
    }
    run(compile.arg("-o").arg(&vvp).args(inputs))?;

    let mut command = Command::new("vvp");
    command
        .arg("-n")
        .arg(&vvp)
        .arg(format!(
            "+vcd={}",
            out.join(format!("{stem}.vcd")).display()
        ))
        .args(plusargs);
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
    let chatter = |line: &str| {
        line.starts_with("VCD ") || line.starts_with("WARNING:") || line.contains("$finish called")
    };
    let log: String = stdout
        .lines()
        .filter(|line| !chatter(line))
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

fn read(path: &Path) -> Result<String> {
    fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))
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
