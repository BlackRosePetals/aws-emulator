// SPDX-License-Identifier: CC0-1.0

//! The `Tags` a Chime SDK Identity CREATE carries, against the family's shared tag directory.
//!
//! RULE under test: a create that carries `Tags` persists them in the family's shared,
//! ARN-keyed tag directory, which stores a merge of what the resource already carries and
//! what the request sends and refuses the write OUTRIGHT — storing none of the pairs — when
//! that merge would take the resource past the tag count the family's `TagList` is bounded
//! by. The create reports created only when the pairs were stored: a refused write is the
//! `ResourceLimitExceededException` (HTTP 400) each of these creates declares, carrying the
//! count the merge would have reached, and the refused create leaves nothing behind — no
//! resource, no spent `ClientRequestToken`, and the tags the resource already carried exactly
//! as they were.
//!
//! Why this is a CROSS-SERVICE suite: the two members that bind the shared `/tags` routes have
//! to answer ONE write against ONE directory the same way. The member that OWNS an
//! `AppInstanceUser` refuses a tagging call for an ARN of its own kinds it holds no resource
//! under, and a SIBLING binding those same routes — which cannot read the owner's store —
//! answers that very refusal, because the owner states the kinds it mints in the shared
//! directory as it is mounted; so the create's refusal is checked against the answer of each of
//! them for the same write.
//!
//! The tags an ARN already carries are SEEDED straight into the shared directory here, through
//! the owner's own statement of that write (`state::write_tags`), because no tagging call can
//! leave them there: an `AppInstanceUser`'s ARN is its instance's ARN plus the
//! `AppInstanceUserId` the caller chose, so it is known before the user exists, and every
//! member refuses a tagging call naming it while nothing is held under it. What the rows
//! exercise is the create's own merge against a directory that already holds tags for the ARN
//! it mints.
//!
//! The table spans what the rule generalises over: how many tags the ARN already carries
//! (none, short of the maximum, one short of it, at it), how many the create sends (one, a
//! few, the whole `TagList`), and whether the keys it sends are new to the resource or ones it
//! already carries — which is the difference between a merge that grows the set and one that
//! only RE-VALUES it, and so between a create that is refused and one that is not.
//! `CreateAppInstance` and `CreateAppInstanceBot` carry the same create-time `Tags` over an
//! ARN that carries a freshly minted uuid, where no earlier tagging call can have addressed
//! it; they are exercised for the stored side of the rule.

use std::collections::BTreeMap;

use serde_json::json;
use smithy_server_runtime::MultiServiceRouter;

use service_com_amazonaws_chimesdkidentity_chimeidentityservice::state as identity_state;
use service_com_amazonaws_chimesdkidentity_chimeidentityservice::state::app_instance_user_arn;

// ONE mounted family, ONE signed request and ONE answer reader per test binary: this suite
// drives `chime_family_wire.rs` rather than copying them.
use crate::chime_family_wire::{
    app_instance, call, router, router_and_engine, tag_list, Reply, IDENTITY_HOST, MESSAGING_HOST,
};

/// How many tags one Chime resource carries at once, and so the most a create can leave on
/// one: the identity model bounds `TagList` at 50 members
/// (`smithy_query(query="operation",operation="CreateAppInstanceUser")`: `Tags` ->
/// `TagList, len 1..50`), which is the per-resource maximum the whole family shares.
const MAX_TAGS_PER_RESOURCE: usize = 50;

/// `CreateAppInstanceUser` with `tags` (sent only when non-empty, `TagList` being
/// `@length(min: 1)`), under the caller's token.
async fn create_user(
    router: &MultiServiceRouter,
    instance: &str,
    user_id: &str,
    token: &str,
    tags: &[(String, String)],
) -> Reply {
    let mut request = json!({
        "AppInstanceArn": instance,
        "AppInstanceUserId": user_id,
        "Name": user_id,
        "ClientRequestToken": token,
    });
    if !tags.is_empty() {
        request["Tags"] = tag_list(tags);
    }
    call(
        router,
        "POST",
        IDENTITY_HOST,
        "/app-instance-users",
        Some(&request),
    )
    .await
}

/// `TagResource` over the shared route, addressed at `host`.
async fn tag_resource(
    router: &MultiServiceRouter,
    host: &str,
    arn: &str,
    pairs: &[(String, String)],
) -> Reply {
    call(
        router,
        "POST",
        host,
        "/tags?operation=tag-resource",
        Some(&json!({ "ResourceARN": arn, "Tags": tag_list(pairs) })),
    )
    .await
}

