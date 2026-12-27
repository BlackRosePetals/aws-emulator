// SPDX-License-Identifier: CC0-1.0

//! What the idempotency-token member of this service IS required for, read where a client reads
//! it: off the `rpcv2Cbor` wire, and in the store afterwards.
//!
//! The rule under test: **a call of this service is served whether or not the request states the
//! idempotency token — the member is one the model leaves optional, so stating none of it costs
//! the caller neither the call nor the resource it mints. What the member is required FOR is
//! REPLAY: only a call that states a token leaves a token for a later retry to be matched
//! against, so a repeat of a tokenless create is the name collision the model declares rather
//! than the earlier resource handed back, while a repeat under the same token replays the one
//! resource that token minted. The member's absence is therefore decided by nothing and decides
//! nothing but that: a tokenless call naming a resource that is not there is refused for the
//! RESOURCE, which is the answer the model declares for it.**
//!
//! Where the rule comes from: the model. `ClientToken` (`@idempotencyToken`, `@length` 1..64,
//! `@pattern` `^[\u0021-\u007E]+$`) is declared on each of the three creates and on the rotation
//! of a webhook credential and marked `@required` on none of them, its own documentation saying
//! the field may be omitted — "The SDK generates one automatically when the field is omitted"
//! (`smithy_query(query="operation", operation="CreateEventBus")`,
//! `smithy_query(query="shape", shape="ClientToken")`). The 400-class refusals those calls model
//! (`LimitExceededException` and the service-common `InvalidInputException`, "A request parameter
//! is missing or not valid.") therefore hold none for a request whose every stated member sits
//! inside its declared constraints.
//!
//! The rows span what the rule generalises over:
//!
//! * every call whose input declares the member — the create of an EventSource, the create of a
//!   subscriber and the rotation of a webhook credential here, the create of an event bus in
//!   `crate::a_bus_create_states_no_idempotency_token` — so the rule is keyed to the member
//!   rather than to one operation;
//! * each of those calls stating a token as well, which is served too, so what the rows show is
//!   that the answer does not turn on the member at all;
//! * what each call left behind: the resource of a tokenless create is in the collection it
//!   joined, read back through its own enumeration;
//! * the replay the member IS required for, over a create repeated with no token (the name
//!   collision) and the same create repeated under one token (the replay);
//! * the ordering the absence no longer decides: a tokenless call naming a resource that does not
//!   exist is refused for that resource;
//! * what the rule does NOT reach: a call whose input declares no such member, which is served
//!   without one.
//!
//! Nothing here waits on the wall clock: the one wait is for a bus to REPORT `ACTIVE`, polled for
//! that CONDITION under a generous deadline by the shared harness.

use engine::InMemoryEngine;

use service_com_amazonaws_eventbridgev2_awseventsv2 as eventsv2;

use eventsv2::ops::create_event_source::CreateEventSource;
use eventsv2::ops::create_subscriber::CreateSubscriber;
use eventsv2::ops::list_event_buses::ListEventBuses;
use eventsv2::ops::rotate_webhook_credentials::RotateWebhookCredentials;
use eventsv2::ops::types::{ListEventBusesInput, RotateWebhookCredentialsInput};

use crate::modelled_input_refusal::{
    assert_refused, create_source, create_subscriber, fresh_client_token, rendered, source_names,
    subscriber_names, unminted_arn, Wire, REGION, RESOURCE_NOT_FOUND_EXCEPTION, WHOLE_PAGE,
};

/// The error a request naming a resource this store never minted earns, and its status: the
/// answer the model declares for it, which the member's absence no longer stands in front of.
const NOT_FOUND_STATUS: u16 = 404;

/// The error a create of a name already taken answers with, and the status its `@httpError`
/// declares — what a repeat of a TOKENLESS create earns, there being no token to replay under.
/// Source: `smithy_query(query="operation", operation="CreateEventSource")`.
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

