// SPDX-License-Identifier: CC0-1.0

//! What a call of this service that is idempotent on a token does when the request states that
//! member not at all — read where a client reads it: off the `rpcv2Cbor` wire, and in the store
//! afterwards.
//!
//! The rule under test: **every call whose input declares the idempotency-token member REQUIRES
//! the request to state it: a request that states none of it is refused `400`
//! `InvalidInputException` naming the member, the refusal is read off the REQUEST alone — so it
//! is answered ahead of every resource the request names — and a create refused for it mints
//! nothing. A request that STATES the member is served, whatever resource it then meets.**
//!
//! Where the rule comes from: the recorded wire. `ClientToken` (`@idempotencyToken`, `@length`
//! 1..64, `@pattern` `^[\u0021-\u007E]+$`) is declared on each of the three creates and on the
//! rotation of a webhook credential, and marked `@required` on none of them
//! (`smithy_query(query="operation", operation="CreateEventBus")`) — and the service requires it
//! regardless: a create stating no token is answered `400` `InvalidInputException` with the
//! sentence below, and a create on a bus that does not exist, stating no token, carries that
//! same refusal rather than the not-found of the bus.
//!
//! The rows span what the rule generalises over:
//!
//! * every call whose input declares the member — the creates of a bus, of an EventSource and of
//!   a subscriber, and the rotation of a webhook credential — so the rule is keyed to the member
//!   rather than to one operation or to creates alone;
//! * each of those calls stating a token, which is served, so the refusal is keyed to the
//!   member's ABSENCE and not to the call;
//! * the ordering, over both resources a tokenless call can name that do not exist — an event
//!   bus and an EventSource — which the refusal is answered ahead of;
//! * what a refused create left behind: nothing, so a later enumeration of the collection it
//!   would have joined does not carry it, while the resource of a call that stated a token is
//!   there;
//! * what the rule does NOT reach: a call whose input declares no such member, which is served
//!   without one.
//!
//! What this suite leaves to its neighbours: the values the member may carry while it IS stated
//! and the envelope a value outside them earns (`crate::idempotency_token_value_boundary`), what
//! a stated token then REPLAYS (`crate::a_create_replays_only_under_the_token_it_states`),
//! and the refusals the model's own constraints declare (`crate::modelled_input_refusal`).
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
use eventsv2::service::stated_client_token::CLIENT_TOKEN_REQUIRED_MESSAGE;

use crate::modelled_input_refusal::{
    assert_refused, bus_names, create_bus, create_source, create_subscriber, fresh_client_token,
    rendered, source_names, subscriber_names, unminted_arn, Wire, REGION, WHOLE_PAGE,
};

/// The refusal a request that states no idempotency token earns, and its status: the shape this
/// service lists as a common error of every operation for "A request parameter is missing or not
/// valid.", on its own `@httpError(400)`.
const INVALID_INPUT_EXCEPTION: &str = "InvalidInputException";
const INVALID_INPUT_STATUS: u16 = 400;

/// The error a request naming a resource this store never minted earns, and its status — the
/// answer a request that DOES state the member gets, the refusal above being out of the way.
const RESOURCE_NOT_FOUND_EXCEPTION: &str = "ResourceNotFoundException";
const NOT_FOUND_STATUS: u16 = 404;

/// A webhook EventSource ARN of the form the member's own `@pattern` admits, naming no stored
/// source: the member's constraints are judged at the request boundary, so a value outside them
/// would be refused for the ARN before any rule of this suite is reached.
fn unminted_source_arn() -> String {
    format!(
        "arn:aws:events:{REGION}:000000000000:event-sourcev2/webhook/no-such-source/\
         zzzzzzzzzzzzzzzzzzzzzzzzz"
    )
}

/// RULE: every call whose input declares the member is refused when the request states none, and
/// each of the same calls is served when it does state one.
#[tokio::test]
async fn every_call_that_takes_the_idempotency_token_requires_it() {
    let wire = Wire::new();
    let bus = wire
        .active_bus("the bus the children are created on", "tokenless-parent-bus")
        .await;
    let absent_source = unminted_source_arn();

    // Every call whose input declares the member, each sent stating the member not at all: the
    // three creates over resources this store CAN mint, and the rotation over an EventSource it
    // never minted — so no row is answered by the resource it names.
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
        (
            "a webhook-credential rotation stating no token",
            wire.call::<RotateWebhookCredentials<InMemoryEngine>>(
                &RotateWebhookCredentialsInput {
                    event_source_arn: absent_source.clone(),
                    client_token: None,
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
            INVALID_INPUT_STATUS,
            INVALID_INPUT_EXCEPTION,
            Some(CLIENT_TOKEN_REQUIRED_MESSAGE),
        );
    }

    // The same calls, each stating a token: the member is out of the way, so what answers each is
    // the resource it names — the three creates are served, and the rotation meets the EventSource
    // that does not exist.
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
            "case {case:?}: a request stating the idempotency token must be served, got {status} \
             with {:?}",
            rendered(&body)
        );
    }

    let (status, body) = wire
        .call::<RotateWebhookCredentials<InMemoryEngine>>(&RotateWebhookCredentialsInput {
            event_source_arn: absent_source.clone(),
            client_token: Some(fresh_client_token()),
            ..Default::default()
        })
        .await;
    assert_refused(
        "a webhook-credential rotation stating a token",
        status,
        &body,
        NOT_FOUND_STATUS,
        RESOURCE_NOT_FOUND_EXCEPTION,
        Some(&format!("EventSource not found: {absent_source}")),
    );
}

