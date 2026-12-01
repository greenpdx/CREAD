//! What a build of a design for an F2 FPGA takes, as files: the design and
//! its wrapper, how the wrapper meets AWS's shell, the constraints of its
//! paced clock, the script that makes the HDK's custom logic (CL) folder
//! of them on the build machine, and the script the build machine runs
//! from start to end.
//!
//! The CL folder is made there, from that machine's own copy of the HDK:
//! its `create_new_cl.py` copies the HDK's template as `cl_creda`, and
//! `make_cl.py` puts `creda_axil` where the template ties off the OCL port,
//! the design beside it, and the constraints after the template's. Nothing
//! of the HDK is kept here.

use serde_json::json;

use crate::{PACE, Port, SAMPLE, STAGE, map, wrapper};

/// The CL's name in the HDK.
pub const CL: &str = "cl_creda";

/// Where and how a build runs.
#[derive(Clone, Debug)]
pub struct Build {
    /// What the run is called: its folder in the bucket, `runs/<id>/`.
    pub id: String,
    pub bucket: String,
    pub region: String,
    /// The HDK's branch or tag to build with.
    pub hdk: String,
    /// The clock recipe of group A: `clk_main_a0` is 250 MHz in each.
    pub recipe: String,
}

/// `creda_axil` reaches the host through the shell's OCL port.
pub const OCL: &str = "\
//=============================================================================
// OCL: the design, behind AXI4-Lite, as CReda wrapped it
//=============================================================================

  creda_axil CREDA (
    .clk     (clk_main_a0),
    .rst_n   (rst_main_n),
    .awaddr  (ocl_cl_awaddr),
    .awvalid (ocl_cl_awvalid),
    .awready (cl_ocl_awready),
    .wdata   (ocl_cl_wdata),
    .wstrb   (ocl_cl_wstrb),
    .wvalid  (ocl_cl_wvalid),
    .wready  (cl_ocl_wready),
    .bresp   (cl_ocl_bresp),
    .bvalid  (cl_ocl_bvalid),
    .bready  (ocl_cl_bready),
    .araddr  (ocl_cl_araddr),
    .arvalid (ocl_cl_arvalid),
    .arready (cl_ocl_arready),
    .rdata   (cl_ocl_rdata),
    .rresp   (cl_ocl_rresp),
    .rvalid  (cl_ocl_rvalid),
    .rready  (ocl_cl_rready)
  );

";

/// The paced clock's constraints: every path into, out of and through
/// the design has at least 8 cycles of `clk_main_a0`.
pub fn timing() -> String {
    format!(
        "# CReda: the design takes a clock edge at most once in {PACE} cycles of clk_main_a0\n\
         # (phase 0); what is written reaches it at phase {STAGE}, what it gives is taken at\n\
         # {SAMPLE}. So every path into, out of and through it has 8 cycles or more.\n\
         set creda_paced [get_cells -hierarchical -filter {{NAME =~ */CREDA/dut/* || NAME =~ */CREDA/staged_* || NAME =~ */CREDA/held_*}}]\n\
         set_multicycle_path -setup 8 -from $creda_paced -to $creda_paced\n\
         set_multicycle_path -hold 7 -from $creda_paced -to $creda_paced\n"
    )
}

/// Run on the build machine in the HDK's folder of CL examples, after
/// `create_new_cl.py --new_cl_name cl_creda`, with the run's files in
/// `creda/`.
pub const MAKE_CL: &str = r#"#!/usr/bin/env python3
"""Makes cl_creda of the HDK's template: creda_axil where the template ties
off the OCL port, the design beside it, CReda's constraints after its own.
Written by CReda."""
import glob, os, shutil, sys

here = sys.argv[1] if len(sys.argv) > 1 else "."
cl = os.path.join(here, "cl_creda")
top = os.path.join(cl, "design", "cl_creda.sv")
lines = open(top).read().split("\n")
# The OCL section: from the banner above "// OCL" to the one above "// SDA".
start = next(i for i, line in enumerate(lines) if line.strip() == "// OCL") - 1
end = next(i for i, line in enumerate(lines) if line.strip() == "// SDA") - 1
if not (lines[start].startswith("//====") and lines[end].startswith("//====") and start < end):
    sys.exit("make_cl.py: the template's OCL section is not where it was")
ocl = open(os.path.join(here, "creda", "ocl.inc")).read().rstrip("\n").split("\n")
open(top, "w").write("\n".join(lines[:start] + ocl + [""] + lines[end:]))
for path in glob.glob(os.path.join(here, "creda", "design", "*")):
    shutil.copy(path, os.path.join(cl, "design"))
with open(os.path.join(cl, "build", "constraints", "cl_timing_user.xdc"), "a") as out:
    out.write("\n" + open(os.path.join(here, "creda", "timing.xdc")).read())
print("make_cl.py: cl_creda made")
"#;

