// SPDX-License-Identifier: CC0-1.0

//! An OpsCenter write reaches an EventBridge rule's Amazon SQS target, describing the OpsItem
//! it changed.
//!
//! The RULE pinned here: **every member of an OpsItem event's `detail` is READ OFF the stored
//! OpsItem, so each is the value the single-OpsItem read reports for it — the id, the title,
//! the description, the source, the status, the TYPE the item is of (the default type for a
//! create that named none), the ARN of the principal that created it and the instant it was
//! created — and an OpsItem a write opened or edited is published once onto the account's
//! DEFAULT EventBridge bus under `source` `aws.ssm` with the `detail-type` of that change,
//! naming the OpsItem's own ARN in `resources`. WHICH change it is decides what the detail
//! states beside those: a CREATE reports the item as it was opened, including the priority,
//! severity and category it carries one of, while an EDIT names who last changed the item and
//! when (`modified-by` / `modified-time`) and states none of those optional attributes.
//! EventBridge routes the envelope by its
//! CONTENT, so a rule whose `EventPattern` filters on one of those detail members — the type,
//! to separate issues from change requests and insights, or the creator, to route the items
//! one principal raised — matches exactly the writes whose stored OpsItem carries that
//! value.**
//!
//! Source for the envelope: the OpsCenter EventBridge events, which the Systems Manager
//! Smithy model does not describe (`smithy_query(query="operation",
//! operation="CreateOpsItem")` models only the synchronous response). So every asserted
//! `detail` member is asserted against what the SAME OpsItem's own control-plane surface
//! reports for it — the `OpsItemType`, `CreatedBy`, `CreatedTime`, `Status`, `Title` and
//! `Description` `GetOpsItem` answers with, and the `OpsItemArn` the create returned — never
//! against a value this suite put there alone.
//!
//! Three crates have to agree for the rule to hold — Systems Manager publishes the write,
//! EventBridge matches the envelope against each installed pattern and hands it over, and
//! Amazon SQS holds what was handed to it — so the suite lives here rather than in any one of
//! them.
//!
//! The rows differ along exactly what the rule generalises over: WHICH type the OpsItem is of,
//! over the whole published catalog (`smithy_query(query="doc", shape="OpsItem",
//! member="OpsItemType")`: `/aws/issue`, `/aws/changerequest`, `/aws/insight`), including the
//! create that names NO type and so takes the default; and whether the item carries the
//! optional attributes a client triages by (priority, category, severity), which are stated in
//! the detail only where the item carries them. Beside the table are the cases a single row
//! cannot carry: which installed `EventPattern` a create is owed, read on a type-scoped and a
//! creator-scoped rule at once, and the EDIT of an OpsItem, whose event describes the same
//! stored item — held, over a table of its own, to the members an update's detail states
//! whatever the edited item carries.

use std::sync::Arc;
use std::time::{Duration, Instant};

use aws_smithy_types::date_time::Format;
use aws_smithy_types::DateTime;
use bytes::Bytes;
use serde_json::{json, Value};
use smithy_server_runtime::MultiServiceRouter;

/// The Region every request below is signed for.
const REGION: &str = "us-east-1";

/// The `source` and the two `detail-type`s OpsCenter publishes a write under, spelled out here
/// rather than imported from the service crate, so a wrong constant in the implementation
/// cannot make this suite pass.
const EVENT_SOURCE: &str = "aws.ssm";
const OPS_ITEM_CREATE: &str = "OpsItem Create";
const OPS_ITEM_UPDATE: &str = "OpsItem Update";

/// The type of "default OpsItems created by OpsCenter", which is what an OpsItem created
/// without an `OpsItemType` is of (`smithy_query(query="doc", shape="OpsItem",
/// member="OpsItemType")`).
const DEFAULT_OPS_ITEM_TYPE: &str = "/aws/issue";

/// The `Source` every create below carries: "the origin of the OpsItem", which may name
/// neither aws, amazon nor amzn.
const OPS_ITEM_SOURCE: &str = "storage-monitor";

