// SPDX-License-Identifier: CC0-1.0

//! What a client is answered by a store that has just come up — no onboarding recorded for any
//! account, and no seam touched to put it in that position — end to end over HTTP.
//!
//! THE RULE UNDER TEST: whether Application Migration Service is initialized in an account is a
//! RECORD this service holds, established by an `InitializeService` that concluded for that
//! account and by nothing else — not by the emulator serving the account's credentials — so
//! every operation whose model declares `UninitializedAccountException` refuses a request acting
//! on an account no onboarding was recorded for: HTTP 400, that shape in the `x-amzn-errortype`
//! header and in the body's `__type`, and the fixed sentence `Account not initialized`. That
//! refusal is an ACCOUNT-level precondition read AFTER the request's own shape is checked (a
//! member outside its modelled pattern is the front end's value refusal, which comes first) and
//! AHEAD of every per-resource lookup (an id the account holds nothing under is answered about
//! the account, not about the resource). An operation whose model declares no such error is
//! answered normally on the same store, and the onboarding call records the account the request
//! was signed for and that account alone.
//!
//! The rows differ along what the rule generalises over: WHICH operation reads the gate (three
//! creates, four listings, two reads, an update and a delete, across applications, waves,
//! connectors, source servers and launch configuration templates), the FORM of the request
//! (members present or absent, filters, a page size, tags, a well-formed id nothing holds),
//! WHICH account it acts on (the one it is signed for, that same one named explicitly, an
//! account the caller cannot onboard) and WHETHER the onboarding has been recorded.
//!
//! What this suite adds to its siblings: `account_gate_needs_onboarding.rs` and
//! `account_gate_outranks_the_records_the_account_holds.rs` put a store in that position through
//! the withdrawal seam; the rows here touch NOTHING, so what they pin is the position a store
//! comes up in, which is the one every client of a freshly started emulator meets.
//!
//! Every assertion goes through the router's `dispatch`, so it exercises the same restJson1
//! deserialize → handle → serialize path a client drives, and what a refused create did not write
//! is read back through this service's own listings. The harness (`Mgn`, `error_code`, the
//! account constants) is the one `application_lifecycle.rs` defines.

use serde_json::{json, Value};

use crate::application_lifecycle::{error_code, Mgn, EMULATOR_ACCOUNT, OTHER_ACCOUNT};

/// The modelled refusal of an account this service holds no initialization of, the status the
/// model states for it (`smithy_query(query="operation",operation="CreateApplication")`:
/// `UninitializedAccountException`, `httpError` 400) and the one sentence it carries, which is
/// wholly fixed text: it names no request value, so it is the same string for every operation and
/// every account.
const UNINITIALIZED: &str = "UninitializedAccountException";
const UNINITIALIZED_STATUS: u16 = 400;
const UNINITIALIZED_MESSAGE: &str = "Account not initialized";

/// The code this service's REST front end refuses a body failing a member's modelled value
/// constraints with, its status and the one sentence it words that failure with
/// (`src/service.rs` owns the rule, `tests/all/request_body_validation.rs` states it).
const BAD_REQUEST: &str = "BadRequestException";
const BAD_REQUEST_STATUS: u16 = 400;
const BAD_REQUEST_MESSAGE: &str = "Invalid request body";

/// The un-gated positive control: `ListNetworkMigrationDefinitions` declares
/// `AccessDeniedException` (403) and no account precondition
/// (`smithy_query(query="operation",operation="ListNetworkMigrationDefinitions")`), and its
/// modelled HTTP binding is a POST to this path rather than to `/<Operation>`.
const UNGATED_PATH: &str = "/network-migration/ListNetworkMigrationDefinitions";
const UNGATED_STATUS: u16 = 200;

/// One gated call: the case, the operation, the request, the status the operation owes ONCE the
/// account's onboarding is recorded, and whether its model carries an `accountID` member
/// (`smithy_query(query="operation",…)`) — only such an operation can be asked about an account
/// other than the one the request is signed for.
struct GatedCall {
    case: &'static str,
    operation: &'static str,
    body: Value,
    onboarded_status: u16,
    addresses_an_account: bool,
}

