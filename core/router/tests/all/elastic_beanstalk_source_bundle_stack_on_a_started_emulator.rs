// SPDX-License-Identifier: CC0-1.0

//! The standard Elastic Beanstalk deploy loop, driven through CloudFormation against the
//! emulator a client STARTS.
//!
//! RULE: a stack whose every declared resource the owning services accept reaches a TERMINAL
//! `StackStatus`, and the Elastic Beanstalk estate it declared is then readable through that
//! service's own API — `DescribeApplicationVersions` lists exactly the version the stack
//! created, under the label CloudFormation decided for it; `DescribeEnvironments` reports that
//! same label on the environment; and `DescribeEnvironmentHealth(AttributeNames=["All"])`
//! reports the environment's operational `Status` as `Ready` with a `HealthStatus` out of the
//! running part of the `EnvironmentHealthStatus` vocabulary. So the deploy loop a client runs
//! — put the bundle in the storage location, declare the version and the enhanced-health
//! environment in one stack, wait for the stack and then for the environment to report healthy
//! — TERMINATES, with a reading rather than with a waiter that never returns.
//!
//! Four services have to agree for that to hold — CloudFormation makes the calls, Amazon S3
//! holds the source bundle, IAM holds the identities the environment runs on, and Elastic
//! Beanstalk launches the environment and settles it — which is why the suite lives here. It
//! drives the BUILT binary, with every service mounted in one process and every call signed
//! and verified, because that is the shape the client this rule is stated about speaks to.
//!
//! The rows span what the rule generalises over: two estates deployed AT THE SAME TIME by two
//! clients, a third client reading throughout (so a read of this service is answered while two
//! launches are in flight), and a further estate deployed afterwards into the store those two
//! left behind — and, across those estates, who DECIDES the environment's name (the template
//! states it, or CloudFormation computes the physical id itself) and how the environment's
//! `ServiceRole` option READS the identity the same stack created (`Ref` to the role's name,
//! `Fn::GetAtt` to its ARN). Each of those two moves the stack through a different part of the
//! walk — a resource whose physical id the naming rules compute, and a declaration WITHHELD
//! until the attribute it reads has been published — so a loop that terminated for one estate
//! and not for the next is exactly this rule failing. What the uploaded ARCHIVE carries is the
//! dimension the owning crate's own suite spans, over every published platform family
//! (`tests/all/cloudformation_shaped_launch_settles.rs`).
//!
//! Every wait is a poll for the CONDITION under a generous deadline, never a
//! fixed sleep, and nothing asserts on elapsed time: how long each step takes is per-run, and
//! that each reaches a terminal reading is the requirement.
//!
//! Starting the binary, trusting its certificate and signing with the credentials it published
//! are the shared harness's ([`crate::started_emulator::Started`], reached through
//! [`crate::cfn_deployed_pipeline_on_a_started_emulator::Started`]'s call shapes), so this file
//! carries only the calls and the assertions that are its own.

use std::time::{Duration, Instant};

use serde_json::json;

use crate::cfn_deployed_pipeline_on_a_started_emulator::Started;
use crate::query_wire::{elements, form_encode, opt_element, physical_ids_of};

/// The Region every call here is signed for, and so the Region the estates belong to.
const REGION: &str = "us-west-2";

/// How often a wait looks again, and how long it goes on looking. GENEROUS: what is asserted
/// is that the condition is reached at all, never how fast this host runs.
const LOOK_INTERVAL: Duration = Duration::from_millis(200);
const SETTLE_DEADLINE: Duration = Duration::from_secs(90);

/// The `StackStatus` a clean create concludes in, and the readings a settled environment
/// reports — the `EnvironmentDescription$Status` that is "available to have an action
/// performed on it" and the two `EnvironmentHealthStatus` values a running application is
/// reported under.
const CREATE_COMPLETE: &str = "CREATE_COMPLETE";
const READY: &str = "Ready";
const RUNNING_HEALTH: &[&str] = &["Ok", "Info"];

