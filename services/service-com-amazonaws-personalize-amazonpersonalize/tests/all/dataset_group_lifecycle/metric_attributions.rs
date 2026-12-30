// SPDX-License-Identifier: CC0-1.0

//! The metric attributions a dataset group holds, end to end over the wire.
//!
//! RULE: `CreateMetricAttribution` persists the attribution its request describes — its dataset
//! group, the metrics it reports on and the output configuration its reports are written
//! through — so `DescribeMetricAttribution` reads back what was created and
//! `ListMetricAttributions` enumerates the attributions of the group the request names, one
//! page at a time. A metric whose expression names no available function over a column a report
//! can sum is refused with the modelled `InvalidInputException` and persists nothing.
//!
//! WHICH output configurations are accepted at all is the sibling rule, driven as a table
//! against IAM, Amazon S3 and KMS in
//! `src/state/metric_attribution_output.rs`; this suite is about what a SERVED create leaves
//! behind and what the reads of it report.
//!
//! Every case drives the production `MultiServiceRouter` with the Personalize control plane
//! (awsJson1_1, `POST /` with `X-Amz-Target: AmazonPersonalize.<Operation>`), Amazon S3 and IAM
//! mounted on ONE shared engine, so what is asserted is what a signing AWS client would see —
//! routing, deserialization, constraint validation, the handlers and serialization included.
//!
//! This crate declares each suite by hand in `tests/all.rs`, a file a fix may not edit; the
//! `#[path]` on this suite's declaration in `dataset_group_lifecycle.rs` is what points it into
//! that suite's own directory.

use std::sync::Arc;

use serde_json::{json, Map, Value};
use smithy_server_runtime::{EmbeddedEmulator, MultiServiceRouter};

/// The region every request is signed for, and every minted ARN is scoped to.
const REGION: &str = "us-east-1";

/// The bucket a metric attribution's reports are written into.
const BUCKET: &str = "personalize-attribution-reports";

/// The folder below the bucket the suite's destinations name.
const FOLDER: &str = "metrics/";

/// Every object of the bucket, which the role and the bucket policy both grant.
const ANY_OBJECT: &str = "arn:aws:s3:::personalize-attribution-reports/*";

/// Amazon S3's own write of one object, and the listing of the bucket it goes in: the two calls
/// storing a report in a destination is made of.
const WRITE_ACTION: &str = "s3:PutObject";
const LIST_ACTION: &str = "s3:ListBucket";

/// The service principal a role has to trust for Amazon Personalize to act as it.
const PERSONALIZE: &str = "personalize.amazonaws.com";

/// The one status an `awsJson1_1` service puts on a client error, whatever `@httpError` the
/// error shape declares (the rule `tests/all/client_error_status.rs` states for this service).
const CLIENT_ERROR_STATUS: u16 = 400;

/// The terminal status of a create in this emulator.
const STATUS_ACTIVE: &str = "ACTIVE";

/// One emulator: the Personalize control plane, Amazon S3 and IAM on ONE shared engine — which
/// is what the assembled router does.
struct Emulator {
    router: MultiServiceRouter,
}

impl Emulator {
    fn new() -> Self {
        let engine: Arc<engine::InMemoryEngine> = Arc::new(engine::InMemoryEngine::new());
        let mut router = MultiServiceRouter::new();
        // Signatures are verified by the emulator, never by a service; this suite is about
        // behaviour, so it signs with a fixed scope and verifies nothing.
        router.set_request_authentication(false);
        router.register_service(
            service_com_amazonaws_personalize_amazonpersonalize::EmulatedService::new(Arc::clone(
                &engine,
            )),
        );
        router.register_service(service_com_amazonaws_s3_amazons3::EmulatedService::new(
            Arc::clone(&engine),
        ));
        router.register_service(
            service_com_amazonaws_iam_awsidentitymanagementv20100508::EmulatedService::new(
                Arc::clone(&engine),
            ),
        );
        Self { router }
    }