/// The tags the directory reports for `arn`, read through the member addressed at `host`.
async fn listed_tags(
    router: &MultiServiceRouter,
    host: &str,
    arn: &str,
) -> (u16, BTreeMap<String, String>) {
    let reply = call(
        router,
        "GET",
        host,
        &format!("/tags?arn={}", crate::query_wire::form_encode(arn)),
        None,
    )
    .await;
    let tags = reply.body["Tags"]
        .as_array()
        .map(|entries| {
            entries
                .iter()
                .filter_map(|tag| {
                    Some((
                        tag["Key"].as_str()?.to_string(),
                        tag["Value"].as_str()?.to_string(),
                    ))
                })
                .collect()
        })
        .unwrap_or_default();
    (reply.status, tags)
}

/// `DescribeAppInstanceUser` by ARN.
async fn describe_user(router: &MultiServiceRouter, arn: &str) -> Reply {
    call(
        router,
        "GET",
        IDENTITY_HOST,
        &format!(
            "/app-instance-users/{}",
            crate::query_wire::form_encode(arn)
        ),
        None,
    )
    .await
}

/// `count` pairs under distinct keys, named by `prefix` so a row can say which of them the
/// resource already carried.
fn pairs(prefix: &str, count: usize, value: &str) -> Vec<(String, String)> {
    (0..count)
        .map(|index| (format!("{prefix}-{index:02}"), value.to_string()))
        .collect()
}

/// One row of the table: the tags the ARN already carries and the tags the create sends.
struct Case {
    case: &'static str,
    /// A per-row suffix, so each row's resources and tokens are its own.
    id: &'static str,
    /// How many tags the sibling member writes for the user's ARN before it exists.
    held: usize,
    /// How many of the create's own `Tags` repeat a key the resource already carries, and so
    /// only re-value it.
    revalued: usize,
    /// How many of the create's own `Tags` carry a key new to the resource.
    added: usize,
    /// The tag count the merge reaches, which decides the answer and is what a refusal
    /// reports.
    merged: usize,
}

