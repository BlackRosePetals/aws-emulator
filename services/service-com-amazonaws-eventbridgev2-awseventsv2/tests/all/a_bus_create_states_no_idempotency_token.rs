// SPDX-License-Identifier: CC0-1.0

//! What the create of an event bus answers a request that states no idempotency token, read where
//! a client reads it: off the `rpcv2Cbor` wire, and in the store afterwards.
//!
//! The rule under test: **a create of an event bus REQUIRES the idempotency token to be STATED on
//! the wire, exactly as the creates of the resources on a bus do
//! (`crate::an_idempotency_token_is_required`). A request stating none of the member is refused
//! for the member — `InvalidInputException` (400) whose whole text is fixed but for the member's
//! own name — and because that reading is made of the REQUEST alone it is made before the store is
//! reached, so a refused create mints nothing: the name it named is still free and no bus of it is
//! enumerated. The identical request stating a token is served and mints its bus.**
//!
//! Where the rule comes from: `ClientToken` (`@idempotencyToken`, `@length` 1..64, `@pattern`
//! `^[\u0021-\u007E]+$`) is marked `@required` on none of this service's creates
//! (`smithy_query(query="operation", operation="CreateEventBus")`), so what the member's ABSENCE
//! earns is not the model's to state — recorded behaviour is, and it refuses every create for the
//! member. The refusal is the service-common `InvalidInputException` ("A request parameter is
//! missing or not valid.", `@error client`, `@httpError 400`), which `CreateEventBus` models.
//!
//! The rows span what the rule generalises over: a create is refused for the absent member
//! whatever ELSE the request states or leaves out, so the rows vary
//!
//! * the optional members alongside the token — a storage configuration, a description, tags, and
//!   a request naming none of them;
//! * the retention period, at each published bound of `RetentionPeriodInDays`' own `@range`
//!   (1..365: `smithy_query(query="shape", shape="RetentionPeriodInDays")`), so no row sits only
//!   where the recorded case sat;
//! * the name, over the grammar `EventBusName` admits — the shortest it takes and one carrying
//!   every punctuation character it allows.
//!
//! And the complement, asserted over the same rows: each of them stating a token is SERVED, with
//! the whole modelled success body backed by a stored bus — so what the rows show is the member's
//! absence deciding the answer rather than the create always being refused. What a STATED token is
//! required FOR — replay — is `crate::an_idempotency_token_is_required`, and the values the member
//! may carry while it IS stated are `crate::idempotency_token_value_boundary`.
//!
//! Nothing here waits on the wall clock: the one wait is for a bus to REPORT `ACTIVE`, polled for
//! that CONDITION under a generous deadline by the shared harness.

use engine::InMemoryEngine;

use service_com_amazonaws_eventbridgev2_awseventsv2 as eventsv2;

use eventsv2::ops::create_event_bus::CreateEventBus;
use eventsv2::ops::types::{CreateEventBusInput, StorageConfiguration};

use crate::modelled_input_refusal::{
    assert_created_bus, assert_refused, bus_names, create_bus, fresh_client_token, Wire,
    DEFAULT_RETENTION, INVALID_INPUT_EXCEPTION,
};

/// The whole `Message` a create that states no idempotency token is refused with: fixed text
/// whose only variable part is the member's own name, as the model spells it.
const CLIENT_TOKEN_REQUIRED: &str = "ClientToken is required";

/// The status that refusal is served on: `InvalidInputException`'s own `@httpError(400)`.
const INVALID_INPUT_STATUS: u16 = 400;

/// The published bounds of `RetentionPeriodInDays`' own `@range`.
/// Source: `smithy_query(query="shape", shape="RetentionPeriodInDays")`.
const RETENTION_MIN: i32 = 1;
const RETENTION_MAX: i32 = 365;

/// One row: a create stating NO `ClientToken`, and the effective retention period the bus the
/// same request WITH a token mints.
struct Row {
    case: &'static str,
    request: CreateEventBusInput,
    effective_retention: i32,
}

/// A tokenless `CreateEventBusInput`, with the optional members this row states.
fn tokenless(
    name: &str,
    retention: Option<i32>,
    description: Option<&str>,
    tags: Option<&[(&str, &str)]>,
) -> CreateEventBusInput {
    CreateEventBusInput {
        storage_configuration: retention.map(|days| StorageConfiguration {
            retention_period_in_days: Some(days),
        }),
        description: description.map(str::to_string),
        tags: tags.map(|stated| {
            stated
                .iter()
                .map(|(key, value)| ((*key).to_string(), (*value).to_string()))
                .collect()
        }),
        // The member under test, stated not at all.
        ..create_bus(name, None)
    }
}