/// One form-wire (`awsQuery`) call signed for [`REGION`], answered with its status and body.
fn form_call(
    emulator: &Started,
    signing_name: &str,
    version: &str,
    action: &str,
    members: &[(&str, &str)],
) -> (u16, String) {
    let mut body = format!("Action={action}&Version={version}");
    for (key, value) in members {
        body.push('&');
        body.push_str(&form_encode(key));
        body.push('=');
        body.push_str(&form_encode(value));
    }
    emulator.call_in_region(
        REGION,
        signing_name,
        "POST",
        "/",
        &[("content-type", "application/x-www-form-urlencoded")],
        body.into_bytes(),
    )
}

/// One Elastic Beanstalk call.
fn beanstalk(emulator: &Started, action: &str, members: &[(&str, &str)]) -> (u16, String) {
    form_call(emulator, "elasticbeanstalk", "2010-12-01", action, members)
}

/// One CloudFormation call.
fn cloudformation(emulator: &Started, action: &str, members: &[(&str, &str)]) -> (u16, String) {
    form_call(emulator, "cloudformation", "2010-05-15", action, members)
}

/// The source bundle every estate uploads: a `.zip` holding no entries — the 22-byte
/// end-of-central-directory record, its signature followed by the five counts, the
/// directory's size and offset and a zero comment length — which is a complete archive an
/// archive reader opens and finds empty.
///
/// What this suite drives is the STACK settling over a source bundle that is a real object of
/// the storage-location bucket, so what the archive CARRIES is no part of it: an archive is
/// written out here rather than built with an archive crate because `core/router/Cargo.toml`
/// is a pinned path in this repository and this test crate can take no dependency at all
/// (`query_wire` records the same constraint). The bundle's contents — a manifest and the
/// entry point a platform starts from it — are the dimension the owning crate's own suite
/// spans, where the archive writer is the `zip` crate's
/// (`tests/all/cloudformation_shaped_launch_settles.rs`).
const SOURCE_BUNDLE: &[u8] = b"PK\x05\x06\
\x00\x00\x00\x00\
\x00\x00\x00\x00\
\x00\x00\x00\x00\
\x00\x00\x00\x00\
\x00\x00";

/// One estate: who names its environment, and how that environment reads the service role the
/// same stack created.
struct Estate {
    case: &'static str,
    /// The names this estate's own records take, so every estate shares one store.
    slug: &'static str,
    /// Whether the template STATES the environment's name. A template that does not leaves the
    /// name to CloudFormation, which computes the physical id itself — the normal case for a
    /// resource whose name a client does not pin.
    names_the_environment: bool,
    /// Whether the environment's `ServiceRole` option reads the role's ARN
    /// (`Fn::GetAtt ... Arn`, which WITHHOLDS the environment until that attribute is
    /// published) rather than the name a `Ref` resolves to.
    reads_the_role_arn: bool,
}

/// The estates the rule is driven over. All but the last are deployed AT THE SAME TIME by one
/// client each; the last afterwards, into the store those left behind.
const ESTATES: &[Estate] = &[
    Estate {
        case: "an estate naming its environment and reading its service role by name",
        slug: "one",
        names_the_environment: true,
        reads_the_role_arn: false,
    },
    Estate {
        case: "an estate naming its environment and reading its service role by ARN",
        slug: "two",
        names_the_environment: true,
        reads_the_role_arn: true,
    },
    Estate {
        case: "an estate leaving the environment's name to CloudFormation and reading its \
               service role by ARN",
        slug: "three",
        names_the_environment: false,
        reads_the_role_arn: true,
    },
];