/// How long a poll loop looks for an envelope before failing the case.
///
/// Generous on purpose: the loop waits for the ENVELOPE, looked for again until it is there,
/// and this deadline only bounds one that is never published at all — so a loaded or a slow
/// host still sees one that is.
const POLL_DEADLINE: Duration = Duration::from_secs(60);

/// Systems Manager, EventBridge and Amazon SQS over ONE engine, as `core/router/src/lib.rs`
/// mounts them: the publication reaches EventBridge through the in-process callback, and a
/// rule on that bus delivers to the queue this suite reads.
fn build_router() -> MultiServiceRouter {
    let engine: Arc<engine::InMemoryEngine> = Arc::new(engine::InMemoryEngine::new());
    let mut router = MultiServiceRouter::new();
    // Nothing here signs: the `Authorization` header carries only the credential scope,
    // which is where a service reads the Region from.
    router.set_request_authentication(false);
    router.register_service(service_com_amazonaws_ssm_amazonssm::EmulatedService::new(
        Arc::clone(&engine),
    ));
    router.register_service(
        service_com_amazonaws_eventbridge_awsevents::EmulatedService::new(Arc::clone(&engine)),
    );
    router.register_service(service_com_amazonaws_sqs_amazonsqs::EmulatedService::new(
        engine,
    ));
    router
}

/// A SigV4 `Authorization` header whose credential scope names `signing_name`.
fn authorization(signing_name: &str) -> String {
    format!(
        "AWS4-HMAC-SHA256 Credential=AKIAIOSFODNN7EXAMPLE/20260101/{REGION}/{signing_name}/\
         aws4_request, SignedHeaders=host;x-amz-target, Signature=0000"
    )
}

/// One JSON-protocol call at `signing_name`'s endpoint, as its status and parsed body
/// (`Value::Null` for an empty or unparseable body).
async fn call(
    router: &MultiServiceRouter,
    signing_name: &str,
    content_type: &str,
    target: &str,
    body: &Value,
) -> (u16, Value) {
    let request = http::Request::builder()
        .method("POST")
        .uri("/")
        .header("host", format!("{signing_name}.{REGION}.amazonaws.com"))
        .header("content-type", content_type)
        .header("x-amz-target", target)
        .header("authorization", authorization(signing_name))
        .body(Bytes::from(body.to_string()))
        .expect("a well-formed test request");
    let response = router.dispatch(request).await;
    let status = response.status().as_u16();
    let parsed = if response.body().is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(response.body()).unwrap_or(Value::Null)
    };
    (status, parsed)
}

/// One Systems Manager call (`awsJson1_1`, `AmazonSSM.<Operation>`), which must answer 200.
async fn ssm(router: &MultiServiceRouter, case: &str, operation: &str, body: &Value) -> Value {
    let (status, parsed) = call(
        router,
        "ssm",
        "application/x-amz-json-1.1",
        &format!("AmazonSSM.{operation}"),
        body,
    )
    .await;
    assert_eq!(
        status, 200,
        "case {case:?}: expected HTTP 200 from Systems Manager {operation}, got {status} with \
         {parsed}"
    );
    parsed
}

/// One EventBridge call (`awsJson1_1`, `AWSEvents.<Operation>`), which must answer 200.
async fn events(router: &MultiServiceRouter, case: &str, operation: &str, body: &Value) -> Value {
    let (status, parsed) = call(
        router,
        "events",
        "application/x-amz-json-1.1",
        &format!("AWSEvents.{operation}"),
        body,
    )
    .await;
    assert_eq!(
        status, 200,
        "case {case:?}: expected HTTP 200 from EventBridge {operation}, got {status} with \
         {parsed}"
    );
    parsed
}

/// One Amazon SQS call (`awsJson1_0`, `AmazonSQS.<Operation>`), which must answer 200.
async fn sqs(router: &MultiServiceRouter, case: &str, operation: &str, body: &Value) -> Value {
    let (status, parsed) = call(
        router,
        "sqs",
        "application/x-amz-json-1.0",
        &format!("AmazonSQS.{operation}"),
        body,
    )
    .await;
    assert_eq!(
        status, 200,
        "case {case:?}: expected HTTP 200 from SQS {operation}, got {status} with {parsed}"
    );
    parsed
}

