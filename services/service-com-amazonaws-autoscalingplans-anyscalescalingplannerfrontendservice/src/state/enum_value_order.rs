// SPDX-License-Identifier: CC0-1.0

//! The ORDER an enum's value set is listed in when this service states it in a refusal.
//!
//! A value outside a modelled enum earns the constraint-violation sentence `Member must
//! satisfy enum value set: [<values>]`, and the values inside those brackets are listed in
//! the API's OWN value order — the order the API lists them in, which a client matching the
//! sentence sees, and which is not alphabetical.
//!
//! For almost every enum of this service that order is the model's own: the framework
//! validates against a schema built from `smithy-model/`, which carries each enum's members
//! in the order the API declares them (`ServiceNamespace`, for one, declares the Auto
//! Scaling, ECS, EC2, Aurora and DynamoDB namespaces in that order rather than
//! alphabetically), and the clause lists them in exactly that order. Nothing here touches
//! those: the model states the order and the framework renders it.
//!
//! What this module holds are the enums whose value order the API's own message does NOT
//! take from that declaration — `PredictiveScalingMode` and
//! `PredictiveScalingMaxCapacityBehavior`, both of which the model's copy carries in
//! another order — stated once each, as a value set rather than as a member or an
//! operation, so the clause reads the same wherever such an enum is carried: whichever
//! member, whichever operation, and at whatever depth in the request.
//!
//! A row holds exactly the values the model lists, no more and no fewer — the test below
//! pins that against the model's own value sets — so a row only ever re-ORDERS a set; it
//! can neither add a value this service accepts nor drop one.
//!
//! Both renderings of the clause read this one order: the refusal the framework hands this
//! service to word ([`reworded`], reached from `crate::service`) and the one a handler
//! words itself ([`crate::state::one_of`]).

use ::aws_smithy_schema_server::constraints::{envelope, Violation, ViolationKind};
use ::smithy_server_runtime::Refused;

/// The error shape a request this service refuses for a constraint violation is answered
/// in: `ValidationException` ("An exception was thrown for a validation issue. Review the
/// parameters provided."), which every operation of this service models
/// (`smithy_query(query="operation",operation="CreateScalingPlan")`), and the code the
/// framework itself names such a refusal by.
const VALIDATION_EXCEPTION: &str = "ValidationException";

/// `PredictiveScalingMode`, in the API's own value order, which lists the forecast-only
/// mode first.
///
/// The member's documentation names the default mode rather than enumerating the two
/// (`smithy_query(query="doc",shape="ScalingInstruction",member="PredictiveScalingMode")`),
/// and the model's own copy carries them the other way round, so neither states the order
/// the API lists them in.
const PREDICTIVE_SCALING_MODE_ORDER: &[&str] = &["ForecastOnly", "ForecastAndScale"];

/// `PredictiveScalingMaxCapacityBehavior`, in the API's own value order, which lists the
/// behaviour that raises the maximum to the forecast first, then the one that enforces the
/// maximum, then the one that raises it by a buffer.
///
/// The member's documentation enumerates the three in another order again
/// (`smithy_query(query="doc",shape="ScalingInstruction",member="PredictiveScalingMaxCapacityBehavior")`),
/// as does the model's own copy, so the order the API lists them in is stated here.
const PREDICTIVE_SCALING_MAX_CAPACITY_BEHAVIOR_ORDER: &[&str] = &[
    "SetMaxCapacityToForecastCapacity",
    "SetForecastCapacityToMaxCapacity",
    "SetMaxCapacityAboveForecastCapacity",
];

/// Every enum value set whose API order is not the order the model declares, each in the
/// API's order.
const API_VALUE_ORDER: &[&[&str]] = &[
    PREDICTIVE_SCALING_MODE_ORDER,
    PREDICTIVE_SCALING_MAX_CAPACITY_BEHAVIOR_ORDER,
];