/// The template an estate is declared by: the application, the version built from the uploaded
/// bundle, the service role and the instance role plus its profile, and the single-instance
/// enhanced-health environment that deploys that version.
fn template(
    estate: &Estate,
    bucket: &str,
    key: &str,
    solution_stack: &str,
    environment: &str,
) -> String {
    let service_trust = json!({
        "Version": "2012-10-17",
        "Statement": [{
            "Effect": "Allow",
            "Principal": { "Service": "elasticbeanstalk.amazonaws.com" },
            "Action": "sts:AssumeRole"
        }]
    });
    let instance_trust = json!({
        "Version": "2012-10-17",
        "Statement": [{
            "Effect": "Allow",
            "Principal": { "Service": "ec2.amazonaws.com" },
            "Action": "sts:AssumeRole"
        }]
    });
    // How the environment's `ServiceRole` option reads the role this stack created: the name a
    // `Ref` resolves to, or the ARN an `Fn::GetAtt` does — which the role publishes only once
    // IAM reports it created, so the environment is WITHHELD until that answer lands.
    let service_role = if estate.reads_the_role_arn {
        json!({ "Fn::GetAtt": ["ServiceRole", "Arn"] })
    } else {
        json!({ "Ref": "ServiceRole" })
    };
    // The environment's own declaration, with the name on it only where the template states one.
    let mut environment_properties = json!({
        "ApplicationName": { "Ref": "Application" },
        "VersionLabel": { "Ref": "AppVersion" },
        "SolutionStackName": solution_stack,
        "OptionSettings": [
            {
                "Namespace": "aws:elasticbeanstalk:environment",
                "OptionName": "EnvironmentType",
                "Value": "SingleInstance"
            },
            {
                "Namespace": "aws:elasticbeanstalk:healthreporting:system",
                "OptionName": "SystemType",
                "Value": "enhanced"
            },
            {
                "Namespace": "aws:elasticbeanstalk:environment",
                "OptionName": "ServiceRole",
                "Value": service_role
            },
            {
                "Namespace": "aws:autoscaling:launchconfiguration",
                "OptionName": "IamInstanceProfile",
                "Value": { "Ref": "InstanceProfile" }
            }
        ]
    });
    if estate.names_the_environment {
        environment_properties["EnvironmentName"] = json!(environment);
    }
    json!({
        "Resources": {
            "Application": {
                "Type": "AWS::ElasticBeanstalk::Application",
                "Properties": { "Description": "the deploy loop's application" }
            },
            "AppVersion": {
                "Type": "AWS::ElasticBeanstalk::ApplicationVersion",
                "Properties": {
                    "ApplicationName": { "Ref": "Application" },
                    "SourceBundle": { "S3Bucket": bucket, "S3Key": key }
                }
            },
            "ServiceRole": {
                "Type": "AWS::IAM::Role",
                "Properties": {
                    "AssumeRolePolicyDocument": service_trust,
                    "ManagedPolicyArns": [
                        "arn:aws:iam::aws:policy/service-role/AWSElasticBeanstalkEnhancedHealth",
                        "arn:aws:iam::aws:policy/AWSElasticBeanstalkManagedUpdatesCustomerRolePolicy"
                    ]
                }
            },
            "InstanceRole": {
                "Type": "AWS::IAM::Role",
                "Properties": {
                    "AssumeRolePolicyDocument": instance_trust,
                    "ManagedPolicyArns": [
                        "arn:aws:iam::aws:policy/AWSElasticBeanstalkWebTier"
                    ]
                }
            },
            "InstanceProfile": {
                "Type": "AWS::IAM::InstanceProfile",
                "Properties": { "Roles": [{ "Ref": "InstanceRole" }] }
            },
            "Environment": {
                "Type": "AWS::ElasticBeanstalk::Environment",
                "Properties": environment_properties
            }
        }
    })
    .to_string()
}

/// RULE: the whole loop terminates — the stack settles on `CREATE_COMPLETE`, the version the
/// stack created is the one Elastic Beanstalk lists and the environment deploys, and that
/// environment reports a running reading.
///
/// Driven for two estates AT THE SAME TIME with a third client reading throughout, and then
/// for one more estate into the store those two left behind.
#[test]
fn a_cloudformation_source_bundle_deploy_reaches_a_terminal_reading() {
    let emulator = Started::start();
    let (at_once, afterwards) = ESTATES.split_at(ESTATES.len() - 1);
    std::thread::scope(|scope| {
        let deploys: Vec<_> = at_once
            .iter()
            .map(|estate| scope.spawn(|| deployed(&emulator, estate)))
            .collect();
        let reader = scope.spawn(|| reads_while_the_launches_run(&emulator));
        for (estate, deploy) in at_once.iter().zip(deploys) {
            deploy
                .join()
                .unwrap_or_else(|_| panic!("case {:?}: its deploying client panicked", estate.case));
        }
        reader.join().expect("the reading client");
    });
    // ...and one more estate, into the store the ones above left behind.
    for estate in afterwards {
        deployed(&emulator, estate);
    }
}