/// A queue called `name`, carrying the grant a rule's target needs — EventBridge makes the
/// target's `sqs:SendMessage` as its own service principal and relies on the queue's resource
/// policy for it, so a queue that has granted it nothing receives nothing. Answers the queue's
/// url and the ARN a rule names it by.
async fn given_queue(router: &MultiServiceRouter, case: &str, name: &str) -> (String, String) {
    let created = sqs(router, case, "CreateQueue", &json!({ "QueueName": name })).await;
    let url = created["QueueUrl"]
        .as_str()
        .unwrap_or_else(|| panic!("case {case:?}: expected a QueueUrl in {created}"))
        .to_string();
    let attributes = sqs(
        router,
        case,
        "GetQueueAttributes",
        &json!({ "QueueUrl": url, "AttributeNames": ["QueueArn"] }),
    )
    .await;
    let arn = attributes["Attributes"]["QueueArn"]
        .as_str()
        .unwrap_or_else(|| panic!("case {case:?}: expected a QueueArn in {attributes}"))
        .to_string();
    let policy = json!({
        "Version": "2012-10-17",
        "Statement": [{
            "Effect": "Allow",
            "Principal": { "Service": "events.amazonaws.com" },
            "Action": "sqs:SendMessage",
            "Resource": &arn,
        }],
    })
    .to_string();
    sqs(
        router,
        case,
        "SetQueueAttributes",
        &json!({ "QueueUrl": url, "Attributes": { "Policy": policy } }),
    )
    .await;
    (url, arn)
}

/// A queue behind an ENABLED rule called `name` whose `EventPattern` is `pattern`, as the url
/// a case reads the envelopes it was handed through.
async fn given_rule_queue(
    router: &MultiServiceRouter,
    case: &str,
    name: &str,
    pattern: &Value,
) -> String {
    let (url, arn) = given_queue(router, case, name).await;
    events(
        router,
        case,
        "PutRule",
        &json!({ "Name": name, "State": "ENABLED", "EventPattern": pattern.to_string() }),
    )
    .await;
    events(
        router,
        case,
        "PutTargets",
        &json!({
            "Rule": name,
            "Targets": [{ "Id": format!("{name}-target"), "Arn": arn }],
        }),
    )
    .await;
    url
}

/// Every envelope waiting on the queue at `url`, oldest first.
///
/// Drained in several receives because one `ReceiveMessage` answers at most ten messages and a
/// received message is invisible afterwards, so the loop sees each message once.
async fn drain(router: &MultiServiceRouter, case: &str, url: &str) -> Vec<Value> {
    /// How many `ReceiveMessage` calls one drain makes at most.
    const MAX_RECEIVES: usize = 4;
    let mut envelopes = Vec::new();
    for _ in 0..MAX_RECEIVES {
        let received = sqs(
            router,
            case,
            "ReceiveMessage",
            &json!({ "QueueUrl": url, "MaxNumberOfMessages": 10 }),
        )
        .await;
        let messages = received["Messages"].as_array().cloned().unwrap_or_default();
        if messages.is_empty() {
            break;
        }
        for message in messages {
            let raw = message["Body"].as_str().unwrap_or_default();
            envelopes.push(serde_json::from_str::<Value>(raw).unwrap_or(Value::Null));
        }
    }
    envelopes
}

/// Poll the queue at `url` until it has handed over at least `wanted` envelopes, or until
/// [`POLL_DEADLINE`] passes.
///
/// The case waits for the ENVELOPES rather than for a span: one not delivered yet is looked for
/// again, and one that is never delivered fails the case at the deadline rather than hanging it.
/// A drain takes what it reports off the queue, so what each attempt collects is kept.
async fn delivered_at_least(
    router: &MultiServiceRouter,
    case: &str,
    url: &str,
    wanted: usize,
) -> Vec<Value> {
    let deadline = Instant::now() + POLL_DEADLINE;
    let mut envelopes = Vec::new();
    loop {
        envelopes.extend(drain(router, case, url).await);
        if envelopes.len() >= wanted {
            return envelopes;
        }
        assert!(
            Instant::now() < deadline,
            "case {case:?}: expected at least {wanted} envelope(s) on {url:?} within \
             {POLL_DEADLINE:?}, got {envelopes:?}"
        );
        // Hand the runtime back, so anything the emulator is doing beside this task makes
        // progress between attempts rather than only when this one happens to block.
        ::tokio::task::yield_now().await;
    }
}

