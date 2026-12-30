// SPDX-License-Identifier: CC0-1.0

//! The ORDER a refusal lists an enum's value set in.
//!
//! The RULE pinned here: **a value outside a modelled enum is refused with the
//! constraint-violation sentence `Member must satisfy enum value set: [<values>]`, and the
//! values inside the brackets are listed in the API's own value order — the order the API
//! lists them in, which is not alphabetical — wherever that member is carried: whichever
//! operation received it, at whatever depth the member sits, and whatever else the same
//! request gets wrong about it.**
//!
//! Which values an enum admits is a different question, pinned over every enum member of
//! every request shape in [`crate::off_enum_member_refusals`]; what this suite adds is the
//! order they are LISTED in, so the two cannot drift: that suite reads the set, this one
//! reads the sequence.
//!
//! Every expected order is spelled out here rather than imported, so a wrong order in the
//! implementation cannot make this suite pass. The rows differ along what the rule
//! generalises over: the enum (two values, three, four, five, eight), the operation that
//! receives the off-enum value, the DEPTH the member sits at (a top-level member, a member
//! of a structure inside a list), the form of the value that misses the set, and whether
//! the API lists the enum in the order its model declares or its own way.
//!
//! The harness (router, dispatch, error-body readers) is reused from
//! [`crate::scaling_plan_lifecycle`]; nothing here builds a second one.

use serde_json::{json, Value};

use service_com_amazonaws_autoscalingplans_anyscalescalingplannerfrontendservice::ops::get_scaling_plan_resource_forecast_data::{
    FORECAST_SCALABLE_DIMENSION, FORECAST_SERVICE_NAMESPACE,
};

use crate::scaling_plan_lifecycle::{
    error_code, error_message, now_secs, simple_instructions, stack_source, Emulator,
};

/// The only scaling-plan version the model documents as valid.
const ONLY_VERSION: i64 = 1;

/// The plan every request below names, so no row is refused for naming no plan.
const STORED_PLAN: &str = "enum order plan";

/// A plan name no row stores, for the create rows.
const NEW_PLAN: &str = "another plan";

/// The Auto Scaling group [`simple_instructions`] instructs, which is also the resource
/// the forecast rows name.
const FORECAST_RESOURCE_ID: &str = "autoScalingGroup/my-asg";

/// `PredictiveScalingMode`, in the API's own value order, which lists the forecast-only
/// mode first — one of the two enums of this service whose order is not the one its model
/// declares.
const PREDICTIVE_SCALING_MODE_ORDER: &str = "ForecastOnly, ForecastAndScale";

/// `PredictiveScalingMaxCapacityBehavior`, in the API's own value order — the other one:
/// the behaviour that raises the maximum to the forecast, then the one that enforces the
/// maximum, then the one that raises it by a buffer.
const PREDICTIVE_SCALING_MAX_CAPACITY_BEHAVIOR_ORDER: &str =
    "SetMaxCapacityToForecastCapacity, SetForecastCapacityToMaxCapacity, \
     SetMaxCapacityAboveForecastCapacity";

/// `ScalableDimension`, in the order the model declares its members in: the Auto Scaling,
/// ECS, EC2 and Aurora dimensions, then the four DynamoDB ones (the shape's member order in
/// `smithy-model/com-amazonaws-autoscalingplans-anyscalescalingplannerfrontendservice.json`;
/// `smithy_query` reports a shape's values sorted, so it does not show that order).
const SCALABLE_DIMENSION_ORDER: &str =
    "autoscaling:autoScalingGroup:DesiredCapacity, ecs:service:DesiredCount, \
     ec2:spot-fleet-request:TargetCapacity, rds:cluster:ReadReplicaCount, \
     dynamodb:table:ReadCapacityUnits, dynamodb:table:WriteCapacityUnits, \
     dynamodb:index:ReadCapacityUnits, dynamodb:index:WriteCapacityUnits";