/// RULE, on the ORDERING: the refusal is read off the request alone, so a request that states no
/// token and names a resource that does not exist carries the MEMBER's refusal — while the
/// identical request stating a token is refused for that resource.
#[tokio::test]
async fn the_absent_member_is_answered_before_the_resource_is_resolved() {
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
    ] {
        let (status, body) = refused;
        assert_refused(
            case,
            status,
            &body,
            INVALID_INPUT_STATUS,
            INVALID_INPUT_EXCEPTION,
            Some(CLIENT_TOKEN_REQUIRED_MESSAGE),
        );
    }

    // The complement, which is what says the ORDERING and not the resource is what the rows above
    // show: the SAME requests, each stating a token, are refused for the resource they name.
    let (status, body) = wire
        .call::<CreateEventSource<InMemoryEngine>>(&create_source(
            "orphan-source-tokened",
            &absent_bus,
            Some(&fresh_client_token()),
        ))
        .await;
    assert_refused(
        "an event-source create stating a token on a bus that does not exist",
        status,
        &body,
        NOT_FOUND_STATUS,
        RESOURCE_NOT_FOUND_EXCEPTION,
        None,
    );

    let (status, body) = wire
        .call::<CreateSubscriber<InMemoryEngine>>(&create_subscriber(
            "orphan-subscriber-tokened",
            &absent_bus,
            Some(&fresh_client_token()),
        ))
        .await;
    assert_refused(
        "a subscriber create stating a token on a bus that does not exist",
        status,
        &body,
        NOT_FOUND_STATUS,
        RESOURCE_NOT_FOUND_EXCEPTION,
        None,
    );
}

/// RULE, on what a refused create leaves behind: nothing — the collection it would have joined
/// does not carry it, while the resource of the same create stating a token is there.
#[tokio::test]
async fn a_create_refused_for_the_member_mints_nothing() {
    let wire = Wire::new();
    let bus = wire
        .active_bus("the bus the children are created on", "token-audit-bus")
        .await;

    let case = "what the creates stating no token left behind";
    for (status, body) in [
        wire.call::<CreateEventBus<InMemoryEngine>>(&create_bus("unminted-bus", None))
            .await,
        wire.call::<CreateEventSource<InMemoryEngine>>(&create_source(
            "unminted-source",
            &bus,
            None,
        ))
        .await,
        wire.call::<CreateSubscriber<InMemoryEngine>>(&create_subscriber(
            "unminted-subscriber",
            &bus,
            None,
        ))
        .await,
    ] {
        assert_refused(
            case,
            status,
            &body,
            INVALID_INPUT_STATUS,
            INVALID_INPUT_EXCEPTION,
            Some(CLIENT_TOKEN_REQUIRED_MESSAGE),
        );
    }

    let buses = bus_names(&wire, case).await;
    assert!(
        !buses.iter().any(|name| name == "unminted-bus"),
        "case {case:?}: a create refused for the member mints no bus, got {buses:?}"
    );
    let sources = source_names(&wire, case, &bus).await;
    assert!(
        !sources.iter().any(|name| name == "unminted-source"),
        "case {case:?}: a create refused for the member mints no event source, got {sources:?}"
    );
    let subscribers = subscriber_names(&wire, case, &bus).await;
    assert!(
        !subscribers.iter().any(|name| name == "unminted-subscriber"),
        "case {case:?}: a create refused for the member mints no subscriber, got {subscribers:?}"
    );

    // The complement: the same three creates stating a token mint their resource, so the
    // enumerations above are reading a store that records what it is given.
    let case = "what the creates stating a token left behind";
    wire.ok::<CreateEventBus<InMemoryEngine>>(
        case,
        &create_bus("minted-bus", Some(&fresh_client_token())),
    )
    .await;
    wire.ok::<CreateEventSource<InMemoryEngine>>(
        case,
        &create_source("minted-source", &bus, Some(&fresh_client_token())),
    )
    .await;
    wire.ok::<CreateSubscriber<InMemoryEngine>>(
        case,
        &create_subscriber("minted-subscriber", &bus, Some(&fresh_client_token())),
    )
    .await;

    let buses = bus_names(&wire, case).await;
    assert!(
        buses.iter().any(|name| name == "minted-bus"),
        "case {case:?}: the create stating a token must mint its bus, got {buses:?}"
    );
    let sources = source_names(&wire, case, &bus).await;
    assert!(
        sources.iter().any(|name| name == "minted-source"),
        "case {case:?}: the create stating a token must mint its event source, got {sources:?}"
    );
    let subscribers = subscriber_names(&wire, case, &bus).await;
    assert!(
        subscribers.iter().any(|name| name == "minted-subscriber"),
        "case {case:?}: the create stating a token must mint its subscriber, got {subscribers:?}"
    );
}

/// What the rule does NOT reach: a call whose input declares no such member is served without
/// one, so what the rows above show is the MEMBER and not every call of this service.
#[tokio::test]
async fn a_call_that_takes_no_such_member_is_served_without_one() {
    let wire = Wire::new();
    let (status, body) = wire
        .call::<ListEventBuses<InMemoryEngine>>(&ListEventBusesInput {
            max_results: WHOLE_PAGE,
            ..Default::default()
        })
        .await;
    assert_eq!(
        status, 200,
        "case \"a listing, whose input declares no idempotency token\": expected 200, got \
         {status} with {:?}",
        rendered(&body)
    );
}
