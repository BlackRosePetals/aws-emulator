// SPDX-License-Identifier: CC0-1.0

//! The tags of a Chime SDK meeting ARN that names no live meeting, across the two services
//! that can serve a tagging call for it.
//!
//! The Amazon Chime family binds the three generic tagging routes (`GET /tags?arn=…`,
//! `POST /tags?operation=tag-resource`, `POST /tags?operation=untag-resource`) in five of
//! its six models, and nothing in a tag or untag request's `Parts` names a service: the
//! resource ARN travels in the request BODY. So a request that names a family endpoint host
//! is served by THAT endpoint, and one that names none — an SDK client pointed at the
//! emulator's own address — is served by the family's declared tagging owner, Chime SDK
//! Identity, whichever member's resource the ARN names.
//!
//! The rule under test: a meeting's tags live exactly as long as the meeting, so once
//! `DeleteMeeting` has run, every tagging call naming that `MeetingArn` is refused with the
//! modelled `BadRequestException` (HTTP 400) reporting the meeting id as invalid — from
//! BOTH members, because which one serves the call is a routing detail the client does not
//! choose. Before the delete the same calls are served, so the refusal is about the deleted
//! meeting and not about the route.
//!
//! The table spans what the rule generalises over: which of the three tagging routes is
//! called, which member serves it (addressed by the Chime SDK Meetings endpoint host, and
//! addressed with no family host at all), whether the meeting carried tags when it was
//! deleted, and which create minted it.
//!
//! The same holds for a meeting that NEVER existed, which
//! `an_arn_naming_no_live_meeting_is_refused_by_whichever_member_serves_the_tagging_call`
//! pins: the owner of a resource type publishes the ARNs of the resources of that type it
//! holds, so a sibling serving the call reads the owner's own refusal for an ARN of the type
//! that names none of them instead of taking the ARN at its word. Its rows span how an ARN of
//! the meeting type fails to name a live meeting — an id nothing ever minted, a live id under
//! another Region, under another account, and after the other id separator.

use serde_json::{json, Value};
use smithy_server_runtime::MultiServiceRouter;

// ONE mounted family, ONE signed request and ONE set of tagging routes per test binary: this
// suite drives `chime_family_wire.rs` rather than copying them.
use crate::chime_family_wire::{router, tagging_routes, EMULATOR_HOST, MEETINGS_HOST};

/// The message a tagging call naming a meeting the Chime SDK Meetings store holds no
/// meeting under is refused with.
const INVALID_MEETING_ID: &str = "Invalid meeting id";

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

/// One row: how the meeting is created and whether it carried tags when it was deleted.
struct Case {
    case: &'static str,
    path: &'static str,
    request: Value,
}

#[tokio::test]
async fn a_deleted_meetings_arn_is_refused_by_whichever_member_serves_the_tagging_call() {
    let rows: Vec<Case> = vec![
        Case {
            case: "a meeting created with no tags",
            path: "/meetings",
            request: json!({
                "ClientRequestToken": "tok-dead-plain",
                "MediaRegion": "us-east-1",
                "ExternalMeetingId": "ext-dead-plain",
            }),
        },
        Case {
            case: "a meeting created WITH tags",
            path: "/meetings",
            request: json!({
                "ClientRequestToken": "tok-dead-tagged",
                "MediaRegion": "eu-west-1",
                "ExternalMeetingId": "ext-dead-tagged",
                "Tags": [{ "Key": "team", "Value": "collab" }],
            }),
        },
        Case {
            case: "a meeting created with its attendees",
            path: "/meetings?operation=create-attendees",
            request: json!({
                "ClientRequestToken": "tok-dead-attendees",
                "MediaRegion": "us-east-1",
                "ExternalMeetingId": "ext-dead-attendees",
                "Attendees": [{ "ExternalUserId": "user-dead" }],
            }),
        },
    ];

    for row in rows {
        let Case {
            case,
            path,
            request,
        } = row;
        let router = router();

        let created = call(&router, "POST", MEETINGS_HOST, path, Some(&request)).await;
        assert_eq!(
            created.status, 200,
            "case {case:?}: expected the create to answer 200, got {} with {:?}",
            created.status, created.body
        );
        let meeting = created.body["Meeting"].clone();
        let meeting_id = meeting["MeetingId"]
            .as_str()
            .unwrap_or_else(|| panic!("case {case:?}: no MeetingId in {meeting:?}"))
            .to_string();
        let arn = meeting["MeetingArn"]
            .as_str()
            .unwrap_or_else(|| panic!("case {case:?}: no MeetingArn in {meeting:?}"))
            .to_string();

        // While the meeting is LIVE both members serve every tagging route, so the
        // refusals below are about the deleted meeting and not about the route.
        for host in [MEETINGS_HOST, EMULATOR_HOST] {
            for (operation, method, route, body) in tagging_routes(&arn) {
                let reply = call(&router, method, host, &route, body.as_ref()).await;
                assert!(
                    reply.status < 300,
                    "case {case:?} ({operation} at {host}, meeting live): expected it served, \
                     got {} {:?} with {:?}",
                    reply.status,
                    reply.code,
                    reply.body
                );
            }
        }

        let deleted = call(
            &router,
            "DELETE",
            MEETINGS_HOST,
            &format!("/meetings/{meeting_id}"),
            None,
        )
        .await;
        assert_eq!(
            deleted.status, 204,
            "case {case:?}: expected DeleteMeeting to answer 204, got {} with {:?}",
            deleted.status, deleted.body
        );

        // After the delete, every route is refused the same way from both members.
        for host in [MEETINGS_HOST, EMULATOR_HOST] {
            for (operation, method, route, body) in tagging_routes(&arn) {
                let reply = call(&router, method, host, &route, body.as_ref()).await;
                assert_eq!(
                    (
                        reply.status,
                        reply.code.as_str(),
                        reply.body["Message"].as_str()
                    ),
                    (400, "BadRequestException", Some(INVALID_MEETING_ID)),
                    "case {case:?} ({operation} at {host}, meeting deleted): expected the \
                     modelled 400 reporting the meeting id as invalid, got {} {:?} with {:?}",
                    reply.status,
                    reply.code,
                    reply.body
                );
            }
        }
    }
}

