//! The plumbing against a stand-in for the `aws` command line: an account
//! made ready from nothing, and found ready again without anything made
//! twice; what is not ready said; a design built (wrapped, packed, sent,
//! a build machine started that ends itself); its run followed to an AFI.
//!
//! The stand-in keeps its account in a folder: what there is, as JSON, the
//! objects of its buckets as files, and every call it was given.

use std::path::{Path, PathBuf};
use std::process::Command;

use creda_aws::{Config, ROLE, build, doctor, follow, runs, setup, status};
use serde_json::{Value, json};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

const STAND_IN: &str = r#"#!/usr/bin/env python3
import json, os, shutil, sys
W = os.environ["CREDA_AWS_WORLD"]
args = sys.argv[1:]
def take(option):
    if option in args:
        at = args.index(option)
        value = args[at + 1]
        del args[at:at + 2]
        return value
region, output, profile = take("--region"), take("--output"), take("--profile")
open(os.path.join(W, "calls.log"), "a").write(json.dumps([region] + args) + "\n")
world = json.load(open(os.path.join(W, "world.json")))
def save():
    json.dump(world, open(os.path.join(W, "world.json"), "w"))
def arg(name):
    return args[args.index(name) + 1] if name in args else None
def no(message, code=254):
    sys.stderr.write(message + "\n")
    sys.exit(code)
def say(value):
    print(json.dumps(value))
def s3(url):
    bucket, _, key = url[5:].partition("/")
    return bucket, key, os.path.join(W, "s3", bucket, key)
service, op = args[0], (args[1] if len(args) > 1 else "")
if service == "sts":
    if world.get("no_credentials"):
        no("Unable to locate credentials. You can configure credentials by running \"aws configure\".")
    say({"Account": world["account"], "Arn": "arn:aws:iam::%s:user/creda" % world["account"]})
elif op == "head-bucket":
    say({}) if arg("--bucket") in world["buckets"] else no("An error occurred (404) when calling the HeadBucket operation: Not Found")
elif op == "create-bucket":
    world["buckets"].append(arg("--bucket"))
    world.setdefault("constraints", {})[arg("--bucket")] = arg("--create-bucket-configuration")
    save()
    say({"Location": "/" + arg("--bucket")})
elif op == "put-public-access-block":
    world.setdefault("closed", []).append(arg("--bucket"))
    save()
elif op == "get-role":
    say({"Role": {"RoleName": arg("--role-name")}}) if arg("--role-name") in world["roles"] else no("An error occurred (NoSuchEntity) when calling the GetRole operation")
elif op == "create-role":
    world["roles"].append(arg("--role-name"))
    world.setdefault("trust", {})[arg("--role-name")] = json.loads(arg("--assume-role-policy-document"))
    save()
    say({"Role": {}})
elif op == "put-role-policy":
    world.setdefault("policies", {})[arg("--role-name")] = json.loads(arg("--policy-document"))
    save()
elif op == "get-instance-profile":
    name = arg("--instance-profile-name")
    if name in world["profiles"]:
        say({"InstanceProfile": {"Roles": [{"RoleName": role} for role in world["profiles"][name]]}})
    else:
        no("An error occurred (NoSuchEntity) when calling the GetInstanceProfile operation")
elif op == "create-instance-profile":
    world["profiles"][arg("--instance-profile-name")] = []
    save()
    say({})
elif op == "add-role-to-instance-profile":
    world["profiles"][arg("--instance-profile-name")].append(arg("--role-name"))
    save()
elif op == "describe-images":
    wanted = arg("--image-ids")
    say({"Images": [image for image in world["images"] if wanted is None or image["ImageId"] == wanted]})
elif op == "get-service-quota":
    say({"Quota": {"Value": world["quota"]}})
elif service == "s3" and op == "cp":
    source, target = [each for each in args[2:] if not each.startswith("--")]
    if source.startswith("s3://"):
        bucket, key, path = s3(source)
        if not os.path.exists(path):
            no("fatal error: An error occurred (404) when calling the HeadObject operation: Key \"%s\" does not exist" % key, 1)
        if target == "-":
            sys.stdout.write(open(path).read())
        else:
            shutil.copy(path, target)
    else:
        bucket, key, path = s3(target)
        if bucket not in world["buckets"]:
            no("upload failed: An error occurred (NoSuchBucket)", 1)
        os.makedirs(os.path.dirname(path), exist_ok=True)
        shutil.copy(source, path)
