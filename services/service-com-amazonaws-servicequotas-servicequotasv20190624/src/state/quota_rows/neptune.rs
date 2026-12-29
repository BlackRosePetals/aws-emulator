// SPDX-License-Identifier: CC0-1.0

//! Amazon Neptune's published default-quota catalog.

use super::*;

/// Amazon Neptune's published default-quota catalog.
///
/// SOURCE: AWS's published Service Quotas data for the `neptune` service code (what
/// `aws service-quotas list-aws-default-service-quotas --service-code neptune` reports), and
/// the recorded default-quota listing of that code for which `QuotaCode` each quota is
/// published under, the name AWS words it with, its limit, its `None` unit, that every one of
/// these planes is adjustable and the sentence published under the DB-instance code.
///
/// Every row is published under the `L-` code AWS mints for it, in the order the recorded
/// listing publishes them. This service's catalog runs past these rows — the event-subscription
/// plane among them — and the rest of it names no code this catalog can cite for the quota it
/// names; the code is the only thing that says which plane a row is for, so those rows are left
/// to the default-quota-set gap rather than published under a code guessed at here, the way
/// [`super::memorydb_quotas`] leaves the rest of that service's catalog.
pub(in crate::state) fn neptune_quotas() -> Vec<QuotaRow> {
    vec![
        // The DB-INSTANCE plane of the account, published with the sentence the recorded
        // listing states for it: the counted-plane form around the plane's own name, which is
        // the form every row of this catalog is published in.
        counted_plane("DB instances", "DB instances", 40.0).code("L-368A3E00"),
        // The cluster-ENDPOINT plane of ONE DB cluster, so its sentence names the cluster the
        // endpoints are counted on rather than the account.
        counted_plane(
            "Cluster endpoints per DB cluster",
            "cluster endpoints per DB cluster",
            5.0,
        )
        .code("L-A425F59F"),
        // The RESERVED DB-instance plane of the account, counted at the same limit as its
        // instances.
        counted_plane("Reserved DB instances", "reserved DB instances", 40.0).code("L-22818E49"),
        // The DB-CLUSTER plane of the account.
        counted_plane("DB clusters", "DB clusters", 40.0).code("L-6D17A5A2"),
        // The manual-SNAPSHOT plane of the account's DB clusters, published under the name
        // AWS words it with — the plural of the possessive is AWS's own spelling, which a row
        // publishes as published rather than corrected, because the name is what a client
        // matches a quota by.
        counted_plane(
            "DB cluster manuals snapshots",
            "DB cluster manuals snapshots",
            100.0,
        )
        .code("L-D6543DBD"),
    ]
}
