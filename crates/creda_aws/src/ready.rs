//! What makes CReda's use of AWS seamless: what is ready and how to make
//! ready what is not ([`checks`]), AWS's refusals said in words with what
//! to do ([`explain`]), what runs and what it costs ([`running`]), and a
//! limit on what may run at once ([`afford`]).

use std::collections::HashMap;
use std::sync::Mutex;

use serde_json::{Value, json};

use crate::{Aws, Config, F_QUOTA, Said};

/// How to make ready what is not.
#[derive(Clone, Debug, PartialEq)]
pub struct Fix {
    /// `setup`: the page (or `creda aws setup`) does it; `hand`: on the
    /// agent's machine, as said; `link`: in AWS's console, at `link`.
    pub how: &'static str,
    pub text: String,
    pub link: Option<String>,
}

/// One thing the builds and runs need.
#[derive(Clone, Debug, PartialEq)]
pub struct Check {
    pub key: &'static str,
    pub ok: bool,
    pub text: String,
    pub fix: Option<Fix>,
}

impl Check {
    pub fn to_json(&self) -> Value {
        json!({
            "key": self.key, "ok": self.ok, "text": self.text,
            "fix": self.fix.as_ref().map(|fix| json!({"how": fix.how, "text": fix.text, "link": fix.link})),
        })
    }
}

fn check(key: &'static str, ok: bool, text: String, fix: Option<Fix>) -> Check {
    Check {
        key,
        ok,
        text,
        fix: if ok { None } else { fix },
    }
}

fn setup_fix(text: &str) -> Option<Fix> {
    Some(Fix {
        how: "setup",
        text: text.to_owned(),
        link: None,
    })
}

const CREDENTIALS: &str = "On the agent's machine, run `aws configure` with an access key of an IAM user that may use EC2, S3, IAM, Service Quotas and the price list; then check again.";

/// The Marketplace's page of the FPGA Developer AMI, found by name.
pub const MARKETPLACE: &str =
    "https://aws.amazon.com/marketplace/search/results?searchTerms=FPGA+Developer+AMI";

/// Where in AWS's console to ask for F instances.
pub fn quota_link(region: &str) -> String {
    format!(
        "https://{region}.console.aws.amazon.com/servicequotas/home/services/ec2/quotas/{F_QUOTA}"
    )
}