/// Every row of the table: a tokenless create, varying what else the request states.
fn rows() -> Vec<Row> {
    vec![
        Row {
            case: "naming only the member the model requires",
            request: tokenless("tokenless-plain-bus", None, None, None),
            effective_retention: DEFAULT_RETENTION,
        },
        Row {
            case: "stating the retention floor",
            request: tokenless("tokenless-floor-bus", Some(RETENTION_MIN), None, None),
            effective_retention: RETENTION_MIN,
        },
        Row {
            case: "stating the retention ceiling",
            request: tokenless("tokenless-ceiling-bus", Some(RETENTION_MAX), None, None),
            effective_retention: RETENTION_MAX,
        },
        Row {
            case: "stating a description beside the storage configuration",
            request: tokenless(
                "tokenless-described-bus",
                Some(30),
                Some("a bus create stating no idempotency token"),
                None,
            ),
            effective_retention: 30,
        },
        Row {
            case: "stating tags",
            request: tokenless(
                "tokenless-tagged-bus",
                None,
                None,
                Some(&[("owner", "platform"), ("tier", "test")]),
            ),
            effective_retention: DEFAULT_RETENTION,
        },
        Row {
            case: "the shortest name the grammar admits",
            request: tokenless("A", None, None, None),
            effective_retention: DEFAULT_RETENTION,
        },
        Row {
            case: "every punctuation character the name grammar admits",
            request: tokenless("A.b-c_9", Some(RETENTION_MAX), None, None),
            effective_retention: RETENTION_MAX,
        },
    ]
}

/// RULE: every row is refused for the member it left out, in the one wording that refusal has,
/// and none of them mints a bus.
#[tokio::test]
async fn a_create_stating_no_token_is_refused_for_the_member() {
    let wire = Wire::new();

    let mut refused_names: Vec<String> = Vec::new();
    for row in rows() {
        let (status, body) = wire.call::<CreateEventBus<InMemoryEngine>>(&row.request).await;
        assert_refused(
            row.case,
            status,
            &body,
            INVALID_INPUT_STATUS,
            INVALID_INPUT_EXCEPTION,
            Some(CLIENT_TOKEN_REQUIRED),
        );
        refused_names.push(row.request.name.clone());
    }

    // The reading is made of the REQUEST alone, so it is made before the store is reached: a
    // refused create left nothing behind for a later read to find.
    let case = "what the refused creates left behind";
    let held = bus_names(&wire, case).await;
    for name in &refused_names {
        assert!(
            !held.contains(name),
            "case {case:?}: a create refused for the absent member must mint no bus {name:?}, got \
             {held:?}"
        );
    }
}

/// RULE, the complement: the SAME rows stating a token are served, each minting its bus with the
/// whole modelled success body backed by a stored resource — so the answer turns on the member.
#[tokio::test]
async fn the_same_create_stating_a_token_is_served() {
    let wire = Wire::new();

    let mut minted: Vec<String> = Vec::new();
    for row in rows() {
        let request = CreateEventBusInput {
            client_token: Some(fresh_client_token()),
            ..row.request
        };
        // `assert_created_bus` holds the answer to 200 and the whole projection — the ARN's
        // minted form, the requested Name, State CREATING, a CreationTime, the effective
        // retention period beside a RetentionWindowStartTime, and the Description exactly where
        // the request named one — then reads the bus back through `DescribeEventBus`.
        let created = assert_created_bus(&wire, row.case, &request, row.effective_retention)
            .await
            .event_bus_arn
            .unwrap_or_else(|| panic!("case {:?}: the projection asserts an ARN", row.case));
        minted.push(created);
    }

    // Each row named a bus of its own under a token of its own, so each minted a bus of its own.
    let mut distinct = minted.clone();
    distinct.sort();
    distinct.dedup();
    assert_eq!(
        distinct.len(),
        minted.len(),
        "every create under a token of its own must mint its own bus, got {minted:?}"
    );
}

/// RULE, on the name a refused create did not take: because the refusal is decided before the
/// store is reached, the name is still free — the create repeated WITH a token is served and
/// mints the bus, and the bus it minted reaches `ACTIVE`.
#[tokio::test]
async fn a_refused_create_leaves_its_name_free() {
    let wire = Wire::new();

    let case = "a create stating no token, on a name nothing holds";
    let (status, body) = wire
        .call::<CreateEventBus<InMemoryEngine>>(&tokenless(
            "tokenless-then-tokened-bus",
            Some(RETENTION_MIN),
            None,
            None,
        ))
        .await;
    assert_refused(
        case,
        status,
        &body,
        INVALID_INPUT_STATUS,
        INVALID_INPUT_EXCEPTION,
        Some(CLIENT_TOKEN_REQUIRED),
    );

    let case = "the same create, now stating a token";
    let arn = assert_created_bus(
        &wire,
        case,
        &CreateEventBusInput {
            client_token: Some(fresh_client_token()),
            ..tokenless(
                "tokenless-then-tokened-bus",
                Some(RETENTION_MIN),
                None,
                None,
            )
        },
        RETENTION_MIN,
    )
    .await
    .event_bus_arn
    .unwrap_or_else(|| panic!("case {case:?}: the projection asserts an ARN"));
    // Polled for the CONDITION under the harness's generous deadline, never for a fixed time.
    wire.await_active(case, &arn).await;
}
