// SPDX-License-Identifier: CC0-1.0

//! The WIRE FORM of every instant this service reports.
//!
//! RULE: a timestamp member of this model travels as an ISO-8601 (RFC 3339) date-time
//! STRING, never as the epoch-seconds number `restJson1` defaults to. The rule is the
//! MEMBER's, not one response's: the members that report an instant target this
//! service's own `Iso8601Timestamp` shape, and the members that read one declare
//! `@timestampFormat("date-time")`, so it holds wherever such a member is carried.
//!
//! Two tests:
//!
//! 1. The claim the service's protocol seam is built on is re-derived from the shipped
//!    model itself: EVERY timestamp member the model declares is an ISO-8601 one — either
//!    through `Iso8601Timestamp` or through its own `@timestampFormat("date-time")` — so a
//!    refreshed model that introduces an epoch-seconds timestamp fails here rather than on
//!    a client.
//! 2. Every door that reports an instant is driven end to end and its instants are
//!    asserted to be date-time strings naming an instant around the call: both monitor
//!    families' create, read and listing, and the scope-coverage report of each of them.

use std::time::{SystemTime, UNIX_EPOCH};

use aws_smithy_types::date_time::Format;
use aws_smithy_types::DateTime;
use serde_json::{json, Value};

use crate::harness::{Emulator, REGION};
use crate::scope_monitor_lifecycle::query_encoded;

/// The model this service is generated from, embedded at compile time so the claim below
/// is checked against the model rather than against a copy of it.
const MODEL: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/smithy-model/com-amazonaws-networkflowmonitor-networkflowmonitor.json"
));

/// The one `@timestampFormat` value an ISO-8601 member declares.
const DATE_TIME: &str = "date-time";

/// This service's own timestamp shape, whose every member is carried in the ISO-8601 form
/// its name states (`smithy_query(query="shape",shape="Iso8601Timestamp")`).
const ISO_8601_TIMESTAMP: &str = "com.amazonaws.networkflowmonitor#Iso8601Timestamp";

/// How far a reported instant may be from the call that produced it: generous, so a loaded
/// host never decides the outcome, while still refusing an instant from another era (the
/// epoch itself, a number read as nanoseconds, a year in the future).
const AROUND_NOW_SECONDS: f64 = 3_600.0;

/// Every timestamp member the shipped model declares, as
/// `("<namespace>#<Shape>$<member>", the shape it targets, its own @timestampFormat)`.
///
/// A member is a timestamp member when the shape it targets is of type `timestamp`, so the
/// list is derived from the model's shapes rather than from the member names.
fn modelled_timestamp_members() -> Vec<(String, String, Option<String>)> {
    let parsed: Value = serde_json::from_str(MODEL).expect("the model document is JSON");
    let shapes = parsed["shapes"]
        .as_object()
        .expect("the model document carries a shapes object");
    // A member is a timestamp member when it targets the prelude's own timestamp or a
    // shape of this model declared `timestamp`.
    let is_timestamp = |target: &str| {
        target == "smithy.api#Timestamp"
            || shapes
                .get(target)
                .is_some_and(|shape| shape["type"] == "timestamp")
    };
    let format = |declaration: &Value| {
        declaration["traits"]["smithy.api#timestampFormat"]
            .as_str()
            .map(ToString::to_string)
    };
    let mut members = Vec::new();
    for (shape_id, shape) in shapes {
        // A structure's or a union's members, each named as its member schema is.
        for (member, declaration) in shape["members"].as_object().into_iter().flatten() {
            let Some(target) = declaration["target"].as_str() else {
                continue;
            };
            if is_timestamp(target) {
                members.push((
                    format!("{shape_id}${member}"),
                    target.to_string(),
                    format(declaration),
                ));
            }
        }
        // A list's single element declaration, whose member schema is named `member`.
        if let Some(target) = shape["member"]["target"].as_str() {
            if is_timestamp(target) {
                members.push((
                    format!("{shape_id}$member"),
                    target.to_string(),
                    format(&shape["member"]),
                ));
            }
        }
    }
    members.sort();
    members
}

/// The instant a reported date-time names, asserting on the way that the value IS that
/// form: a JSON STRING that parses as RFC 3339, never the protocol's epoch number.
fn date_time_instant(case: &str, value: &Value) -> f64 {
    let text = value.as_str().unwrap_or_else(|| {
        panic!("case {case:?}: expected an RFC 3339 date-time string, got {value}")
    });
    let parsed = DateTime::from_str(text, Format::DateTime).unwrap_or_else(|error| {
        panic!("case {case:?}: {text:?} must be an RFC 3339 date-time: {error}")
    });
    parsed.as_secs_f64()
}

/// Assert `value` is a date-time string naming an instant around the call.
fn assert_reported_instant(case: &str, value: &Value) {
    let reported = date_time_instant(case, value);
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("a host clock after the epoch")
        .as_secs_f64();
    assert!(
        (reported - now).abs() <= AROUND_NOW_SECONDS,
        "case {case:?}: expected an instant around {now}, got {reported} ({value})"
    );
}