elif service == "s3" and op == "ls":
    bucket, key, path = s3(args[2])
    if os.path.isdir(path):
        for name in sorted(os.listdir(path)):
            print("                           PRE %s/" % name)
elif op == "run-instances":
    data = arg("--user-data")
    world.setdefault("started", []).append({"args": args, "user_data": open(data[len("file://"):]).read()})
    save()
    say({"Instances": [{"InstanceId": "i-0123456789abcdef0"}]})
elif op == "describe-fpga-images":
    afi = arg("--fpga-image-ids")
    say({"FpgaImages": [{"FpgaImageId": afi, "State": world["fpga_images"].get(afi, {"Code": "pending"})}]})
else:
    no("the stand-in does not know: " + " ".join(args), 2)
"#;

struct World {
    dir: PathBuf,
}

impl World {
    fn new(name: &str) -> World {
        let dir = root().join("target/aws").join(name);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let program = dir.join("aws");
        std::fs::write(&program, STAND_IN).unwrap();
        Command::new("chmod")
            .arg("+x")
            .arg(&program)
            .status()
            .unwrap();
        let world = World { dir };
        world.set(json!({
            "account": "123456789012",
            "buckets": [],
            "roles": [],
            "profiles": {},
            "images": [
                {"ImageId": "ami-ubuntu", "Name": "FPGA Developer AMI(Ubuntu)-1.19.2", "CreationDate": "2026-03-01"},
                {"ImageId": "ami-rocky", "Name": "FPGA Developer AMI(Rocky Linux)-1.19.3", "CreationDate": "2026-02-01"},
                {"ImageId": "ami-rocky-old", "Name": "FPGA Developer AMI(Rocky Linux)-1.18.2", "CreationDate": "2025-08-01"}
            ],
            "quota": 0,
            "fpga_images": {}
        }));
        world
    }

    fn get(&self) -> Value {
        serde_json::from_str(&std::fs::read_to_string(self.dir.join("world.json")).unwrap())
            .unwrap()
    }

    fn set(&self, world: Value) {
        std::fs::write(self.dir.join("world.json"), world.to_string()).unwrap();
    }

    fn edit(&self, change: impl FnOnce(&mut Value)) {
        let mut world = self.get();
        change(&mut world);
        self.set(world);
    }

    fn calls(&self) -> Vec<Vec<String>> {
        std::fs::read_to_string(self.dir.join("calls.log"))
            .unwrap_or_default()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    fn object(&self, url: &str) -> PathBuf {
        let rest = url.strip_prefix("s3://").unwrap();
        self.dir.join("s3").join(rest)
    }

    fn put(&self, url: &str, text: &str) {
        let path = self.object(url);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
}

/// The whole of it, in order, in a process of its own whose environment
/// points `creda_aws` at the stand-in: the test below, run again by this
/// one with that environment (the workspace forbids setting it in place).
#[test]
fn an_account_made_ready_and_a_design_built_on_it() {
    let dir = root().join("target/aws/plumbing");
    let output = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "in_the_stand_in",
            "--ignored",
            "--nocapture",
            "--test-threads",
            "1",
        ])
        .env("CREDA_AWS_CLI", dir.join("aws"))
        .env("CREDA_AWS_WORLD", &dir)
        .env("CREDA_AWS_CONFIG", dir.join("config/aws.json"))
        .output()
        .unwrap();
    let said = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        output.status.success() && said.contains("1 passed"),
        "{said}"
    );
}