/// `ForecastDataType`, in the order the model declares its members in.
const FORECAST_DATA_TYPE_ORDER: &str =
    "CapacityForecast, LoadForecast, ScheduledActionMinCapacity, ScheduledActionMaxCapacity";

/// `ServiceNamespace`, in the order the model declares its members in: Auto Scaling, ECS,
/// EC2, Aurora, DynamoDB — which is not alphabetical, and is what a refusal lists.
const SERVICE_NAMESPACE_ORDER: &str = "autoscaling, ecs, ec2, rds, dynamodb";

/// The whole sentence a value outside `path`'s enum earns.
fn expected_refusal(path: &str, value: &str, listed: &str) -> String {
    format!(
        "1 validation error detected: Value '{value}' at '{path}' failed to satisfy \
         constraint: Member must satisfy enum value set: [{listed}]"
    )
}

/// A `GetScalingPlanResourceForecastData` request with every required member, over a
/// window well inside the documented limits, so only the member a row varies can refuse
/// it.
fn forecast_request(namespace: &str, dimension: &str, data_type: &str) -> Value {
    let start = now_secs();
    json!({
        "ScalingPlanName": STORED_PLAN,
        "ScalingPlanVersion": ONLY_VERSION,
        "ServiceNamespace": namespace,
        "ResourceId": FORECAST_RESOURCE_ID,
        "ScalableDimension": dimension,
        "ForecastDataType": data_type,
        "StartTime": start,
        "EndTime": start + 3_600,
    })
}

/// The valid one-instruction list both write paths accept, with `member` replaced.
fn instruction_with(member: &str, value: Value) -> Value {
    let mut instruction = simple_instructions().remove(0);
    instruction[member] = value;
    json!([instruction])
}

/// A create carrying `instructions`.
fn create_request(instructions: Value) -> Value {
    json!({
        "ScalingPlanName": NEW_PLAN,
        "ApplicationSource": stack_source(2),
        "ScalingInstructions": instructions,
    })
}

/// An update of the stored plan carrying `instructions`.
fn update_request(instructions: Value) -> Value {
    json!({
        "ScalingPlanName": STORED_PLAN,
        "ScalingPlanVersion": ONLY_VERSION,
        "ScalingInstructions": instructions,
    })
}

async fn with_one_stored_plan() -> Emulator {
    let emulator = Emulator::new();
    emulator
        .ok(
            "CreateScalingPlan",
            json!({
                "ScalingPlanName": STORED_PLAN,
                "ApplicationSource": stack_source(1),
                "ScalingInstructions": simple_instructions(),
            }),
        )
        .await;
    emulator.make_all_due();
    emulator
}