/// The gated calls this suite spans, each well formed — so on a store holding no onboarding the
/// only thing that can decide the answer is the account precondition, and once the onboarding is
/// recorded it is the operation's own contract.
///
/// `account` names the account the request addresses for the operations whose model carries an
/// `accountID` member; a request that names none acts on the account it was signed for.
fn gated_calls(account: Option<&str>) -> Vec<GatedCall> {
    let scoped = |mut body: Value, addresses_an_account: bool| -> Value {
        if let (Some(account), true) = (account, addresses_an_account) {
            body["accountID"] = json!(account);
        }
        body
    };
    vec![
        GatedCall {
            case: "CreateApplication, a name only",
            operation: "CreateApplication",
            body: scoped(json!({"name": "billing-app"}), true),
            onboarded_status: 201,
            addresses_an_account: true,
        },
        GatedCall {
            case: "CreateWave, a name, a description and tags",
            operation: "CreateWave",
            body: scoped(
                json!({"name": "cutover-wave", "description": "demo", "tags": {"env": "dev"}}),
                true,
            ),
            onboarded_status: 201,
            addresses_an_account: true,
        },
        GatedCall {
            // `CreateConnector` models no `accountID`. The `ssmInstanceID` satisfies the member's
            // own constraints (`@length` 19..20, `@pattern`
            // `(^i-[0-9a-zA-Z]{17}$)|(^mi-[0-9a-zA-Z]{17}$)`) and names a managed instance nothing
            // holds, so the request clears the front end and meets the gate.
            case: "CreateConnector, a well-formed managed-instance ssmInstanceID and tags",
            operation: "CreateConnector",
            body: json!({
                "name": "migration-connector",
                "ssmInstanceID": "mi-00000000000000000",
                "tags": {"team": "migration"},
            }),
            onboarded_status: 201,
            addresses_an_account: false,
        },
        GatedCall {
            case: "ListApplications, no members",
            operation: "ListApplications",
            body: scoped(json!({}), true),
            onboarded_status: 200,
            addresses_an_account: true,
        },
        GatedCall {
            case: "ListWaves, a page size",
            operation: "ListWaves",
            body: scoped(json!({"maxResults": 10}), true),
            onboarded_status: 200,
            addresses_an_account: true,
        },
        GatedCall {
            case: "ListConnectors, no members",
            operation: "ListConnectors",
            body: json!({}),
            onboarded_status: 200,
            addresses_an_account: false,
        },
        GatedCall {
            case: "DescribeSourceServers, no filters",
            operation: "DescribeSourceServers",
            body: scoped(json!({}), true),
            onboarded_status: 200,
            addresses_an_account: true,
        },
        GatedCall {
            case: "DescribeSourceServers, filtered to the unarchived servers",
            operation: "DescribeSourceServers",
            body: scoped(json!({"filters": {"isArchived": false}}), true),
            onboarded_status: 200,
            addresses_an_account: true,
        },
        GatedCall {
            // The account precondition is read ahead of the per-resource lookup, so these two owe
            // the account refusal on a store holding no onboarding and the modelled not-found
            // once the onboarding is recorded.
            case: "UpdateApplication, an applicationID nothing holds",
            operation: "UpdateApplication",
            body: scoped(
                json!({"applicationID": "app-00000000000000000", "name": "renamed"}),
                true,
            ),
            onboarded_status: 404,
            addresses_an_account: true,
        },
        GatedCall {
            case: "DeleteLaunchConfigurationTemplate, an id nothing holds",
            operation: "DeleteLaunchConfigurationTemplate",
            body: json!({"launchConfigurationTemplateID": "lct-00000000000000000"}),
            onboarded_status: 404,
            addresses_an_account: false,
        },
    ]
}

