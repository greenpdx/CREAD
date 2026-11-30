//! The HDK's CL folder made as a build makes it, from a copy of the HDK:
//! its `create_new_cl.py`, then CReda's `make_cl.py` with what a run
//! sends; the CL then read by Yosys, the shell's ports and all, and by
//! Verilator as Vivado will read it.
//!
//! These need the HDK (`$CREDA_HDK`, or `target/ext/aws-fpga`, which
//! `cargo xtask ci` clones) and Yosys, so a plain `cargo test` leaves
//! them out.

use std::path::{Path, PathBuf};
use std::process::Command;

use creda_fpga::cl::{Build, CL, MAKE_CL, OCL, build_script, description, files, timing};
use creda_fpga::{ports_of, wrapper};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn hdk() -> PathBuf {
    std::env::var_os("CREDA_HDK")
        .map(PathBuf::from)
        .unwrap_or_else(|| root().join("target/ext/aws-fpga"))
}

fn run(command: &mut Command) -> String {
    let output = command
        .output()
        .unwrap_or_else(|error| panic!("{command:?}: {error}"));
    let said = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.status.success(), "{command:?}:\n{said}");
    said
}

fn copy(from: &Path, to: &Path) {
    // The template's scripts are links into the HDK's own: copied whole.
    run(Command::new("cp").arg("-rL").arg(from).arg(to));
}

#[test]
#[ignore = "needs the HDK and Yosys"]
fn the_cl_folder_is_made_of_the_hdks_template() {
    let hdk = hdk();
    assert!(
        hdk.join("hdk/cl/examples/CL_TEMPLATE").is_dir(),
        "no HDK at {}: set CREDA_HDK, or run `cargo xtask ci`",
        hdk.display()
    );
    // The design: the counter of tests/designs.
    let source = std::fs::read_to_string(root().join("tests/designs/counter/counter.v")).unwrap();
    let sources = vec![("counter.v".to_owned(), source)];
    let design = creda_synth::synthesize(&sources, Some("counter")).unwrap();
    let ports = ports_of(&design).unwrap();
    let sent = files("counter", &ports, &sources).unwrap();

    // A copy of the HDK's examples in a repository of its own, as
    // create_new_cl.py wants one.
    let work = root().join("target/fpga/cl");
    let _ = std::fs::remove_dir_all(&work);
    let examples = work.join("hdk/cl/examples");
    std::fs::create_dir_all(&examples).unwrap();
    copy(&hdk.join("hdk/cl/examples/CL_TEMPLATE"), &examples);
    copy(&hdk.join("hdk/cl/examples/create_new_cl.py"), &examples);
    run(Command::new("git").args(["init", "-q"]).current_dir(&work));
    for (path, text) in &sent {
        let at = examples.join("creda").join(path);
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(at, text).unwrap();
    }
    run(Command::new("python3")
        .args(["create_new_cl.py", "--new_cl_name", CL])
        .current_dir(&examples));
    let said = run(Command::new("python3")
        .args(["creda/make_cl.py", "."])
        .current_dir(&examples));
    assert!(said.contains("cl_creda made"), "{said}");

    let cl = examples.join(CL);
    let top = std::fs::read_to_string(cl.join("design/cl_creda.sv")).unwrap();
    // Exactly the template's, renamed, but for its OCL section, which is
    // CReda's: from the banner over `// OCL` to the one over `// SDA`.
    let template =
        std::fs::read_to_string(hdk.join("hdk/cl/examples/CL_TEMPLATE/design/CL_TEMPLATE.sv"))
            .unwrap()
            .replace("CL_TEMPLATE", CL);
    let lines: Vec<&str> = template.split('\n').collect();
    let banner = |name: &str| lines.iter().position(|line| line.trim() == name).unwrap() - 1;
    let mut expected: Vec<&str> = lines[..banner("// OCL")].to_vec();
    expected.extend(OCL.trim_end_matches('\n').split('\n'));
    expected.push("");
    expected.extend(&lines[banner("// SDA")..]);
    assert!(
        top == expected.join("\n"),
        "the template, its OCL section CReda's"
    );
    assert!(top.contains("module cl_creda"), "renamed");
    assert!(top.contains("creda_axil CREDA ("), "the wrapper in");
    assert!(
        !top.contains("cl_ocl_awready = 'b0"),
        "the OCL tie-offs gone"
    );
    assert!(
        top.contains("cl_sda_awready = 'b0"),
        "the SDA tie-offs kept"
    );
    assert_eq!(top.matches("// OCL").count(), 1);
    for kept in ["creda_axil.v", "counter.v"] {
        assert!(cl.join("design").join(kept).is_file(), "{kept}");
    }
    let constraints =
        std::fs::read_to_string(cl.join("build/constraints/cl_timing_user.xdc")).unwrap();
    let theirs = std::fs::read_to_string(
        hdk.join("hdk/cl/examples/CL_TEMPLATE/build/constraints/cl_timing_user.xdc"),
    )
    .unwrap();
    assert_eq!(
        constraints,
        format!("{theirs}\n{}", timing()),
        "the constraints after the template's"
    );

    // Read as Vivado reads them: the CL, the shell's ports, the wrapper
    // with CREDA_FPGA, the design.
    let interfaces = hdk.join("hdk/common/shell_stable/design/interfaces");
    let read = format!(
        "read_verilog -sv -I{} -I{} {} {} {}",
        interfaces.display(),
        cl.join("design").display(),
        cl.join("design/cl_creda.sv").display(),
        cl.join("design/creda_axil.v").display(),
        cl.join("design/counter.v").display()
    );
    run(Command::new("yosys").args(["-q", "-p", &read]));
    // The make script refuses a template it does not know.
    std::fs::write(
        cl.join("design/cl_creda.sv"),
        "module cl_creda; endmodule\n",
    )
    .unwrap();
    let output = Command::new("python3")
        .args(["creda/make_cl.py", "."])
        .current_dir(&examples)
        .output()
        .unwrap();
    assert!(!output.status.success());
}

