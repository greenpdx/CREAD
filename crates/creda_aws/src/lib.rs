//! CReda's builds and runs on AWS's FPGAs, through the `aws` command line
//! of the machine it runs on: its credentials are that machine's (a
//! profile of `aws configure`), never CReda's, never the page's.
//!
//! - [`setup`] makes, once, what the builds need, or finds it made: the
//!   bucket, the role and instance profile a build machine works as, the
//!   FPGA Developer AMI of the region; and keeps it in a [`Config`].
//! - [`doctor`] says what is ready, and what is not and how to make it so.
//! - [`build`] wraps a design, sends it, and starts a build machine that
//!   builds it, puts its checkpoint and reports in the bucket, asks for its
//!   AFI and ends itself. [`status`] and [`follow`] say how it goes.

pub mod ready;
pub mod serve;

use std::path::{Path, PathBuf};
use std::process::Command;

use creda_fpga::cl::{self, Build};
use serde_json::{Value, json};

/// The role and instance profile a build machine works as.
pub const ROLE: &str = "creda-fpga-build";
/// The quota of running on-demand F instances, in vCPUs.
pub const F_QUOTA: &str = "L-74FC7D96";

/// The `aws` command line, as a profile and region of it.
#[derive(Clone, Debug)]
pub struct Aws {
    /// The program: `aws`, or `$CREDA_AWS_CLI`.
    pub program: PathBuf,
    pub profile: Option<String>,
    pub region: String,
}

/// An answer of `aws`: what it gave as JSON, or why it failed.
#[derive(Debug)]
pub enum Said {
    Json(Value),
    /// It ran and said no: its words, such as `NoSuchEntity`.
    No(String),
}

impl Aws {
    pub fn new(profile: Option<String>, region: &str) -> Aws {
        let program =
            std::env::var_os("CREDA_AWS_CLI").map_or_else(|| PathBuf::from("aws"), PathBuf::from);
        Aws {
            program,
            profile,
            region: region.to_owned(),
        }
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(&self.program);
        command
            .args(args)
            .args(["--region", &self.region, "--output", "json"]);
        if let Some(profile) = &self.profile {
            command.args(["--profile", profile]);
        }
        command
    }

    /// Runs `aws ARGS`: its JSON, or its refusal.
    pub fn ask(&self, args: &[&str]) -> Result<Said, String> {
        let output = self.command(args).output().map_err(|error| {
            format!(
                "cannot run `{}`: {error}: is the AWS CLI installed?",
                self.program.display()
            )
        })?;
        if !output.status.success() {
            return Ok(Said::No(
                String::from_utf8_lossy(&output.stderr).trim().to_owned(),
            ));
        }
        let text = String::from_utf8_lossy(&output.stdout);
        if text.trim().is_empty() {
            return Ok(Said::Json(Value::Null));
        }
        serde_json::from_str(&text)
            .map(Said::Json)
            .map_err(|error| format!("`aws {}` gave what is not JSON: {error}", args.join(" ")))
    }

    /// Runs `aws ARGS`, which must succeed.
    pub fn must(&self, args: &[&str]) -> Result<Value, String> {
        match self.ask(args)? {
            Said::Json(value) => Ok(value),
            Said::No(why) => Err(format!("`aws {}`: {why}", args.join(" "))),
        }
    }

    /// The text of an object in S3, if it is there.
    pub fn read(&self, url: &str) -> Result<Option<String>, String> {
        let output = self
            .command(&["s3", "cp", "--only-show-errors", url, "-"])
            .output()
            .map_err(|error| error.to_string())?;
        Ok(output
            .status
            .success()
            .then(|| String::from_utf8_lossy(&output.stdout).into_owned()))
    }

    /// A file put in S3.
    pub fn put(&self, file: &Path, url: &str) -> Result<(), String> {
        let path = file.display().to_string();
        self.must(&["s3", "cp", "--only-show-errors", &path, url])
            .map(|_| ())
    }
}

/// What the builds need, as `setup` made or found it.
#[derive(Clone, Debug, PartialEq)]
pub struct Config {
    pub region: String,
    pub profile: Option<String>,
    pub account: String,
    pub bucket: String,
    pub role: String,
    pub ami: String,
    /// The build machine: AMD's tools want 4 vCPUs and 32 GiB at least.
    pub build_instance: String,
    /// The HDK's branch or tag, and the clock recipe of group A.
    pub hdk: String,
    pub recipe: String,
    /// The F2 a design runs on.
    pub run_instance: String,
    /// The security group letting SSH in to it, from `ssh_from` alone.
    pub security_group: String,
    pub ssh_from: String,
    /// The agent's own SSH key: its private half, on this machine only.
    pub ssh_key: String,
    /// An F2 ends itself after this long idle, and after this long at all.
    pub idle_minutes: u32,
    pub max_hours: u32,
    /// Dollars an hour, at most, for all that runs at once.
    pub limit_per_hour: f64,
}

impl Config {
    pub fn to_json(&self) -> Value {
        json!({
            "region": self.region, "profile": self.profile, "account": self.account,
            "bucket": self.bucket, "role": self.role, "ami": self.ami,
            "build_instance": self.build_instance, "hdk": self.hdk, "recipe": self.recipe,
            "run_instance": self.run_instance, "security_group": self.security_group,
            "ssh_from": self.ssh_from, "ssh_key": self.ssh_key,
            "idle_minutes": self.idle_minutes, "max_hours": self.max_hours,
            "limit_per_hour": self.limit_per_hour,
        })
    }

