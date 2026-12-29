// SPDX-License-Identifier: CC0-1.0

//! Amazon CloudWatch Observability Access Manager's published default-quota catalog.

use super::*;

/// The name `AWS/Usage` publishes this service's API call counts under, which is the `Service`
/// dimension of every metered row below.
///
/// SOURCE: the `Service` dimension of the `AWS/Usage` `CallCount` metrics the recorded
/// default-quota listing of `oam` carries on its rate rows. It is NOT the display name the
/// integrated-service inventory registers the code under (see [`aws_usage_metric`]): the
/// dimension is the key a client puts in a `GetMetricData` query, so it is held once here
/// rather than derived from the `ServiceName`.
const OAM_USAGE_SERVICE: &str = "Observability Access Manager";

/// One per-API REQUEST-RATE quota of this service: the requests per second it serves calls of
/// one operation at.
///
/// Every member of such a row but the operation's own name and the rate is the same across the
/// class — the name is `Rate of <Api> requests`, the window is one second, the metric is that
/// operation's `AWS/Usage` `CallCount` ([`call_count_metric`]) and this service publishes the
/// class as NOT adjustable — so one constructor fills them and two rows of the class cannot
/// drift apart, the way [`super::request_rate`] does for the services whose rate rows word the
/// same fact their own way.
///
/// The row publishes NO sentence: the text AWS publishes under these codes is not among the
/// data available here and this service states none of its own, so a row of the class carries
/// the members that are sourced rather than a sentence another service's class is worded with,
/// and each is replaced the moment its own sentence can be sourced.
fn oam_request_rate(code: &str, api_name: &str, requests_per_second: f64) -> QuotaRow {
    quota(format!("Rate of {api_name} requests"), requests_per_second)
        .code(code)
        .period(1, "SECOND")
        .metric(call_count_metric(OAM_USAGE_SERVICE, api_name))
        .fixed()
}

/// Amazon CloudWatch Observability Access Manager's published default-quota catalog.
///
/// SOURCE: AWS's published Service Quotas data for the `oam` service code (what
/// `aws service-quotas list-aws-default-service-quotas --service-code oam` reports), and the
/// recorded default-quota listing of that code for which `QuotaCode` throttles which operation,
/// the rate published under it, its one-second window, its `None` unit, that the class is
/// published as not adjustable and the `AWS/Usage` call count each row is metered by.
///
/// Every row is published under the `L-` code AWS mints for it, in the order the recorded
/// listing publishes them. This service's catalog runs past these rows, and the rest of it
/// names no code this catalog can cite for the operation it throttles — the throttled operation
/// is what every member of a row of this class is built from — so those rows are left to the
/// default-quota-set gap rather than published under a guessed operation, the way
/// [`super::application_signals_quotas`] leaves the rest of that service's catalog.
pub(in crate::state) fn oam_quotas() -> Vec<QuotaRow> {
    vec![
        // The LINK plane's delete rate, and the two SINK-plane rates: the sinks a monitoring
        // account may list and the delete of one sink. All three are published at the same ten
        // requests a second.
        oam_request_rate("L-1DA9A53C", "DeleteLink", 10.0),
        oam_request_rate("L-022081A8", "ListSinks", 10.0),
        oam_request_rate("L-143B6A4E", "DeleteSink", 10.0),
    ]
}