#[test]
fn a_run_sends_the_design_and_what_makes_the_cl_of_it() {
    let sources = vec![(
        "rtl/top.v".to_owned(),
        "module top (input clk, input a, output reg q); always @(posedge clk) q <= a; endmodule"
            .to_owned(),
    )];
    let design = creda_synth::synthesize(&sources, None).unwrap();
    let ports = ports_of(&design).unwrap();
    let sent = files("top", &ports, &sources).unwrap();
    let paths: Vec<&str> = sent.iter().map(|(path, _)| path.as_str()).collect();
    assert_eq!(
        paths,
        [
            "design/creda_axil.v",
            "ocl.inc",
            "timing.xdc",
            "make_cl.py",
            "map.json",
            "design/top.v"
        ]
    );
    assert!(sent[0].1.starts_with("`define CREDA_FPGA\n"));
    assert_eq!(sent[1].1, OCL);
    assert_eq!(sent[3].1, MAKE_CL);
    assert!(
        timing().contains("set_multicycle_path -setup 8")
            && timing().contains("set_multicycle_path -hold 7")
    );
    // Names the build keeps for its own, and what is not Verilog.
    for (name, said) in [
        ("creda_axil.v", "has a name the build keeps"),
        ("cl_creda.sv", "has a name the build keeps"),
        ("notes.txt", "is not Verilog"),
    ] {
        let error = files("top", &ports, &[(name.to_owned(), String::new())]).unwrap_err();
        assert!(error.contains(said), "{error}");
    }
}

#[test]
fn the_build_script_runs_the_build_from_start_to_end() {
    let build = Build {
        id: "0123abcd".into(),
        bucket: "creda-fpga-test".into(),
        region: "us-east-1".into(),
        hdk: "f2".into(),
        recipe: "A1".into(),
    };
    let script = build_script(&build);
    assert!(script.starts_with("#!/bin/bash\n"));
    for step in [
        "S3=s3://$BUCKET/runs/$RUN",
        "git clone --quiet --depth 1 --branch f2 https://github.com/aws/aws-fpga.git",
        "source hdk_setup.sh",
        "put $S3/cl.tar.gz cl.tar.gz",
        "python3 create_new_cl.py --new_cl_name cl_creda",
        "python3 creda/make_cl.py .",
        "python3 aws_build_dcp_from_cl.py --cl=cl_creda --clock_recipe_a=A1 --no-encrypt",
        "put \"$TAR\" $S3/build.tar",
        "aws ec2 create-fpga-image --region $REGION --name creda-$RUN",
        "Key=runs/$RUN/build.tar",
        "grep -qs \"Timing constraints are not met\" ../reports/*",
        "finish failed \"timing not met: see the timing reports\"",
        "finish built",
        "shutdown -h now",
        "trap 'finish failed",
    ] {
        assert!(script.contains(step), "{step}");
    }
    // In order: prepared, built, imaged.
    let at = |text: &str| script.find(text).unwrap();
    assert!(
        at("status preparing") < at("status building")
            && at("status building") < at("status imaging")
    );
    let described = description("top", &[], &build);
    assert_eq!(
        (described["id"].as_str(), described["pace"].as_u64()),
        (Some("0123abcd"), Some(16))
    );
    // bash reads it.
    let path = root().join("target/fpga/build.sh");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, &script).unwrap();
    run(Command::new("bash").arg("-n").arg(&path));
}

/// The constraints say that every path into, out of and through the design
/// has 8 cycles; so every path must pass through the registers they name.
/// The design takes only `staged_*` and its clock; what it gives reaches
/// nothing but `held_*`. (A simulator cannot see this: only timing can.)
#[test]
fn every_path_to_and_from_the_design_is_paced() {
    let sources = vec![(
        "top.v".to_owned(),
        "module top (input clk, input [3:0] a, input b, output [3:0] y, output reg q);\n\
         assign y = a ^ {4{b}};\n\
         always @(posedge clk) q <= b;\nendmodule\n"
            .to_owned(),
    )];
    let design = creda_synth::synthesize(&sources, None).unwrap();
    let ports = ports_of(&design).unwrap();
    let text = wrapper("top", &ports).unwrap();
    let connections: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|line| line.starts_with('.'))
        .collect();
    assert_eq!(connections.len(), 5, "{connections:?}");
    for line in &connections {
        let inside = &line[line.find('(').unwrap() + 1..line.rfind(')').unwrap()];
        assert!(
            inside == "dclk" || inside.starts_with("staged_") || inside.starts_with("out_"),
            "{line}"
        );
    }
    for line in text
        .lines()
        .map(str::trim)
        .filter(|line| line.contains("out_"))
    {
        let held = line.contains("held_") && line.contains("<= out_");
        assert!(
            line.starts_with("wire ") || line.starts_with('.') || held,
            "{line}"
        );
    }
}