    pub fn from_json(value: &Value) -> Result<Config, String> {
        let text = |key: &str| {
            value
                .get(key)
                .and_then(Value::as_str)
                .map(str::to_owned)
                .ok_or_else(|| format!("the setup has no `{key}`: run `creda aws setup`"))
        };
        Ok(Config {
            region: text("region")?,
            profile: value
                .get("profile")
                .and_then(Value::as_str)
                .map(str::to_owned),
            account: text("account")?,
            bucket: text("bucket")?,
            role: text("role")?,
            ami: text("ami")?,
            build_instance: text("build_instance")?,
            hdk: text("hdk")?,
            recipe: text("recipe")?,
            run_instance: text("run_instance")?,
            security_group: text("security_group")?,
            ssh_from: text("ssh_from")?,
            ssh_key: text("ssh_key")?,
            idle_minutes: value["idle_minutes"].as_u64().unwrap_or(30) as u32,
            max_hours: value["max_hours"].as_u64().unwrap_or(8) as u32,
            limit_per_hour: value["limit_per_hour"].as_f64().unwrap_or(10.0),
        })
    }

    /// Where it is kept: `$CREDA_AWS_CONFIG`, or `~/.creda/aws.json`.
    pub fn path() -> PathBuf {
        if let Some(path) = std::env::var_os("CREDA_AWS_CONFIG") {
            return PathBuf::from(path);
        }
        let home = std::env::var_os("HOME").map_or_else(|| PathBuf::from("."), PathBuf::from);
        home.join(".creda/aws.json")
    }

    pub fn load() -> Result<Config, String> {
        let path = Config::path();
        let text = std::fs::read_to_string(&path).map_err(|_| {
            format!(
                "there is no setup at {}: run `creda aws setup --region REGION`",
                path.display()
            )
        })?;
        let value: Value =
            serde_json::from_str(&text).map_err(|error| format!("{}: {error}", path.display()))?;
        Config::from_json(&value)
    }

    pub fn save(&self) -> Result<(), String> {
        let path = Config::path();
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder)
                .map_err(|error| format!("{}: {error}", folder.display()))?;
        }
        std::fs::write(
            &path,
            format!(
                "{}\n",
                serde_json::to_string_pretty(&self.to_json()).expect("JSON")
            ),
        )
        .map_err(|error| format!("{}: {error}", path.display()))
    }

    pub fn aws(&self) -> Aws {
        Aws::new(self.profile.clone(), &self.region)
    }
}

/// What the build role may do: its bucket, and the AFI of a build.
fn policy(bucket: &str) -> String {
    json!({
        "Version": "2012-10-17",
        "Statement": [
            {"Effect": "Allow", "Action": ["s3:GetObject", "s3:PutObject", "s3:ListBucket", "s3:GetBucketLocation"],
             "Resource": [format!("arn:aws:s3:::{bucket}"), format!("arn:aws:s3:::{bucket}/*")]},
            {"Effect": "Allow", "Action": ["ec2:CreateFpgaImage", "ec2:DescribeFpgaImages", "ec2:CreateTags"], "Resource": "*"}
        ]
    })
    .to_string()
}

const TRUST: &str = r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Principal":{"Service":"ec2.amazonaws.com"},"Action":"sts:AssumeRole"}]}"#;

/// The FPGA Developer AMI of the region, the newest: AWS's on Rocky Linux.
fn developer_ami(aws: &Aws) -> Result<Option<String>, String> {
    let found = aws.must(&[
        "ec2",
        "describe-images",
        "--owners",
        "aws-marketplace",
        "--filters",
        "Name=name,Values=*FPGA Developer AMI*",
    ])?;
    let mut images: Vec<&Value> = found["Images"]
        .as_array()
        .map(|list| list.iter().collect())
        .unwrap_or_default();
    // Rocky first, then the newest.
    images.sort_by_key(|image| {
        let name = image["Name"].as_str().unwrap_or("");
        (
            name.contains("Rocky"),
            image["CreationDate"].as_str().unwrap_or("").to_owned(),
        )
    });
    Ok(images
        .last()
        .and_then(|image| image["ImageId"].as_str())
        .map(str::to_owned))
}