/// RULE: a store that has just come up holds no onboarding of ANY account, so every gated entry
/// point refuses a client's first request — the status, the shape in both the header and the body,
/// and the fixed sentence — while the un-gated operation is served on that same store; recording
/// the onboarding of the account the request is signed for is what turns each of those answers
/// into the operation's own, and it records that account alone, so one naming an account the
/// caller cannot onboard stays refused.
#[tokio::test]
async fn a_store_that_has_just_come_up_refuses_every_gated_request() {
    // The account the request leaves to its signature, that same account named explicitly, and an
    // account this emulator presents no credentials for.
    for account in [None, Some(EMULATOR_ACCOUNT), Some(OTHER_ACCOUNT)] {
        for call in gated_calls(account) {
            if account == Some(OTHER_ACCOUNT) && !call.addresses_an_account {
                // Only an operation whose model carries an `accountID` member can be asked about
                // an account other than the one the request is signed for.
                continue;
            }
            // A fresh emulator per row with NOTHING called on it and no seam touched: this is the
            // position a store comes up in.
            let mgn = Mgn::new();
            assert!(
                !mgn.store().lock().is_initialized(EMULATOR_ACCOUNT),
                "case {:?} (accountID {account:?}): a store that has just come up must hold no \
                 onboarding of the account this emulator serves",
                call.case
            );
            let (status, error_type, refused) = mgn
                .call_reporting_error_type(call.operation, &call.body)
                .await;
            assert_eq!(
                (status, error_code(&refused)),
                (UNINITIALIZED_STATUS, UNINITIALIZED),
                "case {:?} (accountID {account:?}): a gated call on a store holding no onboarding \
                 must be refused about the account, got {status} with {refused:?}",
                call.case
            );
            assert_eq!(
                error_type.as_deref(),
                Some(UNINITIALIZED),
                "case {:?} (accountID {account:?}): the header must name the bare shape \
                 {UNINITIALIZED:?}, got {error_type:?}",
                call.case
            );
            assert_eq!(
                refused["message"].as_str(),
                Some(UNINITIALIZED_MESSAGE),
                "case {:?} (accountID {account:?}): expected the fixed sentence \
                 {UNINITIALIZED_MESSAGE:?}, got {:?}",
                call.case,
                refused["message"]
            );

            // The un-gated operation models no such error, so the same store answers it: the
            // refusal above is the missing record's doing rather than a store that answers
            // nothing.
            let (status, _, ungated) = mgn.call_http("POST", UNGATED_PATH, Some(&json!({}))).await;
            assert_eq!(
                (status, ungated["items"].as_array().is_some()),
                (UNGATED_STATUS, true),
                "case {:?} (accountID {account:?}): an un-gated operation must answer its own \
                 items list on the same store, got {status} with {ungated:?}",
                call.case
            );

            // The onboarding call records the account the request was signed for, and that
            // account alone: so the rows acting on it are answered by the operation's own
            // contract afterwards, and the row naming an account the caller cannot onboard is
            // still refused about that account.
            mgn.initialize().await;
            let (status, answer) = mgn.call(call.operation, &call.body).await;
            let expected = if account == Some(OTHER_ACCOUNT) {
                UNINITIALIZED_STATUS
            } else {
                call.onboarded_status
            };
            assert_eq!(
                status, expected,
                "case {:?} (accountID {account:?}): a recorded onboarding must be answered \
                 {expected}, got {status} with {answer:?}",
                call.case
            );
        }
    }
}