    /// The in-process transport every emulated service reaches another through, which is the
    /// seam the handler asks IAM and Amazon S3 over.
    fn callback(&self) -> EmbeddedEmulator {
        EmbeddedEmulator::from_router(self.router.clone())
    }

    /// One control-plane call (`AmazonPersonalize.<Operation>` on `POST /`).
    async fn call(&self, operation: &str, body: Value) -> (u16, Value) {
        let request = ::http::Request::builder()
            .method("POST")
            .uri("/")
            .header("host", format!("personalize.{REGION}.amazonaws.com"))
            .header("content-type", "application/x-amz-json-1.1")
            .header("x-amz-target", format!("AmazonPersonalize.{operation}"))
            .header(
                "authorization",
                format!(
                    "AWS4-HMAC-SHA256 Credential=AKIDEMULATOR/20260101/{REGION}\
                     /personalize/aws4_request, SignedHeaders=host, Signature=0"
                ),
            )
            .body(::bytes::Bytes::from(
                serde_json::to_vec(&body).expect("the request body serializes"),
            ))
            .expect("a well-formed request");
        let response = self.router.dispatch(request).await;
        let status = response.status().as_u16();
        let payload = response.into_body();
        let parsed = if payload.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&payload).unwrap_or(Value::Null)
        };
        (status, parsed)
    }

    /// Create the dataset group a metric attribution reports on, and answer its ARN.
    async fn given_dataset_group(&self, name: &str) -> String {
        let (status, body) = self.call("CreateDatasetGroup", json!({ "name": name })).await;
        assert_eq!(
            status, 200,
            "CreateDatasetGroup {name}: expected 200, got {status} {body:?}"
        );
        body["datasetGroupArn"]
            .as_str()
            .unwrap_or_else(|| panic!("CreateDatasetGroup {name} answered no ARN: {body:?}"))
            .to_string()
    }

    /// Create [`BUCKET`] and put on it the bucket policy AWS documents for giving Amazon
    /// Personalize access to a bucket: the write of its objects and the listing of the bucket,
    /// for the service principal.
    async fn given_bucket(&self) {
        let s3 = service_common::s3_client::s3_client(&self.callback(), REGION);
        s3.create_bucket()
            .bucket(BUCKET)
            .send()
            .await
            .expect("the object store takes the bucket");
        let document = json!({
            "Version": "2012-10-17",
            "Statement": [{
                "Effect": "Allow",
                "Principal": { "Service": PERSONALIZE },
                "Action": [WRITE_ACTION, LIST_ACTION],
                "Resource": [format!("arn:aws:s3:::{BUCKET}"), ANY_OBJECT],
            }],
        })
        .to_string();
        s3.put_bucket_policy()
            .bucket(BUCKET)
            .policy(document)
            .send()
            .await
            .expect("the object store takes the bucket policy");
    }

    /// Create one IAM role trusting Amazon Personalize and allowing the write of every object of
    /// [`BUCKET`], and answer the ARN IAM persisted for it.
    async fn given_role(&self, name: &str) -> String {
        let iam = service_common::iam_client::iam_client_through(&self.callback(), REGION);
        let trust = json!({
            "Version": "2012-10-17",
            "Statement": [{
                "Effect": "Allow",
                "Principal": { "Service": PERSONALIZE },
                "Action": "sts:AssumeRole",
            }],
        })
        .to_string();
        let created = iam
            .create_role()
            .role_name(name)
            .assume_role_policy_document(trust)
            .send()
            .await
            .expect("IAM takes the role");
        let grant = json!({
            "Version": "2012-10-17",
            "Statement": [{
                "Effect": "Allow",
                "Action": [WRITE_ACTION, LIST_ACTION],
                "Resource": [format!("arn:aws:s3:::{BUCKET}"), ANY_OBJECT],
            }],
        })
        .to_string();
        iam.put_role_policy()
            .role_name(name)
            .policy_name("write-reports")
            .policy_document(grant)
            .send()
            .await
            .expect("IAM takes the role policy");
        created
            .role()
            .map(|role| role.arn().to_string())
            .expect("IAM answers the role it created")
    }
}