/// Makes what the builds need, or finds it made: each step said.
pub fn setup(
    region: &str,
    profile: Option<String>,
    bucket: Option<&str>,
    ssh_from: Option<&str>,
    say: &mut dyn FnMut(&str),
) -> Result<Config, String> {
    let aws = Aws::new(profile.clone(), region);
    let me = aws.must(&["sts", "get-caller-identity"]).map_err(|error| {
        format!("the AWS credentials do not work: {error}: run `aws configure`")
    })?;
    let account = me["Account"]
        .as_str()
        .ok_or("`aws sts get-caller-identity` gave no account")?
        .to_owned();
    say(&format!("account {account}, region {region}"));

    let bucket = bucket.map_or_else(|| format!("creda-fpga-{account}-{region}"), str::to_owned);
    match aws.ask(&["s3api", "head-bucket", "--bucket", &bucket])? {
        Said::Json(_) => say(&format!("bucket {bucket}: there")),
        Said::No(_) => {
            let mut made = vec!["s3api", "create-bucket", "--bucket", &bucket];
            let constraint = format!("LocationConstraint={region}");
            if region != "us-east-1" {
                made.extend(["--create-bucket-configuration", &constraint]);
            }
            aws.must(&made)?;
            aws.must(&["s3api", "put-public-access-block", "--bucket", &bucket, "--public-access-block-configuration", "BlockPublicAcls=true,IgnorePublicAcls=true,BlockPublicPolicy=true,RestrictPublicBuckets=true"])?;
            say(&format!("bucket {bucket}: made, closed to the public"));
        }
    }

    match aws.ask(&["iam", "get-role", "--role-name", ROLE])? {
        Said::Json(_) => say(&format!("role {ROLE}: there")),
        Said::No(_) => {
            aws.must(&[
                "iam",
                "create-role",
                "--role-name",
                ROLE,
                "--assume-role-policy-document",
                TRUST,
                "--description",
                "CReda: a machine building a design for an F2 FPGA",
            ])?;
            say(&format!("role {ROLE}: made"));
        }
    }
    // Always set: the bucket may be another.
    aws.must(&[
        "iam",
        "put-role-policy",
        "--role-name",
        ROLE,
        "--policy-name",
        "creda-fpga-build",
        "--policy-document",
        &policy(&bucket),
    ])?;
    match aws.ask(&[
        "iam",
        "get-instance-profile",
        "--instance-profile-name",
        ROLE,
    ])? {
        Said::Json(found)
            if found["InstanceProfile"]["Roles"]
                .as_array()
                .is_some_and(|roles| !roles.is_empty()) =>
        {
            say(&format!("instance profile {ROLE}: there"))
        }
        Said::Json(_) => {
            aws.must(&[
                "iam",
                "add-role-to-instance-profile",
                "--instance-profile-name",
                ROLE,
                "--role-name",
                ROLE,
            ])?;
            say(&format!("instance profile {ROLE}: given its role"));
        }
        Said::No(_) => {
            aws.must(&[
                "iam",
                "create-instance-profile",
                "--instance-profile-name",
                ROLE,
            ])?;
            aws.must(&[
                "iam",
                "add-role-to-instance-profile",
                "--instance-profile-name",
                ROLE,
                "--role-name",
                ROLE,
            ])?;
            say(&format!("instance profile {ROLE}: made"));
        }
    }

    let ami = developer_ami(&aws)?.ok_or_else(|| {
        format!("there is no FPGA Developer AMI in {region} this account can see: subscribe to it in AWS Marketplace (it is free), then run setup again")
    })?;
    say(&format!("FPGA Developer AMI {ami}"));

    let ssh_key = ssh_key(say)?;
    let ssh_from = match ssh_from {
        Some(cidr) => cidr.to_owned(),
        None => my_address()?,
    };
    let security_group = security_group(&aws, &ssh_from, say)?;

    let config = Config {
        region: region.to_owned(),
        profile,
        account,
        bucket,
        role: ROLE.to_owned(),
        ami,
        build_instance: "r6i.2xlarge".to_owned(),
        hdk: "f2".to_owned(),
        recipe: "A1".to_owned(),
        run_instance: "f2.6xlarge".to_owned(),
        security_group,
        ssh_from,
        ssh_key: ssh_key.display().to_string(),
        idle_minutes: 30,
        max_hours: 8,
        // Kept if set before; else $10 an hour: a build and an F2 at once,
        // with room.
        limit_per_hour: Config::load().map_or(10.0, |before| before.limit_per_hour),
    };
    config.save()?;
    say(&format!("kept in {}", Config::path().display()));
    Ok(config)
}

/// What is ready, and how to make ready what is not.
pub fn doctor(config: &Config) -> Result<Vec<ready::Check>, String> {
    ready::checks(Ok(config))
}

/// A run's name: the time, and a little more.
pub fn run_id() -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    format!("{:x}{:04x}", now.as_secs(), now.subsec_nanos() & 0xffff)
}

