// SPDX-License-Identifier: CC0-1.0

//! Which (resourceType, scope, recommendation preference) combinations
//! `DeleteRecommendationPreferences` ADMITS — the same ones its sibling writer admits.
//!
//! One rule, asserted over the whole cross product rather than the one pair a recording
//! happened to use: a preference is addressed by the resource type it is for, the scope level
//! it sits at and its `RecommendationPreferenceName`, and this API admits a request only where
//! all three can name a record the service holds. A preference named for a `ResourceType` it
//! does not apply to, and an Auto Scaling group preference at any scope level other than the
//! resource level, are refused with `InvalidParameterValueException` (HTTP 400) and the
//! service's own sentence for the condition — by the deletion exactly as by the creation,
//! because a pair the creation refuses is a pair no record can ever be stored under.
//!
//! The supported set of each preference and the sentence its refusal carries are taken from
//! the table `tests/all/preference_resource_type_support.rs` states for the creation, so the
//! two suites cannot drift on which resource types a preference applies to; what this suite
//! adds is the deletion's side of the same rule, the scope-level half of it, and that a
//! refused deletion clears nothing.
//!
//! Every call goes through the shared wire harness (`tests/all/harness.rs`), i.e. the same
//! `MultiServiceRouter::dispatch` the emulator's front door uses.

use serde_json::{json, Value};
use service_com_amazonaws_computeoptimizer_computeoptimizerservice::state::{
    AUTO_SCALING_GROUP_SCOPE_MESSAGE, ORGANIZATION_SCOPE_VALUE, SCOPE_ACCOUNT_ID,
    SCOPE_ORGANIZATION, SCOPE_RESOURCE_ARN,
};

use crate::harness::{
    auto_scaling_group_arn, call, emulator, error_code, get_preferences, opt_in, put_preference,
    scope_for, ACCOUNT, RESOURCE_TYPES,
};
use crate::preference_resource_type_support::members;

/// The `RecommendationPreferenceName` a deletion names the preference a request member carries
/// by — the model's own name for each preference (`RecommendationPreferenceName`:
/// EnhancedInfrastructureMetrics | ExternalMetricsPreference | InferredWorkloadTypes |
/// LookBackPeriodPreference | PreferredResources | UtilizationPreferences), paired with the
/// `PutRecommendationPreferences` member that states it.
fn preference_name_of(member: &str) -> &'static str {
    match member {
        "enhancedInfrastructureMetrics" => "EnhancedInfrastructureMetrics",
        "externalMetricsPreference" => "ExternalMetricsPreference",
        "inferredWorkloadTypes" => "InferredWorkloadTypes",
        "lookBackPeriod" => "LookBackPeriodPreference",
        "preferredResources" => "PreferredResources",
        "utilizationPreferences" => "UtilizationPreferences",
        other => panic!("{other:?} is not a preference member of this API"),
    }
}

/// Every restricted preference, named for every `ResourceType` the enum admits: the deletion is
/// served where that preference applies to the resource type and refused with the service's own
/// sentence where it does not — the same sentence the creation of the same pair is refused with.
#[tokio::test]
async fn a_deletion_is_admitted_exactly_where_the_preference_applies_to_the_resource_type() {
    for (member, value, supported, expected) in members() {
        let name = preference_name_of(member);
        for resource_type in RESOURCE_TYPES {
            let scope = scope_for(resource_type);
            let case = format!("{name} on {resource_type}");
            let admitted = supported.contains(resource_type);

            // A fresh emulator per row, so what a read reports is this row's own writes.
            let router = emulator();
            opt_in(&router).await;

            // The creation of the same pair, which is what the deletion must agree with: it
            // stores the record the deletion then removes where the pair is admitted, and is
            // refused where it is not.
            let mut written = json!({"resourceType": resource_type, "scope": scope});
            written[member] = value.clone();
            let (put_status, put_body) =
                call(&router, "PutRecommendationPreferences", written.clone()).await;

            let asked = json!({
                "resourceType": resource_type,
                "scope": scope,
                "recommendationPreferenceNames": [name],
            });
            let (status, body) =
                call(&router, "DeleteRecommendationPreferences", asked.clone()).await;

            if !admitted {
                assert_eq!(
                    put_status, 400,
                    "case {case:?}: the row's creation must be refused too, got {put_status}: \
                     {put_body}"
                );
                assert_eq!(
                    status, 400,
                    "case {case:?}: expected {asked} to be refused, got {status}: {body}"
                );
                assert!(
                    error_code(&body).contains("InvalidParameterValueException"),
                    "case {case:?}: expected InvalidParameterValueException, got {body}"
                );
                let message = body["message"].as_str().unwrap_or_default();
                assert_eq!(
                    message, expected,
                    "case {case:?}: expected the service's sentence {expected:?}, got {message:?}"
                );
                assert_eq!(
                    message,
                    put_body["message"].as_str().unwrap_or_default(),
                    "case {case:?}: the two writers word one refusal, got {body} and {put_body}"
                );
                assert!(
                    !message.contains(resource_type) && !message.contains(member),
                    "case {case:?}: that sentence names neither the member nor the rejected \
                     resource type, got {body}"
                );
                continue;
            }

            assert_eq!(
                put_status, 200,
                "case {case:?}: the row's creation must be accepted, got {put_status}: {put_body}"
            );
            assert_eq!(
                status, 200,
                "case {case:?}: expected {asked} to be served, got {status}: {body}"
            );
            assert_eq!(
                body,
                json!({}),
                "case {case:?}: DeleteRecommendationPreferences has an empty output, got {body}"
            );
            // And it really deleted: the record held only this preference, so it is gone.
            let read = get_preferences(&router, resource_type, Some(&scope)).await;
            let details = read["recommendationPreferencesDetails"]
                .as_array()
                .unwrap_or_else(|| panic!("case {case:?}: expected a detail list, got {read}"));
            assert!(
                details.is_empty(),
                "case {case:?}: the record held only the deleted preference, so it must be \
                 gone, got {read}"
            );
        }
    }
}

