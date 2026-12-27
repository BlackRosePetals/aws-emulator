// SPDX-License-Identifier: CC0-1.0

//! What a request that STATES no idempotency token does, and does not, cost the call it is.
//!
//! The member is `ClientToken` (`@idempotencyToken`, `@length` 1..64,
//! `@pattern ^[\u{0021}-\u{007E}]+$`), declared on the input of the three creates — of an event
//! bus, of an EventSource and of a subscriber — and of the rotation of a webhook credential
//! (`smithy_query(query="operation", operation="CreateEventBus")`). The model marks it `@required`
//! on none of them, and its own documentation says the field may be omitted ("The SDK generates
//! one automatically when the field is omitted"), so a request stating the member not at all
//! breaks no rule of this API: every one of those calls is SERVED, and mints — or rotates — what
//! it would have with a token.
//!
//! What the absence costs is REPLAY, and nothing else. A resource minted under no token carries no
//! token to be matched against, so no later call replays it: a repeat of a tokenless create is the
//! name collision the model declares (`ResourceAlreadyExistsException`) rather than the earlier
//! resource handed back again. That reading lives in `crate::state::idempotency_token_of`, the ONE
//! place this service decides which call is idempotent on which token, so no two handlers can
//! disagree about it.
//!
//! A value the member DOES state is held to the member's own constraints: one outside its
//! `@length` or its `@pattern` — the empty string among them — is refused by those constraints at
//! the input-validation front door, in the constraint envelope every other bad value is stated in
//! ([`super::validation`]), which is the only refusal this member earns.