#[test]
#[ignore = "run by the test above, with the stand-in's environment"]
fn in_the_stand_in() {
    if std::env::var_os("CREDA_AWS_WORLD").is_none() {
        return;
    }
    let world = World::new("plumbing");

    // No credentials: said, and how to give them.
    world.edit(|world| world["no_credentials"] = json!(true));
    let error = setup("us-west-2", None, None, &mut |_| {}).unwrap_err();
    assert!(
        error.contains("the AWS credentials do not work") && error.contains("aws configure"),
        "{error}"
    );
    world.edit(|world| world["no_credentials"] = json!(false));

    // ---- Made from nothing ----
    let mut said = Vec::new();
    let config = setup("us-west-2", None, None, &mut |line| {
        said.push(line.to_owned())
    })
    .unwrap();
    assert_eq!(
        said,
        [
            "account 123456789012, region us-west-2",
            "bucket creda-fpga-123456789012-us-west-2: made, closed to the public",
            "role creda-fpga-build: made",
            "instance profile creda-fpga-build: made",
            "FPGA Developer AMI ami-rocky",
            &format!("kept in {}", world.dir.join("config/aws.json").display()),
        ]
    );
    let made = world.get();
    assert_eq!(
        made["buckets"],
        json!(["creda-fpga-123456789012-us-west-2"])
    );
    assert_eq!(
        made["constraints"]["creda-fpga-123456789012-us-west-2"],
        "LocationConstraint=us-west-2"
    );
    assert_eq!(made["closed"], json!(["creda-fpga-123456789012-us-west-2"]));
    assert_eq!(
        made["trust"][ROLE]["Statement"][0]["Principal"]["Service"],
        "ec2.amazonaws.com"
    );
    let policy = &made["policies"][ROLE]["Statement"];
    assert_eq!(
        policy[0]["Resource"],
        json!([
            "arn:aws:s3:::creda-fpga-123456789012-us-west-2",
            "arn:aws:s3:::creda-fpga-123456789012-us-west-2/*"
        ])
    );
    assert!(
        policy[1]["Action"]
            .as_array()
            .unwrap()
            .contains(&json!("ec2:CreateFpgaImage"))
    );
    assert_eq!(made["profiles"][ROLE], json!([ROLE]));
    assert_eq!(Config::load().unwrap(), config);
    assert_eq!(
        (
            config.build_instance.as_str(),
            config.hdk.as_str(),
            config.recipe.as_str()
        ),
        ("r6i.2xlarge", "f2", "A1")
    );
    assert!(
        world.calls().iter().all(|call| call[0] == "us-west-2"),
        "every call in the region"
    );

    // ---- Found again: nothing made twice ----
    let before = world.calls().len();
    let mut said = Vec::new();
    setup("us-west-2", None, None, &mut |line| {
        said.push(line.to_owned())
    })
    .unwrap();
    assert!(said.iter().any(|line| line.ends_with(": there")));
    let again: Vec<String> = world.calls()[before..]
        .iter()
        .map(|call| call[2].clone())
        .collect();
    assert!(
        !again
            .iter()
            .any(|op| op.starts_with("create-") || op.starts_with("add-")),
        "{again:?}"
    );
    // An instance profile left without its role (as a half-done setup
    // leaves it): given it again.
    world.edit(|world| world["profiles"][ROLE] = json!([]));
    let mut said = Vec::new();
    setup("us-west-2", None, None, &mut |line| {
        said.push(line.to_owned())
    })
    .unwrap();
    assert!(
        said.contains(&format!("instance profile {ROLE}: given its role")),
        "{said:?}"
    );
    assert_eq!(world.get()["profiles"][ROLE], json!([ROLE]));

    // ---- What is ready ----
    let lines = doctor(&config).unwrap();
    let ready: Vec<bool> = lines.iter().map(|(ok, _)| *ok).collect();
    assert_eq!(ready, [true, true, true, true, false], "{lines:?}");
    assert!(
        lines[4].1.contains("ask for more in Service Quotas") && lines[4].1.contains("us-west-2")
    );
    world.edit(|world| world["quota"] = json!(96));
    assert!(doctor(&config).unwrap().iter().all(|(ok, _)| *ok));
    world.edit(|world| world["images"] = json!([]));
    let lines = doctor(&config).unwrap();
    assert!(
        !lines[3].0 && lines[3].1.contains("subscribe to it in AWS Marketplace"),
        "{lines:?}"
    );

    // ---- A design built ----
    let source = std::fs::read_to_string(root().join("tests/designs/counter/counter.v")).unwrap();
    let mut said = Vec::new();
    let id = build(
        &config,
        &[("counter.v".into(), source)],
        None,
        &mut |line| said.push(line.to_owned()),
    )
    .unwrap();
    assert!(
        said[0].starts_with(&format!("run {id}: `counter`")),
        "{said:?}"
    );
    assert!(
        said.last()
            .unwrap()
            .contains("ends itself when the build is done")
    );
    let base = format!("s3://{}/runs/{id}", config.bucket);
    // What was sent: the files make_cl.py takes, the script, the run.
    let packed = world.object(&format!("{base}/cl.tar.gz"));
    let listed = Command::new("tar")
        .arg("-tzf")
        .arg(&packed)
        .output()
        .unwrap();
    let mut names: Vec<String> = String::from_utf8_lossy(&listed.stdout)
        .lines()
        .map(|name| name.trim_start_matches("./").to_owned())
        .filter(|name| !name.is_empty() && !name.ends_with('/'))
        .collect();
    names.sort();
    assert_eq!(
        names,
        [
            "design/counter.v",
            "design/creda_axil.v",
            "make_cl.py",
            "map.json",
            "ocl.inc",
            "timing.xdc"
        ]
    );
    let script = std::fs::read_to_string(world.object(&format!("{base}/build.sh"))).unwrap();
    assert!(
        script.contains(&format!("RUN={id}"))
            && script.contains(&format!("BUCKET={}", config.bucket))
    );
    let run: Value = serde_json::from_str(
        &std::fs::read_to_string(world.object(&format!("{base}/run.json"))).unwrap(),
    )
    .unwrap();
    assert_eq!(
        (run["top"].as_str(), run["id"].as_str()),
        (Some("counter"), Some(id.as_str()))
    );
    // The machine: the build's, ending itself, its script the user data.
    let started = &world.get()["started"][0];
    let args: Vec<&str> = started["args"]
        .as_array()
        .unwrap()
        .iter()
        .map(|arg| arg.as_str().unwrap())
        .collect();
    let after = |option: &str| args[args.iter().position(|arg| *arg == option).unwrap() + 1];
    assert_eq!(after("--image-id"), "ami-rocky");
    assert_eq!(after("--instance-type"), "r6i.2xlarge");
    assert_eq!(after("--iam-instance-profile"), format!("Name={ROLE}"));
    assert_eq!(after("--instance-initiated-shutdown-behavior"), "terminate");
    assert!(after("--block-device-mappings").contains("VolumeSize=150"));
    assert!(after("--tag-specifications").contains(&format!("Key=creda-run,Value={id}")));
    assert_eq!(started["user_data"].as_str().unwrap(), script);

    // ---- Followed ----
    let now = status(&config, &id).unwrap();
    assert_eq!(
        (now.build.as_str(), now.image.as_deref(), now.over()),
        ("starting", None, false)
    );
    world.put(
        &format!("{base}/build.log"),
        "HDK set up\nVivado: synthesis\n",
    );
    world.put(&format!("{base}/status.json"), r#"{"status": "building", "time": 1, "detail": "Vivado: synthesis, placement and routing"}"#);
    assert_eq!(status(&config, &id).unwrap().build, "building");
    world.put(
        &format!("{base}/build.log"),
        "HDK set up\nVivado: synthesis\nVivado: routed, timing met\n",
    );
    world.put(
        &format!("{base}/status.json"),
        r#"{"status": "built", "time": 2, "detail": "the AFI is being made"}"#,
    );
    world.put(
        &format!("{base}/afi.json"),
        r#"{"FpgaImageId": "afi-0abc", "FpgaImageGlobalId": "agfi-0def"}"#,
    );
    let pending = status(&config, &id).unwrap();
    assert_eq!(
        (
            pending.afi.clone(),
            pending.image.as_deref(),
            pending.over()
        ),
        (
            Some(("afi-0abc".into(), "agfi-0def".into())),
            Some("pending"),
            false
        )
    );
    world.edit(|world| world["fpga_images"]["afi-0abc"] = json!({"Code": "available"}));
    let mut seen = Vec::new();
    let end = follow(
        &config,
        &id,
        std::time::Duration::from_millis(1),
        &mut |line| seen.push(line.to_owned()),
    )
    .unwrap();
    assert_eq!(end.image.as_deref(), Some("available"));
    assert_eq!(
        seen,
        [
            "HDK set up",
            "Vivado: synthesis",
            "Vivado: routed, timing met",
            "[built, AFI available] the AFI is being made"
        ]
    );
    assert_eq!(runs(&config).unwrap(), std::slice::from_ref(&id));

    // A build that failed is over, and says why.
    world.put(
        &format!("{base}/status.json"),
        r#"{"status": "failed", "time": 3, "detail": "the build stopped at line 40"}"#,
    );
    std::fs::remove_file(world.object(&format!("{base}/afi.json"))).unwrap();
    let failed = status(&config, &id).unwrap();
    assert!(failed.over() && failed.detail == "the build stopped at line 40");
    // A run that is not there.
    assert_eq!(status(&config, "nope").unwrap_err(), "there is no run nope");
    // Verilog that does not read: nothing sent, nothing started.
    let started_before = world.get()["started"].as_array().unwrap().len();
    let error = build(
        &config,
        &[(
            "bad.v".into(),
            "module b (input a);\n  assign = a;\nendmodule\n".into(),
        )],
        None,
        &mut |_| {},
    )
    .unwrap_err();
    assert!(error.contains("bad.v:2:10"), "{error}");
    assert_eq!(
        world.get()["started"].as_array().unwrap().len(),
        started_before
    );
}