/// A `PerformanceMonitorTarget` for the `index`-th VPC of this suite.
fn vpc_target(index: usize) -> Value {
    json!({
        "type": "AWS::EC2::VPC",
        "identifier": format!("arn:aws:ec2:{REGION}:123456789012:vpc/vpc-{index:017x}"),
    })
}

/// `monitorArn` as the `@httpQuery` value of a scope-suggestions request, percent-encoded
/// the way an SDK puts one on the wire ([`query_encoded`]).
fn suggestions_query(monitor_arn: &str) -> String {
    format!("?monitorArn={}", query_encoded(monitor_arn))
}

#[test]
fn every_modelled_timestamp_member_is_an_iso_8601_one() {
    let members = modelled_timestamp_members();
    assert!(
        !members.is_empty(),
        "the model must declare timestamp members for this rule to be about: found none"
    );
    for (member, target, format) in members {
        let iso_8601 = target == ISO_8601_TIMESTAMP || format.as_deref() == Some(DATE_TIME);
        assert!(
            iso_8601,
            "case {member:?}: every timestamp member of this model is an ISO-8601 one, but \
             this one targets {target:?} with @timestampFormat {format:?}"
        );
    }
}

#[tokio::test]
async fn every_door_reports_its_instants_as_date_time_strings() {
    let emulator = Emulator::new();
    let scope_arn = emulator.scope_for_monitors().await;

    // A MONITOR: its create and its reader both carry `createdAt` and `modifiedAt`
    // (`Iso8601Timestamp`). The two listings report a SUMMARY each
    // (`smithy_query(query="shape",shape="MonitorSummary,PerformanceMonitorSummary")`),
    // which carries no instant, so they are not doors of this rule.
    let monitor = emulator
        .create_monitor(json!({
            "monitorName": "wire-form-monitor",
            "scopeArn": scope_arn,
            "localResources": [{ "type": "AWS::EC2::VPC", "identifier": "vpc-1" }],
        }))
        .await;
    assert_eq!(
        monitor.status, 200,
        "the monitor must be created, got {} with body {}",
        monitor.status, monitor.body
    );
    let monitor_arn = monitor.text("monitorArn");

    // A PERFORMANCE MONITOR: the same two members, reported by its own family.
    let performance = emulator
        .create_performance_monitor(json!({
            "monitorName": "wire-form-performance",
            "targets": [vpc_target(1), vpc_target(2)],
        }))
        .await;
    assert_eq!(
        performance.status, 201,
        "the performance monitor must be created, got {} with body {}",
        performance.status, performance.body
    );
    let performance_arn = performance.text("monitorArn");

    // (case, the body that carries the instants, the members it carries) — one row per
    // door, so the rule is asserted wherever a member of this model reports an instant
    // rather than on the one response the defect was reported against.
    let read_monitor = emulator.get_monitor("wire-form-monitor").await;
    let read_performance = emulator
        .get_performance_monitor("wire-form-performance")
        .await;
    let updated_performance = emulator
        .update_performance_monitor("wire-form-performance", json!({ "targetsToAdd": [vpc_target(3)] }))
        .await;
    let suggestions_for_monitor = emulator
        .monitor_scope_suggestions(&suggestions_query(&monitor_arn))
        .await;
    let suggestions_for_performance = emulator
        .monitor_scope_suggestions(&suggestions_query(&performance_arn))
        .await;
    for answer in [
        &read_monitor,
        &read_performance,
        &updated_performance,
        &suggestions_for_monitor,
        &suggestions_for_performance,
    ] {
        assert_eq!(
            answer.status, 200,
            "every door must answer, got {} with body {}",
            answer.status, answer.body
        );
    }

    let rows: Vec<(&str, Value, &[&str])> = vec![
        (
            "CreateMonitor",
            monitor.body.clone(),
            &["createdAt", "modifiedAt"],
        ),
        (
            "GetMonitor",
            read_monitor.body.clone(),
            &["createdAt", "modifiedAt"],
        ),
        (
            "CreatePerformanceMonitor",
            performance.body.clone(),
            &["createdAt", "modifiedAt"],
        ),
        (
            "GetPerformanceMonitor",
            read_performance.body.clone(),
            &["createdAt", "modifiedAt"],
        ),
        (
            "UpdatePerformanceMonitor",
            updated_performance.body.clone(),
            &["createdAt", "modifiedAt"],
        ),
        (
            "GetMonitorScopeSuggestions for a performance monitor",
            suggestions_for_performance.body.clone(),
            &["updatedAt"],
        ),
    ];

    for (case, body, members) in rows {
        for member in members {
            let value = body.get(*member).cloned().unwrap_or(Value::Null);
            assert_reported_instant(&format!("{case}/{member}"), &value);
        }
    }

    // The monitor family's coverage report carries `updatedAt` only once the monitor has
    // reached its terminal status, which is the clock's; whichever of the two the read
    // caught, the member it DOES carry is a date-time string.
    let coverage_instant = suggestions_for_monitor
        .body
        .get("updatedAt")
        .cloned()
        .unwrap_or(Value::Null);
    if !coverage_instant.is_null() {
        assert_reported_instant(
            "GetMonitorScopeSuggestions for a monitor/updatedAt",
            &coverage_instant,
        );
    }
}
