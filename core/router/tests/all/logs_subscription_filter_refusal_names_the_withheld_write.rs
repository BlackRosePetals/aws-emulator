// SPDX-License-Identifier: CC0-1.0

//! Retired suite, intentionally empty — the third of four drivings of ONE rule, after
//! `logs_subscription_probe_refusal_wording.rs`.
//!
//! What it held: what the authorization answer in a `PutSubscriptionFilter` refusal SAYS when a
//! document in force withheld the test delivery — the session the write is made as, the action the
//! destination's service authorizes it under, the destination resource, and which document withheld
//! it — over the document that withheld it, the form of the role, and both vendors.
//!
//! Where that rule is asserted now:
//!
//! * `logs_subscription_filter_refusal_separates_grant_from_stream.rs` states the same sentence —
//!   the session of the configuration's own role, the action, the destination resource and the
//!   statement that said no, against the default deny where nothing granted the write — and grades
//!   WHICH of the two sentences each configuration earns, over a role with no permissions at all,
//!   permissions stated inline and through an attached managed policy, the write on another
//!   stream, the batch sibling of the write, an action of another service, an explicit deny, the
//!   write itself, every action on every resource, and a role this service may not assume;
//! * `logs_subscription_filter_refusal_until_the_write_is_granted.rs` states it again over the
//!   grant being written while the configuration is retried;
//! * `logs_subscription_filter_test_delivery_authorization.rs` grades WHICH configurations the rule
//!   serves and refuses, builds the session ARN every one of these reads, and owns the harness and
//!   the wordings — including the reason clause an explicit `Deny` in one of the role's own
//!   documents is refused by.
//!
//! Two rows of this suite are, with this retirement, asserted nowhere in this directory, and are
//! recorded here rather than implied to be covered: a `Deny` in the DESTINATION's own resource
//! policy (the siblings drive that policy as a grant alone), and a session named from a role held
//! under an IAM path. Both belong in the table of the suite that grades which sentence a
//! configuration earns, where they are rows rather than new compiled scaffolding.
//!
//! The file is left without items because this crate's one integration-test target links every
//! service crate, and its compiled code has to stay inside the link budget: a further driving of a
//! rule three suites already span is where that reach is bought most cheaply.
