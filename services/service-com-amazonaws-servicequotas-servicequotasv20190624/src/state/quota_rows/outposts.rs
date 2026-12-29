// SPDX-License-Identifier: CC0-1.0

//! AWS Outposts' published default-quota catalog.

use super::*;

/// AWS Outposts' published default-quota catalog.
///
/// SOURCE: AWS's published Service Quotas data for the `outposts` service code (what
/// `aws service-quotas list-aws-default-service-quotas --service-code outposts` reports), and
/// the recorded default-quota listing of that code for which `QuotaCode` each quota is published
/// under, the name AWS words it with, its limit, its `None` unit, that the planes are counted
/// per Region rather than account-wide and that both are adjustable.
///
/// Both rows are published under the `L-` code AWS mints for them, in the order the recorded
/// listing publishes them. They publish NO sentence: the text AWS publishes under either code is
/// not among the data available here and the two planes word nothing in common, so each row
/// carries the members that are sourced rather than a sentence worded in this file, and is
/// replaced the moment its own sentence can be sourced.
pub(in crate::state) fn outposts_quotas() -> Vec<QuotaRow> {
    vec![
        // The SITE plane of the account: the sites an account may register for its Outposts.
        quota("Outpost sites", 100.0).code("L-3D389D34"),
        // The Outpost plane of ONE site, counted on the site rather than on the account.
        quota("Outposts per site", 10.0).code("L-0B277C74"),
    ]
}