/// The OpsItem one create minted: the id and ARN it answered, and the OpsItem its own read
/// reports.
struct Opened {
    ops_item_id: String,
    ops_item_arn: String,
    read: Value,
}

/// Open one OpsItem and read it back, so every expectation below is the stored OpsItem's own.
async fn given_ops_item(router: &MultiServiceRouter, case: &str, request: &Value) -> Opened {
    let created = ssm(router, case, "CreateOpsItem", request).await;
    let ops_item_id = created["OpsItemId"]
        .as_str()
        .unwrap_or_else(|| panic!("case {case:?}: expected an OpsItemId in {created}"))
        .to_string();
    let ops_item_arn = created["OpsItemArn"]
        .as_str()
        .unwrap_or_else(|| panic!("case {case:?}: expected an OpsItemArn in {created}"))
        .to_string();
    let read = ssm(
        router,
        case,
        "GetOpsItem",
        &json!({ "OpsItemId": ops_item_id }),
    )
    .await;
    Opened {
        ops_item_id,
        ops_item_arn,
        read: read["OpsItem"].clone(),
    }
}

/// The envelope among `seen` whose detail names `ops_item_id` and which is of `detail_type`.
fn envelope_of<'a>(
    case: &str,
    seen: &'a [Value],
    detail_type: &str,
    ops_item_id: &str,
) -> &'a Value {
    let found: Vec<&Value> = seen
        .iter()
        .filter(|envelope| {
            envelope["detail-type"] == json!(detail_type)
                && envelope["detail"]["ops-item-id"] == json!(ops_item_id)
        })
        .collect();
    assert_eq!(
        found.len(),
        1,
        "case {case:?}: expected exactly one {detail_type:?} envelope for {ops_item_id:?}, got \
         {seen:?}"
    );
    found[0]
}

/// The detail members EVERY OpsItem event states, paired with what the single-OpsItem read
/// reports for each — the one place those pairings are written.
fn described_members(opened: &Opened) -> Vec<(&'static str, Value)> {
    let read = &opened.read;
    vec![
        ("ops-item-id", json!(opened.ops_item_id)),
        ("title", read["Title"].clone()),
        ("description", read["Description"].clone()),
        ("source", read["Source"].clone()),
        ("ops-item-type", read["OpsItemType"].clone()),
        ("status", read["Status"].clone()),
        ("created-by", read["CreatedBy"].clone()),
    ]
}