/// A design built: wrapped here, its files sent, a build machine started.
/// The run's id.
pub fn build(
    config: &Config,
    sources: &[(String, String)],
    top: Option<&str>,
    say: &mut dyn FnMut(&str),
) -> Result<String, String> {
    let design = creda_synth::synthesize(sources, top).map_err(|problems| problems.join("\n"))?;
    let name = design.modules[design.top].name.clone();
    let ports = creda_fpga::ports_of(&design)?;
    let files = cl::files(&name, &ports, sources)?;
    let id = run_id();
    let build = Build {
        id: id.clone(),
        bucket: config.bucket.clone(),
        region: config.region.clone(),
        hdk: config.hdk.clone(),
        recipe: config.recipe.clone(),
    };
    say(&format!("run {id}: `{name}`, {} files", files.len()));

    // The files, packed.
    let work = std::env::temp_dir().join(format!("creda-aws-{id}"));
    let _ = std::fs::remove_dir_all(&work);
    for (path, text) in &files {
        let at = work.join("cl").join(path);
        std::fs::create_dir_all(at.parent().expect("a folder"))
            .map_err(|error| error.to_string())?;
        std::fs::write(&at, text).map_err(|error| error.to_string())?;
    }
    let packed = work.join("cl.tar.gz");
    let tar = Command::new("tar")
        .arg("-czf")
        .arg(&packed)
        .arg("-C")
        .arg(work.join("cl"))
        .arg(".")
        .output()
        .map_err(|error| format!("tar: {error}"))?;
    if !tar.status.success() {
        return Err(format!("tar: {}", String::from_utf8_lossy(&tar.stderr)));
    }
    let script = work.join("build.sh");
    std::fs::write(&script, cl::build_script(&build)).map_err(|error| error.to_string())?;
    let described = work.join("run.json");
    std::fs::write(
        &described,
        cl::description(&name, &ports, &build).to_string(),
    )
    .map_err(|error| error.to_string())?;
    let started = work.join("status.json");
    std::fs::write(
        &started,
        json!({"status": "starting", "detail": "a build machine asked for"}).to_string(),
    )
    .map_err(|error| error.to_string())?;
    let url = |file: &str| format!("s3://{}/runs/{id}/{file}", config.bucket);
    let aws = config.aws();
    aws.put(&packed, &url("cl.tar.gz"))?;
    aws.put(&described, &url("run.json"))?;
    aws.put(&work.join("cl/map.json"), &url("map.json"))?;
    aws.put(&script, &url("build.sh"))?;
    aws.put(&started, &url("status.json"))?;
    say(&format!("sent to s3://{}/runs/{id}/", config.bucket));

    // The machine: it builds, then shuts down, which ends it.
    let user_data = format!("file://{}", script.display());
    let profile = format!("Name={}", config.role);
    let tags = format!(
        "ResourceType=instance,Tags=[{{Key=Name,Value=creda-build-{id}}},{{Key=creda-run,Value={id}}}]"
    );
    if let Err(why) = ready::afford(config, &config.build_instance) {
        let _ = std::fs::write(
            &started,
            json!({"status": "failed", "detail": format!("not started: {why}")}).to_string(),
        );
        let _ = aws.put(&started, &url("status.json"));
        return Err(why);
    }
    let refused = |raw: String| {
        let (why, link) = ready::explain(
            &raw,
            config,
            &format!("starting an {} to build", config.build_instance),
        );
        let why = link.map_or(why.clone(), |link| format!("{why} {link}"));
        let _ = std::fs::write(
            &started,
            json!({"status": "failed", "detail": format!("not started: {why}")}).to_string(),
        );
        let _ = aws.put(&started, &url("status.json"));
        why
    };
    let started = aws
        .must(&[
            "ec2",
            "run-instances",
            "--image-id",
            &config.ami,
            "--instance-type",
            &config.build_instance,
            "--iam-instance-profile",
            &profile,
            "--instance-initiated-shutdown-behavior",
            "terminate",
            "--block-device-mappings",
            "DeviceName=/dev/sda1,Ebs={VolumeSize=150,VolumeType=gp3,DeleteOnTermination=true}",
            "--user-data",
            &user_data,
            "--tag-specifications",
            &tags,
            "--count",
            "1",
        ])
        .map_err(refused)?;
    let instance = started["Instances"][0]["InstanceId"]
        .as_str()
        .ok_or("`aws ec2 run-instances` gave no instance")?
        .to_owned();
    say(&format!(
        "build machine {instance} ({}) started: it ends itself when the build is done",
        config.build_instance
    ));
    let _ = std::fs::remove_dir_all(&work);
    Ok(id)
}

/// How a run is: its build's state, and its AFI's once asked for.
#[derive(Clone, Debug, PartialEq)]
pub struct Status {
    /// `starting`, `preparing`, `building`, `imaging`, `built`, `failed`.
    pub build: String,
    pub detail: String,
    /// The AFI's id and global id, once asked for.
    pub afi: Option<(String, String)>,
    /// `pending`, `available`, `failed`, once asked for.
    pub image: Option<String>,
}

impl Status {
    /// Whether nothing more will happen to it.
    pub fn over(&self) -> bool {
        self.build == "failed"
            || matches!(
                self.image.as_deref(),
                Some("available" | "failed" | "unavailable")
            )
    }
}

pub fn status(config: &Config, id: &str) -> Result<Status, String> {
    let aws = config.aws();
    let base = format!("s3://{}/runs/{id}", config.bucket);
    let said = aws
        .read(&format!("{base}/status.json"))?
        .ok_or_else(|| format!("there is no run {id}"))?;
    let said: Value =
        serde_json::from_str(&said).map_err(|error| format!("run {id}: status: {error}"))?;
    let mut status = Status {
        build: said["status"].as_str().unwrap_or("?").to_owned(),
        detail: said["detail"].as_str().unwrap_or("").to_owned(),
        afi: None,
        image: None,
    };
    if let Some(afi) = aws.read(&format!("{base}/afi.json"))? {
        let afi: Value =
            serde_json::from_str(&afi).map_err(|error| format!("run {id}: afi: {error}"))?;
        let (local, global) = (
            afi["FpgaImageId"].as_str().unwrap_or(""),
            afi["FpgaImageGlobalId"].as_str().unwrap_or(""),
        );
        let images = aws.must(&["ec2", "describe-fpga-images", "--fpga-image-ids", local])?;
        let image = &images["FpgaImages"][0];
        status.image = image["State"]["Code"].as_str().map(str::to_owned);
        if let Some(message) = image["State"]["Message"].as_str() {
            status.detail = message.to_owned();
        }
        status.afi = Some((local.to_owned(), global.to_owned()));
    }
    Ok(status)
}

/// The build's log as far as it has got.
pub fn log(config: &Config, id: &str) -> Result<String, String> {
    Ok(config
        .aws()
        .read(&format!("s3://{}/runs/{id}/build.log", config.bucket))?
        .unwrap_or_default())
}

/// A run followed to its end: the log's new lines and each change of
/// state given to `each`, looked at every `every`. Its status at the end.
pub fn follow(
    config: &Config,
    id: &str,
    every: std::time::Duration,
    each: &mut dyn FnMut(&str),
) -> Result<Status, String> {
    let mut shown = 0;
    let mut last = String::new();
    loop {
        let text = log(config, id)?;
        if text.len() > shown {
            for line in text[shown..].lines() {
                each(line);
            }
            shown = text.len();
        }
        let now = status(config, id)?;
        let said = format!(
            "[{}{}] {}",
            now.build,
            now.image
                .as_ref()
                .map(|image| format!(", AFI {image}"))
                .unwrap_or_default(),
            now.detail
        );
        if said != last {
            each(&said);
            last = said;
        }
        if now.over() {
            return Ok(now);
        }
        std::thread::sleep(every);
    }
}