/// One metric a `CreateMetricAttribution` reports on: the model's own example expression
/// (`smithy_query(query="doc", shape="MetricAttribute", member="expression")`).
fn metrics() -> Value {
    json!([{
        "eventType": "Purchase",
        "metricName": "revenue",
        "expression": "SUM(Items.PRICE)",
    }])
}

/// The `__type` discriminator an error body carries, or `""`.
fn error_code(body: &Value) -> &str {
    body.get("__type").and_then(Value::as_str).unwrap_or("")
}

/// The `message` an error body carries, or `""`.
fn error_message(body: &Value) -> &str {
    body.get("message")
        .or_else(|| body.get("Message"))
        .and_then(Value::as_str)
        .unwrap_or("")
}

/// RULE: a create that was served persists the attribution, and `DescribeMetricAttribution`
/// reports back what it was created with — its name, its dataset group, the output configuration
/// exactly as the request spelled it, and the status the clock owes it — while an ARN this
/// service holds no attribution for is answered as a missing resource.
///
/// The rows vary the form of the destination path (a folder, a folder written without the
/// delimiter, a deep folder, the bucket root), so the round trip is asserted over the forms
/// `S3DataConfig$path` admits for a place rather than over one of them.
#[tokio::test]
async fn a_created_attribution_is_read_back_as_it_was_created() {
    for (ordinal, folder) in ["metrics/", "metrics", "deep/path/under/it/", ""]
        .into_iter()
        .enumerate()
    {
        let case = format!("path {folder:?}");
        let emulator = Emulator::new();
        let group = emulator.given_dataset_group("roundtrip-group").await;
        emulator.given_bucket().await;
        let role = emulator
            .given_role(&format!("RoundTripRole{ordinal}"))
            .await;

        let name = format!("roundtrip-{ordinal}");
        let output = json!({
            "s3DataDestination": { "path": format!("s3://{BUCKET}/{folder}") },
            "roleArn": role,
        });
        let (status, body) = emulator
            .call(
                "CreateMetricAttribution",
                json!({
                    "name": name,
                    "datasetGroupArn": group,
                    "metrics": metrics(),
                    "metricsOutputConfig": output,
                }),
            )
            .await;
        assert_eq!(
            status, 200,
            "case {case:?}: expected the create to be served, got {status} {body:?}"
        );
        let arn = body["metricAttributionArn"]
            .as_str()
            .unwrap_or_else(|| panic!("case {case:?}: expected an ARN, got {body:?}"))
            .to_string();

        let (read, answered) = emulator
            .call(
                "DescribeMetricAttribution",
                json!({ "metricAttributionArn": arn }),
            )
            .await;
        assert_eq!(
            read, 200,
            "case {case:?}: expected the attribution to be read back, got {read} {answered:?}"
        );
        let reported = &answered["metricAttribution"];
        assert_eq!(
            reported["name"].as_str(),
            Some(name.as_str()),
            "case {case:?}: expected the name {name:?}, got {reported:?}"
        );
        assert_eq!(
            reported["metricAttributionArn"].as_str(),
            Some(arn.as_str()),
            "case {case:?}: expected the ARN {arn:?}, got {reported:?}"
        );
        assert_eq!(
            reported["datasetGroupArn"].as_str(),
            Some(group.as_str()),
            "case {case:?}: expected the dataset group {group:?}, got {reported:?}"
        );
        assert_eq!(
            reported["metricsOutputConfig"], output,
            "case {case:?}: expected the configuration {output:?}, got {reported:?}"
        );
        assert_eq!(
            reported["status"].as_str(),
            Some(STATUS_ACTIVE),
            "case {case:?}: expected the terminal status, got {reported:?}"
        );
        assert!(
            reported["creationDateTime"].is_number() && reported["lastUpdatedDateTime"].is_number(),
            "case {case:?}: expected both timestamps to be reported, got {reported:?}"
        );

        // An ARN this service holds no attribution for resolves to nothing, so a create that
        // was refused leaves nothing a read can find either.
        let absent = format!("{arn}-absent");
        let (missing, refusal) = emulator
            .call(
                "DescribeMetricAttribution",
                json!({ "metricAttributionArn": absent }),
            )
            .await;
        assert_eq!(
            missing, CLIENT_ERROR_STATUS,
            "case {case:?}: expected an unknown ARN to be refused, got {missing} {refusal:?}"
        );
        assert_eq!(
            error_code(&refusal),
            "ResourceNotFoundException",
            "case {case:?}: expected ResourceNotFoundException, got {refusal:?}"
        );
        assert_eq!(
            error_message(&refusal),
            format!("Resource Arn {absent} does not exist."),
            "case {case:?}: expected the Arn-generic not-found sentence, got {refusal:?}"
        );
    }
}