/// RULE: the account precondition is read AFTER the request's own shape is checked, so a member
/// outside its modelled pattern is the front end's value refusal on the very same store a
/// well-formed request meets the account refusal on — and neither records anything.
///
/// The rows differ in HOW the `ssmInstanceID` falls outside the modelled pattern
/// (`smithy_query(query="shape",shape="SsmInstanceID")`: `@length` 19..20, `@pattern`
/// `(^i-[0-9a-zA-Z]{17}$)|(^mi-[0-9a-zA-Z]{17}$)`) and, for the ones inside it, which of the two
/// alternatives the id spells.
#[tokio::test]
async fn a_malformed_member_is_refused_ahead_of_the_account_precondition() {
    // (the case, the ssmInstanceID) — outside the modelled pattern.
    for (case, ssm_instance_id) in [
        ("neither prefix the pattern allows", "not-a-valid-ssm-instance-id"),
        ("the instance prefix with too short a body", "i-0123456789abcde"),
        ("the managed prefix with too long a body", "mi-000000000000000000"),
        ("a body outside the pattern's alphabet", "i-0123456789abcdef_"),
        ("an empty id", ""),
    ] {
        let mgn = Mgn::new();
        let (status, answer) = mgn
            .call(
                "CreateConnector",
                &json!({"name": "migration-connector", "ssmInstanceID": ssm_instance_id}),
            )
            .await;
        assert_eq!(
            (status, error_code(&answer)),
            (BAD_REQUEST_STATUS, BAD_REQUEST),
            "case {case:?}: a member outside its modelled pattern must be the value refusal, got \
             {status} with {answer:?}"
        );
        assert_eq!(
            answer["message"].as_str(),
            Some(BAD_REQUEST_MESSAGE),
            "case {case:?}: expected the front end's fixed sentence {BAD_REQUEST_MESSAGE:?}, got \
             {:?}",
            answer["message"]
        );
    }

    // (the case, the ssmInstanceID) — inside it, one row per alternative the pattern allows.
    for (case, ssm_instance_id) in [
        ("an instance id inside the pattern", "i-0123456789abcdefg"),
        ("a managed-instance id inside the pattern", "mi-00000000000000000"),
    ] {
        let mgn = Mgn::new();
        let (status, answer) = mgn
            .call(
                "CreateConnector",
                &json!({"name": "migration-connector", "ssmInstanceID": ssm_instance_id}),
            )
            .await;
        assert_eq!(
            (status, error_code(&answer)),
            (UNINITIALIZED_STATUS, UNINITIALIZED),
            "case {case:?}: a well-formed id must clear the front end and meet the account \
             precondition, got {status} with {answer:?}"
        );

        // Neither refusal recorded a connector: the account's own listing says so once the
        // onboarding is recorded.
        mgn.initialize().await;
        let (status, listed) = mgn.call("ListConnectors", &json!({})).await;
        assert_eq!(
            (status, listed["items"].as_array().map(Vec::len)),
            (UNGATED_STATUS, Some(0)),
            "case {case:?}: a refused create must have minted no connector, got {status} with \
             {listed:?}"
        );
    }
}

/// RULE: a request refused about the account did none of the operation's work — the gate is read
/// before anything is minted — so once the onboarding is recorded the account holds nothing the
/// refused creates asked for.
#[tokio::test]
async fn a_refused_first_request_mints_nothing() {
    let mgn = Mgn::new();
    for call in gated_calls(None) {
        let (status, refused) = mgn.call(call.operation, &call.body).await;
        assert_eq!(
            (status, error_code(&refused)),
            (UNINITIALIZED_STATUS, UNINITIALIZED),
            "case {:?}: the call must be refused before anything is minted, got {status} with \
             {refused:?}",
            call.case
        );
    }

    mgn.initialize().await;
    // (the listing, the member its items are identified by) — one per resource family a refused
    // create above would have added a record to.
    for (operation, member) in [
        ("ListApplications", "applicationID"),
        ("ListWaves", "waveID"),
        ("ListConnectors", "connectorID"),
    ] {
        let (status, listed) = mgn.call(operation, &json!({})).await;
        let ids: Vec<&str> = listed["items"]
            .as_array()
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| item[member].as_str())
                    .collect()
            })
            .unwrap_or_default();
        assert_eq!(
            (status, ids.as_slice()),
            (UNGATED_STATUS, [].as_slice()),
            "case {operation:?}: a refused create must have left the account empty, got {status} \
             with {listed:?}"
        );
    }
}
