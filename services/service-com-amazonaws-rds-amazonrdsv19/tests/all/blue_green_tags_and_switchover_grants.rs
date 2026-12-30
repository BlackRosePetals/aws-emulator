// SPDX-License-Identifier: CC0-1.0

//! End-to-end tests for the TAGS a blue/green deployment carries over its two environments, and
//! for the grant a `SwitchoverBlueGreenDeployment` is decided by when that grant is conditioned
//! on the deployment's own tags.
//!
//! The rules under test:
//!
//! * a blue/green deployment keeps the production tag set on production: creating the deployment
//!   copies the blue database's tags onto the green database it clones, the `Tags` the create
//!   carries go on the DEPLOYMENT, and the switchover exchanges the two databases' tag sets with
//!   their names — so the database reached by the production name carries the tags production
//!   carried, and the one renamed out of the way carries the set staged on the green environment;
//! * a request that names a blue/green deployment is authorized over that deployment's ARN with
//!   the tags the deployment holds answered as `aws:ResourceTag/<key>`, so a grant conditioned on
//!   a tag the deployment does not carry does not permit the switchover, and nothing is switched
//!   over for a refused call.
//!
//! The tables span what the rules generalise over: both kinds of database a deployment pairs (DB
//! instances and DB clusters), tag sets differing in count, order and value form (an empty value,
//! a value carrying spaces and non-ASCII text), and each way a tag-conditioned document decides a
//! call (the value it requires, another value, the tag absent, a pattern match, and a
//! tag-conditioned `Deny` beside a wildcard `Allow`).

use smithy_server_runtime::MultiServiceRouter;

use service_com_amazonaws_rds_amazonrdsv19::state::{
    BLUE_GREEN_STATUS_AVAILABLE, BLUE_GREEN_STATUS_SWITCHOVER_COMPLETED,
};

use crate::db_instance_engine_endpoint::{
    available_instance, MASTER_PASSWORD, MASTER_USER,
};
use crate::db_instances::{
    call, emulator, expect_ok, optional_text, subtrees, text, texts, REGION,
};
use crate::identity_based_authorization::{
    emulator as iam_emulator, member, rds_as, session_of, ACCESS_DENIED, ACCOUNT_KEY_ID,
    DENIED_STATUS,
};
use crate::lifecycle_poll_loops::poll_until;

/// The account id every generated emulator presents, which the ARNs below are read against.
const ACCOUNT: &str = "000000000000";

/// `[(name, value.to_string()), ..]` — the query parameters of one call.
macro_rules! params {
    ($($name:expr => $value:expr),* $(,)?) => {
        [$(($name, $value.to_string())),*]
    };
}

/// Which kind of database a deployment pairs: the two `CreateBlueGreenDeployment$Source` accepts.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Databases {
    Instances,
    Clusters,
}

impl Databases {
    /// The ARN of the database `identifier` names, as `Source` carries it.
    fn arn(self, identifier: &str) -> String {
        match self {
            Self::Instances => format!("arn:aws:rds:{REGION}:{ACCOUNT}:db:{identifier}"),
            Self::Clusters => format!("arn:aws:rds:{REGION}:{ACCOUNT}:cluster:{identifier}"),
        }
    }

    /// The report that reads one of them back.
    fn describe(self) -> &'static str {
        match self {
            Self::Instances => "DescribeDBInstances",
            Self::Clusters => "DescribeDBClusters",
        }
    }

    /// The member that names one in that report's request.
    fn identifier_member(self) -> &'static str {
        match self {
            Self::Instances => "DBInstanceIdentifier",
            Self::Clusters => "DBClusterIdentifier",
        }
    }

    /// The member carrying the status it reports.
    fn status_member(self) -> &'static str {
        match self {
            Self::Instances => "DBInstanceStatus",
            Self::Clusters => "Status",
        }
    }
}

/// The ARN of the blue/green deployment `identifier` names, as Amazon RDS spells it
/// ("Resource types defined by Amazon RDS": `…:deployment:${BlueGreenDeploymentIdentifier}`).
fn deployment_arn(identifier: &str) -> String {
    format!("arn:aws:rds:{REGION}:{ACCOUNT}:deployment:{identifier}")
}