/// RULE: a listing reports the attributions this store holds, narrowed to one dataset group's
/// when the request names one, and pages through them a `maxResults` at a time; a `nextToken`
/// the operation did not issue is refused rather than read as "from the start".
#[tokio::test]
async fn a_listing_reports_the_attributions_of_the_group_it_names() {
    let emulator = Emulator::new();
    let first = emulator.given_dataset_group("listed-group").await;
    let second = emulator.given_dataset_group("other-group").await;
    emulator.given_bucket().await;
    let role = emulator.given_role("ListingRole").await;

    let mut created: Vec<String> = Vec::new();
    for (ordinal, group) in [&first, &first, &first, &second].into_iter().enumerate() {
        let name = format!("listed-{ordinal}");
        let (status, body) = emulator
            .call(
                "CreateMetricAttribution",
                json!({
                    "name": name,
                    "datasetGroupArn": group,
                    "metrics": metrics(),
                    "metricsOutputConfig": {
                        "s3DataDestination": { "path": format!("s3://{BUCKET}/{FOLDER}") },
                        "roleArn": role,
                    },
                }),
            )
            .await;
        assert_eq!(
            status, 200,
            "case {name:?}: expected the create to be served, got {status} {body:?}"
        );
        if group == &first {
            created.push(
                body["metricAttributionArn"]
                    .as_str()
                    .expect("the create answers an ARN")
                    .to_string(),
            );
        }
    }
    created.sort();

    // Every page the listing of one group serves, walked to the end: the token a page carries
    // resumes after its last entry, and the final page carries none.
    let mut walked: Vec<String> = Vec::new();
    let mut next: Option<String> = None;
    let mut pages = 0;
    loop {
        let mut request = json!({ "datasetGroupArn": first, "maxResults": 1 });
        if let Some(token) = next.as_deref() {
            request["nextToken"] = json!(token);
        }
        let (status, body) = emulator.call("ListMetricAttributions", request).await;
        assert_eq!(
            status, 200,
            "expected the listing to answer 200, got {status} {body:?}"
        );
        let page = body["metricAttributions"]
            .as_array()
            .expect("the listing answers a list")
            .clone();
        assert!(
            page.len() <= 1,
            "expected at most the page size asked for, got {page:?}"
        );
        for entry in &page {
            assert_eq!(
                entry["status"].as_str(),
                Some(STATUS_ACTIVE),
                "expected each summary to carry the status the clock owes it, got {entry:?}"
            );
            walked.push(
                entry["metricAttributionArn"]
                    .as_str()
                    .unwrap_or_default()
                    .to_string(),
            );
        }
        pages += 1;
        assert!(
            pages <= created.len() + 1,
            "expected the walk to terminate, got {pages} page(s) for {} attribution(s)",
            created.len()
        );
        match body["nextToken"].as_str() {
            Some(token) => next = Some(token.to_string()),
            None => break,
        }
    }
    assert_eq!(
        walked, created,
        "expected the listing of one group to report exactly its own attributions"
    );

    let (status, body) = emulator
        .call(
            "ListMetricAttributions",
            json!({ "nextToken": "not-a-token" }),
        )
        .await;
    assert_eq!(
        status, CLIENT_ERROR_STATUS,
        "expected an unreadable token to be refused, got {status} {body:?}"
    );
    assert_eq!(
        error_code(&body),
        "InvalidNextTokenException",
        "expected InvalidNextTokenException, got {body:?}"
    );
}