/// What is ready, the setup or not: each check, and how to fix it.
pub fn checks(config: Result<&Config, &str>) -> Result<Vec<Check>, String> {
    let config = match config {
        Ok(config) => config,
        Err(why) => {
            // No setup: the credentials checked as they are, and the setup asked for.
            let aws = Aws::new(None, "us-east-1");
            let me = aws.ask(&["sts", "get-caller-identity"])?;
            let mut checks = vec![match &me {
                Said::Json(me) => check(
                    "credentials",
                    true,
                    format!(
                        "credentials: account {}",
                        me["Account"].as_str().unwrap_or("?")
                    ),
                    None,
                ),
                Said::No(why) => check(
                    "credentials",
                    false,
                    format!("credentials: {why}"),
                    Some(Fix {
                        how: "hand",
                        text: CREDENTIALS.to_owned(),
                        link: None,
                    }),
                ),
            }];
            checks.push(check("setup", false, format!("setup: {why}"), setup_fix("Set up: a bucket, a role for the build machines, an SSH key and a security group of the agent's, in a region with F2 FPGAs.")));
            return Ok(checks);
        }
    };
    let aws = config.aws();
    let mut checks = Vec::new();
    let me = aws.ask(&["sts", "get-caller-identity"])?;
    checks.push(match &me {
        Said::Json(me) => check(
            "credentials",
            true,
            format!(
                "credentials: account {}",
                me["Account"].as_str().unwrap_or("?")
            ),
            None,
        ),
        Said::No(why) => check(
            "credentials",
            false,
            format!("credentials: {why}"),
            Some(Fix {
                how: "hand",
                text: CREDENTIALS.to_owned(),
                link: None,
            }),
        ),
    });
    if matches!(me, Said::No(_)) {
        return Ok(checks);
    }
    let bucket = matches!(
        aws.ask(&["s3api", "head-bucket", "--bucket", &config.bucket])?,
        Said::Json(_)
    );
    checks.push(check(
        "bucket",
        bucket,
        format!(
            "bucket {}{}",
            config.bucket,
            if bucket { "" } else { ": not there" }
        ),
        setup_fix("Set up again: the bucket is made."),
    ));
    let role = matches!(
        aws.ask(&[
            "iam",
            "get-instance-profile",
            "--instance-profile-name",
            &config.role
        ])?,
        Said::Json(_)
    );
    checks.push(check(
        "role",
        role,
        format!(
            "build role {}{}",
            config.role,
            if role { "" } else { ": not there" }
        ),
        setup_fix("Set up again: the role is made."),
    ));
    let ami = aws.must(&["ec2", "describe-images", "--image-ids", &config.ami])?;
    let image = ami["Images"].as_array().and_then(|images| images.first());
    checks.push(check(
        "ami",
        image.is_some(),
        match image {
            Some(image) => format!("FPGA Developer AMI {} ({})", config.ami, image["Name"].as_str().unwrap_or("")),
            None => format!("FPGA Developer AMI {}: this account may not use it", config.ami),
        },
        Some(Fix { how: "link", text: "Subscribe to the FPGA Developer AMI in AWS Marketplace (it costs nothing), signed in as this account; then set up again.".to_owned(), link: Some(MARKETPLACE.to_owned()) }),
    ));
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
    checks.push(check(
        "quota",
        vcpus >= 24.0,
        format!("F instances: {vcpus} vCPUs{}", if vcpus >= 24.0 { ", enough for an f2.6xlarge" } else { ", and an f2.6xlarge takes 24" }),
        Some(Fix {
            how: "link",
            text: format!("Ask AWS for 24 vCPUs or more of \"Running On-Demand F instances\" in {}: AWS answers in a day or two. Builds do not need it; running on an F2 does.", config.region),
            link: Some(quota_link(&config.region)),
        }),
    ));
    checks.push(check(
        "limit",
        true,
        format!(
            "spending limit: ${:.2} an hour for all that runs at once",
            config.limit_per_hour
        ),
        None,
    ));
    Ok(checks)
}

/// An AWS refusal, said in words with what to do; and where, if in AWS's
/// console. `doing` is what was being done, as `starting an f2.6xlarge`.
pub fn explain(raw: &str, config: &Config, doing: &str) -> (String, Option<String>) {
    let has = |code: &str| raw.contains(code);
    if has("VcpuLimitExceeded") || has("vCPU limit") {
        return (
            format!(
                "AWS refused {doing}: the account may not run that many vCPUs of that kind in {}. Ask for more (for F2: \"Running On-Demand F instances\", 24 vCPUs or more; for builds: \"Running On-Demand Standard instances\"); AWS answers in a day or two.",
                config.region
            ),
            Some(quota_link(&config.region)),
        );
    }
    if has("OptInRequired") || has("Subscribe") || has("subscribe") {
        return (
            format!(
                "AWS refused {doing}: the account is not subscribed to the FPGA Developer AMI. Subscribe to it in AWS Marketplace (it costs nothing), then try again."
            ),
            Some(MARKETPLACE.to_owned()),
        );
    }
    if has("InsufficientInstanceCapacity") {
        return (
            format!(
                "AWS has none free for {doing} in {} just now: try again in a while, or set up in another region with F2.",
                config.region
            ),
            None,
        );
    }
    if has("Invalid IamInstanceProfile") || (has("iamInstanceProfile") && has("Invalid")) {
        return (
            format!(
                "AWS does not know the build role yet, just made: it takes a minute. Try {doing} again in a minute."
            ),
            None,
        );
    }
    if has("UnauthorizedOperation") || has("AccessDenied") {
        return (
            format!(
                "AWS refused {doing}: the agent's AWS user may not do it. Give that user the permissions for EC2, S3, IAM, Service Quotas and the price list. AWS said: {raw}"
            ),
            None,
        );
    }
    (format!("AWS refused {doing}: {raw}"), None)
}