#[tokio::test]
async fn a_create_stores_its_tags_or_is_refused_with_none_of_them_stored() {
    let rows = [
        Case {
            case: "nothing held, one tag created",
            id: "r1",
            held: 0,
            revalued: 0,
            added: 1,
            merged: 1,
        },
        Case {
            case: "nothing held, the whole TagList created",
            id: "r2",
            held: 0,
            revalued: 0,
            added: MAX_TAGS_PER_RESOURCE,
            merged: MAX_TAGS_PER_RESOURCE,
        },
        Case {
            case: "one short of the maximum held, one new key created",
            id: "r3",
            held: MAX_TAGS_PER_RESOURCE - 1,
            revalued: 0,
            added: 1,
            merged: MAX_TAGS_PER_RESOURCE,
        },
        Case {
            case: "at the maximum, a key it already carries re-valued",
            id: "r4",
            held: MAX_TAGS_PER_RESOURCE,
            revalued: 1,
            added: 0,
            merged: MAX_TAGS_PER_RESOURCE,
        },
        Case {
            case: "at the maximum, three keys it already carries re-valued",
            id: "r5",
            held: MAX_TAGS_PER_RESOURCE,
            revalued: 3,
            added: 0,
            merged: MAX_TAGS_PER_RESOURCE,
        },
        Case {
            case: "at the maximum, one new key created",
            id: "r6",
            held: MAX_TAGS_PER_RESOURCE,
            revalued: 0,
            added: 1,
            merged: MAX_TAGS_PER_RESOURCE + 1,
        },
        Case {
            case: "two short of the maximum, three new keys created",
            id: "r7",
            held: MAX_TAGS_PER_RESOURCE - 2,
            revalued: 0,
            added: 3,
            merged: MAX_TAGS_PER_RESOURCE + 1,
        },
        Case {
            case: "at the maximum, one key re-valued and one new key created",
            id: "r8",
            held: MAX_TAGS_PER_RESOURCE,
            revalued: 1,
            added: 1,
            merged: MAX_TAGS_PER_RESOURCE + 1,
        },
        Case {
            case: "well short of the maximum, the whole TagList created",
            id: "r9",
            held: 10,
            revalued: 0,
            added: MAX_TAGS_PER_RESOURCE,
            merged: 10 + MAX_TAGS_PER_RESOURCE,
        },
    ];

    for Case {
        case,
        id,
        held,
        revalued,
        added,
        merged,
    } in rows
    {
        let (router, shared_engine) = router_and_engine();
        let instance = app_instance(&router, &format!("instance-{id}")).await;
        let user_id = format!("alice-{id}");
        let arn = app_instance_user_arn(&instance, &user_id);

        // What the ARN already carries, seeded into the one directory both members read: no
        // tagging call can put tags there, because every member refuses a call naming an ARN
        // the owner holds no resource under (asserted below).
        let before = pairs("held", held, "before");
        if !before.is_empty() {
            let directory = identity_state::chime_tags(&*shared_engine)
                .expect("the shared engine holds the family's tag directory");
            let seeded = identity_state::write_tags(&mut directory.lock(), &arn, before.clone());
            assert!(
                seeded.is_ok(),
                "case {case:?}: expected the {held} tags the ARN starts with to be seeded for \
                 {arn}"
            );
        }

        // The create's own `Tags`: keys the resource already carries (re-valued) and keys new
        // to it (which are what can grow the set past its maximum).
        let mut sent = pairs("held", revalued, "after");
        sent.extend(pairs("added", added, "created"));

        let created = create_user(&router, &instance, &user_id, &format!("tok-{id}"), &sent).await;

        if merged <= MAX_TAGS_PER_RESOURCE {
            assert_eq!(
                (created.status, created.body["AppInstanceUserArn"].as_str()),
                (201, Some(arn.as_str())),
                "case {case:?}: expected the create to answer 201 with {arn}, got {} {:?}",
                created.status,
                created.body
            );

            // The merge: every key the resource held, re-valued where the create sent that
            // key, plus every key the create added.
            let mut expected: BTreeMap<String, String> = before.iter().cloned().collect();
            expected.extend(sent.iter().cloned());
            let (status, listed) = listed_tags(&router, IDENTITY_HOST, &arn).await;
            assert_eq!(
                (status, &listed),
                (200, &expected),
                "case {case:?}: expected the directory to report the merged {merged} tags, \
                 got {status} {listed:?}"
            );

            let described = describe_user(&router, &arn).await;
            assert_eq!(
                (
                    described.status,
                    described.body["AppInstanceUser"]["AppInstanceUserArn"].as_str()
                ),
                (200, Some(arn.as_str())),
                "case {case:?}: expected the created user to read back, got {} {:?}",
                described.status,
                described.body
            );
            continue;
        }

        // Past the maximum the directory stores NONE of the pairs, so the create is the
        // modelled resource-limit refusal carrying the count the merge would have reached.
        let expected_refusal = (
            400,
            "ResourceLimitExceededException".to_string(),
            "ResourceLimitExceeded".to_string(),
            format!(
                "{merged} tags were requested for {arn}, which is more than the maximum of \
                 {MAX_TAGS_PER_RESOURCE} tags per resource"
            ),
        );
        assert_eq!(
            created.refusal(),
            expected_refusal,
            "case {case:?}: expected the create to answer the modelled resource-limit \
             refusal, got {} {:?} {:?}",
            created.status,
            created.error_type,
            created.body
        );

        // The same write over the shared tagging route, addressed at the SIBLING while the
        // user does not exist, earns the OWNER's absent-resource refusal instead: the owner
        // states the kinds it mints in the shared directory as it is mounted, so the sibling
        // — which cannot read the owner's store — answers the owner's class, `Code` and
        // sentence rather than taking the ARN at its word. One ARN, one verdict, whichever
        // member serves the call; the resource-limit refusal is what the write earns once the
        // resource exists (below).
        let tagged = tag_resource(&router, MESSAGING_HOST, &arn, &sent).await;
        assert_eq!(
            tagged.refusal(),
            (
                400,
                "BadRequestException".to_string(),
                "NotFound".to_string(),
                format!("resource {arn} does not exist"),
            ),
            "case {case:?}: expected the sibling to answer the owner's refusal for an ARN the \
             owner holds no resource under, got {} {:?} {:?}",
            tagged.status,
            tagged.error_type,
            tagged.body
        );

        // Nothing of the refused create is left: the tags the ARN carried are exactly as they
        // were, no user was stored under the id, and the token it was presented with was not
        // spent — the same token creates the user once the request fits. The tags are read out
        // of the shared directory itself, because no member serves a tagging call for an ARN
        // the owner holds no resource under.
        let expected_before: BTreeMap<String, String> = before.iter().cloned().collect();
        let listed: BTreeMap<String, String> = identity_state::chime_tags(&*shared_engine)
            .expect("the shared engine holds the family's tag directory")
            .lock()
            .tags_of(&arn)
            .into_iter()
            .collect();
        assert_eq!(
            &listed, &expected_before,
            "case {case:?}: expected the {held} tags the ARN carried to be untouched, got \
             {listed:?}"
        );

        let described = describe_user(&router, &arn).await;
        assert_eq!(
            (
                described.status,
                described.body["Code"].as_str(),
                described.body.get("AppInstanceUser").is_some()
            ),
            (400, Some("NotFound"), false),
            "case {case:?}: expected no user stored under the refused create's id, got {} {:?}",
            described.status,
            described.body
        );

        let again = create_user(&router, &instance, &user_id, &format!("tok-{id}"), &[]).await;
        assert_eq!(
            (again.status, again.body["AppInstanceUserArn"].as_str()),
            (201, Some(arn.as_str())),
            "case {case:?}: expected the refused create's token and id to be free, got {} {:?}",
            again.status,
            again.body
        );

        // With the user live, the OWNER's own tagging route answers that same refused write
        // the same way: the create and the tagging call are one write against one directory.
        let owner_tagged = tag_resource(&router, IDENTITY_HOST, &arn, &sent).await;
        assert_eq!(
            owner_tagged.refusal(),
            expected_refusal,
            "case {case:?}: expected the owner's TagResource to answer the create's refusal \
             for the same write, got {} {:?} {:?}",
            owner_tagged.status,
            owner_tagged.error_type,
            owner_tagged.body
        );
    }
}

