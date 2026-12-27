// SPDX-License-Identifier: CC0-1.0

//! A Voice Connector's ARN on the family's shared tagging routes, from each member that can
//! serve the call.
//!
//! The Amazon Chime family binds the three generic tagging routes (`GET /tags?arn=…`,
//! `POST /tags?operation=tag-resource`, `POST /tags?operation=untag-resource`) in five of its
//! six models, and nothing in a tag or untag request's `Parts` names a service: the resource
//! ARN travels in the request BODY. So a request that names a family endpoint host is served
//! by THAT endpoint, and one that names none — an SDK client pointed at the emulator's own
//! address — is served by the family's declared tagging owner, Chime SDK Identity, whichever
//! member's resource the ARN names.
//!
//! The RULE under test: a tagging call's `ResourceARN` has to ADDRESS a taggable resource, and
//! an ARN of the Chime SDK Voice connector type addresses one only while that connector
//! exists. So a value naming no live connector — one nothing ever minted, one a delete has
//! removed, or a live connector's id under another Region, account or id separator — is
//! refused with HTTP 400 `BadRequestException`, `Code` `BadRequest` and the sentence `Invalid
//! resource`, and that same refusal comes from BOTH members: which one serves the call is a
//! routing detail the client does not choose, and the member that serves it cannot read the
//! owner's store, so what tells it the ARN names nothing is the record the owner publishes in
//! the family's shared directory. A live connector's own ARN is served by both, so each
//! refusal is about the ARN and not about the route.
//!
//! The table spans what the rule generalises over: how the ARN fails to name a live connector
//! (never minted, deleted, another Region, another account, another id separator), which of
//! the three routes is called, which member serves it, and whether the connector carried tags.

use serde_json::{json, Value};
use smithy_server_runtime::MultiServiceRouter;

// ONE mounted family, ONE signed request and ONE set of tagging routes per test binary: this
// suite drives `chime_family_wire.rs` rather than copying them.
use crate::chime_family_wire::{router, tagging_routes, EMULATOR_HOST, VOICE_HOST};

/// The whole sentence a tagging call naming an ARN that addresses no taggable resource is
/// refused with — fixed text, naming no value of the request.
const INVALID_RESOURCE: &str = "Invalid resource";

/// The `Code` that refusal carries, the `BadRequest` value of each model's `ErrorCode` enum.
const BAD_REQUEST_CODE: &str = "BadRequest";

/// One answer: the HTTP status, the restJson1 error code, and the parsed body.
struct Reply {
    status: u16,
    code: String,
    body: Value,
}

/// [`crate::chime_family_wire::call`], read the way this suite names the error type.
async fn call(
    router: &MultiServiceRouter,
    method: &str,
    host: &str,
    path: &str,
    body: Option<&Value>,
) -> Reply {
    let answer = crate::chime_family_wire::call(router, method, host, path, body).await;
    Reply {
        status: answer.status,
        code: answer.error_type,
        body: answer.body,
    }
}

/// Create a Voice Connector through the Chime SDK Voice endpoint and answer its
/// `(VoiceConnectorId, VoiceConnectorArn)`.
async fn voice_connector(
    router: &MultiServiceRouter,
    case: &str,
    request: &Value,
) -> (String, String) {
    let created = call(router, "POST", VOICE_HOST, "/voice-connectors", Some(request)).await;
    assert_eq!(
        created.status, 201,
        "case {case:?}: expected CreateVoiceConnector to answer 201, got {} with {:?}",
        created.status, created.body
    );
    let connector = created.body["VoiceConnector"].clone();
    let id = connector["VoiceConnectorId"]
        .as_str()
        .unwrap_or_else(|| panic!("case {case:?}: no VoiceConnectorId in {connector:?}"))
        .to_string();
    let arn = connector["VoiceConnectorArn"]
        .as_str()
        .unwrap_or_else(|| panic!("case {case:?}: no VoiceConnectorArn in {connector:?}"))
        .to_string();
    (id, arn)
}

