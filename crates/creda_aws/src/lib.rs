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
}

impl Config {
    pub fn to_json(&self) -> Value {
        json!({
            "region": self.region, "profile": self.profile, "account": self.account,
            "bucket": self.bucket, "role": self.role, "ami": self.ami,
            "build_instance": self.build_instance, "hdk": self.hdk, "recipe": self.recipe,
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
    };
    config.save()?;
    say(&format!("kept in {}", Config::path().display()));
    Ok(config)
}

/// What is ready, each a line: true if it is.
pub fn doctor(config: &Config) -> Result<Vec<(bool, String)>, String> {
    let aws = config.aws();
    let mut lines = Vec::new();
    let me = aws.ask(&["sts", "get-caller-identity"])?;
    lines.push(match &me {
        Said::Json(me) => (
            true,
            format!(
                "credentials: account {}",
                me["Account"].as_str().unwrap_or("?")
            ),
        ),
        Said::No(why) => (false, format!("credentials: {why}: run `aws configure`")),
    });
    if matches!(me, Said::No(_)) {
        return Ok(lines);
    }
    lines.push(
        match aws.ask(&["s3api", "head-bucket", "--bucket", &config.bucket])? {
            Said::Json(_) => (true, format!("bucket {}", config.bucket)),
            Said::No(why) => (
                false,
                format!("bucket {}: {why}: run `creda aws setup`", config.bucket),
            ),
        },
    );
    lines.push(
        match aws.ask(&[
            "iam",
            "get-instance-profile",
            "--instance-profile-name",
            &config.role,
        ])? {
            Said::Json(_) => (true, format!("build role {}", config.role)),
            Said::No(_) => (
                false,
                format!(
                    "build role {}: not there: run `creda aws setup`",
                    config.role
                ),
            ),
        },
    );
    let ami = aws.must(&["ec2", "describe-images", "--image-ids", &config.ami])?;
    lines.push(
        match ami["Images"].as_array().and_then(|images| images.first()) {
            Some(image) => (
                true,
                format!(
                    "FPGA Developer AMI {} ({})",
                    config.ami,
                    image["Name"].as_str().unwrap_or("")
                ),
            ),
            None => (
                false,
                format!(
                    "FPGA Developer AMI {}: not to be had: subscribe to it in AWS Marketplace",
                    config.ami
                ),
            ),
        },
    );
    let quota = aws.ask(&[
        "service-quotas",
        "get-service-quota",
        "--service-code",
        "ec2",
        "--quota-code",
        F_QUOTA,
    ])?;
    let vcpus = match &quota {
        Said::Json(quota) => quota["Quota"]["Value"].as_f64().unwrap_or(0.0),
        Said::No(_) => 0.0,
    };
    lines.push(if vcpus >= 24.0 {
        (true, format!("F instances: {vcpus} vCPUs, enough for an f2.6xlarge to run on"))
    } else {
        (false, format!("F instances: {vcpus} vCPUs, and an f2.6xlarge takes 24: ask for more in Service Quotas, \"Running On-Demand F instances\", in {}", config.region))
    });
    Ok(lines)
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
    aws.put(&script, &url("build.sh"))?;
    aws.put(&started, &url("status.json"))?;
    say(&format!("sent to s3://{}/runs/{id}/", config.bucket));

    // The machine: it builds, then shuts down, which ends it.
    let user_data = format!("file://{}", script.display());
    let profile = format!("Name={}", config.role);
    let tags = format!(
        "ResourceType=instance,Tags=[{{Key=Name,Value=creda-build-{id}}},{{Key=creda-run,Value={id}}}]"
    );
    let started = aws.must(&[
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
    ])?;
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
