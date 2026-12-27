// SPDX-License-Identifier: CC0-1.0

//! The idempotency token a call of this service that declares one takes, and what a request
//! stating none of it decides.
//!
//! Every create of this service declares `ClientToken` (`@idempotencyToken`, `@length` 1..64,
//! `@pattern ^[\u{0021}-\u{007E}]+$`), as does the rotation of a webhook credential. The model
//! does not mark the member `@required`, and the service requires it all the same: recorded on
//! the wire, a request stating it not at all is refused `400` `InvalidInputException` naming the
//! member, from the request alone and ahead of every resource the request names
//! ([`super::stated_client_token`]). What a STATED value decides — replay — is
//! `crate::state::idempotency_token_of`, so no two handlers can disagree about either half.
//!
//! A value the member DOES state is held to the member's own constraints: one outside its
//! `@length` or its `@pattern` — the empty string among them — is refused by those constraints at
//! the input-validation front door, in the constraint envelope every other bad value is stated in
//! ([`super::validation`]).
//!
//! The token a request states then decides replay: a retry carrying the token of an earlier call
//! replays that call's resource, and one carrying it with other parameters is the mismatch the
//! model names.
