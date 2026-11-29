//! The designs of `tests/designs`, written by CReda, still the same
//! designs: each testbench, read and written too, prints under Icarus
//! what its `expect.log` says; and Yosys proves each design as written
//! the same as the original.
//!
//! These need Icarus and Yosys, so a plain `cargo test` leaves them out;
//! `cargo xtask ci` runs them. picorv32's programs come from `cargo xtask
//! ref picorv32` (in `target/ref`); a bench whose program is not built is
//! said, not counted.

use std::path::{Path, PathBuf};
use std::process::Command;

use creda_verilog::{read, write};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn sources(dir: &Path) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap()
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|path| path.extension().is_some_and(|ext| ext == "v"))
        .collect();
    found.sort();
    found
}

fn designs() -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(root().join("tests/designs"))
        .unwrap()
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|path| path.is_dir())
        .collect();
    found.sort();
    found
}

/// Every source of a design written by CReda into `target/verilog/<name>`.
fn written(dir: &Path) -> PathBuf {
    let name = dir.file_name().unwrap().to_str().unwrap();
    let out = root().join("target/verilog").join(name);
    std::fs::create_dir_all(&out).unwrap();
    for source in sources(dir) {
        let text = std::fs::read_to_string(&source).unwrap();
        let read = read(&source.display().to_string(), &text, &|_| None, &[]);
        assert!(read.problems.is_empty(), "{}", read.said().join("\n"));
        std::fs::write(out.join(source.file_name().unwrap()), write(&read)).unwrap();
    }
    out
}

fn is_bench(path: &Path) -> bool {
    path.file_stem()
        .and_then(|stem| stem.to_str())
        .is_some_and(|stem| stem == "tb" || stem.starts_with("tb_"))
}

/// What a testbench printed under Icarus, the simulator's own lines left
/// out, as `cargo xtask ref` keeps them.
fn icarus(files: &[PathBuf], plusargs: &[String], built: &Path) -> String {
    let compile = Command::new("iverilog")
        .args(["-g2012", "-s", "tb", "-o"])
        .arg(built)
        .args(files)
        .output()
        .expect("iverilog must be installed");
    assert!(
        compile.status.success(),
        "iverilog: {}",
        String::from_utf8_lossy(&compile.stderr)
    );
    let run = Command::new("timeout")
        .args(["600", "vvp", "-n"])
        .arg(built)
        .args(plusargs)
        .output()
        .expect("vvp must be installed");
    assert!(run.status.success(), "vvp failed on {}", built.display());
    String::from_utf8_lossy(&run.stdout)
        .lines()
        .filter(|line| {
            !(line.starts_with("VCD ")
                || line.starts_with("WARNING:")
                || line.contains("$finish called"))
        })
        .map(|line| format!("{line}\n"))
        .collect()
}

#[test]
#[ignore = "needs Icarus Verilog"]
fn every_testbench_prints_the_same_from_what_was_written() {
    let mut ran = 0;
    let mut skipped = Vec::new();
    for dir in designs() {
        let name = dir.file_name().unwrap().to_str().unwrap().to_owned();
        let out = written(&dir);
        let all = sources(&dir);
        let design: Vec<PathBuf> = all
            .iter()
            .filter(|path| !is_bench(path))
            .map(|path| out.join(path.file_name().unwrap()))
            .collect();
        for bench in all.iter().filter(|path| is_bench(path)) {
            let stem = bench.file_stem().unwrap().to_str().unwrap();
            let tag = stem.strip_prefix("tb").unwrap().trim_start_matches('_');
            let expect = if tag.is_empty() {
                dir.join("expect.log")
            } else {
                dir.join(format!("expect_{tag}.log"))
            };
            let mut plusargs = Vec::new();
            if dir.join("fw").join(format!("{tag}.S")).is_file() {
                let hex = root()
                    .join("target/ref")
                    .join(&name)
                    .join(format!("{tag}.hex"));
                if !hex.is_file() {
                    skipped.push(format!("{name} {stem}: no {}", hex.display()));
                    continue;
                }
                plusargs.push(format!("+hex={}", hex.display()));
            }
            let mut files = vec![out.join(bench.file_name().unwrap())];
            files.extend(design.iter().cloned());
            let printed = icarus(&files, &plusargs, &out.join(format!("{stem}.vvp")));
            let expected = std::fs::read_to_string(&expect).unwrap();
            assert_eq!(
                printed, expected,
                "{name} {stem}: written, not what it printed before"
            );
            ran += 1;
        }
    }
    if !skipped.is_empty() {
        eprintln!("not run: {}", skipped.join("; "));
    }
    assert!(ran >= 20, "{ran} testbenches run");
    eprintln!("{ran} testbenches print what they printed, from what CReda wrote");
}

#[test]
#[ignore = "needs Yosys"]
fn yosys_proves_every_design_as_written_the_same() {
    let mut proved = 0;
    for dir in designs() {
        let name = dir.file_name().unwrap().to_str().unwrap().to_owned();
        let out = written(&dir);
        let originals: Vec<PathBuf> = sources(&dir)
            .into_iter()
            .filter(|path| !is_bench(path))
            .collect();
        let copies: Vec<PathBuf> = originals
            .iter()
            .map(|path| out.join(path.file_name().unwrap()))
            .collect();
        let list = |files: &[PathBuf]| {
            files
                .iter()
                .map(|path| path.display().to_string())
                .collect::<Vec<_>>()
                .join(" ")
        };
        let prepare =
            format!("hierarchy -check -top {name}; proc; memory; flatten; async2sync; opt_clean");
        let script = format!(
            "read_verilog -sv {gold}; {prepare}; rename {name} gold; design -stash gold; \
             read_verilog -sv {gate}; {prepare}; rename {name} gate; design -stash gate; \
             design -copy-from gold -as gold gold; design -copy-from gate -as gate gate; \
             equiv_make gold gate equiv; hierarchy -top equiv; \
             equiv_simple -seq 5; equiv_induct -seq 5; equiv_status -assert",
            gold = list(&originals),
            gate = list(&copies),
        );
        let run = Command::new("timeout")
            .args(["600", "yosys", "-q", "-p", &script])
            .output()
            .expect("yosys must be installed");
        assert!(
            run.status.success(),
            "{name}: Yosys did not prove it the same:\n{}\n{}",
            String::from_utf8_lossy(&run.stdout),
            String::from_utf8_lossy(&run.stderr)
        );
        proved += 1;
    }
    assert!(proved >= 20, "{proved} designs");
    eprintln!("{proved} designs proved the same as written");
}