/// The runs in the bucket, newest first.
pub fn runs(config: &Config) -> Result<Vec<String>, String> {
    let output = config
        .aws()
        .command(&["s3", "ls", &format!("s3://{}/runs/", config.bucket)])
        .output()
        .map_err(|error| error.to_string())?;
    let mut ids: Vec<String> = String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| {
            line.trim()
                .strip_prefix("PRE ")
                .map(|id| id.trim_end_matches('/').to_owned())
        })
        .collect();
    ids.sort();
    ids.reverse();
    Ok(ids)
}

/// The folder the setup is kept in, with the agent's SSH key.
fn folder() -> PathBuf {
    Config::path()
        .parent()
        .map_or_else(|| PathBuf::from("."), Path::to_path_buf)
}

/// The agent's SSH key, made once: `aws_ssh` beside the setup.
fn ssh_key(say: &mut dyn FnMut(&str)) -> Result<PathBuf, String> {
    let key = folder().join("aws_ssh");
    if key.is_file() {
        say(&format!("SSH key {}: there", key.display()));
        return Ok(key);
    }
    std::fs::create_dir_all(folder()).map_err(|error| error.to_string())?;
    let made = Command::new("ssh-keygen")
        .args(["-q", "-t", "ed25519", "-N", "", "-C", "creda-fpga", "-f"])
        .arg(&key)
        .output()
        .map_err(|error| format!("ssh-keygen: {error}"))?;
    if !made.status.success() {
        return Err(format!(
            "ssh-keygen: {}",
            String::from_utf8_lossy(&made.stderr)
        ));
    }
    say(&format!("SSH key {}: made", key.display()));
    Ok(key)
}

/// This machine's address as AWS sees it, as a CIDR of one.
fn my_address() -> Result<String, String> {
    if let Ok(given) = std::env::var("CREDA_SSH_FROM") {
        return Ok(given);
    }
    let output = Command::new("curl")
        .args(["-fsS", "--max-time", "10", "https://checkip.amazonaws.com"])
        .output()
        .map_err(|error| format!("curl: {error}"))?;
    let address = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    if !output.status.success() || address.parse::<std::net::Ipv4Addr>().is_err() {
        return Err(
            "cannot find this machine's address: give it, as `--ssh-from 203.0.113.7/32`"
                .to_owned(),
        );
    }
    Ok(format!("{address}/32"))
}

/// The group letting SSH in to the F2s from `from` alone: made, or found
/// and set so.
pub const GROUP: &str = "creda-fpga-run";

fn security_group(aws: &Aws, from: &str, say: &mut dyn FnMut(&str)) -> Result<String, String> {
    let filter = format!("Name=group-name,Values={GROUP}");
    let found = aws.must(&["ec2", "describe-security-groups", "--filters", &filter])?;
    let (id, rules) = match found["SecurityGroups"]
        .as_array()
        .and_then(|groups| groups.first())
    {
        Some(group) => {
            say(&format!("security group {GROUP}: there"));
            (
                group["GroupId"].as_str().unwrap_or("").to_owned(),
                group["IpPermissions"].clone(),
            )
        }
        None => {
            let made = aws.must(&[
                "ec2",
                "create-security-group",
                "--group-name",
                GROUP,
                "--description",
                "CReda: SSH to the F2s running designs, from the agent alone",
            ])?;
            say(&format!("security group {GROUP}: made"));
            (
                made["GroupId"]
                    .as_str()
                    .ok_or("`aws ec2 create-security-group` gave no id")?
                    .to_owned(),
                Value::Array(Vec::new()),
            )
        }
    };
    let mut open = false;
    for rule in rules.as_array().into_iter().flatten() {
        if rule["FromPort"].as_u64() != Some(22) {
            continue;
        }
        for range in rule["IpRanges"].as_array().into_iter().flatten() {
            let cidr = range["CidrIp"].as_str().unwrap_or("");
            if cidr == from {
                open = true;
            } else {
                aws.must(&[
                    "ec2",
                    "revoke-security-group-ingress",
                    "--group-id",
                    &id,
                    "--protocol",
                    "tcp",
                    "--port",
                    "22",
                    "--cidr",
                    cidr,
                ])?;
                say(&format!("security group {GROUP}: SSH from {cidr} shut"));
            }
        }
    }
    if !open {
        aws.must(&[
            "ec2",
            "authorize-security-group-ingress",
            "--group-id",
            &id,
            "--protocol",
            "tcp",
            "--port",
            "22",
            "--cidr",
            from,
        ])?;
        say(&format!("security group {GROUP}: SSH from {from} let in"));
    }
    Ok(id)
}

