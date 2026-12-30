// SPDX-License-Identifier: CC0-1.0

//! A value one of a catalog search's DIMENSIONS cannot take, refused the way
//! savingsplans refuses it: at the LIST member, quoting the whole list the request
//! sent, and naming the values that member accepts.
//!
//! ## The rule
//!
//! The two catalog searches narrow their answers by the dimensions the rate card is
//! keyed by — the SERVICE a line item bills under (`serviceCodes`, which both
//! searches carry) and the PRODUCT it prices (`products`) — and the service holds
//! those members to the set of values its catalog names rather than to the element
//! shape's own constraints. A value that set does not hold is therefore ONE
//! validation error about the MEMBER, whichever constraint of the element shape it
//! happened to break: the clause quotes the whole list that member carried, rendered
//! the way a list renders, states the member path rooted at [`CATALOG_ROOT`], and
//! requires the accepted value set.
//!
//! So an unlisted service code, a product spelled in the wrong case, a code carrying
//! a character the member's expression excludes and one past its length maximum are
//! all answered with the same sentence — the one that tells a caller which values the
//! search accepts — and a list with two offending entries is one validation error
//! rather than two.
//!
//! ## What it does NOT change
//!
//! Every OTHER member keeps the wording the service already states: the framework's
//! constraint walk reports a violation at the ELEMENT it found it on
//! (`<member>.<1-based position>.member`, quoting that one element) and this service
//! roots that path at the request object, which is what its recordings show for the
//! plan-ARN, usage-type, currency, payment-option and description members. Nothing
//! here re-checks anything either: the violations are the framework's own, so a
//! request it admits is never refused by this, and a dimension's value set is read
//! off the MODEL rather than listed again here.

use std::collections::{HashMap, HashSet};

use aws_smithy_schema_server::constraints::{Violation, ViolationKind};
use service_common::validation::list_of_element;
use service_common::validation_message::{
    collection_clause, element_constraint_set, envelope_over, requirement,
};
use smithy_server_runtime::Operation;

/// The object a clause about a catalog dimension roots its member path at.
///
/// Recorded behaviour of the live service, which no model records: a clause about one
/// of these members names the member from this object inwards
/// (`baseRequest.serviceCodes`), where every other clause of this service names it
/// from the one [`super::REQUEST_ROOT`] states. The two validators the live service
/// runs in front of these operations spell their roots differently, and this is the
/// one that holds the catalog dimensions.
const CATALOG_ROOT: &str = "baseRequest";

/// The member naming the SERVICE a line item bills under, on both catalog searches.
const SERVICE_CODES: &str = "serviceCodes";

/// The member naming the PRODUCT a rate prices, on the rate search.
const PRODUCTS: &str = "products";

/// The catalog dimensions the operation `key` names holds, or nothing for an
/// operation that is not a catalog search.
///
/// The operation is recognised by its own wire name ([`Operation::NAME`]), so no
/// name is spelled twice; the operation TYPE is named with a placeholder engine,
/// because nothing here constructs one.
fn dimensions(key: &str) -> &'static [&'static str] {
    use crate::ops::describe_savings_plans_offering_rates::DescribeSavingsPlansOfferingRates;
    use crate::ops::describe_savings_plans_offerings::DescribeSavingsPlansOfferings;

    if key == <DescribeSavingsPlansOfferingRates<()> as Operation>::NAME {
        // The rate search is keyed by both dimensions: `SavingsPlanRateServiceCode`
        // and `SavingsPlanProductType`.
        return &[SERVICE_CODES, PRODUCTS];
    }
    if key == <DescribeSavingsPlansOfferings<()> as Operation>::NAME {
        // The offerings search names the service only; its `productType` is a single
        // enum member rather than a list, so no clause of this class can be about it.
        return &[SERVICE_CODES];
    }
    &[]
}

/// The values a catalog dimension accepts, as the clause about it lists them.
///
/// Read off the RATE search's input schema for both searches, because that is where
/// the model closes each dimension: `serviceCodes` targets
/// `SavingsPlanRateServiceCodeList` there and `products`
/// `SavingsPlanProductTypeList`, each over an enumerated element shape, while the
/// offerings search's own `serviceCodes` targets a string shape the model constrains
/// by expression alone. The service accepts the same services through both searches,
/// so the one declared set answers for both — and reading it off the model keeps the
/// clause in step with the catalog instead of restating the values here.
fn accepted_value_set(member: &str) -> Option<Vec<String>> {
    element_constraint_set(
        &[crate::ops::types::DESCRIBE_SAVINGS_PLANS_OFFERING_RATES_INPUT_SCHEMA],
        member,
    )?
    .into_iter()
    .find_map(|kind| match kind {
        ViolationKind::EnumValue(values) => Some(values),
        _ => None,
    })
}

