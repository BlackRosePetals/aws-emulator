// SPDX-License-Identifier: CC0-1.0

//! What a request that STATES no idempotency token does, and does not, cost the call it is.
//!
//! The member is `ClientToken` (`@idempotencyToken`, `@length` 1..64,
//! `@pattern ^[\u{0021}-\u{007E}]+$`), declared on the input of the three creates — of an event
//! bus, of an EventSource and of a subscriber — and of the rotation of a webhook credential
//! (`smithy_query(query="operation", operation="CreateEventBus")`). The model marks it
//! `@required` on none of them, so what a request stating the member not at all earns is not the
//! model's to say. Recorded behaviour is, and it is ONE answer for every create:
//!
//! * a CREATE is REFUSED for the member — of the event bus itself as much as of a resource on a
//!   bus, an EventSource or a subscriber: `InvalidInputException` (`@httpError` 400) stating the
//!   member's own name, decided from the request alone and therefore ahead of the store and of any
//!   resource the request names, so such a create naming a bus that is not there is refused for
//!   the member rather than for the bus, and a refused create mints nothing;
//! * a call that creates no resource — the rotation of a webhook credential — is answered by the
//!   resource it names whether or not it states one.
//!
//! That reading lives in one place, `crate::state::absent_idempotency_token_fault` beside
//! `crate::state::idempotency_token_of`, so no two handlers can disagree about either.
//!
//! What a STATED token is required FOR is REPLAY: a retry carrying the token of an earlier call
//! replays that call's resource, and one carrying it with other parameters is the mismatch the
//! model names.
//!
//! A value the member DOES state is held to the member's own constraints: one outside its
//! `@length` or its `@pattern` — the empty string among them — is refused by those constraints at
//! the input-validation front door, in the constraint envelope every other bad value is stated in
//! ([`super::validation`]), which is the refusal a STATED value earns.
