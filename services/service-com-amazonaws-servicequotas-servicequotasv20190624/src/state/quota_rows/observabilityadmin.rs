// SPDX-License-Identifier: CC0-1.0

//! Amazon CloudWatch Observability Admin's published default-quota catalog.

use super::*;

/// The name `AWS/Usage` publishes this plane's API call counts under, which is the `Service`
/// dimension of every metered row below.
///
/// SOURCE: the `Service` dimension of the `AWS/Usage` `CallCount` metric the recorded
/// default-quota listing of `observabilityadmin` carries on its metered rate row. The telemetry
/// plane is listed under a `ServiceCode` of its own while the series its rates are measured on
/// are CloudWatch's, so the dimension is CloudWatch's display name rather than this plane's
/// code or the name the inventory registers it under (see [`aws_usage_metric`]).
const OBSERVABILITY_ADMIN_USAGE_SERVICE: &str = "CloudWatch";

/// One per-API THROTTLE quota of this service: the transactions per second it serves calls of
/// one operation at, metered by that operation's `AWS/Usage` call count.
///
/// Every member of such a row but the operation's own name and the rate is the same across the
/// class — the name is `<Api> throttle limit in transactions per second`, the window is one
/// second and this service publishes the class as NOT adjustable — so one constructor fills
/// them and two rows of the class cannot drift apart, the way [`super::events_request_rate`]
/// does for the service whose rate rows carry the same name form.
///
/// The row publishes NO sentence: the text AWS publishes under these codes is not among the
/// data available here and this service states none of its own, so a row of the class carries
/// the members that are sourced rather than a sentence another service's class is worded with.
fn throttle_limit(code: &str, api_name: &str, transactions_per_second: f64) -> QuotaRow {
    quota(
        format!("{api_name} throttle limit in transactions per second"),
        transactions_per_second,
    )
    .code(code)
    .period(1, "SECOND")
    .metric(call_count_metric(
        OBSERVABILITY_ADMIN_USAGE_SERVICE,
        api_name,
    ))
    .fixed()
}

/// The transactions per second this service publishes its per-API throttles at.
///
/// SOURCE: the recorded default-quota listing of `observabilityadmin`, whose stated rate rows
/// are every one of them published at this figure. It is held once here so a row of the class
/// whose own figure is not stated carries the class's rate rather than a number chosen per row.
const OBSERVABILITY_ADMIN_THROTTLE: f64 = 5.0;

/// Amazon CloudWatch Observability Admin's published default-quota catalog.
///
/// SOURCE: AWS's published Service Quotas data for the `observabilityadmin` service code (what
/// `aws service-quotas list-aws-default-service-quotas --service-code observabilityadmin`
/// reports), and the recorded default-quota listing of that code for which `QuotaCode` throttles
/// which operation, the transactions per second published under it, its one-second window, its
/// `None` unit, that the class is published as not adjustable, and which of the rows is metered
/// by an `AWS/Usage` call count and which publishes no usage series at all.
///
/// Every row is published under the `L-` code AWS mints for it, in the order the recorded
/// listing publishes them. This service's catalog runs past these rows, and the rest of it names
/// no code this catalog can cite for the operation it throttles — the throttled operation is what
/// every member of a row of this class is built from — so those rows are left to the
/// default-quota-set gap rather than published under a guessed operation.
pub(in crate::state) fn observabilityadmin_quotas() -> Vec<QuotaRow> {
    vec![
        // The READ of the third-party telemetry enrichment of an account.
        throttle_limit(
            "L-EAAAE20E",
            "GetThirdPartyTelemetryEnrichment",
            OBSERVABILITY_ADMIN_THROTTLE,
        ),
        // The CONNECTOR listing, which the recorded listing publishes with NO usage series:
        // the row names the rate and the window it is served over and no metric at all, so it
        // is built off the class constructor rather than through it.
        quota(
            "ListConnectors throttle limit in transactions per second",
            OBSERVABILITY_ADMIN_THROTTLE,
        )
        .code("L-4E76C898")
        .period(1, "SECOND")
        .fixed(),
        // The STOP of the third-party telemetry enrichment, the sibling of the read above.
        // Its own figure is not among the data available here, so it carries the rate this
        // service publishes for its whole throttle class
        // ([`OBSERVABILITY_ADMIN_THROTTLE`]) rather than a number chosen here, and the row is
        // replaced the moment its own figure can be sourced.
        throttle_limit(
            "L-A819B6E7",
            "StopThirdPartyTelemetryEnrichment",
            OBSERVABILITY_ADMIN_THROTTLE,
        ),
    ]
}