/// RULE: every metric's expression is judged before anything the request names is resolved, so
/// an expression no report could be computed from is refused with `InvalidInputException` and
/// persists nothing.
///
/// The rows span the ways an expression fails the rule — a function that is not one of the two
/// available, a `SUM()` of a column reserved for a record's own members, a `SUM()` of a dataset
/// type that is not summable, and a parameter given to the function that takes none — beside the
/// model's own accepted example and a column the issue did not cite.
#[tokio::test]
async fn an_expression_no_report_can_be_computed_from_is_refused() {
    let emulator = Emulator::new();
    let group = emulator.given_dataset_group("expression-group").await;
    emulator.given_bucket().await;
    let role = emulator.given_role("ExpressionRole").await;

    for (ordinal, (expression, accepted)) in [
        ("SUM(Items.PRICE)", true),
        ("SAMPLECOUNT()", true),
        ("SUM(Interactions.EVENT_VALUE)", true),
        ("AVG(Items.PRICE)", false),
        ("SUM(Interactions.TIMESTAMP)", false),
        ("SUM(Interactions.USER_ID)", false),
        ("SUM(Users.AGE)", false),
        ("SAMPLECOUNT(Items.PRICE)", false),
    ]
    .into_iter()
    .enumerate()
    {
        let name = format!("expression-{ordinal}");
        let (status, body) = emulator
            .call(
                "CreateMetricAttribution",
                json!({
                    "name": name,
                    "datasetGroupArn": group,
                    "metrics": [{
                        "eventType": "Purchase",
                        "metricName": "measured",
                        "expression": expression,
                    }],
                    "metricsOutputConfig": {
                        "s3DataDestination": { "path": format!("s3://{BUCKET}/{FOLDER}") },
                        "roleArn": role,
                    },
                }),
            )
            .await;
        if accepted {
            assert_eq!(
                status, 200,
                "case {expression:?}: expected the create to be served, got {status} {body:?}"
            );
            continue;
        }
        assert_eq!(
            status, CLIENT_ERROR_STATUS,
            "case {expression:?}: expected the create to be refused, got {status} {body:?}"
        );
        assert_eq!(
            error_code(&body),
            "InvalidInputException",
            "case {expression:?}: expected InvalidInputException, got {body:?}"
        );
        assert!(
            !error_message(&body).is_empty(),
            "case {expression:?}: expected a refusal message, got {body:?}"
        );
        // Nothing is persisted by a refused create: the listing of the group reports only the
        // attributions whose creates were served.
        let (listed, enumerated) = emulator
            .call(
                "ListMetricAttributions",
                json!({ "datasetGroupArn": group }),
            )
            .await;
        assert_eq!(
            listed, 200,
            "case {expression:?}: expected the listing to answer 200, got {listed} {enumerated:?}"
        );
        assert!(
            !enumerated["metricAttributions"]
                .as_array()
                .expect("the listing answers a list")
                .iter()
                .any(|entry| entry["name"].as_str() == Some(name.as_str())),
            "case {expression:?}: expected the refused attribution to be absent, got \
             {enumerated:?}"
        );
    }
}

/// The page sizes `ListMetricAttributions` admits, as one table: no `maxResults` at all,
/// each published bound of the member's range, and a size between them.
///
/// Source: `smithy_query(query="operation", operation="ListMetricAttributions")` —
/// `maxResults` targets `MaxResults`, `@range` 1..100.
const ADMITTED_PAGE_SIZES: &[Option<usize>] = &[None, Some(1), Some(2), Some(100)];

/// The page sizes one past each published bound of that range, which no listing serves.
const REFUSED_PAGE_SIZES: &[i64] = &[0, 101];