/// On-demand prices, by instance type, as AWS's price list gives them for
/// Linux in the region; looked up once.
/// Prices known, by region and instance type: `None` if the list had none.
type Prices = HashMap<(String, String), Option<f64>>;
static PRICES: Mutex<Option<Prices>> = Mutex::new(None);

/// The price an hour of an instance type in the setup's region, if AWS's
/// price list says.
pub fn price(config: &Config, kind: &str) -> Option<f64> {
    let key = (config.region.clone(), kind.to_owned());
    if let Some(known) = PRICES
        .lock()
        .expect("the prices")
        .get_or_insert_with(HashMap::new)
        .get(&key)
    {
        return *known;
    }
    // The price list answers in us-east-1, whatever the region asked of.
    let aws = Aws::new(config.profile.clone(), "us-east-1");
    let filter = |field: &str, value: &str| format!("Type=TERM_MATCH,Field={field},Value={value}");
    let filters = [
        filter("instanceType", kind),
        filter("regionCode", &config.region),
        filter("operatingSystem", "Linux"),
        filter("tenancy", "Shared"),
        filter("preInstalledSw", "NA"),
        filter("capacitystatus", "Used"),
    ];
    let mut args = vec![
        "pricing",
        "get-products",
        "--service-code",
        "AmazonEC2",
        "--filters",
    ];
    args.extend(filters.iter().map(String::as_str));
    let found = match aws.ask(&args) {
        Ok(Said::Json(found)) => found["PriceList"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|product| serde_json::from_str::<Value>(product.as_str()?).ok())
            .filter_map(|product| {
                let terms = product["terms"]["OnDemand"].as_object()?;
                terms
                    .values()
                    .flat_map(|term| {
                        term["priceDimensions"]
                            .as_object()
                            .into_iter()
                            .flat_map(|dimensions| dimensions.values())
                    })
                    .find_map(|dimension| {
                        dimension["pricePerUnit"]["USD"]
                            .as_str()?
                            .parse::<f64>()
                            .ok()
                            .filter(|usd| *usd > 0.0)
                    })
            })
            .next(),
        _ => None,
    };
    PRICES
        .lock()
        .expect("the prices")
        .get_or_insert_with(HashMap::new)
        .insert(key, found);
    found
}

/// A machine of CReda's that runs, and what it costs.
#[derive(Clone, Debug, PartialEq)]
pub struct Running {
    /// `build` or `session`.
    pub kind: &'static str,
    /// The run's or the session's id.
    pub id: String,
    pub instance: String,
    pub instance_type: String,
    /// Seconds since 1970, as AWS says it started.
    pub since: u64,
    pub hourly: Option<f64>,
}

impl Running {
    /// Its cost so far, at `now`.
    pub fn so_far(&self, now: u64) -> Option<f64> {
        self.hourly
            .map(|hourly| hourly * now.saturating_sub(self.since) as f64 / 3600.0)
    }
}

/// `2026-11-30T10:00:00+00:00` (or `.000Z`) as seconds since 1970.
pub fn seconds_of(time: &str) -> Option<u64> {
    let number = |range: std::ops::Range<usize>| time.get(range)?.parse::<i64>().ok();
    let (year, month, day) = (number(0..4)?, number(5..7)?, number(8..10)?);
    let (hour, minute, second) = (number(11..13)?, number(14..16)?, number(17..19)?);
    // Days from the civil date (Howard Hinnant's algorithm).
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let of_era = year - era * 400;
    let of_year = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    let of_era_days = of_era * 365 + of_era / 4 - of_era / 100 + of_year;
    let days = era * 146_097 + of_era_days - 719_468;
    u64::try_from(days * 86_400 + hour * 3600 + minute * 60 + second).ok()
}

