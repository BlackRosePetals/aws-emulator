// SPDX-License-Identifier: CC0-1.0

//! AWS Marketplace Agreement Service's published default-quota catalog.

use super::*;

/// The sentence this service publishes for a plane counted PER RESOURCE of an account: the
/// counted-plane form with what the row counts in it, closed on the resource and the account
/// the plane is counted for.
///
/// SOURCE: the recorded default-quota listing of `marketplaceagreement`, which states exactly
/// this sentence for its active-agreement plane with `active agreements` in it. It is the
/// wording of the whole per-resource class this service publishes, so one constructor fills it
/// and two rows of the class cannot drift apart.
fn per_resource_plane(code: &str, quota_name: &str, counted: &str, limit: f64) -> QuotaRow {
    quota(quota_name, limit).code(code).describe(&format!(
        "The maximum number of {counted} that you can create per resource per account."
    ))
}

/// AWS Marketplace Agreement Service's published default-quota catalog.
///
/// SOURCE: AWS's published Service Quotas data for the `marketplaceagreement` service code
/// (what `aws service-quotas list-aws-default-service-quotas --service-code
/// marketplaceagreement` reports), and the recorded default-quota listing of that code for
/// which `QuotaCode` each quota is published under, the name AWS words it with, its limit, its
/// `None` unit, that it is counted per Region rather than account-wide, which of the rows is
/// published as NOT adjustable, and the sentence published under the active-agreement code.
///
/// Every row is published under the `L-` code AWS mints for it, in the order the recorded
/// listing publishes them: the agreement plane of one resource, the two proposal CEILINGS and
/// the free-trial plane of one resource.
pub(in crate::state) fn marketplaceagreement_quotas() -> Vec<QuotaRow> {
    vec![
        // The agreement plane of ONE resource: the agreements that may be active against a
        // resource at a time, published with the sentence this service words that class with.
        per_resource_plane(
            "L-F1BF419D",
            "Active agreements per resource",
            "active agreements",
            100.0,
        ),
        // The two proposal CEILINGS — the value an agreement reached from a targeted proposal
        // may carry, and the value one reached from a general proposal may carry. They are a
        // VALUE rather than a count of resources, so neither takes the counted-plane sentence
        // of the class above, and this service publishes no SOURCED row of their shape to take
        // a class wording from: each therefore publishes its limit and no sentence rather than
        // one worded in this file, and each is replaced the moment its own sentence can be
        // sourced.
        quota("Agreement value for targeted proposal", 1_000_000_000.0).code("L-A67D6489"),
        quota("Agreement value for general proposal", 1_000_000.0).code("L-C00A36D2"),
        // The free-trial plane of ONE resource, which this service publishes as NOT
        // adjustable: the same shape as the agreement plane above, so it carries that class's
        // sentence with what this row counts in it rather than publishing none, and it is
        // replaced the moment the sentence published under its own code can be sourced.
        per_resource_plane("L-1D52CF88", "Free trials per resource", "free trials", 1.0).fixed(),
    ]
}
