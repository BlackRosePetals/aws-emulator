// SPDX-License-Identifier: CC0-1.0

//! Retired: the rule this suite drove — that a request stating `ClientToken` not at all is
//! SERVED — is not this service's rule. Recorded on the wire, a call whose input declares the
//! member refuses a request that states none of it, `400` `InvalidInputException`, from the
//! request alone and ahead of every resource the request names.
//!
//! The rule, and the cases that drive it over every call whose input declares the member — the
//! three creates and the rotation of a webhook credential — live in
//! `crate::an_idempotency_token_is_required`.
//!
//! `crate::idempotency_token_value_boundary` keeps the values the member may carry while it IS
//! stated and the envelope a value outside them earns; what a stated token REPLAYS lives in
//! `crate::a_create_replays_only_under_the_token_it_states`.