/// The dimension `path` names an element of, with the values that dimension accepts —
/// `None` for a path that names no list element, for a member that is not a dimension
/// of this operation, and for one the model closes no value set for.
fn dimension_of(dimensions: &[&'static str], path: &str) -> Option<(&'static str, Vec<String>)> {
    let collection = list_of_element(path)?;
    let member = dimensions
        .iter()
        .copied()
        .find(|member| *member == collection)?;
    Some((member, accepted_value_set(member)?))
}

/// `violation` with its member path rooted at `root`.
///
/// ONLY the path is restated: the requirement sentence, the echoed value and the
/// `@sensitive` mark stay the framework's own, so the two roots this service states
/// cannot drift in anything but the root itself.
pub(super) fn rooted(root: &str, violation: &Violation) -> Violation {
    Violation {
        path: if violation.path.is_empty() {
            root.to_owned()
        } else {
            format!("{root}.{}", violation.path)
        },
        kind: violation.kind.clone(),
        value: violation.value.clone(),
        sensitive: violation.sensitive,
    }
}

/// The violations and the message this service states for `violations` under the
/// operation `key`, or `None` when none of them is about a catalog dimension — which
/// leaves the service's other wording exactly as it is.
///
/// `submitted` are the lists the request carried, keyed by the member path the
/// validating walk reports each at and rendered the way AWS quotes a list-valued
/// member (`service_common::validation::refusing_violations_with_lists`): the value
/// half of a clause stated at a list member is that member's own value, which no
/// violation carries.
///
/// One request is ONE counted refusal: a clause about a dimension is stated once
/// however many of that member's entries offend, and every other violation of the
/// same request is counted in the same envelope with the clause it earns today.
pub(super) fn stated(
    key: &str,
    violations: &[Violation],
    submitted: &HashMap<String, String>,
) -> Option<(Vec<Violation>, String)> {
    let dimensions = dimensions(key);
    let mut restated: Vec<Violation> = Vec::with_capacity(violations.len());
    let mut clauses: Vec<String> = Vec::new();
    // An identical clause is stated once; recognised through a set rather than by
    // rescanning what is already collected, so the cost stays linear in the violation
    // count (which the collecting walk itself bounds).
    let mut said: HashSet<String> = HashSet::new();
    let mut about_a_dimension = false;
    for violation in violations {
        let dimension = dimension_of(dimensions, &violation.path);
        let root = if dimension.is_some() {
            CATALOG_ROOT
        } else {
            super::REQUEST_ROOT
        };
        let stated = rooted(root, violation);
        let clause = match dimension {
            Some((member, accepted)) => {
                about_a_dimension = true;
                collection_clause(
                    &format!("{CATALOG_ROOT}.{member}"),
                    submitted.get(member).map(String::as_str),
                    // The requirement is the framework's own sentence for an
                    // enumerated value set, so the one clause class this module words
                    // reads like every other clause the tree states.
                    &requirement(ViolationKind::EnumValue(accepted)),
                )
            }
            None => stated.message(),
        };
        restated.push(stated);
        if said.insert(clause.clone()) {
            clauses.push(clause);
        }
    }
    if !about_a_dimension {
        return None;
    }
    Some((restated, envelope_over(&clauses)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// RULE: the dimensions collected are the list members of the catalog searches
    /// that name a service or a product, and nothing else — so no other member's
    /// clause is reworded.
    #[test]
    fn the_dimensions_are_the_catalog_searchs_service_and_product_members() {
        let rows: [(&str, &[&str]); 4] = [
            (
                "DescribeSavingsPlansOfferingRates",
                &[SERVICE_CODES, PRODUCTS],
            ),
            ("DescribeSavingsPlansOfferings", &[SERVICE_CODES]),
            ("DescribeSavingsPlans", &[]),
            ("NotAnOperation", &[]),
        ];
        for (key, expected) in rows {
            let found = dimensions(key);
            assert_eq!(
                found, expected,
                "case {key:?}: expected the dimensions {expected:?}, got {found:?}"
            );
        }
    }

    /// RULE: a dimension's accepted value set is the enumerated one the model closes
    /// for it, and a member the model closes none for has none.
    #[test]
    fn an_accepted_value_set_is_the_one_the_model_closes() {
        let services = accepted_value_set(SERVICE_CODES)
            .expect("the model closes the rate search's serviceCodes over an enum");
        let products = accepted_value_set(PRODUCTS)
            .expect("the model closes the rate search's products over an enum");
        // Spot values from each set, and one value each set must NOT hold: the
        // spellings the sibling dimension uses.
        assert!(
            services.contains(&"AWSLambda".to_string()) && !services.contains(&"Lambda".to_string()),
            "the service dimension lists the service codes, got {services:?}"
        );
        assert!(
            products.contains(&"Lambda".to_string()) && !products.contains(&"AWSLambda".to_string()),
            "the product dimension lists the product types, got {products:?}"
        );
        for (member, values) in [(SERVICE_CODES, &services), (PRODUCTS, &products)] {
            let unique: HashSet<&String> = values.iter().collect();
            assert_eq!(
                unique.len(),
                values.len(),
                "case {member:?}: the accepted set states each value once, got {values:?}"
            );
        }
        assert!(
            accepted_value_set("usageTypes").is_none(),
            "a member the model constrains by expression closes no value set"
        );
    }

    /// RULE: an element path of a dimension is recognised; a path naming the list
    /// itself, a nested list, another member's element or no element at all is not.
    #[test]
    fn only_a_dimensions_element_path_is_recognised() {
        let dimensions: &[&'static str] = &[SERVICE_CODES, PRODUCTS];
        let matched: [(&str, Option<&str>); 7] = [
            ("serviceCodes.1.member", Some(SERVICE_CODES)),
            ("products.12.member", Some(PRODUCTS)),
            ("serviceCodes", None),
            ("products.1", None),
            ("filters.1.values.1.member", None),
            ("usageTypes.1.member", None),
            ("", None),
        ];
        for (path, expected) in matched {
            let found = dimension_of(dimensions, path).map(|(member, _)| member);
            assert_eq!(
                found, expected,
                "case {path:?}: expected the dimension {expected:?}, got {found:?}"
            );
        }
    }
}
