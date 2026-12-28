// SPDX-License-Identifier: CC0-1.0

//! What the idempotency-token member of this service IS required for, read where a client reads
//! it: off the `rpcv2Cbor` wire, and in the store afterwards.
//!
//! The rule under test: **a create of this service requires the idempotency token to be STATED on
//! the wire — a request stating none of the member is refused for the member,
//! `InvalidInputException` (400) whose whole text is fixed but for the member's own name — and
//! that refusal is read off the REQUEST alone, so it is answered before the store is reached and
//! before any resource the request names is resolved: a create stating no token on a bus that does
//! not exist is refused for the member it left out, not for the bus it named. What a STATED token
//! is required FOR is REPLAY: a repeat under the same token replays the one resource that token
//! minted, while a repeat of the same name under another token is the collision the model
//! declares.**
//!
//! Where the rule comes from: `ClientToken` (`@idempotencyToken`, `@length` 1..64, `@pattern`
//! `^[\u0021-\u007E]+$`) is declared on each of the three creates and on the rotation of a webhook
//! credential and marked `@required` on none of them
//! (`smithy_query(query="operation", operation="CreateEventBus")`,
//! `smithy_query(query="shape", shape="ClientToken")`), so what the member's ABSENCE earns is not
//! the model's to state — recorded behaviour is, and it refuses every create for the member. The
//! refusal is the service-common `InvalidInputException` ("A request parameter is missing or not
//! valid.", `@error client`, `@httpError 400`), which every one of those creates models.
//!
//! The rows span what the rule generalises over:
//!
//! * every create this service declares — of an event bus, of an EventSource and of a subscriber —
//!   so the rule is keyed to the member and to the create rather than to one operation;
//! * each of those creates stating a token as well, which is served, so what the rows show is the
//!   member's absence deciding the answer rather than the create always being refused;
//! * the ordering the absence decides: the same tokenless creates naming a bus that does not
//!   exist earn the SAME member refusal, while the identical creates stating a token are refused
//!   for the bus;
//! * what a refused create left behind: nothing — the bus's enumerations hold only the resources
//!   the served creates minted;
//! * what the rule does NOT reach: a call that creates no resource — the rotation of a webhook
//!   credential, answered by the EventSource it names either way — and a call whose input declares
//!   no such member at all;
//! * the replay the member is required FOR, over a create repeated under one token (the replay)
//!   and the same name created under another (the collision).
//!
//! The bus create's own rows — the optional members, the published retention bounds and the name
//! grammar a tokenless bus create is refused across — are
//! `crate::a_bus_create_states_no_idempotency_token`.
//!
//! Nothing here waits on the wall clock: the one wait is for a bus to REPORT `ACTIVE`, polled for
//! that CONDITION under a generous deadline by the shared harness.

use engine::InMemoryEngine;

use service_com_amazonaws_eventbridgev2_awseventsv2 as eventsv2;

use eventsv2::ops::create_event_bus::CreateEventBus;
use eventsv2::ops::create_event_source::CreateEventSource;
use eventsv2::ops::create_subscriber::CreateSubscriber;
use eventsv2::ops::list_event_buses::ListEventBuses;
use eventsv2::ops::rotate_webhook_credentials::RotateWebhookCredentials;
use eventsv2::ops::types::{ListEventBusesInput, RotateWebhookCredentialsInput};

use crate::modelled_input_refusal::{
    assert_refused, bus_names, create_bus, create_source, create_subscriber, fresh_client_token,
    rendered, source_names, subscriber_names, unminted_arn, Wire, INVALID_INPUT_EXCEPTION, REGION,
    RESOURCE_NOT_FOUND_EXCEPTION, WHOLE_PAGE,
};

/// The whole `Message` a create that states no idempotency token is refused with: fixed
/// text whose only variable part is the member's own name, as the model spells it.
const CLIENT_TOKEN_REQUIRED: &str = "ClientToken is required";

/// The status that refusal is served on: `InvalidInputException`'s own `@httpError(400)`.
const INVALID_INPUT_STATUS: u16 = 400;

/// The error a request naming a resource this store never minted earns, and its status — the
/// answer a create whose own parameters are all stated earns for a bus that is not there.
const NOT_FOUND_STATUS: u16 = 404;

/// The error a create of a name already taken answers with, and the status its `@httpError`
/// declares — what a repeat of a create under ANOTHER token earns, there being no earlier call of
/// that token to replay.
/// Source: `smithy_query(query="operation", operation="CreateEventBus")`.
const RESOURCE_ALREADY_EXISTS_EXCEPTION: &str = "ResourceAlreadyExistsException";
const RESOURCE_ALREADY_EXISTS_STATUS: u16 = 409;

/// A webhook EventSource ARN of the form the member's own `@pattern` admits, naming no stored
/// source: the member's constraints are judged at the request boundary, so a value outside them
/// would be refused for the ARN before any rule of this suite is reached.
fn unminted_source_arn() -> String {
    format!(
        "arn:aws:events:{REGION}:000000000000:event-sourcev2/webhook/no-such-source/\
         zzzzzzzzzzzzzzzzzzzzzzzzz"
    )
}