/// The error code an input outside a modelled constraint is refused with, on the envelope's
/// `__type` (the rule `tests/all/refusal_wording/pattern_constraint_wording.rs` states).
const VALIDATION_EXCEPTION: &str = "ValidationException";

/// A ceiling on how many pages one walk may take before the test calls the cursor stuck. Far
/// above the number any case of this suite needs, so it bounds a non-terminating loop and
/// nothing else.
const MAX_PAGES: usize = 64;

/// Create one metric attribution of `group` writing its reports through `role`, and answer the
/// ARN the create minted.
async fn given_attribution(
    emulator: &Emulator,
    name: &str,
    group: &str,
    role: &str,
    case: &str,
) -> String {
    let (status, body) = emulator
        .call(
            "CreateMetricAttribution",
            json!({
                "name": name,
                "datasetGroupArn": group,
                "metrics": metrics(),
                "metricsOutputConfig": {
                    "s3DataDestination": { "path": format!("s3://{BUCKET}/{FOLDER}") },
                    "roleArn": role,
                },
            }),
        )
        .await;
    assert_eq!(
        status, 200,
        "case {case:?}: expected the create of {name:?} to be served, got {status} {body:?}"
    );
    body["metricAttributionArn"]
        .as_str()
        .unwrap_or_else(|| {
            panic!("case {case:?}: expected the create of {name:?} to answer an ARN, got {body:?}")
        })
        .to_string()
}

/// Walk every page of one listing to the end, answering the ARNs it reported in the order it
/// reported them.
///
/// Each page is checked against what the request asked for — a served status, a list, and no
/// more entries than the page size — so a walk that reports the right set the wrong way still
/// fails.
async fn walk_listing(
    emulator: &Emulator,
    dataset_group_arn: Option<&str>,
    max_results: Option<usize>,
    case: &str,
) -> Vec<String> {
    let mut reported: Vec<String> = Vec::new();
    let mut next: Option<String> = None;
    let mut pages = 0;
    loop {
        let mut request = Map::new();
        if let Some(group) = dataset_group_arn {
            request.insert("datasetGroupArn".to_string(), json!(group));
        }
        if let Some(size) = max_results {
            request.insert("maxResults".to_string(), json!(size));
        }
        if let Some(token) = next.as_deref() {
            request.insert("nextToken".to_string(), json!(token));
        }
        let (status, body) = emulator
            .call("ListMetricAttributions", Value::Object(request))
            .await;
        assert_eq!(
            status, 200,
            "case {case:?}: expected the listing to answer 200, got {status} {body:?}"
        );
        let page = body["metricAttributions"]
            .as_array()
            .unwrap_or_else(|| panic!("case {case:?}: expected a list, got {body:?}"))
            .clone();
        if let Some(size) = max_results {
            assert!(
                page.len() <= size,
                "case {case:?}: expected at most {size} entries in a page, got {}",
                page.len()
            );
        }
        for entry in &page {
            assert_eq!(
                entry["status"].as_str(),
                Some(STATUS_ACTIVE),
                "case {case:?}: expected each summary to carry the status the clock owes it, got \
                 {entry:?}"
            );
            reported.push(
                entry["metricAttributionArn"]
                    .as_str()
                    .unwrap_or_else(|| {
                        panic!("case {case:?}: expected a summary ARN, got {entry:?}")
                    })
                    .to_string(),
            );
        }
        pages += 1;
        assert!(
            pages <= MAX_PAGES,
            "case {case:?}: expected the walk to terminate, got {pages} page(s)"
        );
        match body["nextToken"].as_str() {
            Some(token) => next = Some(token.to_string()),
            None => break,
        }
    }
    reported
}