#[tokio::test]
async fn an_instance_and_a_bot_store_the_tags_their_creates_carry() {
    // `CreateAppInstance` and `CreateAppInstanceBot` mint an ARN carrying a fresh uuid, so no
    // earlier tagging call can have addressed it and their merge is the request itself: the
    // whole `TagList` is stored and read back through the shared route.
    let router = router();
    let instance_tags = pairs("instance", MAX_TAGS_PER_RESOURCE, "created");
    let created = call(
        &router,
        "POST",
        IDENTITY_HOST,
        "/app-instances",
        Some(&json!({
            "Name": "tagged-instance",
            "ClientRequestToken": "tok-instance",
            "Tags": tag_list(&instance_tags),
        })),
    )
    .await;
    assert_eq!(
        created.status, 201,
        "case \"a tagged app instance\": expected 201, got {} {:?}",
        created.status, created.body
    );
    let instance = created.body["AppInstanceArn"]
        .as_str()
        .unwrap_or_else(|| {
            panic!(
                "case \"a tagged app instance\": no AppInstanceArn in {:?}",
                created.body
            )
        })
        .to_string();

    let bot_tags = pairs("bot", 3, "created");
    let created_bot = call(
        &router,
        "POST",
        IDENTITY_HOST,
        "/app-instance-bots",
        Some(&json!({
            "AppInstanceArn": instance,
            "Name": "tagged-bot",
            "ClientRequestToken": "tok-bot",
            "Tags": tag_list(&bot_tags),
            "Configuration": {
                "Lex": {
                    "LexBotAliasArn":
                        "arn:aws:lex:us-west-2:123456789012:bot-alias/BOTIDAAAAA/ALIASAAAAA",
                    "LocaleId": "en_US",
                    "InvokedBy": { "StandardMessages": "ALL", "TargetedMessages": "ALL" },
                }
            },
        })),
    )
    .await;
    assert_eq!(
        created_bot.status, 201,
        "case \"a tagged app instance bot\": expected 201, got {} {:?}",
        created_bot.status, created_bot.body
    );
    let bot = created_bot.body["AppInstanceBotArn"]
        .as_str()
        .unwrap_or_else(|| {
            panic!(
                "case \"a tagged app instance bot\": no AppInstanceBotArn in {:?}",
                created_bot.body
            )
        })
        .to_string();

    for (case, arn, expected) in [
        ("a tagged app instance", instance.as_str(), &instance_tags),
        ("a tagged app instance bot", bot.as_str(), &bot_tags),
    ] {
        let expected: BTreeMap<String, String> = expected.iter().cloned().collect();
        let (status, listed) = listed_tags(&router, IDENTITY_HOST, arn).await;
        assert_eq!(
            (status, &listed),
            (200, &expected),
            "case {case:?}: expected its create-time tags to be stored, got {status} {listed:?}"
        );
    }
}