/// An Auto Scaling group preference exists only at the resource level, so a deletion
/// addressing one at any other scope level is refused with the service's own sentence for the
/// condition — and served at the resource level, which is where such a record can be held.
#[tokio::test]
async fn an_auto_scaling_group_deletion_is_admitted_only_at_the_resource_level() {
    let group = auto_scaling_group_arn("batch-tier");
    // Every scope level a request can carry, from the model's `Scope$name`
    // (`ScopeName`: Organization | AccountId | ResourceArn), plus the account default a
    // request carrying no scope at all addresses.
    let rows: Vec<(&str, Option<Value>, bool)> = vec![
        (
            "the resource level",
            Some(json!({"name": SCOPE_RESOURCE_ARN, "value": group})),
            true,
        ),
        (
            "the account level",
            Some(json!({"name": SCOPE_ACCOUNT_ID, "value": ACCOUNT})),
            false,
        ),
        (
            "the organization level",
            Some(json!({"name": SCOPE_ORGANIZATION, "value": ORGANIZATION_SCOPE_VALUE})),
            false,
        ),
        ("no scope at all", None, false),
    ];
    for (case, scope, admitted) in rows {
        let router = emulator();
        opt_in(&router).await;

        let mut asked = json!({
            "resourceType": "AutoScalingGroup",
            "recommendationPreferenceNames": ["EnhancedInfrastructureMetrics"],
        });
        if let Some(scope) = &scope {
            asked["scope"] = scope.clone();
        }
        let (status, body) = call(&router, "DeleteRecommendationPreferences", asked.clone()).await;

        if !admitted {
            assert_eq!(
                status, 400,
                "case {case:?}: expected {asked} to be refused, got {status}: {body}"
            );
            assert!(
                error_code(&body).contains("InvalidParameterValueException"),
                "case {case:?}: expected InvalidParameterValueException, got {body}"
            );
            assert_eq!(
                body["message"].as_str(),
                Some(AUTO_SCALING_GROUP_SCOPE_MESSAGE),
                "case {case:?}: expected the service's sentence for an Auto Scaling group \
                 preference outside the resource level, got {body}"
            );
            continue;
        }

        // The level a group preference IS held at: the record is created there and the same
        // deletion takes it away, so the rows above pin a scope rule rather than a deletion
        // that refuses every Auto Scaling group request.
        put_preference(
            &router,
            &json!({
                "resourceType": "AutoScalingGroup",
                "scope": scope.clone().expect("the served row carries a scope"),
                "enhancedInfrastructureMetrics": "Active",
            }),
        )
        .await;
        let (status, body) = call(&router, "DeleteRecommendationPreferences", asked.clone()).await;
        assert_eq!(
            status, 200,
            "case {case:?}: expected {asked} to be served, got {status}: {body}"
        );
        let read = get_preferences(&router, "AutoScalingGroup", scope.as_ref()).await;
        assert!(
            read["recommendationPreferencesDetails"]
                .as_array()
                .is_none_or(|details| details.is_empty()),
            "case {case:?}: the record held only the deleted preference, so it must be gone, \
             got {read}"
        );
    }
}

/// A refused deletion clears NOTHING: a request naming one preference the resource type
/// carries and one it does not is refused for the one it does not, and the preference it
/// could have deleted is still on the record afterwards — whichever order the names arrive in.
#[tokio::test]
async fn a_refused_deletion_leaves_every_named_preference_on_the_record() {
    // `EcsService` carries a look-back period but no external metrics preference, so one
    // request can name a preference of this resource type and one that is none of its
    // ([`members`] states which preference applies to which resource type).
    let resource_type = "EcsService";
    let scope = scope_for(resource_type);
    let held = "LookBackPeriodPreference";
    let unsupported = "ExternalMetricsPreference";
    let expected = members()
        .into_iter()
        .find(|(member, ..)| preference_name_of(member) == unsupported)
        .map(|(.., sentence)| sentence)
        .expect("the table states the refusal for every restricted preference");

    for (case, names) in [
        ("the unsupported name last", json!([held, unsupported])),
        ("the unsupported name first", json!([unsupported, held])),
    ] {
        let router = emulator();
        opt_in(&router).await;
        put_preference(
            &router,
            &json!({
                "resourceType": resource_type,
                "scope": scope,
                "lookBackPeriod": "DAYS_93",
            }),
        )
        .await;

        let asked = json!({
            "resourceType": resource_type,
            "scope": scope,
            "recommendationPreferenceNames": names,
        });
        let (status, body) = call(&router, "DeleteRecommendationPreferences", asked.clone()).await;
        assert_eq!(
            status, 400,
            "case {case:?}: expected {asked} to be refused, got {status}: {body}"
        );
        assert_eq!(
            body["message"].as_str(),
            Some(expected),
            "case {case:?}: expected the sentence for the preference the resource type does \
             not carry, got {body}"
        );

        let read = get_preferences(&router, resource_type, Some(&scope)).await;
        assert_eq!(
            read["recommendationPreferencesDetails"][0]["lookBackPeriod"],
            json!("DAYS_93"),
            "case {case:?}: a refused deletion clears nothing, got {read}"
        );
    }
}