/// RULE: a listing reports the metric attributions this store holds — every one of them when
/// the request names no dataset group, and only that group's when it names one — so a group
/// this account holds no attribution for is reported as an empty listing rather than refused.
///
/// The rows vary what the request narrows by: nothing at all, each of two groups that hold
/// attributions, and a group that holds none.
#[tokio::test]
async fn a_listing_reports_every_attribution_it_is_not_narrowed_away_from() {
    let emulator = Emulator::new();
    let case = "attributions spread over three dataset groups";
    let first = emulator.given_dataset_group("narrowed-first").await;
    let second = emulator.given_dataset_group("narrowed-second").await;
    let empty = emulator.given_dataset_group("narrowed-empty").await;
    emulator.given_bucket().await;
    let role = emulator.given_role("NarrowedRole").await;

    let mut of_first = Vec::new();
    for ordinal in 0..2 {
        of_first.push(
            given_attribution(
                &emulator,
                &format!("narrowed-first-{ordinal}"),
                &first,
                &role,
                case,
            )
            .await,
        );
    }
    let of_second =
        vec![given_attribution(&emulator, "narrowed-second-0", &second, &role, case).await];
    let mut everything: Vec<String> = of_first.iter().chain(of_second.iter()).cloned().collect();
    of_first.sort();
    everything.sort();

    // Narrowed by nothing: every attribution this store holds, whichever group it reports on.
    let listed = walk_listing(&emulator, None, None, case).await;
    assert_eq!(
        listed, everything,
        "case {case:?}: expected a listing naming no group to report every attribution"
    );

    for (group, expected) in [(&first, &of_first), (&second, &of_second)] {
        let listed = walk_listing(&emulator, Some(group), None, case).await;
        assert_eq!(
            &listed, expected,
            "case {case:?}: expected the listing of {group:?} to report exactly its own \
             attributions"
        );
    }

    // A group this account holds no attribution for: this operation models no missing-resource
    // error, so the listing is served and reports nothing.
    let (status, body) = emulator
        .call(
            "ListMetricAttributions",
            json!({ "datasetGroupArn": empty }),
        )
        .await;
    assert_eq!(
        status, 200,
        "case {case:?}: expected a group holding nothing to be served, got {status} {body:?}"
    );
    assert_eq!(
        body["metricAttributions"].as_array().map(Vec::len),
        Some(0),
        "case {case:?}: expected an empty listing for a group holding nothing, got {body:?}"
    );
    assert!(
        body["nextToken"].is_null(),
        "case {case:?}: expected no cursor beyond an empty listing, got {body:?}"
    );
}

/// RULE: a listing serves one page of at most `maxResults` attributions and a cursor that
/// resumes after its last entry, so every page size the member's range admits walks the same
/// attributions in the same order, and the last page of a walk carries no cursor; a size
/// outside that range is refused and serves no page at all.
#[tokio::test]
async fn every_page_size_the_range_admits_walks_the_same_attributions() {
    let emulator = Emulator::new();
    let case = "one group holding more attributions than the smallest page";
    let group = emulator.given_dataset_group("paged-group").await;
    emulator.given_bucket().await;
    let role = emulator.given_role("PagedRole").await;

    let mut created = Vec::new();
    for ordinal in 0..3 {
        created.push(
            given_attribution(&emulator, &format!("paged-{ordinal}"), &group, &role, case).await,
        );
    }
    created.sort();

    for size in ADMITTED_PAGE_SIZES {
        let walked = walk_listing(&emulator, Some(&group), *size, case).await;
        assert_eq!(
            walked, created,
            "case {case:?}: expected maxResults {size:?} to walk every attribution in ARN order"
        );
    }

    for size in REFUSED_PAGE_SIZES {
        let (status, body) = emulator
            .call(
                "ListMetricAttributions",
                json!({ "datasetGroupArn": group, "maxResults": size }),
            )
            .await;
        assert_eq!(
            status, CLIENT_ERROR_STATUS,
            "case maxResults {size}: expected a size outside the modelled range to be refused, \
             got {status} {body:?}"
        );
        assert!(
            error_code(&body).contains(VALIDATION_EXCEPTION),
            "case maxResults {size}: expected {VALIDATION_EXCEPTION}, got {body:?}"
        );
        assert!(
            body["metricAttributions"].is_null(),
            "case maxResults {size}: expected a refusal to serve no page, got {body:?}"
        );
    }
}