/// Create the blue database of kind `kind` and poll it to `available`.
async fn available_blue(router: &MultiServiceRouter, case: &str, kind: Databases, identifier: &str) {
    match kind {
        Databases::Instances => {
            available_instance(router, identifier, "mysql", &params!["EngineVersion" => "8.0.39"])
                .await;
        }
        Databases::Clusters => {
            expect_ok(
                case,
                call(
                    router,
                    "CreateDBCluster",
                    &params![
                        "DBClusterIdentifier" => identifier,
                        "Engine" => "aurora-mysql",
                        "MasterUsername" => MASTER_USER,
                        "MasterUserPassword" => MASTER_PASSWORD,
                    ],
                )
                .await,
            );
        }
    }
    poll_database_until(router, case, kind, identifier, "available").await;
}

/// Poll the report of `kind` until the database `identifier` reports `status`, answering the body
/// it settled on.
async fn poll_database_until(
    router: &MultiServiceRouter,
    case: &str,
    kind: Databases,
    identifier: &str,
    status: &str,
) -> String {
    let request = params![kind.identifier_member() => identifier];
    let (body, _) = poll_until(
        case,
        &format!("{identifier} reaching {status}"),
        || call(router, kind.describe(), &request),
        |http_status, body| http_status == 200 && text(body, kind.status_member()) == status,
    )
    .await;
    body
}

/// Poll `DescribeBlueGreenDeployments` until the deployment `identifier` reports `status`.
async fn poll_deployment_until(
    router: &MultiServiceRouter,
    case: &str,
    identifier: &str,
    status: &str,
) {
    let request = params!["BlueGreenDeploymentIdentifier" => identifier];
    poll_until(
        case,
        &format!("deployment {identifier} reaching {status}"),
        || call(router, "DescribeBlueGreenDeployments", &request),
        |http_status, body| http_status == 200 && text(body, "Status") == status,
    )
    .await;
}

/// The awsQuery parameters carrying `tags` on a call that takes a `TagList`.
fn tag_params(prefix: &str, tags: &[(&str, &str)]) -> Vec<(String, String)> {
    tags.iter()
        .enumerate()
        .flat_map(|(index, (key, value))| {
            [
                (format!("{prefix}.{}.Key", index + 1), (*key).to_string()),
                (format!("{prefix}.{}.Value", index + 1), (*value).to_string()),
            ]
        })
        .collect()
}

/// `AddTagsToResource` for `resource_name`.
async fn add_tags(
    router: &MultiServiceRouter,
    case: &str,
    resource_name: &str,
    tags: &[(&str, &str)],
) {
    let mut request = vec![("ResourceName".to_string(), resource_name.to_string())];
    request.extend(tag_params("Tags.Tag", tags));
    expect_ok(case, call(router, "AddTagsToResource", &request).await);
}

/// `RemoveTagsFromResource` for `resource_name`.
async fn remove_tags(
    router: &MultiServiceRouter,
    case: &str,
    resource_name: &str,
    keys: &[&str],
) {
    let mut request = vec![("ResourceName".to_string(), resource_name.to_string())];
    for (index, key) in keys.iter().enumerate() {
        request.push((format!("TagKeys.member.{}", index + 1), (*key).to_string()));
    }
    expect_ok(case, call(router, "RemoveTagsFromResource", &request).await);
}

/// The `(Key, Value)` of every tag `ListTagsForResource` reports for `resource_name`, in the
/// order it reports them.
async fn listed_tags(
    router: &MultiServiceRouter,
    case: &str,
    resource_name: &str,
) -> Vec<(String, String)> {
    let body = expect_ok(
        case,
        call(
            router,
            "ListTagsForResource",
            &[("ResourceName", resource_name)],
        )
        .await,
    );
    subtrees(&body, "Tag")
        .iter()
        .map(|tag| {
            (
                optional_text(tag, "Key").unwrap_or_default(),
                optional_text(tag, "Value").unwrap_or_default(),
            )
        })
        .collect()
}

/// `tags` as the pairs a report of them answers with.
fn expected_tags(tags: &[(&str, &str)]) -> Vec<(String, String)> {
    tags.iter()
        .map(|(key, value)| ((*key).to_string(), (*value).to_string()))
        .collect()
}