#[tokio::test]
async fn an_off_enum_value_is_refused_with_the_value_set_in_the_apis_own_order() {
    let emulator = with_one_stored_plan().await;

    // (case, operation, request, the path the refusal names, the rejected value, the
    //  values as the sentence must list them)
    let rows: Vec<(&str, &str, Value, &str, &str, &str)> = vec![
        (
            "a two-value enum inside a list element, on the create path",
            "CreateScalingPlan",
            create_request(instruction_with("PredictiveScalingMode", json!("Forecast"))),
            "scalingInstructions.1.member.predictiveScalingMode",
            "Forecast",
            PREDICTIVE_SCALING_MODE_ORDER,
        ),
        (
            "the same member on the update path",
            "UpdateScalingPlan",
            update_request(instruction_with("PredictiveScalingMode", json!("forecastonly"))),
            "scalingInstructions.1.member.predictiveScalingMode",
            "forecastonly",
            PREDICTIVE_SCALING_MODE_ORDER,
        ),
        (
            "the same member, missed by an empty value",
            "CreateScalingPlan",
            create_request(instruction_with("PredictiveScalingMode", json!(""))),
            "scalingInstructions.1.member.predictiveScalingMode",
            "",
            PREDICTIVE_SCALING_MODE_ORDER,
        ),
        (
            "the three-value behaviour enum the API lists its own way",
            "CreateScalingPlan",
            create_request(instruction_with(
                "PredictiveScalingMaxCapacityBehavior",
                json!("SetMaxCapacity"),
            )),
            "scalingInstructions.1.member.predictiveScalingMaxCapacityBehavior",
            "SetMaxCapacity",
            PREDICTIVE_SCALING_MAX_CAPACITY_BEHAVIOR_ORDER,
        ),
        (
            "the eight scalable dimensions, inside a list element",
            "UpdateScalingPlan",
            update_request(instruction_with(
                "ScalableDimension",
                json!("dynamodb:table:Nonsense"),
            )),
            "scalingInstructions.1.member.scalableDimension",
            "dynamodb:table:Nonsense",
            SCALABLE_DIMENSION_ORDER,
        ),
        (
            "the same dimensions as a top-level member of the forecast read",
            "GetScalingPlanResourceForecastData",
            forecast_request(
                FORECAST_SERVICE_NAMESPACE,
                "autoscaling:autoScalingGroup:Nonsense",
                "CapacityForecast",
            ),
            "scalableDimension",
            "autoscaling:autoScalingGroup:Nonsense",
            SCALABLE_DIMENSION_ORDER,
        ),
        (
            "the four forecast data types",
            "GetScalingPlanResourceForecastData",
            forecast_request(
                FORECAST_SERVICE_NAMESPACE,
                FORECAST_SCALABLE_DIMENSION,
                "Forecast",
            ),
            "forecastDataType",
            "Forecast",
            FORECAST_DATA_TYPE_ORDER,
        ),
        (
            "an enum the API lists in the order its model declares",
            "GetScalingPlanResourceForecastData",
            forecast_request("bogus", FORECAST_SCALABLE_DIMENSION, "CapacityForecast"),
            "serviceNamespace",
            "bogus",
            SERVICE_NAMESPACE_ORDER,
        ),
    ];

    for (case, operation, request, path, value, listed) in rows {
        let (status, body) = emulator.call(operation, &request).await;
        let reported = error_message(&body);
        let expected = expected_refusal(path, value, listed);
        assert_eq!(
            (status, error_code(&body)),
            (400, "ValidationException"),
            "case {case} ({operation} at {path}): expected a 400 ValidationException, got \
             {status} with {body}"
        );
        assert_eq!(
            reported, expected,
            "case {case} ({operation} at {path}): expected {expected:?}, got {reported:?}"
        );
    }
}

#[tokio::test]
async fn the_value_set_is_listed_in_the_same_order_for_every_carrier_of_one_enum() {
    let emulator = with_one_stored_plan().await;

    // One enum carried at three different places — two instruction members of the two
    // write paths and a top-level member of the forecast read — must be listed the same
    // way at each: the order belongs to the enum, not to the member that carries it.
    let carriers: Vec<(&str, &str, Value, &str)> = vec![
        (
            "the create path's instruction member",
            "CreateScalingPlan",
            create_request(instruction_with("ScalableDimension", json!("nope"))),
            "scalingInstructions.1.member.scalableDimension",
        ),
        (
            "the update path's instruction member",
            "UpdateScalingPlan",
            update_request(instruction_with("ScalableDimension", json!("nope"))),
            "scalingInstructions.1.member.scalableDimension",
        ),
        (
            "the forecast read's own member",
            "GetScalingPlanResourceForecastData",
            forecast_request(FORECAST_SERVICE_NAMESPACE, "nope", "CapacityForecast"),
            "scalableDimension",
        ),
    ];

    for (case, operation, request, path) in carriers {
        let (_, body) = emulator.call(operation, &request).await;
        let reported = error_message(&body);
        let expected = expected_refusal(path, "nope", SCALABLE_DIMENSION_ORDER);
        assert_eq!(
            reported, expected,
            "case {case}: expected {expected:?}, got {reported:?}"
        );
    }
}