/// How many times the reading client looks while the two launches run.
const READS_WHILE_LAUNCHING: usize = 40;

/// The third client: it reads this service throughout, and every read it makes is ANSWERED —
/// the listing of the environments the account runs, and a report asked for an environment
/// that does not exist, which is refused `400` rather than left hanging.
fn reads_while_the_launches_run(emulator: &Started) {
    let case = "a client reading while two launches run";
    for _ in 0..READS_WHILE_LAUNCHING {
        let (status, body) = beanstalk(emulator, "DescribeEnvironments", &[]);
        assert_eq!(
            status, 200,
            "case {case:?}: DescribeEnvironments must answer 200, got {status} with {body}"
        );
        let (status, body) = beanstalk(
            emulator,
            "DescribeInstancesHealth",
            &[("EnvironmentName", "no-such-environment")],
        );
        assert_eq!(
            status, 400,
            "case {case:?}: a report asked for an environment this service does not hold must \
             be refused 400, got {status} with {body}"
        );
        std::thread::sleep(LOOK_INTERVAL);
    }
}

/// Deploy one estate named for `slug` and read the whole rule back off it.
fn deployed(emulator: &Started, estate: &Estate) {
    let case = estate.case;
    let slug = estate.slug;
    let stack = format!("deploy-loop-{slug}");
    let stack = stack.as_str();
    let environment_name = format!("deploy-loop-{slug}-env");

    // The bucket a client uploads its bundle into is the account's own storage location, which
    // is what `CreateStorageLocation` reports and stands up.
    let (status, answer) = beanstalk(emulator, "CreateStorageLocation", &[]);
    assert_eq!(
        status, 200,
        "case {case:?}: CreateStorageLocation must answer 200, got {status} with {answer}"
    );
    let bucket = opt_element(&answer, "S3Bucket").unwrap_or_else(|| {
        panic!("case {case:?}: CreateStorageLocation must report its bucket, got {answer}")
    });
    let key = format!("deploy-loop-{slug}/bundle.zip");
    let key = key.as_str();

    let (status, answer) = emulator.call_in_region(
        REGION,
        "s3",
        "PUT",
        &format!("/{bucket}/{key}"),
        &[("content-type", "application/octet-stream")],
        SOURCE_BUNDLE.to_vec(),
    );
    assert_eq!(
        status, 200,
        "case {case:?}: PutObject of the bundle must answer 200, got {status} with {answer}"
    );

    // The platform the environment runs, taken from what this service PUBLISHES rather than
    // from a name written here: a non-Docker Node.js stack, the family the uploaded bundle
    // carries an entry point for.
    let (status, answer) = beanstalk(emulator, "ListAvailableSolutionStacks", &[]);
    assert_eq!(
        status, 200,
        "case {case:?}: ListAvailableSolutionStacks must answer 200, got {status} with {answer}"
    );
    let solution_stack = elements(&answer, "member")
        .into_iter()
        .find(|name| name.contains("Node.js") && !name.contains("Docker"))
        .unwrap_or_else(|| {
            panic!("case {case:?}: the published catalogue must offer a Node.js stack, got {answer}")
        });

    let body = template(estate, &bucket, key, &solution_stack, &environment_name);
    let (status, answer) = cloudformation(
        emulator,
        "CreateStack",
        &[
            ("StackName", stack),
            ("TemplateBody", &body),
            ("Capabilities.member.1", "CAPABILITY_IAM"),
        ],
    );
    assert_eq!(
        status, 200,
        "case {case:?}: CreateStack must be accepted, got {status} with {answer}; the log:\n{}",
        emulator.log()
    );

    // The stack reaches a TERMINAL status — the reading a client's waiter is waiting for.
    let giving_up_at = Instant::now() + SETTLE_DEADLINE;
    let mut reported = String::new();
    let mut described = String::new();
    while Instant::now() < giving_up_at {
        let (status, answered) = cloudformation(emulator, "DescribeStacks", &[("StackName", stack)]);
        assert_eq!(
            status, 200,
            "case {case:?}: DescribeStacks must answer 200, got {status} with {answered}"
        );
        reported = opt_element(&answered, "StackStatus").unwrap_or_default();
        described = answered;
        let settled = reported == CREATE_COMPLETE
            || reported.ends_with("_FAILED")
            || reported.contains("ROLLBACK");
        if settled {
            break;
        }
        std::thread::sleep(LOOK_INTERVAL);
    }
    let (_, resources) =
        cloudformation(emulator, "DescribeStackResources", &[("StackName", stack)]);
    assert_eq!(
        reported, CREATE_COMPLETE,
        "case {case:?}: the stack must reach a terminal {CREATE_COMPLETE}, got {reported:?} \
         with {described} and resources {resources}; the log:\n{}",
        emulator.log()
    );

    let physical = physical_ids_of(&resources);
    let application = physical
        .get("Application")
        .unwrap_or_else(|| panic!("case {case:?}: the stack must name its application, got {resources}"))
        .clone();
    let version_label = physical
        .get("AppVersion")
        .unwrap_or_else(|| panic!("case {case:?}: the stack must name its version, got {resources}"))
        .clone();
    let environment = physical
        .get("Environment")
        .unwrap_or_else(|| panic!("case {case:?}: the stack must name its environment, got {resources}"))
        .clone();
    if estate.names_the_environment {
        assert_eq!(
            environment, environment_name,
            "case {case:?}: the environment's physical id is the name the template stated, got \
             {resources}"
        );
    } else {
        // A name CloudFormation computed itself still has to be a name a client can ADDRESS the
        // environment by: `DescribeEnvironmentHealth$EnvironmentName` and
        // `DescribeEnvironments` take `EnvironmentName`, whose model fixes `@length min 4 max
        // 40` (smithy_query(query="shape", shape="EnvironmentName")), and the health read below
        // addresses the environment by exactly this name.
        let length = environment.chars().count();
        assert!(
            (4..=40).contains(&length),
            "case {case:?}: expected the computed environment name to be 4..40 characters, got \
             {environment:?} of {length} with {resources}"
        );
    }

    // Exactly the one version the stack created, under the label CloudFormation decided —
    // never a sample the launch invented beside it.
    let (status, answer) = beanstalk(
        emulator,
        "DescribeApplicationVersions",
        &[("ApplicationName", &application)],
    );
    assert_eq!(
        status, 200,
        "case {case:?}: DescribeApplicationVersions must answer 200, got {status} with {answer}"
    );
    assert_eq!(
        elements(&answer, "VersionLabel"),
        vec![version_label.clone()],
        "case {case:?}: the application must hold exactly the version the stack created, got \
         {answer}"
    );

    // And the environment deploys it.
    let (status, answer) = beanstalk(
        emulator,
        "DescribeEnvironments",
        &[("ApplicationName", &application)],
    );
    assert_eq!(
        status, 200,
        "case {case:?}: DescribeEnvironments must answer 200, got {status} with {answer}"
    );
    assert_eq!(
        elements(&answer, "VersionLabel"),
        vec![version_label.clone()],
        "case {case:?}: the environment must report the version it deploys, got {answer}"
    );

    // The reading the deploy loop ends on.
    let giving_up_at = Instant::now() + SETTLE_DEADLINE;
    let mut health = String::new();
    let mut settled = false;
    while Instant::now() < giving_up_at {
        let (status, answered) = beanstalk(
            emulator,
            "DescribeEnvironmentHealth",
            &[
                ("EnvironmentName", &environment),
                ("AttributeNames.member.1", "All"),
            ],
        );
        assert_eq!(
            status, 200,
            "case {case:?}: DescribeEnvironmentHealth must answer 200, got {status} with \
             {answered}"
        );
        let status_of = opt_element(&answered, "Status").unwrap_or_default();
        let health_of = opt_element(&answered, "HealthStatus").unwrap_or_default();
        health = answered;
        if status_of == READY && RUNNING_HEALTH.contains(&health_of.as_str()) {
            settled = true;
            break;
        }
        std::thread::sleep(LOOK_INTERVAL);
    }
    assert!(
        settled,
        "case {case:?}: the environment must report {READY:?} with a health status in \
         {RUNNING_HEALTH:?}, got {health}; the log:\n{}",
        emulator.log()
    );
}