/// `CreateBlueGreenDeployment` over `source_arn` carrying `tags`, answering the identifier the
/// service assigned the deployment and the identifier of the green database it cloned.
async fn create_deployment(
    router: &MultiServiceRouter,
    case: &str,
    name: &str,
    source_arn: &str,
    tags: &[(&str, &str)],
) -> (String, String) {
    let mut request: Vec<(String, String)> = vec![
        ("BlueGreenDeploymentName".to_string(), name.to_string()),
        ("Source".to_string(), source_arn.to_string()),
    ];
    request.extend(tag_params("Tags.Tag", tags));
    let created = expect_ok(
        case,
        call(router, "CreateBlueGreenDeployment", &request).await,
    );
    let green = text(&created, "Target")
        .rsplit(':')
        .next()
        .expect("the target ARN names the green database")
        .to_string();
    (
        text(&created, "BlueGreenDeploymentIdentifier"),
        green,
    )
}

/// One row of the tag-propagation table.
struct TagCase {
    case: &'static str,
    kind: Databases,
    /// The tags the BLUE database carries when the deployment is created, in the order it
    /// carries them.
    blue: &'static [(&'static str, &'static str)],
    /// The tags the create carries for the DEPLOYMENT itself.
    deployment: &'static [(&'static str, &'static str)],
    /// The tag staged on the GREEN database after the deployment was created.
    staged: (&'static str, &'static str),
}

/// The rows: both kinds of database, tag sets differing in count and order, and values of
/// different forms — an empty value, a value with spaces and non-ASCII text.
const TAG_CASES: &[TagCase] = &[
    TagCase {
        case: "DB instances, three blue tags",
        kind: Databases::Instances,
        blue: &[
            ("owner", "platform"),
            ("cost-centre", "ledger 42"),
            ("описание", "производство"),
        ],
        deployment: &[("change", "CHG-1")],
        staged: ("green-note", "staged"),
    },
    TagCase {
        case: "DB clusters, one blue tag with an empty value",
        kind: Databases::Clusters,
        blue: &[("stage", "")],
        deployment: &[("change", "CHG-2"), ("approval", "granted")],
        staged: ("green-note", "pre-switchover"),
    },
];