/// Assert that every tagging route refuses `resource_arn` the same way from both members.
async fn assert_refused_by_both(router: &MultiServiceRouter, case: &str, resource_arn: &str) {
    for host in [VOICE_HOST, EMULATOR_HOST] {
        for (operation, method, route, body) in tagging_routes(resource_arn) {
            let reply = call(router, method, host, &route, body.as_ref()).await;
            assert_eq!(
                (
                    reply.status,
                    reply.code.as_str(),
                    reply.body["Code"].as_str(),
                    reply.body["Message"].as_str(),
                ),
                (
                    400,
                    "BadRequestException",
                    Some(BAD_REQUEST_CODE),
                    Some(INVALID_RESOURCE),
                ),
                "case {case:?} ({operation} at {host}, {resource_arn}): expected the \
                 malformed-request refusal from whichever member serves the call, got {} {:?} \
                 with {:?}",
                reply.status,
                reply.code,
                reply.body
            );
            // The refusal names the request it answers, as every client error of this family
            // does, whichever member rendered it.
            assert!(
                reply.body["RequestId"]
                    .as_str()
                    .is_some_and(|id| !id.is_empty()),
                "case {case:?} ({operation} at {host}): expected a RequestId member, got {:?}",
                reply.body
            );
        }
    }
}

/// Assert that every tagging route is served for `resource_arn` by both members.
async fn assert_served_by_both(router: &MultiServiceRouter, case: &str, resource_arn: &str) {
    for host in [VOICE_HOST, EMULATOR_HOST] {
        for (operation, method, route, body) in tagging_routes(resource_arn) {
            let reply = call(router, method, host, &route, body.as_ref()).await;
            assert!(
                reply.status < 300,
                "case {case:?} ({operation} at {host}, {resource_arn}): expected it served, \
                 got {} {:?} with {:?}",
                reply.status,
                reply.code,
                reply.body
            );
        }
    }
}

/// One row: how the connector is created, and the ARN forms that name no live connector once
/// it exists.
struct Case {
    case: &'static str,
    request: Value,
}

#[tokio::test]
async fn an_arn_naming_no_live_voice_connector_is_refused_by_whichever_member_serves_the_call() {
    let rows: Vec<Case> = vec![
        Case {
            case: "a connector created with no tags",
            request: json!({ "Name": "plain-connector", "RequireEncryption": true }),
        },
        Case {
            case: "a connector created WITH tags, in another Region",
            request: json!({
                "Name": "tagged-connector",
                "RequireEncryption": false,
                "AwsRegion": "eu-west-1",
                "Tags": [{ "Key": "team", "Value": "voice" }],
            }),
        },
    ];

    for Case { case, request } in rows {
        let router = router();
        let (id, arn) = voice_connector(&router, case, &request).await;

        // While the connector exists, both members serve every tagging route for its own ARN.
        assert_served_by_both(&router, case, &arn).await;

        // Values that name no live connector, with the connector still there: the id under
        // another Region or account, the colon id separator, an id nothing minted (in the
        // modelled uuid form the service's own ARNs do not use), and the resource type with
        // no id at all.
        for (label, other) in [
            (
                "the id under another Region",
                format!("arn:aws:chime:ap-northeast-1:000000000000:vc/{id}"),
            ),
            (
                "the id under another account",
                format!("arn:aws:chime:us-east-1:111122223333:vc/{id}"),
            ),
            (
                "the id after the colon separator",
                format!("arn:aws:chime:us-east-1:000000000000:vc:{id}"),
            ),
            (
                "an id nothing minted",
                "arn:aws:chime:us-east-1:000000000000:vc/00000000-0000-4000-8000-000000000000"
                    .to_string(),
            ),
            (
                "the resource type with no id",
                "arn:aws:chime:us-east-1:000000000000:vc".to_string(),
            ),
        ] {
            assert_refused_by_both(&router, label, &other).await;
        }

        // And once the connector is deleted under them, its own ARN addresses nothing either:
        // the same refusal, from the same two members.
        let deleted = call(
            &router,
            "DELETE",
            VOICE_HOST,
            &format!("/voice-connectors/{id}"),
            None,
        )
        .await;
        assert_eq!(
            deleted.status, 204,
            "case {case:?}: expected DeleteVoiceConnector to answer 204, got {} with {:?}",
            deleted.status, deleted.body
        );
        assert_refused_by_both(&router, case, &arn).await;
    }
}