/// The script an F2 runs at its start: a user for the agent's key, AWS's
/// FPGA tools, the AFI loaded, CReda's program in place; then a watch that
/// ends the machine when it has been idle too long, or up too long.
pub fn session_script(config: &Config, id: &str, agfi: &str, public_key: &str) -> String {
    let Config {
        bucket,
        region,
        hdk,
        idle_minutes,
        max_hours,
        ..
    } = config;
    let program = creda_fpga::drive::INSTANCE_PROGRAM;
    let key = public_key.trim();
    format!(
        r#"#!/bin/bash
# Written by CReda: session {id}, the AFI {agfi} on an F2.
set -uo pipefail
SESSION={id}
REGION={region}
S3=s3://{bucket}/sessions/$SESSION
LOG=/var/log/creda-session.log
exec > >(tee -a $LOG) 2>&1

put() {{ aws s3 cp --region $REGION --only-show-errors "$@"; }}
status() {{
  printf '{{"status": "%s", "time": %s, "detail": "%s"}}\n' "$1" "$(date +%s)" "${{2:-}}" > /tmp/status.json
  put /tmp/status.json $S3/status.json
}}
end() {{
  status "$1" "${{2:-}}"
  put $LOG $S3/session.log
  shutdown -h now
}}
trap 'end failed "the start stopped at line $LINENO"' ERR
set -e

status preparing "the agent's user and AWS's FPGA tools"
id creda >/dev/null 2>&1 || useradd -m -s /bin/bash creda
install -d -m 700 -o creda -g creda /home/creda/.ssh
echo '{key}' > /home/creda/.ssh/authorized_keys
chown creda:creda /home/creda/.ssh/authorized_keys
chmod 600 /home/creda/.ssh/authorized_keys
echo 'creda ALL=(root) NOPASSWD: /usr/bin/python3 /opt/creda/creda_fpga.py *' > /etc/sudoers.d/creda
chmod 440 /etc/sudoers.d/creda
mkdir -p /opt/creda
cat > /opt/creda/creda_fpga.py <<'CREDA_PROGRAM'
{program}CREDA_PROGRAM
cd /home
rm -rf creda-sdk && mkdir creda-sdk && cd creda-sdk
git clone --quiet --depth 1 --branch {hdk} https://github.com/aws/aws-fpga.git
cd aws-fpga
set +e
source sdk_setup.sh
set -e
command -v fpga-load-local-image >/dev/null || end failed "AWS's FPGA tools did not install"

status loading "the AFI {agfi}"
fpga-clear-local-image -S 0 -H
fpga-load-local-image -S 0 -I {agfi} -H
fpga-describe-local-image -S 0 -R -H | tee /tmp/slot.txt
grep -q 'loaded' /tmp/slot.txt || end failed "the AFI did not load"
touch /run/creda-active
status ready "the AFI loaded on slot 0"
put $LOG $S3/session.log

# Ended when idle {idle_minutes} minutes, or up {max_hours} hours.
trap - ERR
started=$(date +%s)
while sleep 60; do
  now=$(date +%s)
  idle=$(( now - $(stat -c %Y /run/creda-active) ))
  if [ $idle -gt $(( {idle_minutes} * 60 )) ]; then end ended "idle {idle_minutes} minutes"; fi
  if [ $(( now - started )) -gt $(( {max_hours} * 3600 )) ]; then end ended "up {max_hours} hours"; fi
done
"#
    )
}

/// A design on an F2: its session's id, and what it is.
#[derive(Clone, Debug, PartialEq)]
pub struct Session {
    pub id: String,
    pub run: String,
    pub instance: String,
    /// `pending`, `running`, as EC2 says.
    pub state: String,
    pub address: Option<String>,
    /// As the F2 says: `starting`, `preparing`, `loading`, `ready`,
    /// `failed`, `ended`.
    pub status: String,
    pub detail: String,
}

/// An F2 started with the AFI of `run`: its session's id.
pub fn session_start(
    config: &Config,
    run: &str,
    say: &mut dyn FnMut(&str),
) -> Result<String, String> {
    let built = status(config, run)?;
    let agfi = match (&built.afi, built.image.as_deref()) {
        (Some((_, agfi)), Some("available")) => agfi.clone(),
        (Some(_), image) => {
            return Err(format!(
                "run {run}'s AFI is not available yet: it is {}",
                image.unwrap_or("?")
            ));
        }
        (None, _) => {
            return Err(format!(
                "run {run} has no AFI yet: it is {} ({})",
                built.build, built.detail
            ));
        }
    };
    let aws = config.aws();
    let map = aws
        .read(&format!("s3://{}/runs/{run}/map.json", config.bucket))?
        .ok_or_else(|| format!("run {run} has no map"))?;
    let public_key = std::fs::read_to_string(format!("{}.pub", config.ssh_key))
        .map_err(|error| format!("{}.pub: {error}: run `creda aws setup`", config.ssh_key))?;
    let id = run_id();
    let work = std::env::temp_dir().join(format!("creda-session-{id}"));
    std::fs::create_dir_all(&work).map_err(|error| error.to_string())?;
    let write = |name: &str, text: &str| -> Result<PathBuf, String> {
        let path = work.join(name);
        std::fs::write(&path, text).map_err(|error| error.to_string())?;
        Ok(path)
    };
    let base = format!("s3://{}/sessions/{id}", config.bucket);
    aws.put(&write("map.json", &map)?, &format!("{base}/map.json"))?;
    aws.put(
        &write(
            "session.json",
            &json!({"id": id, "run": run, "agfi": agfi}).to_string(),
        )?,
        &format!("{base}/session.json"),
    )?;
    aws.put(
        &write(
            "status.json",
            &json!({"status": "starting", "detail": "an F2 asked for"}).to_string(),
        )?,
        &format!("{base}/status.json"),
    )?;
    let script = write(
        "session.sh",
        &session_script(config, &id, &agfi, &public_key),
    )?;
    let user_data = format!("file://{}", script.display());
    let profile = format!("Name={}", config.role);
    let tags = format!(
        "ResourceType=instance,Tags=[{{Key=Name,Value=creda-session-{id}}},{{Key=creda-session,Value={id}}},{{Key=creda-run,Value={run}}}]"
    );
    ready::afford(config, &config.run_instance)?;
    let started = aws
        .must(&[
            "ec2",
            "run-instances",
            "--image-id",
            &config.ami,
            "--instance-type",
            &config.run_instance,
            "--iam-instance-profile",
            &profile,
            "--security-group-ids",
            &config.security_group,
            "--instance-initiated-shutdown-behavior",
            "terminate",
            "--user-data",
            &user_data,
            "--tag-specifications",
            &tags,
            "--count",
            "1",
        ])
        .map_err(|raw| {
            let (why, link) = ready::explain(
                &raw,
                config,
                &format!("starting an {} to run on", config.run_instance),
            );
            link.map_or(why.clone(), |link| format!("{why} {link}"))
        })?;
    let instance = started["Instances"][0]["InstanceId"]
        .as_str()
        .ok_or("`aws ec2 run-instances` gave no instance")?
        .to_owned();
    say(&format!(
        "session {id}: F2 {instance} ({}) started with {agfi}: it ends itself after {} idle minutes",
        config.run_instance, config.idle_minutes
    ));
    let _ = std::fs::remove_dir_all(&work);
    Ok(id)
}