/// RULE: every create of this service is refused for the member when the request states
/// none of it, and each of the same creates is served when it does state one — so the answer turns
/// on the member, and a served create mints the resource it names.
#[tokio::test]
async fn a_create_is_refused_without_the_idempotency_token() {
    let wire = Wire::new();
    let bus = wire
        .active_bus("the bus the children are created on", "tokenless-parent-bus")
        .await;

    // The creates stating the member not at all: each is refused for the member, in the one
    // wording that refusal has.
    for (case, refused) in [
        (
            "a bus create stating no token",
            wire.call::<CreateEventBus<InMemoryEngine>>(&create_bus("tokenless-bus", None))
                .await,
        ),
        (
            "an event-source create stating no token",
            wire.call::<CreateEventSource<InMemoryEngine>>(&create_source(
                "tokenless-source",
                &bus,
                None,
            ))
            .await,
        ),
        (
            "a subscriber create stating no token",
            wire.call::<CreateSubscriber<InMemoryEngine>>(&create_subscriber(
                "tokenless-subscriber",
                &bus,
                None,
            ))
            .await,
        ),
    ] {
        let (status, body) = refused;
        assert_refused(
            case,
            status,
            &body,
            INVALID_INPUT_STATUS,
            INVALID_INPUT_EXCEPTION,
            Some(CLIENT_TOKEN_REQUIRED),
        );
    }

    // The same creates stating a token: served, and each mints its resource.
    for (case, served) in [
        (
            "a bus create stating a token",
            wire.call::<CreateEventBus<InMemoryEngine>>(&create_bus(
                "tokened-bus",
                Some(&fresh_client_token()),
            ))
            .await,
        ),
        (
            "an event-source create stating a token",
            wire.call::<CreateEventSource<InMemoryEngine>>(&create_source(
                "tokened-source",
                &bus,
                Some(&fresh_client_token()),
            ))
            .await,
        ),
        (
            "a subscriber create stating a token",
            wire.call::<CreateSubscriber<InMemoryEngine>>(&create_subscriber(
                "tokened-subscriber",
                &bus,
                Some(&fresh_client_token()),
            ))
            .await,
        ),
    ] {
        let (status, body) = served;
        assert_eq!(
            status,
            200,
            "case {case:?}: a create stating the member, whose every stated member satisfies the \
             model, must be served, got {status} with {:?}",
            rendered(&body)
        );
    }

    // What the calls left behind: the store holds the resources of the served creates and NOTHING
    // of the refused ones, so a refused create minted nothing.
    let case = "what the creates left behind";
    let buses = bus_names(&wire, case).await;
    assert!(
        buses.contains(&"tokened-bus".to_string()) && !buses.contains(&"tokenless-bus".to_string()),
        "case {case:?}: only the bus create that stated a token may have minted a bus, got \
         {buses:?}"
    );
    let sources = source_names(&wire, case, &bus).await;
    assert_eq!(
        sources,
        vec!["tokened-source".to_string()],
        "case {case:?}: only the create that stated a token may have minted an event source"
    );
    let subscribers = subscriber_names(&wire, case, &bus).await;
    assert_eq!(
        subscribers,
        vec!["tokened-subscriber".to_string()],
        "case {case:?}: only the create that stated a token may have minted a subscriber"
    );
}

/// RULE, on the ordering the member's absence decides: a create on a bus that does not exist,
/// stating no token, is refused for the MEMBER — the reading being made of the request alone, the
/// bus is never resolved — while the identical create stating a token is refused for the bus.
#[tokio::test]
async fn the_absent_member_is_answered_before_the_bus_is_resolved() {
    let wire = Wire::new();
    let absent_bus = unminted_arn(REGION, "no-such-bus", "zzzzzzzzzzzzzzzzzzzzzzzzz");
    let absent_source = unminted_source_arn();

    for (case, refused) in [
        (
            "an event-source create stating no token on a bus that does not exist",
            wire.call::<CreateEventSource<InMemoryEngine>>(&create_source(
                "orphan-source",
                &absent_bus,
                None,
            ))
            .await,
        ),
        (
            "a subscriber create stating no token on a bus that does not exist",
            wire.call::<CreateSubscriber<InMemoryEngine>>(&create_subscriber(
                "orphan-subscriber",
                &absent_bus,
                None,
            ))
            .await,
        ),
    ] {
        let (status, body) = refused;
        assert_refused(
            case,
            status,
            &body,
            INVALID_INPUT_STATUS,
            INVALID_INPUT_EXCEPTION,
            Some(CLIENT_TOKEN_REQUIRED),
        );
    }

    // The complement: the SAME creates stating a token get as far as the bus, and are refused for
    // it — so what the member's absence changes is which of the two refusals is reached.
    for (case, refused) in [
        (
            "an event-source create stating a token on a bus that does not exist",
            wire.call::<CreateEventSource<InMemoryEngine>>(&create_source(
                "orphan-source-tokened",
                &absent_bus,
                Some(&fresh_client_token()),
            ))
            .await,
        ),
        (
            "a subscriber create stating a token on a bus that does not exist",
            wire.call::<CreateSubscriber<InMemoryEngine>>(&create_subscriber(
                "orphan-subscriber-tokened",
                &absent_bus,
                Some(&fresh_client_token()),
            ))
            .await,
        ),
        // What the rule does not reach: the rotation of a webhook credential is no create of a
        // resource on a bus, so it is answered by the EventSource it names whether or not the
        // request states a token.
        (
            "a rotation stating no token on an EventSource that does not exist",
            wire.call::<RotateWebhookCredentials<InMemoryEngine>>(
                &RotateWebhookCredentialsInput {
                    event_source_arn: absent_source.clone(),
                    client_token: None,
                    ..Default::default()
                },
            )
            .await,
        ),
        (
            "a rotation stating a token on an EventSource that does not exist",
            wire.call::<RotateWebhookCredentials<InMemoryEngine>>(
                &RotateWebhookCredentialsInput {
                    event_source_arn: absent_source.clone(),
                    client_token: Some(fresh_client_token()),
                    ..Default::default()
                },
            )
            .await,
        ),
    ] {
        let (status, body) = refused;
        assert_refused(
            case,
            status,
            &body,
            NOT_FOUND_STATUS,
            RESOURCE_NOT_FOUND_EXCEPTION,
            None,
        );
    }
}