#[tokio::test]
async fn the_production_tag_set_follows_the_name_production_is_reached_by() {
    for TagCase {
        case,
        kind,
        blue,
        deployment,
        staged,
    } in TAG_CASES
    {
        let router = emulator();
        let blue_name = "emu-bluegreen-tags";
        let retired = format!("{blue_name}-old1");
        let source_arn = kind.arn(blue_name);
        available_blue(&router, case, *kind, blue_name).await;
        add_tags(&router, case, &source_arn, blue).await;

        let (identifier, green) =
            create_deployment(&router, case, "emuTagged", &source_arn, deployment).await;
        let green_arn = kind.arn(&green);
        poll_database_until(&router, case, *kind, &green, "available").await;
        poll_deployment_until(&router, case, &identifier, BLUE_GREEN_STATUS_AVAILABLE).await;

        // The green database was cloned from the blue one, tags included, and the `Tags` the
        // create carried are the DEPLOYMENT's.
        let on_green = listed_tags(&router, case, &green_arn).await;
        assert_eq!(
            on_green,
            expected_tags(blue),
            "case {case:?}: the green database must carry the blue database's tags, got \
             {on_green:?}"
        );
        let on_deployment = listed_tags(&router, case, &deployment_arn(&identifier)).await;
        assert_eq!(
            on_deployment,
            expected_tags(deployment),
            "case {case:?}: the deployment must carry the tags the create assigned it, got \
             {on_deployment:?}"
        );
        let on_blue = listed_tags(&router, case, &source_arn).await;
        assert_eq!(
            on_blue,
            expected_tags(blue),
            "case {case:?}: the blue database keeps its own tags, got {on_blue:?}"
        );

        // The green environment stays in sync with production while the deployment stands: a
        // tag written on the blue database after the deployment was created is written on the
        // green one too, and one taken off the blue database is taken off there too.
        let synced = ("sync", "written-after-the-create");
        add_tags(&router, case, &source_arn, &[synced]).await;
        let mut synced_set = expected_tags(blue);
        synced_set.push((synced.0.to_string(), synced.1.to_string()));
        for (what, arn) in [("blue", &source_arn), ("green", &green_arn)] {
            let listed = listed_tags(&router, case, arn).await;
            assert_eq!(
                listed, synced_set,
                "case {case:?}: the {what} database must carry the tag written on production, \
                 got {listed:?}"
            );
        }
        remove_tags(&router, case, &source_arn, &[synced.0]).await;
        for (what, arn) in [("blue", &source_arn), ("green", &green_arn)] {
            let listed = listed_tags(&router, case, arn).await;
            assert_eq!(
                listed,
                expected_tags(blue),
                "case {case:?}: the {what} database must have stopped carrying the tag taken \
                 off production, got {listed:?}"
            );
        }

        // A tag staged on the green environment while it is being tested is the green
        // environment's own.
        add_tags(&router, case, &green_arn, &[*staged]).await;
        let mut staged_set = expected_tags(blue);
        staged_set.push((staged.0.to_string(), staged.1.to_string()));
        let on_green = listed_tags(&router, case, &green_arn).await;
        assert_eq!(
            on_green,
            staged_set,
            "case {case:?}: the staged tag must be on the green database, got {on_green:?}"
        );
        let on_blue = listed_tags(&router, case, &source_arn).await;
        assert_eq!(
            on_blue,
            expected_tags(blue),
            "case {case:?}: a tag staged on the green environment is not written on \
             production, got {on_blue:?}"
        );

        expect_ok(
            case,
            call(
                &router,
                "SwitchoverBlueGreenDeployment",
                &params!["BlueGreenDeploymentIdentifier" => identifier.clone()],
            )
            .await,
        );
        poll_deployment_until(
            &router,
            case,
            &identifier,
            BLUE_GREEN_STATUS_SWITCHOVER_COMPLETED,
        )
        .await;
        poll_database_until(&router, case, *kind, blue_name, "available").await;
        poll_database_until(&router, case, *kind, &retired, "available").await;

        // Production is reached by the name it has always been reached by, and carries the tag
        // set production carried: the switchover re-asserted it on the database that took
        // production over, so the tag staged on the green environment alone stops being
        // carried.
        let on_production = listed_tags(&router, case, &source_arn).await;
        assert_eq!(
            on_production,
            expected_tags(blue),
            "case {case:?}: production must carry the production tag set after the switchover, \
             got {on_production:?}"
        );
        // And the database renamed out of the way keeps the tags it has always carried:
        // nothing was taken off it.
        let on_retired = listed_tags(&router, case, &kind.arn(&retired)).await;
        assert_eq!(
            on_retired,
            expected_tags(blue),
            "case {case:?}: the retired database must keep the tags it has always carried, got \
             {on_retired:?}"
        );
        assert!(
            !on_retired.iter().any(|(key, _)| key == staged.0)
                && !on_production.iter().any(|(key, _)| key == staged.0),
            "case {case:?}: the tag staged on the green environment alone stops being carried, \
             got {on_production:?} and {on_retired:?}"
        );
        // The deployment's own tags are untouched by the switchover.
        let on_deployment = listed_tags(&router, case, &deployment_arn(&identifier)).await;
        assert_eq!(
            on_deployment,
            expected_tags(deployment),
            "case {case:?}: the deployment keeps the tags it was created with, got \
             {on_deployment:?}"
        );
    }
}

/// The action a tag-conditioned grant below covers.
const SWITCHOVER_ACTION: &str = "rds:SwitchoverBlueGreenDeployment";

/// The tag key every document below is conditioned on, and the value it admits.
const APPROVAL_KEY: &str = "approval";
const APPROVED: &str = "granted";

/// A one-statement document: `effect` on the switchover over every resource, under `condition`.
fn conditioned(effect: &str, condition: &str) -> String {
    format!(
        r#"{{"Version":"2012-10-17","Statement":[{{"Effect":"{effect}","Action":"{SWITCHOVER_ACTION}","Resource":"*","Condition":{condition}}}]}}"#
    )
}

/// The clause a refusal closes with when no readable statement allows the action.
fn no_allow_reason() -> String {
    format!("because no identity-based policy allows the {SWITCHOVER_ACTION} action")
}