/// The sessions whose F2s are up, newest first.
pub fn sessions(config: &Config) -> Result<Vec<Session>, String> {
    let aws = config.aws();
    let found = aws.must(&[
        "ec2",
        "describe-instances",
        "--filters",
        "Name=tag-key,Values=creda-session",
        "Name=instance-state-name,Values=pending,running",
    ])?;
    let mut sessions = Vec::new();
    for reservation in found["Reservations"].as_array().into_iter().flatten() {
        for instance in reservation["Instances"].as_array().into_iter().flatten() {
            let tag = |key: &str| {
                instance["Tags"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .find(|tag| tag["Key"] == key)
                    .and_then(|tag| tag["Value"].as_str())
                    .unwrap_or("")
                    .to_owned()
            };
            let id = tag("creda-session");
            let said = aws
                .read(&format!("s3://{}/sessions/{id}/status.json", config.bucket))?
                .and_then(|text| serde_json::from_str::<Value>(&text).ok())
                .unwrap_or(Value::Null);
            sessions.push(Session {
                run: tag("creda-run"),
                instance: instance["InstanceId"].as_str().unwrap_or("").to_owned(),
                state: instance["State"]["Name"].as_str().unwrap_or("").to_owned(),
                address: instance["PublicIpAddress"].as_str().map(str::to_owned),
                status: said["status"].as_str().unwrap_or("starting").to_owned(),
                detail: said["detail"].as_str().unwrap_or("").to_owned(),
                id,
            });
        }
    }
    sessions.sort_by(|a, b| b.id.cmp(&a.id));
    Ok(sessions)
}

fn session(config: &Config, id: &str) -> Result<Session, String> {
    sessions(config)?
        .into_iter()
        .find(|session| session.id == id)
        .ok_or_else(|| format!("there is no session {id} up"))
}

/// A session's F2, its program reached over SSH.
pub type Link = creda_fpga::drive::LineBus<
    std::process::ChildStdin,
    std::io::BufReader<std::process::ChildStdout>,
>;

/// The design on a session's F2, driven through CReda's program there:
/// the device, and the SSH that carries it (ended when dropped).
pub struct Open {
    pub device: creda_fpga::drive::Device<Link>,
    pub ssh: std::process::Child,
}

impl Drop for Open {
    fn drop(&mut self) {
        let _ = self.ssh.kill();
        let _ = self.ssh.wait();
    }
}

/// The SSH command line to a session's F2, its program the command:
/// `$CREDA_SSH`, or `ssh`.
pub fn ssh_command(config: &Config, id: &str, address: &str) -> Command {
    let program = std::env::var_os("CREDA_SSH").map_or_else(|| PathBuf::from("ssh"), PathBuf::from);
    let known = folder().join("known_hosts");
    let _ = std::fs::create_dir_all(&known);
    let mut command = Command::new(program);
    command
        .args([
            "-i",
            &config.ssh_key,
            "-o",
            "BatchMode=yes",
            "-o",
            "StrictHostKeyChecking=accept-new",
            "-o",
            "ConnectTimeout=20",
            "-o",
            "ServerAliveInterval=30",
        ])
        .arg("-o")
        .arg(format!("UserKnownHostsFile={}", known.join(id).display()))
        .arg(format!("creda@{address}"))
        .args([
            "sudo",
            "/usr/bin/python3",
            "/opt/creda/creda_fpga.py",
            "--slot",
            "0",
        ]);
    command
}

pub fn session_open(config: &Config, id: &str) -> Result<Open, String> {
    let up = session(config, id)?;
    if up.status != "ready" {
        return Err(format!(
            "session {id} is not ready: it is {} ({})",
            up.status, up.detail
        ));
    }
    let address = up
        .address
        .ok_or_else(|| format!("session {id}'s F2 has no public address"))?;
    let map = config
        .aws()
        .read(&format!("s3://{}/sessions/{id}/map.json", config.bucket))?
        .ok_or_else(|| format!("session {id} has no map"))?;
    let map: Value =
        serde_json::from_str(&map).map_err(|error| format!("session {id}'s map: {error}"))?;
    let mut ssh = ssh_command(config, id, &address)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .map_err(|error| format!("ssh: {error}"))?;
    let link = creda_fpga::drive::LineBus {
        to: ssh.stdin.take().expect("ssh's input"),
        from: std::io::BufReader::new(ssh.stdout.take().expect("ssh's output")),
    };
    match creda_fpga::drive::Device::new(link, &map) {
        Ok(device) => Ok(Open { device, ssh }),
        Err(why) => {
            let _ = ssh.kill();
            let _ = ssh.wait();
            Err(format!("session {id}: {why}"))
        }
    }
}

/// A session's F2 ended.
pub fn session_stop(config: &Config, id: &str) -> Result<(), String> {
    let up = session(config, id)?;
    config
        .aws()
        .must(&["ec2", "terminate-instances", "--instance-ids", &up.instance])?;
    Ok(())
}

/// A run, as the list of runs shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct RunSummary {
    pub id: String,
    pub top: String,
    pub build: String,
    pub detail: String,
    pub afi: Option<(String, String)>,
    pub image: Option<String>,
}