/// RULE: every call whose input declares the member is served when the request states none of it,
/// and each of the same calls is served when it does state one — so the answer turns on the
/// resource the call is about and not on the member.
#[tokio::test]
async fn every_call_that_takes_the_idempotency_token_is_served_without_it() {
    let wire = Wire::new();
    let bus = wire
        .active_bus("the bus the children are created on", "tokenless-parent-bus")
        .await;

    // The creates over resources this store CAN mint, each sent stating the member not at all and
    // then stating one: neither row is answered for the member.
    for (case, served) in [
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
            "case {case:?}: a create whose stated members all satisfy the model must be served, \
             got {status} with {:?}",
            rendered(&body)
        );
    }

    // What they left behind: the resources of the tokenless creates are on the bus beside the
    // resources of the tokened ones, so a served create minted real state rather than a body.
    let case = "what the creates left on the bus";
    let sources = source_names(&wire, case, &bus).await;
    for minted in ["tokenless-source", "tokened-source"] {
        assert!(
            sources.iter().any(|name| name == minted),
            "case {case:?}: the served create of {minted:?} must mint its event source, got \
             {sources:?}"
        );
    }
    let subscribers = subscriber_names(&wire, case, &bus).await;
    for minted in ["tokenless-subscriber", "tokened-subscriber"] {
        assert!(
            subscribers.iter().any(|name| name == minted),
            "case {case:?}: the served create of {minted:?} must mint its subscriber, got \
             {subscribers:?}"
        );
    }
}

/// RULE, on the ordering the member's absence no longer decides: a call stating no token and
/// naming a resource that does not exist is refused for THAT RESOURCE — the answer the model
/// declares for it — exactly as the identical call stating a token is.
#[tokio::test]
async fn a_tokenless_call_is_answered_by_the_resource_it_names() {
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
        // The complement: the SAME calls stating a token are refused for the same resource, so
        // the member decides nothing about which answer a request gets.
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

/// RULE, on what the member IS required for: REPLAY. A create that stated no token left no token
/// to be matched against, so its repeat is the name collision; the same create under one token is
/// replayed, and the second call reports the very resource the first minted.
#[tokio::test]
async fn only_a_create_that_states_a_token_is_replayed() {
    let wire = Wire::new();
    let bus = wire
        .active_bus("the bus the creates are made on", "replay-parent-bus")
        .await;

    let case = "a tokenless create, repeated";
    let first = wire
        .ok::<CreateEventSource<InMemoryEngine>>(case, &create_source("replay-source", &bus, None))
        .await
        .event_source_arn
        .unwrap_or_else(|| panic!("case {case:?}: a served create must report an EventSourceArn"));
    let (status, body) = wire
        .call::<CreateEventSource<InMemoryEngine>>(&create_source("replay-source", &bus, None))
        .await;
    assert_refused(
        case,
        status,
        &body,
        RESOURCE_ALREADY_EXISTS_STATUS,
        RESOURCE_ALREADY_EXISTS_EXCEPTION,
        Some(eventsv2::state::RESOURCE_ALREADY_EXISTS_MESSAGE),
    );

    let case = "a create under one token, repeated under the same token";
    let token = fresh_client_token();
    let minted = wire
        .ok::<CreateEventSource<InMemoryEngine>>(
            case,
            &create_source("replayable-source", &bus, Some(&token)),
        )
        .await
        .event_source_arn
        .unwrap_or_else(|| panic!("case {case:?}: a served create must report an EventSourceArn"));
    let replayed = wire
        .ok::<CreateEventSource<InMemoryEngine>>(
            case,
            &create_source("replayable-source", &bus, Some(&token)),
        )
        .await
        .event_source_arn
        .unwrap_or_else(|| panic!("case {case:?}: a replay must report an EventSourceArn"));
    assert_eq!(
        replayed, minted,
        "case {case:?}: a repeat under the same token must replay the resource that token minted"
    );
    assert_ne!(
        replayed, first,
        "case {case:?}: the replay must be of the resource its own token minted, not of the \
         tokenless create's"
    );

    // And the store holds exactly the two sources those four calls account for: the tokenless one
    // and the replayed one, the collision having minted nothing.
    let case = "what the repeats left on the bus";
    let mut sources = source_names(&wire, case, &bus).await;
    sources.sort();
    assert_eq!(
        sources,
        vec![
            "replay-source".to_string(),
            "replayable-source".to_string()
        ],
        "case {case:?}: a refused repeat must mint nothing and a replay must mint nothing new"
    );
}

/// What the rule does NOT reach: a call whose input declares no such member is served without
/// one, so no request of this service is held to a member its own input shape does not carry.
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