/// RULE, on what a STATED token is required FOR: REPLAY. A repeat carrying the token of an
/// earlier create replays the very resource that call minted, while the same name created under
/// ANOTHER token has no earlier call of that token to replay and is the collision the model
/// declares.
#[tokio::test]
async fn only_a_create_that_states_a_token_is_replayed() {
    let wire = Wire::new();

    let case = "a bus create repeated under another token";
    let bus_token = fresh_client_token();
    let first = wire
        .ok::<CreateEventBus<InMemoryEngine>>(
            case,
            &create_bus("replay-parent-bus", Some(&bus_token)),
        )
        .await
        .event_bus_arn
        .unwrap_or_else(|| panic!("case {case:?}: a served create must report an EventBusArn"));
    let (status, body) = wire
        .call::<CreateEventBus<InMemoryEngine>>(&create_bus(
            "replay-parent-bus",
            Some(&fresh_client_token()),
        ))
        .await;
    assert_refused(
        case,
        status,
        &body,
        RESOURCE_ALREADY_EXISTS_STATUS,
        RESOURCE_ALREADY_EXISTS_EXCEPTION,
        None,
    );

    let case = "a bus create repeated under the same token";
    let replayed_bus = wire
        .ok::<CreateEventBus<InMemoryEngine>>(
            case,
            &create_bus("replay-parent-bus", Some(&bus_token)),
        )
        .await
        .event_bus_arn
        .unwrap_or_else(|| panic!("case {case:?}: a replay must report an EventBusArn"));
    assert_eq!(
        replayed_bus, first,
        "case {case:?}: a repeat under the same token must replay the bus that token minted"
    );
    wire.await_active(case, &first).await;

    let case = "a create under one token, repeated under the same token";
    let token = fresh_client_token();
    let minted = wire
        .ok::<CreateEventSource<InMemoryEngine>>(
            case,
            &create_source("replayable-source", &first, Some(&token)),
        )
        .await
        .event_source_arn
        .unwrap_or_else(|| panic!("case {case:?}: a served create must report an EventSourceArn"));
    let replayed = wire
        .ok::<CreateEventSource<InMemoryEngine>>(
            case,
            &create_source("replayable-source", &first, Some(&token)),
        )
        .await
        .event_source_arn
        .unwrap_or_else(|| panic!("case {case:?}: a replay must report an EventSourceArn"));
    assert_eq!(
        replayed, minted,
        "case {case:?}: a repeat under the same token must replay the resource that token minted"
    );

    // And the store holds exactly what those calls account for: the one bus and the one source,
    // the collision having minted nothing and the replays nothing new.
    let case = "what the repeats left behind";
    let buses = bus_names(&wire, case).await;
    assert_eq!(
        buses
            .iter()
            .filter(|name| name.as_str() == "replay-parent-bus")
            .count(),
        1,
        "case {case:?}: the name must hold exactly the one bus the first create minted, got \
         {buses:?}"
    );
    let sources = source_names(&wire, case, &first).await;
    assert_eq!(
        sources,
        vec!["replayable-source".to_string()],
        "case {case:?}: a refused repeat must mint nothing and a replay must mint nothing new"
    );
}

/// What the rule does NOT reach: a call whose input declares no such member is served without one
/// — so no request of this service is held to a member its own input shape does not carry.
#[tokio::test]
async fn a_call_without_the_member_is_served() {
    let wire = Wire::new();

    let case = "a listing, whose input declares no idempotency token";
    let (status, body) = wire
        .call::<ListEventBuses<InMemoryEngine>>(&ListEventBusesInput {
            max_results: WHOLE_PAGE,
            ..Default::default()
        })
        .await;
    assert_eq!(
        status,
        200,
        "case {case:?}: expected 200, got {status} with {:?}",
        rendered(&body)
    );
}
