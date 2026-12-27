// SPDX-License-Identifier: CC0-1.0

//! Whether a request STATES the idempotency token, and what the absence of that member costs it.
//!
//! The member is `ClientToken` (`@idempotencyToken`, `@length` 1..64,
//! `@pattern ^[\u{0021}-\u{007E}]+$`), declared on the input of the three creates — of an event
//! bus, of an EventSource and of a subscriber — and of the rotation of a webhook credential
//! (`smithy_query(query="operation", operation="CreateEventBus")`). The model does not mark it
//! `@required`, and the SERVICE does: recorded on the wire, a call whose input declares the
//! member and whose request states it not at all is refused `400` `InvalidInputException` with
//! [`CLIENT_TOKEN_REQUIRED_MESSAGE`].
//!
//! That refusal is read off the REQUEST alone, so each handler answers it before it resolves
//! anything the request names and before it touches the store: a create on a bus that does not
//! exist, stating no token, is this refusal rather than the not-found, and a create refused for
//! it mints nothing.
//!
//! A value the member DOES state is held to the member's own constraints first: one outside its
//! `@length` or its `@pattern` — the empty string among them — is refused by those constraints at
//! the input-validation front door, in the constraint envelope every other bad value is stated in.
//! What a stated token then decides is REPLAY, which is `crate::state::idempotency_token_of`.

/// The member a call that is idempotent on a token takes it in, spelled as this service's model
/// declares it.
pub const CLIENT_TOKEN_MEMBER: &str = "ClientToken";

/// The whole `Message` of the refusal a request that states no idempotency token earns.
///
/// FIXED text naming the member the request left out, as this service words it on the wire. The
/// ONE wording of that refusal, so the four calls that require the member cannot disagree about
/// it.
pub const CLIENT_TOKEN_REQUIRED_MESSAGE: &str = "ClientToken is required";

/// Whether a request states NO idempotency token: the member absent.
///
/// The ONE reading of that question for this service. A call whose input declares the member and
/// whose request answers `true` here is refused ([`CLIENT_TOKEN_REQUIRED_MESSAGE`]); a request
/// that states any value states the member, and what that value may be is the member's own
/// constraints' business.
#[must_use]
pub fn states_no_idempotency_token(client_token: Option<&str>) -> bool {
    client_token.is_none()
}

/// This service's refusal of a call that states no idempotency token, or `None` for a request
/// that states the member.
///
/// Built here rather than in each handler, so every call that requires the member answers the
/// same shape with the same sentence.
#[must_use]
pub fn client_token_refusal(
    client_token: Option<&str>,
) -> Option<crate::service::types_local::InvalidInputException> {
    states_no_idempotency_token(client_token).then(|| {
        crate::service::types_local::InvalidInputException {
            message: Some(CLIENT_TOKEN_REQUIRED_MESSAGE.to_string()),
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// RULE: the request stating the member not at all is the only one that states no token, and
    /// the only one refused for it; a request stating any value states the member, and what that
    /// value may be is the member's own constraints' business.
    #[test]
    fn only_the_absent_member_states_no_token() {
        let longest = "t".repeat(64);
        for (case, stated, states_none) in [
            ("the member absent", None, true),
            (
                "a token",
                Some("f81d4fae-7dec-11d0-a765-00a0c91e6bf6"),
                false,
            ),
            ("the shortest the member admits", Some("t"), false),
            (
                "the longest the member admits",
                Some(longest.as_str()),
                false,
            ),
            ("the empty string", Some(""), false),
            ("one space", Some(" "), false),
        ] {
            let actual = states_no_idempotency_token(stated);
            assert_eq!(
                actual, states_none,
                "case {case:?}: expected a request stating no token: {states_none}, got {actual}"
            );
            let refusal = client_token_refusal(stated);
            assert_eq!(
                refusal.is_some(),
                states_none,
                "case {case:?}: expected a refusal: {states_none}, got {refusal:?}"
            );
            if let Some(refused) = refusal {
                assert_eq!(
                    refused.message.as_deref(),
                    Some(CLIENT_TOKEN_REQUIRED_MESSAGE),
                    "case {case:?}: expected the service's own sentence"
                );
            }
        }
    }
}