/// Hold the detail of `envelope` to each of `members`, which must carry a value.
fn assert_members(case: &str, envelope: &Value, members: &[(&'static str, Value)]) {
    for (member, reported) in members {
        assert_eq!(
            &envelope["detail"][member],
            reported,
            "case {case:?}: expected detail.{member} to be what the read reports ({reported}), \
             got {envelope}"
        );
        assert!(
            envelope["detail"][member]
                .as_str()
                .is_some_and(|held| !held.is_empty()),
            "case {case:?}: expected detail.{member} to carry a value, got {envelope}"
        );
    }
}

/// The instant the detail states for `member`, which the read reports for `reported` as an
/// epoch instant and the detail states in ISO-8601: the same instant, to the second.
fn assert_instant(case: &str, envelope: &Value, member: &str, read: &Value, reported: &str) {
    assert_eq!(
        stated_instant(case, envelope, member),
        reported_instant(case, read, reported),
        "case {case:?}: expected detail.{member} to be the instant the read reports for \
         {reported}, got {envelope}"
    );
}

/// Hold one envelope to the whole of what the rule says it carries: the envelope OpsCenter
/// publishes, and a `detail` whose every member is what the stored OpsItem's own read reports.
fn assert_describes(case: &str, envelope: &Value, detail_type: &str, opened: &Opened) {
    assert_eq!(
        envelope["source"],
        json!(EVENT_SOURCE),
        "case {case:?}: expected the source {EVENT_SOURCE:?}, got {envelope}"
    );
    assert_eq!(
        envelope["detail-type"],
        json!(detail_type),
        "case {case:?}: expected the detail-type {detail_type:?}, got {envelope}"
    );
    assert_eq!(
        envelope["region"],
        json!(REGION),
        "case {case:?}: expected the region {REGION:?}, got {envelope}"
    );
    assert_eq!(
        envelope["resources"],
        json!([opened.ops_item_arn]),
        "case {case:?}: expected the OpsItem's own ARN in resources, got {envelope}"
    );
    let detail = &envelope["detail"];
    let read = &opened.read;
    // The members every OpsItem carries, each asserted against the single-OpsItem read.
    assert_members(case, envelope, &described_members(opened));
    // The instant the item was created.
    assert_instant(case, envelope, "created-time", read, "CreatedTime");
    // An attribute the OpsItem carries nothing for is left out rather than stated empty, the
    // way the read reports nothing for it — so a member neither of them holds reads as absent
    // on both sides.
    for (member, reported) in [
        ("priority", &read["Priority"]),
        ("category", &read["Category"]),
        ("severity", &read["Severity"]),
    ] {
        assert_eq!(
            &detail[member], reported,
            "case {case:?}: expected detail.{member} to be what the read reports ({reported}), \
             got {envelope}"
        );
    }
}

/// The members an `OpsItem Update` event's detail states, which is what tells a consumer an
/// EDIT from the create of the same item — the creation provenance and the modification
/// provenance beside the item's own attributes — spelled out here in the order
/// [`assert_update_detail`] compares them in, sorted.
const UPDATE_DETAIL_MEMBERS: [&str; 10] = [
    "created-by",
    "created-time",
    "description",
    "modified-by",
    "modified-time",
    "ops-item-id",
    "ops-item-type",
    "source",
    "status",
    "title",
];

/// The instant `member` states, which every event states in ISO-8601.
fn stated_instant(case: &str, envelope: &Value, member: &str) -> i64 {
    let stated = envelope["detail"][member]
        .as_str()
        .unwrap_or_else(|| panic!("case {case:?}: expected a detail.{member} in {envelope}"));
    DateTime::from_str(stated, Format::DateTime)
        .unwrap_or_else(|error| {
            panic!("case {case:?}: detail.{member} is an ISO-8601 instant ({error}): {stated:?}")
        })
        .secs()
}

/// The instant the single-OpsItem read reports for `member`, as an epoch second.
fn reported_instant(case: &str, read: &Value, member: &str) -> i64 {
    DateTime::from_secs_f64(
        read[member]
            .as_f64()
            .unwrap_or_else(|| panic!("case {case:?}: expected a {member} in {read}")),
    )
    .secs()
}

/// Hold an edit's envelope to what the rule says an update's detail carries: EXACTLY the
/// members of [`UPDATE_DETAIL_MEMBERS`], each the value the single-OpsItem read reports.
fn assert_update_detail(case: &str, envelope: &Value, opened: &Opened) {
    let detail = envelope["detail"]
        .as_object()
        .unwrap_or_else(|| panic!("case {case:?}: expected an object detail in {envelope}"));
    let mut stated: Vec<&str> = detail.keys().map(String::as_str).collect();
    stated.sort_unstable();
    assert_eq!(
        stated,
        UPDATE_DETAIL_MEMBERS.to_vec(),
        "case {case:?}: expected an update detail of exactly {UPDATE_DETAIL_MEMBERS:?}, got \
         {envelope}"
    );
    let read = &opened.read;
    // The members every OpsItem event states, and the principal this EDIT names beside them.
    let mut members = described_members(opened);
    members.push(("modified-by", read["LastModifiedBy"].clone()));
    assert_members(case, envelope, &members);
    // The two instants the detail states, each the instant the read reports for it, to the
    // second: when the item was created, and when this edit changed it.
    assert_instant(case, envelope, "created-time", read, "CreatedTime");
    assert_instant(case, envelope, "modified-time", read, "LastModifiedTime");
    assert!(
        stated_instant(case, envelope, "modified-time")
            >= stated_instant(case, envelope, "created-time"),
        "case {case:?}: expected the edit to be stated no earlier than the create, got {envelope}"
    );
}

/// One row of [`an_ops_item_update_event_names_who_modified_it_and_when`]: the case, the create
/// the row opens the OpsItem with, and the edit it then makes.
type EditRow = (&'static str, Value, Value);

/// RULE: an OpsItem EDIT's event names WHO last changed the item and WHEN — the `modified-by` /
/// `modified-time` pair a consumer routing or auditing edits keys on — beside the creation
/// provenance and the item's own attributes, and its detail states exactly those members
/// whatever the edited item carries.
///
/// The rows differ along what the edit CHANGES (the status, the title and description, a
/// priority the item had none of, the severity and category it already carried) and along what
/// the EDITED item carries (an item opened with every triage attribute, and one opened with
/// none), which is what the key set must not turn on.
#[tokio::test]
async fn an_ops_item_update_event_names_who_modified_it_and_when() {
    let case = "four edits of OpsItems carrying different attributes";
    let router = build_router();
    let queue = given_rule_queue(
        &router,
        case,
        "ops-item-edits",
        &json!({ "source": [EVENT_SOURCE] }),
    )
    .await;

    let rows: [EditRow; 4] = [
        (
            "an edit that moves the status of an item carrying no triage attribute",
            json!({
                "Title": "disk usage above threshold",
                "Description": "Free space on the data volume fell below ten percent.",
                "Source": OPS_ITEM_SOURCE,
            }),
            json!({ "Status": "InProgress" }),
        ),
        (
            "an edit that retitles an item carrying every triage attribute",
            json!({
                "Title": "a title the edit replaces",
                "Description": "a description the edit replaces",
                "Source": OPS_ITEM_SOURCE,
                "Priority": 3,
                "Category": "Availability",
                "Severity": "2",
            }),
            json!({
                "Title": "the title the edit left",
                "Description": "the description the edit left",
            }),
        ),
        (
            "an edit that sets a priority the item had none of",
            json!({
                "Title": "a change request to raise the priority of",
                "Description": "Replace the data volume outside business hours.",
                "Source": OPS_ITEM_SOURCE,
                "OpsItemType": "/aws/changerequest",
            }),
            json!({ "Priority": 1 }),
        ),
        (
            "an edit that changes the severity and category of an insight",
            json!({
                "Title": "an insight the edit reclassifies",
                "Description": "The same failure was seen on three nodes.",
                "Source": OPS_ITEM_SOURCE,
                "OpsItemType": "/aws/insight",
                "Priority": 5,
                "Category": "Security",
                "Severity": "4",
            }),
            json!({ "Category": "Performance", "Severity": "1" }),
        ),
    ];

    let mut edited = Vec::new();
    for (row, create, edit) in &rows {
        let case = &format!("{case}: {row}");
        let item = given_ops_item(&router, case, create).await;
        let mut body = edit.clone();
        body["OpsItemId"] = json!(item.ops_item_id);
        ssm(&router, case, "UpdateOpsItem", &body).await;
        // Every expectation is the STORED OpsItem's own, read back after the edit.
        let read = ssm(
            &router,
            case,
            "GetOpsItem",
            &json!({ "OpsItemId": item.ops_item_id }),
        )
        .await;
        edited.push((
            *row,
            Opened {
                ops_item_id: item.ops_item_id.clone(),
                ops_item_arn: item.ops_item_arn.clone(),
                read: read["OpsItem"].clone(),
            },
        ));
    }

    // One envelope for each create and one for each edit.
    let wanted = rows.len() * 2;
    let seen = delivered_at_least(&router, case, &queue, wanted).await;
    assert_eq!(
        seen.len(),
        wanted,
        "case {case:?}: expected one envelope per create and one per edit, got {seen:?}"
    );
    for (row, item) in &edited {
        let case = &format!("{case}: {row}");
        let envelope = envelope_of(case, &seen, OPS_ITEM_UPDATE, &item.ops_item_id);
        assert_eq!(
            envelope["source"],
            json!(EVENT_SOURCE),
            "case {case:?}: expected the source {EVENT_SOURCE:?}, got {envelope}"
        );
        assert_eq!(
            envelope["resources"],
            json!([item.ops_item_arn]),
            "case {case:?}: expected the OpsItem's own ARN in resources, got {envelope}"
        );
        assert_update_detail(case, envelope, item);
    }
}
type Triage = (i64, &'static str, &'static str);

/// One row of [`an_ops_item_create_event_describes_the_stored_item`]: the case, the
/// `OpsItemType` the create names (`None` for a create that names none), the type the stored
/// OpsItem is then of, and the triage attributes it carries.
type TypeRow = (&'static str, Option<&'static str>, &'static str, Option<Triage>);

/// RULE: the `OpsItem Create` event's detail describes the STORED OpsItem — its type (the
/// default for a create that named none) and its creator's ARN among the members — with the
/// values the single-OpsItem read reports.
#[tokio::test]
async fn an_ops_item_create_event_describes_the_stored_item() {
    let case = "every type of OpsItem a create can open";
    let router = build_router();
    let queue = given_rule_queue(
        &router,
        case,
        "ops-item-creates",
        &json!({ "source": [EVENT_SOURCE], "detail-type": [OPS_ITEM_CREATE] }),
    )
    .await;

    // (the case, the `OpsItemType` the create names, the type the stored item is of, the
    // optional triage attributes it carries)
    //
    // The types are the whole published catalog (`smithy_query(query="doc", shape="OpsItem",
    // member="OpsItemType")`: `/aws/issue`, `/aws/changerequest`, `/aws/insight`), plus the
    // create that names none and so takes the default.
    let rows: [TypeRow; 5] = [
        ("a create that names no type", None, DEFAULT_OPS_ITEM_TYPE, None),
        (
            "the default type, named, with every triage attribute",
            Some("/aws/issue"),
            "/aws/issue",
            Some((3, "Availability", "2")),
        ),
        (
            "an insight",
            Some("/aws/insight"),
            "/aws/insight",
            None,
        ),
        (
            "a change request",
            Some("/aws/changerequest"),
            "/aws/changerequest",
            Some((1, "Performance", "1")),
        ),
        (
            "an insight carrying triage attributes",
            Some("/aws/insight"),
            "/aws/insight",
            Some((5, "Security", "4")),
        ),
    ];

    let mut opened = Vec::new();
    for (row, named, stored_type, triage) in rows {
        let case = &format!("{case}: {row}");
        let mut request = json!({
            "Title": format!("disk usage above threshold: {row}"),
            "Description": "Free space on the data volume fell below ten percent.",
            "Source": OPS_ITEM_SOURCE,
        });
        if let Some(named) = named {
            request["OpsItemType"] = json!(named);
        }
        if let Some((priority, category, severity)) = triage {
            request["Priority"] = json!(priority);
            request["Category"] = json!(category);
            request["Severity"] = json!(severity);
        }
        let item = given_ops_item(&router, case, &request).await;
        assert_eq!(
            item.read["OpsItemType"],
            json!(stored_type),
            "case {case:?}: the stored OpsItem is of the type {stored_type:?}, got {}",
            item.read
        );
        opened.push((row, stored_type, item));
    }

    let seen = delivered_at_least(&router, case, &queue, opened.len()).await;
    assert_eq!(
        seen.len(),
        opened.len(),
        "case {case:?}: expected one envelope per create and nothing else, got {seen:?}"
    );
    for (row, stored_type, item) in &opened {
        let case = &format!("{case}: {row}");
        let envelope = envelope_of(case, &seen, OPS_ITEM_CREATE, &item.ops_item_id);
        assert_describes(case, envelope, OPS_ITEM_CREATE, item);
        assert_eq!(
            envelope["detail"]["ops-item-type"],
            json!(stored_type),
            "case {case:?}: expected detail.ops-item-type {stored_type:?}, got {envelope}"
        );
    }
}

/// RULE, read the way a consumer uses it: an envelope is routed by its CONTENT, so a rule
/// filtering on the item's type matches exactly the creates of items of that type, and one
/// filtering on the creator matches every write that principal made — the EDIT of an OpsItem
/// included, whose event describes the same stored item.
#[tokio::test]
async fn a_type_and_creator_scoped_rule_match_the_writes_they_name() {
    let case = "a type-scoped and a creator-scoped rule over three writes";
    let router = build_router();

    // The creator's ARN is the OpsItem's own `CreatedBy`, so it is read off a probe OpsItem
    // opened before either rule exists — nothing is delivered for that one.
    let probe = given_ops_item(
        &router,
        case,
        &json!({
            "Title": "a probe OpsItem, opened before the rules",
            "Description": "Opened to read back the ARN of the principal that creates them.",
            "Source": OPS_ITEM_SOURCE,
        }),
    )
    .await;
    let creator = probe.read["CreatedBy"]
        .as_str()
        .unwrap_or_else(|| panic!("case {case:?}: expected a CreatedBy in {}", probe.read))
        .to_string();

    let by_type = given_rule_queue(
        &router,
        case,
        "ops-item-change-requests",
        &json!({
            "source": [EVENT_SOURCE],
            "detail-type": [OPS_ITEM_CREATE],
            "detail": { "ops-item-type": ["/aws/changerequest"] },
        }),
    )
    .await;
    let by_creator = given_rule_queue(
        &router,
        case,
        "ops-items-of-one-creator",
        &json!({
            "source": [EVENT_SOURCE],
            "detail": { "created-by": [creator] },
        }),
    )
    .await;

    let issue = given_ops_item(
        &router,
        case,
        &json!({
            "Title": "an issue the type-scoped rule must not match",
            "Description": "Free space on the data volume fell below ten percent.",
            "Source": OPS_ITEM_SOURCE,
        }),
    )
    .await;
    let change = given_ops_item(
        &router,
        case,
        &json!({
            "Title": "a change request the type-scoped rule must match",
            "Description": "Replace the data volume outside business hours.",
            "Source": OPS_ITEM_SOURCE,
            "OpsItemType": "/aws/changerequest",
        }),
    )
    .await;

    // And one EDIT, whose event describes the same stored item: the status it now holds, with
    // the type and the creator unchanged.
    ssm(
        &router,
        case,
        "UpdateOpsItem",
        &json!({ "OpsItemId": issue.ops_item_id, "Status": "InProgress" }),
    )
    .await;
    let edited = ssm(
        &router,
        case,
        "GetOpsItem",
        &json!({ "OpsItemId": issue.ops_item_id }),
    )
    .await;
    let edited = Opened {
        ops_item_id: issue.ops_item_id.clone(),
        ops_item_arn: issue.ops_item_arn.clone(),
        read: edited["OpsItem"].clone(),
    };
    assert_eq!(
        edited.read["Status"],
        json!("InProgress"),
        "case {case:?}: the edit moved the stored OpsItem's status, got {}",
        edited.read
    );

    // The type-scoped rule is owed the change request's create and nothing else.
    let scoped = delivered_at_least(&router, &format!("{case}: the type-scoped rule"), &by_type, 1)
        .await;
    assert_eq!(
        scoped.len(),
        1,
        "case {case:?}: expected only the change request's create on the type-scoped rule, got \
         {scoped:?}"
    );
    let envelope = envelope_of(case, &scoped, OPS_ITEM_CREATE, &change.ops_item_id);
    assert_describes(case, envelope, OPS_ITEM_CREATE, &change);

    // The creator-scoped rule is owed all three writes: both creates and the edit.
    let of_creator = delivered_at_least(
        &router,
        &format!("{case}: the creator-scoped rule"),
        &by_creator,
        3,
    )
    .await;
    assert_eq!(
        of_creator.len(),
        3,
        "case {case:?}: expected both creates and the edit on the creator-scoped rule, got \
         {of_creator:?}"
    );
    for (row, detail_type, item) in [
        ("the issue's create", OPS_ITEM_CREATE, &issue),
        ("the change request's create", OPS_ITEM_CREATE, &change),
        ("the issue's edit", OPS_ITEM_UPDATE, &edited),
    ] {
        let case = &format!("{case}: {row}");
        let envelope = envelope_of(case, &of_creator, detail_type, &item.ops_item_id);
        assert_describes(case, envelope, detail_type, item);
    }
}
