//! Verilog read, written, and read again: every file of the repo, and
//! (ignored by a plain `cargo test`, as they need what is installed)
//! every one of Yosys's, Icarus's and Verilator's.
//!
//! For each: read with no problem; written, the same tokens as the file
//! (after its macros); written again, the same text; its comments all
//! there, in order.

use std::path::{Path, PathBuf};

use creda_verilog::{read, tokens, write};

/// Macros Yosys's libraries are read with.
const DEFINES: &[(&str, &str)] = &[
    ("LUT_WIDTH", "4"),
    ("LUT_SIZE", "4"),
    ("DSP_A_MAXWIDTH", "18"),
    ("DSP_B_MAXWIDTH", "18"),
    ("DSP_A_MINWIDTH", "2"),
    ("DSP_B_MINWIDTH", "2"),
    ("DSP_Y_MINWIDTH", "2"),
    ("DSP_NAME", "$__MUL"),
    ("MIN_MUX_INPUTS", "2"),
];

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<PathBuf> = entries
        .filter_map(|entry| Some(entry.ok()?.path()))
        .collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            if !matches!(
                path.file_name().and_then(|name| name.to_str()),
                Some("target" | "node_modules" | ".git")
            ) {
                files(&path, out);
            }
        } else if path.extension().is_some_and(|ext| ext == "v") {
            out.push(path);
        }
    }
}

/// Reads, writes and reads again; what was wrong, if anything.
fn round_trip(path: &Path) -> Result<(), String> {
    let text = std::fs::read_to_string(path).map_err(|error| error.to_string())?;
    let dir = path.parent().unwrap().to_owned();
    let include = move |name: &str| std::fs::read_to_string(dir.join(name)).ok();
    let name = path.display().to_string();
    let first = read(&name, &text, &include, DEFINES);
    if !first.problems.is_empty() {
        return Err(format!(
            "read: {}",
            first.said()[..first.said().len().min(3)].join("\n  ")
        ));
    }
    let written = write(&first);
    let second = read(&name, &written, &include, DEFINES);
    if !second.problems.is_empty() {
        return Err(format!(
            "written, then read: {}\n--- written ---\n{}",
            second.said()[..second.said().len().min(3)].join("\n  "),
            excerpt(&written, &second)
        ));
    }
    let (before, after) = (
        tokens(&name, &text, &include, DEFINES),
        tokens(&name, &written, &include, DEFINES),
    );
    if before != after {
        let at = before
            .iter()
            .zip(&after)
            .position(|(a, b)| a != b)
            .unwrap_or(before.len().min(after.len()));
        let show = |list: &[(creda_verilog::lex::Kind, String)]| {
            list[at.saturating_sub(4)..(at + 4).min(list.len())]
                .iter()
                .map(|(_, text)| text.as_str())
                .collect::<Vec<_>>()
                .join(" ")
        };
        return Err(format!(
            "tokens differ at {at}:\n  read:    {}\n  written: {}",
            show(&before),
            show(&after)
        ));
    }
    let again = write(&second);
    if again != written {
        let line = written
            .lines()
            .zip(again.lines())
            .position(|(a, b)| a != b)
            .unwrap_or(0);
        return Err(format!(
            "written twice, not the same, line {}:\n  {:?}\n  {:?}",
            line + 1,
            written.lines().nth(line),
            again.lines().nth(line)
        ));
    }
    // Every comment of the file, in order, in what was written.
    let mut rest = written.as_str();
    for comment in first
        .comments
        .iter()
        .filter(|comment| comment.span.file == 0)
    {
        let first_line = comment.text.lines().next().unwrap_or("");
        match rest.find(first_line) {
            Some(at) => rest = &rest[at + first_line.len()..],
            None => return Err(format!("comment lost or out of order: {first_line}")),
        }
    }
    Ok(())
}

fn excerpt(written: &str, read: &creda_verilog::Read) -> String {
    let Some(problem) = read.problems.first() else {
        return String::new();
    };
    let (line, _) = read.sources.line_column(problem.span);
    written
        .lines()
        .enumerate()
        .skip(line.saturating_sub(4))
        .take(7)
        .map(|(number, text)| format!("{:5} {text}", number + 1))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Files that are not read, and what is said of each: what is not
/// taken, or what is not Verilog.
const NOT_READ: &[(&str, &str)] = &[
    (
        "verilator/examples/json_py/sub.v",
        "type parameters are not taken",
    ),
    (
        "verilator/examples/make_tracing_c/sub.v",
        "`assert` is not taken",
    ),
    (
        "verilator/examples/make_tracing_sc/sub.v",
        "`assert` is not taken",
    ),
    // `input a, b,` going on into the next `input`: Yosys takes it.
    (
        "yosys/gowin/cells_xtra_gw5a.v",
        "expected a name, not `input`",
    ),
];

fn check_all(dirs: &[PathBuf]) -> (usize, Vec<String>) {
    let mut paths = Vec::new();
    for dir in dirs {
        files(dir, &mut paths);
    }
    let mut failed = Vec::new();
    for path in &paths {
        let shown = path.display().to_string();
        let result = round_trip(path);
        match NOT_READ.iter().find(|(end, _)| shown.ends_with(end)) {
            Some((_, said)) => match result {
                Err(error) if error.starts_with("read:") && error.contains(said) => {}
                Err(error) => {
                    failed.push(format!("{shown}: not read, but not for `{said}`: {error}"))
                }
                Ok(()) => failed.push(format!("{shown}: read, though `{said}` was to be said")),
            },
            None => {
                if let Err(error) = result {
                    failed.push(format!("{shown}: {error}"));
                }
            }
        }
    }
    (paths.len(), failed)
}

#[test]
fn every_file_of_the_repo_read_written_and_read_again() {
    let (count, failed) = check_all(&[root().join("tests")]);
    assert!(count >= 40, "{count} files");
    assert!(
        failed.is_empty(),
        "{} of {count} failed:\n{}",
        failed.len(),
        failed.join("\n\n")
    );
}

#[test]
#[ignore = "needs Yosys, Icarus and Verilator installed"]
fn every_installed_verilog_file_read_written_and_read_again() {
    let dirs = [
        "/usr/share/yosys",
        "/usr/share/doc/iverilog",
        "/usr/share/verilator/examples",
    ]
    .map(PathBuf::from);
    let (count, failed) = check_all(&dirs);
    assert!(count >= 200, "{count} files");
    assert!(
        failed.is_empty(),
        "{} of {count} failed:\n{}",
        failed.len(),
        failed.join("\n\n")
    );
}