/// The order `values` is listed in when a refusal states them: the API's own value order
/// where it differs from the order the caller handed in, and the order handed in — which is
/// the model's — otherwise.
pub fn listed_order<'a>(values: &'a [&'a str]) -> &'a [&'a str] {
    api_order(values).unwrap_or(values)
}

/// The API's value order for the enum whose value set is exactly `values`, if a row holds
/// it.
///
/// Matched on the SET rather than on a name, so a row answers wherever its enum is carried
/// — whichever member, operation or depth the value set arrived from.
fn api_order(values: &[&str]) -> Option<&'static [&'static str]> {
    API_VALUE_ORDER
        .iter()
        .copied()
        .find(|order| holds_the_same_values(order, values))
}

/// Whether `order` and `values` hold the same values, so one is a re-ordering of the
/// other.
fn holds_the_same_values(order: &[&str], values: &[&str]) -> bool {
    order.len() == values.len() && values.iter().all(|value| order.contains(value))
}

/// Restate `violations` with every enum value set in the API's own value order, as the
/// refusal this service answers with.
///
/// `None` leaves the framework's own wording alone: nothing to restate (no enum value set,
/// or one the API lists in the order the model declares) means the sentence the framework
/// rendered is already the sentence AWS states. The code travels with the message, and is
/// the one the framework itself names a constraint violation by, so only the ORDER inside
/// the brackets differs from what it would have answered.
pub fn reworded(violations: &[Violation]) -> Option<Refused> {
    let mut restated: Vec<Violation> = violations.to_vec();
    let mut changed = false;
    for violation in &mut restated {
        let ViolationKind::EnumValue(values) = &violation.kind else {
            continue;
        };
        let listed: Vec<&str> = values.iter().map(String::as_str).collect();
        let Some(order) = api_order(&listed) else {
            continue;
        };
        if order == listed.as_slice() {
            continue;
        }
        violation.kind =
            ViolationKind::EnumValue(order.iter().map(|value| (*value).to_string()).collect());
        changed = true;
    }
    if !changed {
        return None;
    }
    Some(Refused {
        code: VALIDATION_EXCEPTION.to_string(),
        message: envelope(&restated)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::ops::types::{
        FORECAST_DATA_TYPE_VALUES, LOAD_METRIC_TYPE_VALUES, METRIC_STATISTIC_VALUES,
        PREDICTIVE_SCALING_MAX_CAPACITY_BEHAVIOR_VALUES, PREDICTIVE_SCALING_MODE_VALUES,
        SCALABLE_DIMENSION_VALUES, SCALING_METRIC_TYPE_VALUES,
        SCALING_POLICY_UPDATE_BEHAVIOR_VALUES, SERVICE_NAMESPACE_VALUES,
    };

    /// Every enum value set a request member of this service carries, as the model lists
    /// it.
    const MODELLED_VALUE_SETS: &[&[&str]] = &[
        FORECAST_DATA_TYPE_VALUES,
        LOAD_METRIC_TYPE_VALUES,
        METRIC_STATISTIC_VALUES,
        PREDICTIVE_SCALING_MAX_CAPACITY_BEHAVIOR_VALUES,
        PREDICTIVE_SCALING_MODE_VALUES,
        SCALABLE_DIMENSION_VALUES,
        SCALING_METRIC_TYPE_VALUES,
        SCALING_POLICY_UPDATE_BEHAVIOR_VALUES,
        SERVICE_NAMESPACE_VALUES,
    ];

    /// RULE: a row re-orders one modelled value set and nothing else — it holds exactly
    /// the values the model lists for that enum, so stating a set in the API's order can
    /// neither add an accepted value nor drop one.
    #[test]
    fn every_row_holds_exactly_one_modelled_value_set() {
        for order in API_VALUE_ORDER {
            let mut listed: Vec<&str> = order.to_vec();
            listed.sort_unstable();
            let matched = MODELLED_VALUE_SETS.iter().find(|modelled| {
                let mut values: Vec<&str> = modelled.to_vec();
                values.sort_unstable();
                values == listed
            });
            assert!(
                matched.is_some(),
                "case {order:?}: a row must hold exactly the values one modelled enum \
                 lists, and no modelled set holds these"
            );
        }
    }

    /// RULE: the order a value set is listed in is the API's own where that differs from
    /// the order the set was handed in, and the order handed in — the model's — for every
    /// other enum.
    #[test]
    fn only_the_enums_the_api_lists_its_own_way_are_re_ordered() {
        // (case, the set as it is handed in, the order a refusal states it in)
        let rows: &[(&str, &[&str], &[&str])] = &[
            (
                "a two-value enum the API lists its own way",
                PREDICTIVE_SCALING_MODE_VALUES,
                PREDICTIVE_SCALING_MODE_ORDER,
            ),
            (
                "that same enum handed in in the API's order already",
                PREDICTIVE_SCALING_MODE_ORDER,
                PREDICTIVE_SCALING_MODE_ORDER,
            ),
            (
                "a three-value enum the API lists its own way",
                PREDICTIVE_SCALING_MAX_CAPACITY_BEHAVIOR_VALUES,
                PREDICTIVE_SCALING_MAX_CAPACITY_BEHAVIOR_ORDER,
            ),
            (
                "the namespaces, left exactly as handed in",
                SERVICE_NAMESPACE_VALUES,
                SERVICE_NAMESPACE_VALUES,
            ),
            (
                "the eight scalable dimensions, likewise",
                SCALABLE_DIMENSION_VALUES,
                SCALABLE_DIMENSION_VALUES,
            ),
            (
                "the four forecast data types, likewise",
                FORECAST_DATA_TYPE_VALUES,
                FORECAST_DATA_TYPE_VALUES,
            ),
            (
                "the five metric statistics, likewise",
                METRIC_STATISTIC_VALUES,
                METRIC_STATISTIC_VALUES,
            ),
        ];
        for (case, handed_in, expected) in rows {
            let listed = listed_order(handed_in);
            assert_eq!(
                listed, *expected,
                "case {case:?}: expected {expected:?}, got {listed:?}"
            );
        }
    }

    /// RULE: only the order inside the brackets is restated — the path, the rejected
    /// value and the rest of the sentence are the framework's own, and a violation that
    /// states no enum value set is left to it entirely.
    #[test]
    fn only_the_value_sets_order_is_restated() {
        let enum_violation = |values: &[&str]| Violation {
            path: "scalingInstructions.1.member.predictiveScalingMode".to_string(),
            kind: ViolationKind::EnumValue(
                values.iter().map(|value| (*value).to_string()).collect(),
            ),
            value: Some("Forecast".to_string()),
            sensitive: false,
        };

        let restated = reworded(&[enum_violation(PREDICTIVE_SCALING_MODE_VALUES)])
            .expect("a value set the API lists its own way is restated");
        let expected = format!(
            "1 validation error detected: Value 'Forecast' at \
             'scalingInstructions.1.member.predictiveScalingMode' failed to satisfy \
             constraint: Member must satisfy enum value set: [{}]",
            PREDICTIVE_SCALING_MODE_ORDER.join(", ")
        );
        assert_eq!(
            (restated.code.as_str(), restated.message.as_str()),
            (VALIDATION_EXCEPTION, expected.as_str()),
            "case the one re-ordered enum: expected {expected:?}, got {restated:?}"
        );

        // (case, the violations handed in)
        let left_alone: &[(&str, Vec<Violation>)] = &[
            ("no violation at all", Vec::new()),
            (
                "a value set already in the API's order",
                vec![enum_violation(PREDICTIVE_SCALING_MODE_ORDER)],
            ),
            (
                "a value set the API lists as the model declares it",
                vec![enum_violation(SERVICE_NAMESPACE_VALUES)],
            ),
            (
                "a violation that states no value set",
                vec![Violation {
                    path: "scalingPlanName".to_string(),
                    kind: ViolationKind::MissingRequiredMember,
                    value: None,
                    sensitive: false,
                }],
            ),
        ];
        for (case, violations) in left_alone {
            let restated = reworded(violations);
            assert!(
                restated.is_none(),
                "case {case:?}: the framework's own wording must be left alone, got \
                 {restated:?}"
            );
        }
    }
}
