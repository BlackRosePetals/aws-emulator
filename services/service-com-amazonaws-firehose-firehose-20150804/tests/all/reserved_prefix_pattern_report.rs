// SPDX-License-Identifier: CC0-1.0

//! The EXPRESSION a constraint report quotes for a member whose `@pattern` opens with a
//! negative look-ahead, over the `awsJson1_1` wire.
//!
//! The rule under test: a look-ahead over a LITERAL standing behind the start anchor
//! excludes a reserved PREFIX — a namespace held back from a caller — rather than
//! describing what the value is written with, so the clause states the rest of the
//! expression as the model spells it, anchors included, and leaves that look-ahead out. A
//! look-ahead over anything else is a clause about the value itself and is quoted as
//! spelled.
//!
//! `TagKey` (`smithy_query(query="shape", shape="TagKey")`:
//! `^(?!aws:)[\p{L}\p{Z}\p{N}_.:\/=+\-@%]*$`) is the one shape of this service whose
//! expression opens with such a look-ahead, and it is reached through every member that
//! takes a tag key, so the rows below span those members and the ways a key can break the
//! constraint — a character the class leaves out, a length past the bound, and the
//! reserved prefix itself. `HttpEndpointName`'s `^(?!\s*$).+$` is the contrast: its
//! look-ahead is about the value, and the clause keeps it.
//!
//! The harness (`Emulator`, `error_code`, `error_message`) is the lifecycle suite's, and
//! the tag helpers are the listing suite's, so every request goes through the same real
//! router.

use serde_json::{json, Value};

use crate::delivery_stream_lifecycle::{error_code, error_message, s3_configuration, Emulator};
use crate::delivery_stream_tags::{create_tagged, owned};
// The clause one `@pattern` constraint states is the `refusal_messages` suite's wording, so
// both suites state one constraint in one sentence.
use crate::refusal_messages::must_match;

/// `TagKey`'s expression as a constraint clause quotes it: the characters a key may be
/// written with, anchored as the model spells them, and no look-ahead.
const REPORTED: &str = r"^[\p{L}\p{Z}\p{N}_.:\/=+\-@%]*$";

/// The look-ahead the model spells in front of that class, which no clause states.
const PREFIX_EXCLUSION: &str = "(?!aws:)";

/// A tag key the constraint does not admit, one way per row.
struct KeyCase {
    reason: &'static str,
    key: String,
    /// Whether the way the key breaks the constraint is the `@pattern` — its character
    /// class or the prefix its look-ahead excludes — rather than the `@length` bound. A
    /// NAMED member quotes the expression only for a value that broke it; a list ELEMENT
    /// has no member name of its own, so its clause states the element's whole constraint
    /// set either way.
    breaks_the_pattern: bool,
    /// Whether the way it breaks it is the reserved PREFIX, which a paging cursor is not
    /// judged by at all, because a cursor writes no key.
    reserved_prefix: bool,
}

fn keys_outside_the_constraint() -> Vec<KeyCase> {
    vec![
        KeyCase {
            reason: "a character the class leaves out",
            key: "ke!y".to_string(),
            breaks_the_pattern: true,
            reserved_prefix: false,
        },
        KeyCase {
            reason: "a bracket the class leaves out",
            key: "ke[y".to_string(),
            breaks_the_pattern: true,
            reserved_prefix: false,
        },
        // `TagKey` is `@length(1..128)`: one past the ceiling breaks the bound and not the
        // expression, which the element clause states alongside the bound regardless.
        KeyCase {
            reason: "one character past the length ceiling",
            key: "k".repeat(129),
            breaks_the_pattern: false,
            reserved_prefix: false,
        },
        KeyCase {
            reason: "the reserved prefix the look-ahead excludes",
            key: "aws:owner".to_string(),
            breaks_the_pattern: true,
            reserved_prefix: true,
        },
    ]
}

#[tokio::test]
async fn a_reserved_prefix_look_ahead_is_left_out_of_the_quoted_expression() {
    let emulator = Emulator::new();
    create_tagged(&emulator, "quoted-pattern", &owned(&[("env", "prod")])).await;

    for case_row in keys_outside_the_constraint() {
        let key = case_row.key.as_str();
        // Every member that takes a tag key, as a list ELEMENT and as a NAMED member: the
        // quoted expression is the SHAPE's, so the member may not change it. The third
        // member of the tuple is whether this request's clause quotes the expression at all.
        let mut requests: Vec<(&str, Value, bool)> = vec![
            (
                "UntagDeliveryStream",
                json!({ "DeliveryStreamName": "quoted-pattern", "TagKeys": [key] }),
                true,
            ),
            (
                "TagDeliveryStream",
                json!({
                    "DeliveryStreamName": "quoted-pattern",
                    "Tags": [{ "Key": key, "Value": "v" }],
                }),
                case_row.breaks_the_pattern,
            ),
        ];
        if !case_row.reserved_prefix {
            // The paging cursor writes no key, so only the CHARACTER clause of the
            // expression is applied to it and a cursor inside the reserved namespace is
            // answered with the tags behind it.
            requests.push((
                "ListTagsForDeliveryStream",
                json!({
                    "DeliveryStreamName": "quoted-pattern",
                    "ExclusiveStartTagKey": key,
                }),
                case_row.breaks_the_pattern,
            ));
        }
        for (operation, request, quotes_the_expression) in requests {
            let case = format!("{operation} with {} ({key:?})", case_row.reason);
            let (status, refused) = emulator.call(operation, request).await;
            assert_eq!(status, 400, "case {case:?}: got {status} {refused:?}");
            let message = error_message(&refused);
            let expected = must_match(REPORTED);
            assert_eq!(
                message.contains(&expected),
                quotes_the_expression,
                "case {case:?}: expected the clause {expected:?} to be \
                 {quotes_the_expression}, got {message:?}"
            );
            assert!(
                !message.contains(PREFIX_EXCLUSION),
                "case {case:?}: the reserved-prefix look-ahead is not quoted, got \
                 {message:?}"
            );
        }
    }
}

#[tokio::test]
async fn a_look_ahead_about_the_value_itself_is_quoted_as_the_model_spells_it() {
    let emulator = Emulator::new();

    // `HttpEndpointName` admits any value except a blank one
    // (`smithy_query(query="shape", shape="HttpEndpointName")`: `^(?!\s*$).+$`): the
    // look-ahead is a clause about the value, so the quoted expression keeps it — less the
    // end anchor the trailing run of any character already reaches.
    let (status, refused) = emulator
        .call(
            "CreateDeliveryStream",
            json!({
                "DeliveryStreamName": "blank-endpoint-name",
                "HttpEndpointDestinationConfiguration": {
                    "EndpointConfiguration": {
                        "Url": "https://example.com/firehose",
                        "Name": "   ",
                    },
                    "S3Configuration": s3_configuration(),
                },
            }),
        )
        .await;
    assert_eq!(status, 400, "got {status} {refused:?}");
    let code = error_code(&refused);
    assert_eq!(
        code, "ValidationException",
        "expected the request-shape code, got {code:?} in {refused:?}"
    );
    let message = error_message(&refused);
    let expected = must_match(r"^(?!\s*$).+");
    assert!(
        message.contains(&expected),
        "expected the clause {expected:?}, got {message:?}"
    );
}