pub fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

/// CReda's machines that run now: builds and F2s.
pub fn running(config: &Config) -> Result<Vec<Running>, String> {
    let found = config.aws().must(&[
        "ec2",
        "describe-instances",
        "--filters",
        "Name=tag-key,Values=creda-run,creda-session",
        "Name=instance-state-name,Values=pending,running",
    ])?;
    let mut running = Vec::new();
    for reservation in found["Reservations"].as_array().into_iter().flatten() {
        for instance in reservation["Instances"].as_array().into_iter().flatten() {
            let tag = |key: &str| {
                instance["Tags"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .find(|tag| tag["Key"] == key)
                    .and_then(|tag| tag["Value"].as_str())
                    .map(str::to_owned)
            };
            let (kind, id) = match (tag("creda-session"), tag("creda-run")) {
                (Some(session), _) => ("session", session),
                (None, Some(run)) => ("build", run),
                (None, None) => continue,
            };
            let instance_type = instance["InstanceType"].as_str().unwrap_or("").to_owned();
            running.push(Running {
                kind,
                id,
                instance: instance["InstanceId"].as_str().unwrap_or("").to_owned(),
                hourly: price(config, &instance_type),
                instance_type,
                since: instance["LaunchTime"]
                    .as_str()
                    .and_then(seconds_of)
                    .unwrap_or_else(now),
            });
        }
    }
    running.sort_by_key(|each| each.since);
    Ok(running)
}

/// Whether one more `kind` may start under the limit: what runs now, and
/// it. Refused in words if not.
pub fn afford(config: &Config, kind: &str) -> Result<(), String> {
    let now: f64 = running(config)?
        .iter()
        .filter_map(|running| running.hourly)
        .sum();
    let Some(more) = price(config, kind) else {
        // Its price not known: not held back by a limit that cannot be judged.
        return Ok(());
    };
    if now + more > config.limit_per_hour + 1e-9 {
        return Err(format!(
            "an {kind} costs ${more:.2} an hour, and with what runs now (${now:.2} an hour) that is over the limit of ${:.2} an hour: stop something, or raise the limit",
            config.limit_per_hour
        ));
    }
    Ok(())
}

/// The spending limit set, in dollars an hour.
pub fn set_limit(limit: f64) -> Result<Config, String> {
    if !(limit.is_finite() && limit > 0.0) {
        return Err(format!(
            "a limit is dollars an hour, more than 0: not {limit}"
        ));
    }
    let mut config = Config::load()?;
    config.limit_per_hour = limit;
    config.save()?;
    Ok(config)
}

/// The costs as the page shows them.
pub fn costs_json(config: &Config, running: &[Running]) -> Value {
    let now = now();
    let hourly: f64 = running.iter().filter_map(|each| each.hourly).sum();
    json!({
        "running": running.iter().map(|each| json!({
            "kind": each.kind, "id": each.id, "instance": each.instance, "type": each.instance_type,
            "since": each.since, "hourly": each.hourly, "so_far": each.so_far(now),
        })).collect::<Vec<_>>(),
        "hourly": hourly,
        "limit": config.limit_per_hour,
        "region": config.region,
        "prices": {
            "build": price(config, &config.build_instance), "build_type": config.build_instance,
            "run": price(config, &config.run_instance), "run_type": config.run_instance,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_as_aws_writes_them() {
        assert_eq!(seconds_of("1970-01-01T00:00:00+00:00"), Some(0));
        assert_eq!(seconds_of("2026-11-30T10:00:00+00:00"), Some(1_796_032_800));
        assert_eq!(seconds_of("2000-03-01T00:00:01.000Z"), Some(951_868_801));
        assert_eq!(seconds_of("then"), None);
    }
}