/// The script the build machine runs at its start: the run's files from
/// the bucket, the HDK, the build, the checkpoint and reports to the
/// bucket, the AFI asked for; its log to the bucket as it goes; and the
/// machine shut down (and so ended) at the end, done or not.
pub fn build_script(build: &Build) -> String {
    let Build {
        id,
        bucket,
        region,
        hdk,
        recipe,
    } = build;
    format!(
        r#"#!/bin/bash
# Written by CReda: the build of run {id}, on a machine of the FPGA Developer AMI.
set -uo pipefail
RUN={id}
BUCKET={bucket}
REGION={region}
S3=s3://$BUCKET/runs/$RUN
LOG=/var/log/creda-build.log
exec > >(tee -a $LOG) 2>&1

put() {{ aws s3 cp --region $REGION --only-show-errors "$@"; }}
status() {{
  printf '{{"status": "%s", "time": %s, "detail": "%s"}}\n' "$1" "$(date +%s)" "${{2:-}}" > /tmp/status.json
  put /tmp/status.json $S3/status.json
}}
log() {{ put $LOG $S3/build.log; }}
finish() {{
  status "$1" "${{2:-}}"
  log
  shutdown -h now
}}
trap 'finish failed "the build stopped at line $LINENO"' ERR
set -e
(while sleep 20; do log; done) &

status preparing "the HDK and the design"
cd /home
rm -rf creda-build && mkdir creda-build && cd creda-build
git clone --quiet --depth 1 --branch {hdk} https://github.com/aws/aws-fpga.git
cd aws-fpga
set +e
source hdk_setup.sh
set -e
[ -n "${{HDK_DIR:-}}" ] || finish failed "the HDK did not set up"
cd hdk/cl/examples
put $S3/cl.tar.gz cl.tar.gz
mkdir creda && tar -xzf cl.tar.gz -C creda
python3 create_new_cl.py --new_cl_name {CL}
python3 creda/make_cl.py .

status building "Vivado: synthesis, placement and routing"
cd {CL}/build/scripts
export CL_DIR=$(cd ../.. && pwd)
python3 aws_build_dcp_from_cl.py --cl={CL} --clock_recipe_a={recipe} --no-encrypt
TAR=$(ls ../checkpoints/*.Developer_CL.tar | head -1)
[ -n "$TAR" ] || finish failed "no checkpoint was made"
put "$TAR" $S3/build.tar
for report in ../reports/*; do put "$report" $S3/reports/$(basename "$report"); done
# Vivado's timing summary says so when timing is not met: no AFI of that.
if grep -qs "Timing constraints are not met" ../reports/*; then
  finish failed "timing not met: see the timing reports"
  exit 1
fi

status imaging "the AFI asked for"
aws ec2 create-fpga-image --region $REGION --name creda-$RUN \
  --description "CReda run $RUN" \
  --input-storage-location Bucket=$BUCKET,Key=runs/$RUN/build.tar \
  --logs-storage-location Bucket=$BUCKET,Key=runs/$RUN/afi-logs/ \
  --tag-specifications 'ResourceType=fpga-image,Tags=[{{Key=creda-run,Value={id}}}]' > /tmp/afi.json
put /tmp/afi.json $S3/afi.json
finish built "the AFI is being made"
"#
    )
}

/// The files a run sends: what `make_cl.py` takes in `creda/`, as paths
/// and texts. `sources` are the design's Verilog, by file name.
pub fn files(
    top: &str,
    ports: &[Port],
    sources: &[(String, String)],
) -> Result<Vec<(String, String)>, String> {
    let mut files = vec![
        (
            "design/creda_axil.v".to_owned(),
            format!("`define CREDA_FPGA\n{}", wrapper(top, ports)?),
        ),
        ("ocl.inc".to_owned(), OCL.to_owned()),
        ("timing.xdc".to_owned(), timing()),
        ("make_cl.py".to_owned(), MAKE_CL.to_owned()),
        (
            "map.json".to_owned(),
            format!(
                "{}\n",
                serde_json::to_string_pretty(&map(top, ports)?).expect("JSON")
            ),
        ),
    ];
    for (name, text) in sources {
        let base = name.rsplit('/').next().unwrap_or(name);
        if !(base.ends_with(".v") || base.ends_with(".sv")) {
            return Err(format!("`{name}` is not Verilog: a .v or .sv file"));
        }
        if base == "creda_axil.v" || base.starts_with("cl_creda") {
            return Err(format!("`{name}` has a name the build keeps for its own"));
        }
        files.push((format!("design/{base}"), text.clone()));
    }
    Ok(files)
}

/// What a run is, kept with it: the design's top, its ports, and how it
/// is built.
pub fn description(top: &str, ports: &[Port], build: &Build) -> serde_json::Value {
    json!({
        "id": build.id,
        "top": top,
        "region": build.region,
        "hdk": build.hdk,
        "clock_recipe_a": build.recipe,
        "pace": PACE,
        "inputs": ports.iter().filter(|port| port.input && !port.clock).count(),
        "outputs": ports.iter().filter(|port| !port.input).count(),
    })
}