/// Assert that every tagging route refuses `resource_arn` with the Chime SDK Meetings refusal,
/// from BOTH members that can serve the call.
async fn assert_refused_by_both(router: &MultiServiceRouter, case: &str, resource_arn: &str) {
    for host in [MEETINGS_HOST, EMULATOR_HOST] {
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
                    Some(INVALID_MEETING_ID),
                ),
                "case {case:?} ({operation} at {host}, {resource_arn}): expected the modelled \
                 400 reporting the meeting id as invalid from whichever member serves the \
                 call, got {} {:?} with {:?}",
                reply.status,
                reply.code,
                reply.body
            );
        }
    }
}

#[tokio::test]
async fn an_arn_naming_no_live_meeting_is_refused_by_whichever_member_serves_the_tagging_call() {
    let router = router();

    let created = call(
        &router,
        "POST",
        MEETINGS_HOST,
        "/meetings",
        Some(&json!({
            "ClientRequestToken": "tok-absent",
            "MediaRegion": "us-east-1",
            "ExternalMeetingId": "ext-absent",
            "Tags": [{ "Key": "env", "Value": "dev" }],
        })),
    )
    .await;
    assert_eq!(
        created.status, 200,
        "expected CreateMeeting to answer 200, got {} with {:?}",
        created.status, created.body
    );
    let meeting = created.body["Meeting"].clone();
    let meeting_id = meeting["MeetingId"]
        .as_str()
        .unwrap_or_else(|| panic!("no MeetingId in {meeting:?}"))
        .to_string();
    let arn = meeting["MeetingArn"]
        .as_str()
        .unwrap_or_else(|| panic!("no MeetingArn in {meeting:?}"))
        .to_string();

    // While the meeting is live both members serve every tagging route for its OWN ARN, so
    // each refusal below is about the ARN and not about the route.
    for host in [MEETINGS_HOST, EMULATOR_HOST] {
        for (operation, method, route, body) in tagging_routes(&arn) {
            let reply = call(&router, method, host, &route, body.as_ref()).await;
            assert!(
                reply.status < 300,
                "({operation} at {host}, the live meeting's own ARN): expected it served, got \
                 {} {:?} with {:?}",
                reply.status,
                reply.code,
                reply.body
            );
        }
    }

    // Values of the meeting resource type that name no live meeting, with that meeting still
    // there: an id in the modelled `GuidString` form nothing ever minted, the live id under
    // another Region or account, and the live id after the other id separator an ARN's
    // resource field is written with.
    for (case, absent) in [
        (
            "an id nothing ever minted",
            "arn:aws:chime:us-east-1:000000000000:meeting/00000000-0000-4000-8000-000000000000"
                .to_string(),
        ),
        (
            "the live id under another Region",
            format!("arn:aws:chime:ap-northeast-1:000000000000:meeting/{meeting_id}"),
        ),
        (
            "the live id under another account",
            format!("arn:aws:chime:us-east-1:111122223333:meeting/{meeting_id}"),
        ),
        (
            "the live id after the colon separator",
            format!("arn:aws:chime:us-east-1:000000000000:meeting:{meeting_id}"),
        ),
    ] {
        assert_refused_by_both(&router, case, &absent).await;
    }
}
