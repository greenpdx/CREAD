//! The plumbing against a stand-in for the `aws` command line: an account
//! made ready from nothing, and found ready again without anything made
//! twice; what is not ready said; a design built (wrapped, packed, sent,
//! a build machine started that ends itself); its run followed to an AFI.
//!
//! The stand-in keeps its account in a folder: what there is, as JSON, the
//! objects of its buckets as files, and every call it was given.

use std::path::{Path, PathBuf};
use std::process::Command;

use creda_aws::{
    Config, GROUP, ROLE, build, doctor, follow, runs, session_open, session_start, session_stop,
    sessions, setup, status,
};
use creda_fpga::drive::{INSTANCE_PROGRAM, words_of};

/// The agent's address, as setup is told it.
const FROM: &str = "203.0.113.7/32";
use serde_json::{Value, json};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The stand-in for `aws`, which the page's test uses too.
const STAND_IN: &str = include_str!("stand-in/aws");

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
        // ssh: the instance's program on a file for its BAR, the command
        // line it was given kept.
        let ssh = dir.join("ssh");
        std::fs::write(&ssh, format!("#!/bin/bash\nprintf '%s\\n' \"$@\" > {0}/ssh.args\nexec python3 -I {0}/creda_fpga.py --bar {0}/bar --timeout 0.5 --active {0}/active\n", dir.display())).unwrap();
        std::fs::write(dir.join("creda_fpga.py"), INSTANCE_PROGRAM).unwrap();
        Command::new("chmod").arg("+x").arg(&ssh).status().unwrap();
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
            "fpga_images": {},
            "prices": {"us-west-2": {"r6i.2xlarge": 0.504, "f2.6xlarge": 1.98}, "us-east-1": {"r6i.2xlarge": 9.0, "f2.6xlarge": 9.0}}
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
        .env("CREDA_SSH", dir.join("ssh"))
        .env("CREDA_SSH_FROM", "203.0.113.7/32")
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
    let error = setup("us-west-2", None, None, Some(FROM), &mut |_| {}).unwrap_err();
    assert!(
        error.contains("the AWS credentials do not work") && error.contains("aws configure"),
        "{error}"
    );
    world.edit(|world| world["no_credentials"] = json!(false));

    // ---- Made from nothing ----
    let mut said = Vec::new();
    let config = setup("us-west-2", None, None, Some(FROM), &mut |line| {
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
            &format!(
                "SSH key {}: made",
                world.dir.join("config/aws_ssh").display()
            ),
            "security group creda-fpga-run: made",
            "security group creda-fpga-run: SSH from 203.0.113.7/32 let in",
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
    setup("us-west-2", None, None, Some(FROM), &mut |line| {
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
    setup("us-west-2", None, None, Some(FROM), &mut |line| {
        said.push(line.to_owned())
    })
    .unwrap();
    assert!(
        said.contains(&format!("instance profile {ROLE}: given its role")),
        "{said:?}"
    );
    assert_eq!(world.get()["profiles"][ROLE], json!([ROLE]));
    // From another address: the old one shut, the new let in.
    let mut said = Vec::new();
    setup(
        "us-west-2",
        None,
        None,
        Some("198.51.100.9/32"),
        &mut |line| said.push(line.to_owned()),
    )
    .unwrap();
    assert!(
        said.contains(&format!(
            "security group {GROUP}: SSH from 203.0.113.7/32 shut"
        )),
        "{said:?}"
    );
    assert!(
        said.contains(&format!(
            "security group {GROUP}: SSH from 198.51.100.9/32 let in"
        )),
        "{said:?}"
    );
    assert_eq!(
        world.get()["groups"][GROUP]["ssh"],
        json!(["198.51.100.9/32"])
    );
    assert!(said.contains(&format!(
        "SSH key {}: there",
        world.dir.join("config/aws_ssh").display()
    )));

    // ---- What is ready, and how to make ready what is not ----
    let checks = doctor(&config).unwrap();
    let keys: Vec<(&str, bool)> = checks.iter().map(|check| (check.key, check.ok)).collect();
    assert_eq!(
        keys,
        [
            ("credentials", true),
            ("bucket", true),
            ("role", true),
            ("ami", true),
            ("quota", false),
            ("limit", true)
        ],
        "{checks:?}"
    );
    let quota = checks[4].fix.as_ref().unwrap();
    assert_eq!(quota.how, "link");
    assert!(
        quota.text.contains("Running On-Demand F instances") && quota.text.contains("us-west-2"),
        "{quota:?}"
    );
    assert_eq!(
        quota.link.as_deref(),
        Some(
            "https://us-west-2.console.aws.amazon.com/servicequotas/home/services/ec2/quotas/L-74FC7D96"
        )
    );
    assert!(
        checks
            .iter()
            .filter(|check| check.ok)
            .all(|check| check.fix.is_none())
    );
    assert_eq!(
        checks[5].text,
        "spending limit: $10.00 an hour for all that runs at once"
    );
    world.edit(|world| world["quota"] = json!(96));
    assert!(doctor(&config).unwrap().iter().all(|check| check.ok));
    let images = world.get()["images"].clone();
    world.edit(|world| world["images"] = json!([]));
    let checks = doctor(&config).unwrap();
    let ami = &checks[3];
    assert!(
        !ami.ok && ami.fix.as_ref().unwrap().link.as_deref() == Some(creda_aws::ready::MARKETPLACE),
        "{ami:?}"
    );
    world.edit(|world| world["images"] = images);
    // No credentials: on the agent's machine, by hand.
    world.edit(|world| world["no_credentials"] = json!(true));
    let checks = doctor(&config).unwrap();
    assert_eq!(
        (
            checks.len(),
            checks[0].ok,
            checks[0].fix.as_ref().unwrap().how
        ),
        (1, false, "hand")
    );
    assert!(
        checks[0]
            .fix
            .as_ref()
            .unwrap()
            .text
            .contains("aws configure")
    );
    world.edit(|world| world["no_credentials"] = json!(false));
    // No setup: asked for, the page may do it.
    let checks = creda_aws::ready::checks(Err("there is no setup")).unwrap();
    assert_eq!(
        checks
            .iter()
            .map(|check| (check.key, check.ok))
            .collect::<Vec<_>>(),
        [("credentials", true), ("setup", false)]
    );
    assert_eq!(checks[1].fix.as_ref().unwrap().how, "setup");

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
    let run_map = std::fs::read_to_string(world.object(&format!("{base}/map.json"))).unwrap();
    let map: Value = serde_json::from_str(&run_map).unwrap();
    assert_eq!(map["top"], "counter");

    // ---- A session: the AFI on an F2 ----
    assert_eq!(
        session_start(&config, "nope", &mut |_| {}).unwrap_err(),
        "there is no run nope"
    );
    world.edit(|world| world["fpga_images"]["afi-0abc"] = json!({"Code": "pending"}));
    let error = session_start(&config, &id, &mut |_| {}).unwrap_err();
    assert_eq!(
        error,
        format!("run {id}'s AFI is not available yet: it is pending")
    );
    world.edit(|world| world["fpga_images"]["afi-0abc"] = json!({"Code": "available"}));
    let mut said = Vec::new();
    let session = session_start(&config, &id, &mut |line| said.push(line.to_owned())).unwrap();
    assert!(
        said[0].starts_with(&format!("session {session}: F2 i-"))
            && said[0].ends_with("with agfi-0def: it ends itself after 30 idle minutes"),
        "{said:?}"
    );
    let started = world.get()["started"]
        .as_array()
        .unwrap()
        .last()
        .unwrap()
        .clone();
    let args: Vec<&str> = started["args"]
        .as_array()
        .unwrap()
        .iter()
        .map(|arg| arg.as_str().unwrap())
        .collect();
    let after = |option: &str| args[args.iter().position(|arg| *arg == option).unwrap() + 1];
    assert_eq!(after("--instance-type"), "f2.6xlarge");
    assert_eq!(after("--security-group-ids"), "sg-0c4eda");
    assert_eq!(after("--instance-initiated-shutdown-behavior"), "terminate");
    assert!(after("--tag-specifications").contains(&format!("Key=creda-session,Value={session}")));
    // What it runs: the agent's key let in, the program, the AFI, the watch.
    let script = started["user_data"].as_str().unwrap();
    let key = std::fs::read_to_string(format!("{}.pub", config.ssh_key)).unwrap();
    for part in [
        format!("echo '{}' > /home/creda/.ssh/authorized_keys", key.trim()),
        format!(
            "cat > /opt/creda/creda_fpga.py <<'CREDA_PROGRAM'\n{INSTANCE_PROGRAM}CREDA_PROGRAM\n"
        ),
        "fpga-load-local-image -S 0 -I agfi-0def -H".to_owned(),
        // The agent's user may run the program as root, and nothing else.
        "echo 'creda ALL=(root) NOPASSWD: /usr/bin/python3 /opt/creda/creda_fpga.py *' > /etc/sudoers.d/creda".to_owned(),
        "status ready".to_owned(),
        "end ended \"idle 30 minutes\"".to_owned(),
        "end ended \"up 8 hours\"".to_owned(),
    ] {
        assert!(script.contains(&part), "{part}");
    }
    let path = world.dir.join("session.sh");
    std::fs::write(&path, script).unwrap();
    assert!(
        Command::new("bash")
            .arg("-n")
            .arg(&path)
            .status()
            .unwrap()
            .success()
    );
    let kept = |file: &str| {
        std::fs::read_to_string(
            world.object(&format!("s3://{}/sessions/{session}/{file}", config.bucket)),
        )
        .unwrap()
    };
    assert_eq!(kept("map.json"), run_map);

    let up = sessions(&config).unwrap();
    assert_eq!(up.len(), 1);
    assert_eq!(
        (
            up[0].id.as_str(),
            up[0].run.as_str(),
            up[0].state.as_str(),
            up[0].status.as_str()
        ),
        (session.as_str(), id.as_str(), "running", "starting")
    );
    assert_eq!(up[0].address.as_deref(), Some("198.51.100.20"));
    let error = session_open(&config, &session).err().unwrap();
    assert_eq!(
        error,
        format!("session {session} is not ready: it is starting (an F2 asked for)")
    );

    // Ready: the design reached over SSH, through the program on its BAR.
    world.put(
        &format!("s3://{}/sessions/{session}/status.json", config.bucket),
        r#"{"status": "ready", "detail": "the AFI loaded on slot 0"}"#,
    );
    let offset = |key: &str, name: &str| {
        map[key]
            .as_array()
            .unwrap()
            .iter()
            .find(|port| port["name"] == name)
            .unwrap()["offset"]
            .as_u64()
            .unwrap() as usize
    };
    let mut bar = vec![0u8; 4096];
    bar[0..4].copy_from_slice(&creda_fpga::ID.to_le_bytes());
    bar[offset("outputs", "q")..offset("outputs", "q") + 4]
        .copy_from_slice(&0x1a5_u32.to_le_bytes());
    std::fs::write(world.dir.join("bar"), bar).unwrap();
    let mut open = session_open(&config, &session).unwrap();
    let reading = open
        .device
        .io(&[("en".into(), words_of(1, "1").unwrap())], 0)
        .unwrap();
    // q is 8 bits: what is above them is not q's.
    assert_eq!(
        reading
            .outputs
            .iter()
            .find(|(name, _)| name == "q")
            .unwrap()
            .1,
        [0xa5]
    );
    drop(open);
    let bar = std::fs::read(world.dir.join("bar")).unwrap();
    assert_eq!(bar[offset("inputs", "en")], 1);
    let ssh: Vec<String> = std::fs::read_to_string(world.dir.join("ssh.args"))
        .unwrap()
        .lines()
        .map(str::to_owned)
        .collect();
    let line = ssh.join(" ");
    assert!(
        line.starts_with(&format!(
            "-i {} -o BatchMode=yes -o StrictHostKeyChecking=accept-new",
            config.ssh_key
        )),
        "{line}"
    );
    assert!(
        line.contains(&format!(
            "UserKnownHostsFile={}",
            world
                .dir
                .join("config/known_hosts")
                .join(&session)
                .display()
        )),
        "{line}"
    );
    assert!(
        line.ends_with(
            "creda@198.51.100.20 sudo /usr/bin/python3 /opt/creda/creda_fpga.py --slot 0"
        ),
        "{line}"
    );

    // ---- The agent's calls, as the page makes them ----
    let agent = creda_aws::serve::Agent::new(Some("secret".into()));
    let call = |method: &str, path: &str, body: &str| {
        let answer = agent.answer(method, path, Some("Bearer secret"), body.as_bytes());
        let text = String::from_utf8(answer.body).unwrap();
        (
            answer.status,
            serde_json::from_str::<Value>(&text).unwrap_or(Value::String(text)),
        )
    };
    let health = agent.answer("GET", "/api/aws/health", None, b"");
    assert_eq!(
        (health.status, String::from_utf8(health.body).unwrap()),
        (200, r#"{"agent":"creda-aws","token":true}"#.to_owned())
    );
    assert_eq!(agent.answer("GET", "/api/aws/runs", None, b"").status, 401);
    assert_eq!(
        agent
            .answer("GET", "/api/aws/runs", Some("Bearer wrong"), b"")
            .status,
        401
    );
    let (code, listed) = call("GET", "/api/aws/runs", "");
    assert_eq!(code, 200, "{listed}");
    assert_eq!(
        listed["runs"],
        json!([{"id": id, "top": "counter", "build": "built", "detail": "the AFI is being made", "afi": "afi-0abc", "agfi": "agfi-0def", "image": "available"}])
    );
    let (_, run) = call("GET", &format!("/api/aws/runs/{id}"), "");
    assert_eq!(
        (run["image"].as_str(), run["over"].as_bool()),
        (Some("available"), Some(true))
    );
    let (_, log) = call("GET", &format!("/api/aws/runs/{id}/log"), "");
    assert_eq!(
        log,
        Value::String("HDK set up\nVivado: synthesis\nVivado: routed, timing met\n".into())
    );
    assert_eq!(call("GET", "/api/aws/runs/nope", "").0, 404);
    let (_, up) = call("GET", "/api/aws/sessions", "");
    assert_eq!(
        (
            up["sessions"][0]["id"].as_str(),
            up["sessions"][0]["status"].as_str()
        ),
        (Some(session.as_str()), Some("ready"))
    );
    let (_, kept_map) = call("GET", &format!("/api/aws/sessions/{session}/map"), "");
    assert_eq!(kept_map, map);
    let (code, reading) = call(
        "POST",
        &format!("/api/aws/sessions/{session}/io"),
        r#"{"set": {"en": 0}, "step": 0}"#,
    );
    assert_eq!(
        (code, &reading["outputs"]["q"], &reading["outputs"]["wrap"]),
        (200, &json!("0xa5"), &json!("0x0")),
        "{reading}"
    );
    assert_eq!(
        std::fs::read(world.dir.join("bar")).unwrap()[offset("inputs", "en")],
        0
    );
    // The same SSH for the next call: one more line on it, none opened.
    std::fs::remove_file(world.dir.join("ssh.args")).unwrap();
    assert_eq!(
        call(
            "POST",
            &format!("/api/aws/sessions/{session}/io"),
            r#"{"set": {"en": "0x1"}}"#
        )
        .0,
        200
    );
    assert!(!world.dir.join("ssh.args").exists());
    // A call that fails ends that SSH: the next opens another.
    let status_at = creda_fpga::REG_STATUS as usize;
    let mut bar = std::fs::read(world.dir.join("bar")).unwrap();
    bar[status_at] = 1;
    std::fs::write(world.dir.join("bar"), &bar).unwrap();
    let (code, said) = call("POST", &format!("/api/aws/sessions/{session}/io"), "{}");
    assert_eq!(code, 502, "{said}");
    assert!(
        said["error"]
            .as_str()
            .unwrap()
            .contains("waited 0.5s for 18"),
        "{said}"
    );
    bar[status_at] = 0;
    std::fs::write(world.dir.join("bar"), &bar).unwrap();
    assert_eq!(
        call("POST", &format!("/api/aws/sessions/{session}/io"), "{}").0,
        200
    );
    assert!(world.dir.join("ssh.args").exists(), "a new SSH");
    // A run's cycles replayed: each cycle's outputs read (the program's
    // BAR holds q at 0xa5 throughout), its inputs written.
    let (code, read) = call(
        "POST",
        &format!("/api/aws/sessions/{session}/replay"),
        r#"{"inputs": ["rst", "en"], "cycles": [["0x1", "0x0"], ["0x0", "0x1"], ["0x0", "0x1"]]}"#,
    );
    assert_eq!(code, 200, "{read}");
    assert_eq!(
        read,
        json!({"outputs": ["q", "wrap"], "cycles": [["0xa5", "0x0"], ["0xa5", "0x0"], ["0xa5", "0x0"]]})
    );
    let bar = std::fs::read(world.dir.join("bar")).unwrap();
    assert_eq!(
        (bar[offset("inputs", "rst")], bar[offset("inputs", "en")]),
        (0, 1),
        "the last cycle's inputs written"
    );
    // A replay that fails ends that SSH too: the next opens another.
    let mut bar = std::fs::read(world.dir.join("bar")).unwrap();
    bar[status_at] = 1;
    std::fs::write(world.dir.join("bar"), &bar).unwrap();
    let (code, said) = call(
        "POST",
        &format!("/api/aws/sessions/{session}/replay"),
        r#"{"inputs": ["rst", "en"], "cycles": [["0x0", "0x0"]]}"#,
    );
    assert_eq!(code, 502, "{said}");
    bar[status_at] = 0;
    std::fs::write(world.dir.join("bar"), &bar).unwrap();
    std::fs::remove_file(world.dir.join("ssh.args")).unwrap();
    assert_eq!(
        call(
            "POST",
            &format!("/api/aws/sessions/{session}/replay"),
            r#"{"inputs": ["rst", "en"], "cycles": []}"#
        )
        .0,
        200
    );
    assert!(world.dir.join("ssh.args").exists(), "a new SSH");
    for (body, said) in [
        (
            r#"{"inputs": ["en", "rst"], "cycles": []}"#,
            "the inputs sent (en, rst) are not the design's (rst, en)",
        ),
        (
            r#"{"inputs": ["rst", "en"], "cycles": [["0x1"]]}"#,
            "cycle 0 has not a value for each input",
        ),
        (
            r#"{"inputs": ["rst", "en"], "cycles": [["0x2", "0x0"]]}"#,
            "cycle 0: `rst`: `0x2` is wider than 1 bits",
        ),
        (
            r#"{"cycles": []}"#,
            "a replay wants `inputs`: the names, in order",
        ),
    ] {
        let (code, answer) = call("POST", &format!("/api/aws/sessions/{session}/replay"), body);
        assert_eq!(
            (code, answer["error"].as_str()),
            (400, Some(said)),
            "{body}"
        );
    }
    let (code, said) = call(
        "POST",
        &format!("/api/aws/sessions/{session}/io"),
        r#"{"set": {"nope": 1}}"#,
    );
    assert_eq!(
        (code, said["error"].as_str()),
        (400, Some("`counter` has no input `nope`"))
    );
    let (code, said) = call(
        "POST",
        &format!("/api/aws/sessions/{session}/io"),
        r#"{"set": {"en": "0x2"}}"#,
    );
    assert_eq!(
        (code, said["error"].as_str()),
        (400, Some("`en`: `0x2` is wider than 1 bits"))
    );
    assert_eq!(call("POST", "/api/aws/runs", "{}").0, 400);
    assert_eq!(
        call("POST", "/api/aws/sessions", r#"{"run": "nope"}"#).0,
        404
    );
    assert_eq!(call("GET", "/api/aws/elsewhere", "").0, 404);
    assert_eq!(call("POST", "/api/aws/runs", "not json").0, 400);

    // Stopped by the agent: its F2 ended, and gone from the sessions.
    let (code, _) = call("DELETE", &format!("/api/aws/sessions/{session}"), "");
    assert_eq!(code, 200);
    assert!(sessions(&config).unwrap().is_empty());
    assert_eq!(
        call("DELETE", &format!("/api/aws/sessions/{session}"), "").0,
        404
    );
    // And as the library stops one.
    world.edit(|world| {
        world["instances"]
            .as_array_mut()
            .unwrap()
            .last_mut()
            .unwrap()["State"]["Name"] = json!("running")
    });
    session_stop(&config, &session).unwrap();
    assert!(sessions(&config).unwrap().is_empty());
    assert_eq!(
        session_stop(&config, &session).unwrap_err(),
        format!("there is no session {session} up")
    );
    assert!(session_open(&config, &session).is_err());

    // ---- What runs and what it costs; the limit ----
    let running = creda_aws::ready::running(&config).unwrap();
    assert_eq!(
        running
            .iter()
            .map(|each| (
                each.kind,
                each.id.as_str(),
                each.instance_type.as_str(),
                each.hourly
            ))
            .collect::<Vec<_>>(),
        [("build", id.as_str(), "r6i.2xlarge", Some(0.504))]
    );
    let now = creda_aws::ready::now();
    assert!(
        running[0].since <= now && now - running[0].since < 600,
        "it started just now"
    );
    let tight = creda_aws::ready::set_limit(1.0).unwrap();
    assert_eq!(Config::load().unwrap().limit_per_hour, 1.0);
    let error = session_start(&tight, &id, &mut |_| {}).unwrap_err();
    assert_eq!(
        error,
        "an f2.6xlarge costs $1.98 an hour, and with what runs now ($0.50 an hour) that is over the limit of $1.00 an hour: stop something, or raise the limit"
    );
    let tight = creda_aws::ready::set_limit(2.2).unwrap();
    assert_eq!(
        session_start(&tight, &id, &mut |_| {}).unwrap_err(),
        "an f2.6xlarge costs $1.98 an hour, and with what runs now ($0.50 an hour) that is over the limit of $2.20 an hour: stop something, or raise the limit",
        "alone it fits; with what runs it does not"
    );
    assert!(creda_aws::ready::set_limit(0.0).is_err());
    let config = creda_aws::ready::set_limit(10.0).unwrap();
    // AWS's refusals, in words with what to do.
    world.edit(|world| world["refuse"] = json!("An error occurred (VcpuLimitExceeded) when calling the RunInstances operation: You have requested more vCPU capacity than your current vCPU limit of 0 allows for the instance bucket that the specified instance type belongs to."));
    let error = session_start(&config, &id, &mut |_| {}).unwrap_err();
    assert!(error.starts_with("AWS refused starting an f2.6xlarge to run on: the account may not run that many vCPUs of that kind in us-west-2."), "{error}");
    assert!(
        error.ends_with(&creda_aws::ready::quota_link("us-west-2")),
        "{error}"
    );
    world.edit(|world| world["refuse"] = json!("An error occurred (OptInRequired) when calling the RunInstances operation: In order to use this AWS Marketplace product you need to accept terms and subscribe."));
    let source = std::fs::read_to_string(root().join("tests/designs/counter/counter.v")).unwrap();
    let error = build(
        &config,
        &[("counter.v".into(), source.clone())],
        None,
        &mut |_| {},
    )
    .unwrap_err();
    assert!(
        error.contains("not subscribed to the FPGA Developer AMI")
            && error.ends_with(creda_aws::ready::MARKETPLACE),
        "{error}"
    );
    // That run says why it never started.
    let refused_run = runs(&config).unwrap()[0].clone();
    assert_ne!(refused_run, id);
    let said = status(&config, &refused_run).unwrap();
    assert!(
        said.build == "failed"
            && said
                .detail
                .starts_with("not started: AWS refused starting an r6i.2xlarge to build"),
        "{said:?}"
    );
    world.edit(|world| world["refuse"] = json!(null));
    let (text, link) = creda_aws::ready::explain(
        "An error occurred (InsufficientInstanceCapacity)",
        &config,
        "starting an f2.6xlarge",
    );
    assert_eq!(
        (text.as_str(), link),
        (
            "AWS has none free for starting an f2.6xlarge in us-west-2 just now: try again in a while, or set up in another region with F2.",
            None
        )
    );
    // Its reports.
    world.put(
        &format!("{base}/reports/cl_creda.T.post_route_timing.rpt"),
        "Timing constraints are met.\n",
    );
    world.put(
        &format!("{base}/reports/cl_creda.T.post_route_util.rpt"),
        "LUTs 1%\n",
    );
    assert_eq!(
        creda_aws::reports(&config, &id).unwrap(),
        [
            "cl_creda.T.post_route_timing.rpt",
            "cl_creda.T.post_route_util.rpt"
        ]
    );
    assert_eq!(
        creda_aws::report(&config, &id, "cl_creda.T.post_route_timing.rpt")
            .unwrap()
            .as_deref(),
        Some("Timing constraints are met.\n")
    );
    assert_eq!(
        creda_aws::report(&config, &id, "nothing.rpt").unwrap(),
        None
    );
    assert!(creda_aws::report(&config, &id, "../status.json").is_err());

    // ---- The agent's calls for these ----
    let agent = creda_aws::serve::Agent::new(None);
    let call = |method: &str, path: &str, body: &str| {
        let answer = agent.answer(method, path, None, body.as_bytes());
        let text = String::from_utf8(answer.body).unwrap();
        (
            answer.status,
            serde_json::from_str::<Value>(&text).unwrap_or(Value::String(text)),
        )
    };
    world.edit(|world| world["quota"] = json!(0));
    let (code, ready) = call("GET", "/api/aws/doctor", "");
    assert_eq!(
        (code, ready["ready"].as_bool()),
        (200, Some(false)),
        "{ready}"
    );
    world.edit(|world| world["quota"] = json!(96));
    let (code, ready) = call("GET", "/api/aws/doctor", "");
    assert_eq!(
        (
            code,
            ready["ready"].as_bool(),
            ready["checks"].as_array().unwrap().len()
        ),
        (200, Some(true), 6),
        "{ready}"
    );
    let (_, costs) = call("GET", "/api/aws/costs", "");
    assert_eq!(
        (
            costs["running"][0]["kind"].as_str(),
            costs["running"][0]["hourly"].as_f64(),
            costs["hourly"].as_f64(),
            costs["limit"].as_f64()
        ),
        (Some("build"), Some(0.504), Some(0.504), Some(10.0)),
        "{costs}"
    );
    assert_eq!(
        (
            costs["prices"]["build"].as_f64(),
            costs["prices"]["run"].as_f64()
        ),
        (Some(0.504), Some(1.98))
    );
    assert_eq!(
        call("POST", "/api/aws/limit", r#"{"limit": 4.5}"#),
        (200, json!({"limit": 4.5}))
    );
    assert_eq!(call("POST", "/api/aws/limit", r#"{"limit": -1}"#).0, 400);
    let (_, names) = call("GET", &format!("/api/aws/runs/{id}/reports"), "");
    assert_eq!(names["reports"].as_array().unwrap().len(), 2);
    assert_eq!(
        call(
            "GET",
            &format!("/api/aws/runs/{id}/reports/cl_creda.T.post_route_util.rpt"),
            ""
        ),
        (200, Value::String("LUTs 1%\n".into()))
    );
    assert_eq!(
        call("GET", &format!("/api/aws/runs/{id}/reports/none.rpt"), "").0,
        404
    );
    assert_eq!(call("POST", "/api/aws/setup", "{}").0, 400);
    let (code, set) = call(
        "POST",
        "/api/aws/setup",
        r#"{"region": "us-west-2", "limit": 6}"#,
    );
    assert_eq!(code, 200, "{set}");
    let said: Vec<&str> = set["said"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert!(
        said.contains(&"bucket creda-fpga-123456789012-us-west-2: there")
            && said.last() == Some(&"spending limit: $6.00 an hour"),
        "{said:?}"
    );
    // Stopped by hand: its machine ended, it says so; nothing runs.
    assert_eq!(call("DELETE", &format!("/api/aws/runs/{id}"), "").0, 200);
    assert!(creda_aws::ready::running(&config).unwrap().is_empty());
    assert_eq!(status(&config, &id).unwrap().detail, "stopped by hand");
    assert_eq!(
        creda_aws::build_stop(&config, &id).unwrap_err(),
        format!("there is no build {id} running")
    );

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