/// One row of the tag-conditioned authorization table.
struct GrantCase {
    case: &'static str,
    /// The tags the DEPLOYMENT carries.
    tags: &'static [(&'static str, &'static str)],
    /// The documents in force on the calling role, built from [`conditioned`].
    documents: fn() -> Vec<(&'static str, String)>,
    /// Whether the switchover is served; a refused one is this gate's 403.
    served: bool,
    /// The clause the refusal closes with, for a row that is refused.
    reason: fn() -> String,
}

/// The rows: every way a document conditioned on the deployment's tags decides the call.
fn grant_cases() -> Vec<GrantCase> {
    vec![
        GrantCase {
            case: "the approval tag with the value the grant requires",
            tags: &[(APPROVAL_KEY, APPROVED)],
            documents: || {
                vec![(
                    "allow-approved",
                    conditioned(
                        "Allow",
                        r#"{"StringEquals":{"aws:ResourceTag/approval":"granted"}}"#,
                    ),
                )]
            },
            served: true,
            reason: String::new,
        },
        GrantCase {
            case: "the approval tag carrying another value",
            tags: &[(APPROVAL_KEY, "pending")],
            documents: || {
                vec![(
                    "allow-approved",
                    conditioned(
                        "Allow",
                        r#"{"StringEquals":{"aws:ResourceTag/approval":"granted"}}"#,
                    ),
                )]
            },
            served: false,
            reason: no_allow_reason,
        },
        GrantCase {
            case: "a deployment carrying no approval tag at all",
            tags: &[("change", "CHG-3")],
            documents: || {
                vec![(
                    "allow-approved",
                    conditioned(
                        "Allow",
                        r#"{"StringEquals":{"aws:ResourceTag/approval":"granted"}}"#,
                    ),
                )]
            },
            served: false,
            reason: no_allow_reason,
        },
        GrantCase {
            case: "a grant matching the approval tag by pattern",
            tags: &[(APPROVAL_KEY, "granted-by-change-board")],
            documents: || {
                vec![(
                    "allow-approved",
                    conditioned("Allow", r#"{"StringLike":{"aws:ResourceTag/approval":"gra*"}}"#),
                )]
            },
            served: true,
            reason: String::new,
        },
        GrantCase {
            // Amazon RDS publishes its own resource-tag key family beside the global one,
            // named after the ARN's resource type ("Condition keys for Amazon RDS", IAM
            // Service Authorization Reference), so a document written in that spelling
            // decides the same call the same way.
            case: "a grant written under this service's own key family",
            tags: &[(APPROVAL_KEY, APPROVED)],
            documents: || {
                vec![(
                    "allow-approved",
                    conditioned(
                        "Allow",
                        r#"{"StringEquals":{"rds:deployment-tag/approval":"granted"}}"#,
                    ),
                )]
            },
            served: true,
            reason: String::new,
        },
        GrantCase {
            case: "that same family requiring a value the deployment does not carry",
            tags: &[(APPROVAL_KEY, "pending")],
            documents: || {
                vec![(
                    "allow-approved",
                    conditioned(
                        "Allow",
                        r#"{"StringEquals":{"rds:deployment-tag/approval":"granted"}}"#,
                    ),
                )]
            },
            served: false,
            reason: no_allow_reason,
        },
        GrantCase {
            case: "a tag-conditioned deny beside a grant of the whole service",
            tags: &[(APPROVAL_KEY, APPROVED), ("freeze", "on")],
            documents: || {
                vec![
                    (
                        "allow-rds",
                        r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":"rds:*","Resource":"*"}]}"#
                            .to_string(),
                    ),
                    (
                        "deny-frozen",
                        conditioned("Deny", r#"{"StringEquals":{"aws:ResourceTag/freeze":"on"}}"#),
                    ),
                ]
            },
            served: false,
            reason: || "with an explicit deny in an identity-based policy".to_string(),
        },
    ]
}

/// Stand the blue instance and a deployment of it up as the account's own credential, answering
/// the deployment's identifier once it is `AVAILABLE`.
async fn deployment_ready_for(
    router: &MultiServiceRouter,
    case: &str,
    blue_name: &str,
    tags: &[(&str, &str)],
) -> String {
    let source_arn = Databases::Instances.arn(blue_name);
    expect_ok(
        case,
        rds_as(
            router,
            ACCOUNT_KEY_ID,
            "CreateDBInstance",
            &[
                ("DBInstanceIdentifier", blue_name),
                ("Engine", "postgres"),
                ("DBInstanceClass", "db.t3.micro"),
            ],
        )
        .await,
    );
    let blue_request = [("DBInstanceIdentifier", blue_name)];
    poll_until(
        case,
        &format!("{blue_name} reaching available"),
        || {
            rds_as(
                router,
                ACCOUNT_KEY_ID,
                "DescribeDBInstances",
                &blue_request,
            )
        },
        |status, body| status == 200 && text(body, "DBInstanceStatus") == "available",
    )
    .await;

    let mut request: Vec<(String, String)> = vec![
        (
            "BlueGreenDeploymentName".to_string(),
            format!("emu{}", blue_name.replace('-', "")),
        ),
        ("Source".to_string(), source_arn),
    ];
    request.extend(tag_params("Tags.Tag", tags));
    let sent: Vec<(&str, &str)> = request
        .iter()
        .map(|(name, value)| (name.as_str(), value.as_str()))
        .collect();
    let created = expect_ok(
        case,
        rds_as(
            router,
            ACCOUNT_KEY_ID,
            "CreateBlueGreenDeployment",
            &sent,
        )
        .await,
    );
    let identifier = text(&created, "BlueGreenDeploymentIdentifier");
    // The green environment has to be there before production can move to it, so both the green
    // database and the deployment are polled for the CONDITION the switchover needs.
    let green = text(&created, "Target")
        .rsplit(':')
        .next()
        .expect("the target ARN names the green database")
        .to_string();
    let green_request = [("DBInstanceIdentifier", green.as_str())];
    poll_until(
        case,
        &format!("{green} reaching available"),
        || {
            rds_as(
                router,
                ACCOUNT_KEY_ID,
                "DescribeDBInstances",
                &green_request,
            )
        },
        |status, body| status == 200 && text(body, "DBInstanceStatus") == "available",
    )
    .await;
    let request = [("BlueGreenDeploymentIdentifier", identifier.as_str())];
    poll_until(
        case,
        &format!("deployment {identifier} reaching {BLUE_GREEN_STATUS_AVAILABLE}"),
        || {
            rds_as(
                router,
                ACCOUNT_KEY_ID,
                "DescribeBlueGreenDeployments",
                &request,
            )
        },
        |status, body| status == 200 && text(body, "Status") == BLUE_GREEN_STATUS_AVAILABLE,
    )
    .await;
    identifier
}

#[tokio::test]
async fn a_switchover_is_decided_by_the_deployments_own_resource_tags() {
    let router = iam_emulator();
    for (index, row) in grant_cases().into_iter().enumerate() {
        let case = row.case;
        let blue_name = format!("emu-bgd-grant-{index}");
        let identifier = deployment_ready_for(&router, case, &blue_name, row.tags).await;
        let role = format!("rds-bgd-grant-{index}");
        let (akid, principal) =
            session_of(&router, case, &role, &(row.documents)()).await;

        let (status, body) = rds_as(
            &router,
            &akid,
            "SwitchoverBlueGreenDeployment",
            &[("BlueGreenDeploymentIdentifier", identifier.as_str())],
        )
        .await;
        if row.served {
            assert_eq!(
                status, 200,
                "case {case:?}: expected the switchover to be served, got {status} {body}"
            );
            let reported = texts(&body, "Status");
            assert!(
                !reported.is_empty(),
                "case {case:?}: the served switchover reports the deployment's status, got {body}"
            );
            continue;
        }

        assert_eq!(
            status, DENIED_STATUS,
            "case {case:?}: expected HTTP {DENIED_STATUS}, got {status} {body}"
        );
        assert_eq!(
            member(&body, "Code"),
            ACCESS_DENIED,
            "case {case:?}: expected {ACCESS_DENIED}, got {body}"
        );
        assert_eq!(
            member(&body, "Message"),
            format!(
                "User: {principal} is not authorized to perform: {SWITCHOVER_ACTION} on resource: \
                 {} {}",
                deployment_arn(&identifier),
                (row.reason)()
            ),
            "case {case:?}: expected IAM's refusal naming the deployment, got {body}"
        );

        // Nothing was switched over: the deployment is still waiting to be, production is still
        // the database it has always been, and no database was renamed out of the way.
        let (status, reported) = rds_as(
            &router,
            ACCOUNT_KEY_ID,
            "DescribeBlueGreenDeployments",
            &[("BlueGreenDeploymentIdentifier", identifier.as_str())],
        )
        .await;
        assert_eq!(
            status, 200,
            "case {case:?}: the deployment must still be readable, got {status} {reported}"
        );
        assert_eq!(
            text(&reported, "Status"),
            BLUE_GREEN_STATUS_AVAILABLE,
            "case {case:?}: the refused switchover must leave the deployment available, got \
             {reported}"
        );
        let (status, retired) = rds_as(
            &router,
            ACCOUNT_KEY_ID,
            "DescribeDBInstances",
            &[("DBInstanceIdentifier", &format!("{blue_name}-old1"))],
        )
        .await;
        assert_eq!(
            status, 404,
            "case {case:?}: the refused switchover must have renamed nothing, got {status} \
             {retired}"
        );
    }
}