/// The runs, newest first: their small files read in one copy, their
/// AFIs' states in one question.
pub fn runs_summary(config: &Config) -> Result<Vec<RunSummary>, String> {
    let aws = config.aws();
    let here = std::env::temp_dir().join(format!("creda-runs-{}", run_id()));
    let target = here.display().to_string();
    let source = format!("s3://{}/runs/", config.bucket);
    aws.must(&[
        "s3",
        "cp",
        &source,
        &target,
        "--recursive",
        "--only-show-errors",
        "--exclude",
        "*",
        "--include",
        "*/status.json",
        "--include",
        "*/run.json",
        "--include",
        "*/afi.json",
    ])?;
    let read = |id: &str, file: &str| -> Value {
        std::fs::read_to_string(here.join(id).join(file))
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or(Value::Null)
    };
    let mut ids: Vec<String> = std::fs::read_dir(&here)
        .map(|entries| {
            entries
                .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
                .collect()
        })
        .unwrap_or_default();
    ids.sort();
    ids.reverse();
    let mut runs: Vec<RunSummary> = ids
        .iter()
        .map(|id| {
            let (said, run, afi) = (
                read(id, "status.json"),
                read(id, "run.json"),
                read(id, "afi.json"),
            );
            RunSummary {
                id: id.clone(),
                top: run["top"].as_str().unwrap_or("").to_owned(),
                build: said["status"].as_str().unwrap_or("?").to_owned(),
                detail: said["detail"].as_str().unwrap_or("").to_owned(),
                afi: afi["FpgaImageId"].as_str().map(|local| {
                    (
                        local.to_owned(),
                        afi["FpgaImageGlobalId"].as_str().unwrap_or("").to_owned(),
                    )
                }),
                image: None,
            }
        })
        .collect();
    let _ = std::fs::remove_dir_all(&here);
    let afis: Vec<String> = runs
        .iter()
        .filter_map(|run| run.afi.as_ref().map(|(local, _)| local.clone()))
        .collect();
    if !afis.is_empty() {
        let mut question = vec!["ec2", "describe-fpga-images", "--fpga-image-ids"];
        question.extend(afis.iter().map(String::as_str));
        let images = aws.must(&question)?;
        for image in images["FpgaImages"].as_array().into_iter().flatten() {
            let local = image["FpgaImageId"].as_str().unwrap_or("");
            for run in runs
                .iter_mut()
                .filter(|run| run.afi.as_ref().is_some_and(|(id, _)| id == local))
            {
                run.image = image["State"]["Code"].as_str().map(str::to_owned);
                if let Some(message) = image["State"]["Message"].as_str() {
                    run.detail = message.to_owned();
                }
            }
        }
    }
    Ok(runs)
}

/// A build ended by hand: its machine, and its status said so.
pub fn build_stop(config: &Config, id: &str) -> Result<(), String> {
    let machine = ready::running(config)?
        .into_iter()
        .find(|each| each.kind == "build" && each.id == id)
        .ok_or_else(|| format!("there is no build {id} running"))?;
    let aws = config.aws();
    aws.must(&[
        "ec2",
        "terminate-instances",
        "--instance-ids",
        &machine.instance,
    ])?;
    let said = std::env::temp_dir().join(format!("creda-stop-{id}.json"));
    std::fs::write(
        &said,
        json!({"status": "failed", "detail": "stopped by hand"}).to_string(),
    )
    .map_err(|error| error.to_string())?;
    let put = aws.put(
        &said,
        &format!("s3://{}/runs/{id}/status.json", config.bucket),
    );
    let _ = std::fs::remove_file(&said);
    put
}

/// The reports a build kept, by name.
pub fn reports(config: &Config, id: &str) -> Result<Vec<String>, String> {
    let output = config
        .aws()
        .command(&[
            "s3",
            "ls",
            &format!("s3://{}/runs/{id}/reports/", config.bucket),
        ])
        .output()
        .map_err(|error| error.to_string())?;
    let mut names: Vec<String> = String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter(|line| !line.trim_start().starts_with("PRE "))
        .filter_map(|line| line.split_whitespace().nth(3).map(str::to_owned))
        .collect();
    names.sort();
    Ok(names)
}

/// One report of a build, if it is there.
pub fn report(config: &Config, id: &str, name: &str) -> Result<Option<String>, String> {
    if name.contains('/') || name.starts_with('.') {
        return Err(format!("`{name}` is not a report's name"));
    }
    config
        .aws()
        .read(&format!("s3://{}/runs/{id}/reports/{name}", config.bucket))
}
