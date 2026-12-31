// SPDX-License-Identifier: CC0-1.0

//! How this service states a request refused on a MODELLED CONSTRAINT — the counted report every
//! such refusal travels in.
//!
//! RULE: the report names the POSITION the failed constraint is declared at and the REQUIREMENT
//! the request failed, and nothing of the value the request carried:
//!
//! * the clause is `Value at '<path>' failed to satisfy constraint: <requirement>` for a value the
//!   request held, and `Value null at '<path>' …` for a member it held none for — the submitted
//!   value is never echoed, so one defect class reads the same whatever was sent;
//! * a `@pattern` is quoted as the regular expression without the anchors the model writes it
//!   with (`::service_common::validation::unanchored`, the workspace's one such rendering);
//! * a constraint reached through a COLLECTION's element is reported at the collection's own path,
//!   with the element's requirement nested — `Member must satisfy constraint: [<requirement>]` —
//!   because what failed is a member of the collection rather than the collection itself.
//!
//! Every one of those is the WORKSPACE's own rendering
//! (`::service_common::validation_message`), reached through the one entry point that takes the
//! two choices this service makes: the grouping over a collection's elements and the value half of
//! every other clause. Nothing here re-spells the envelope, the clause, the requirement sentences
//! or the member paths — this module only states, for a violation the shared body hands it, WHICH
//! collection a clause belongs to and what goes inside the nested set.
//!
//! Two readings are this service's to make, and both are stated here rather than assumed:
//!
//! * WHICH members are collections of scalars. The shared body reads that off the operation input
//!   shapes, and the collections of this service whose elements carry a constraint all sit INSIDE
//!   structures the request nests (a rule's condition values, a policy statement's values), which
//!   no top-level member path names — so the nested requirement is stated here, from the
//!   constraint the violation carries, rather than looked up. Telling a list's position from a map
//!   entry's key is still the model's answer and not the path's
//!   ([`::service_common::validation_message::declares_map_member`] over
//!   [`MAP_DECLARING_INPUT_SHAPES`]).
//! * the ORDER an enumerated type's value set is stated in ([`STATED_ENUM_VALUE_SETS`]).
//!
//! The ENVELOPE is the framework's (the refusal keeps the member that layer writes its text in):
//! only the words change here.

use ::aws_smithy_schema::Schema;
use ::aws_smithy_schema_server::constraints::{Violation, ViolationKind};
use ::service_common::validation::{list_of_element, unanchored};
use ::service_common::validation_message::{
    aws_validation_refusal_over_elements_quoting_withholding_violations_stating_clauses,
    collection_clause, declares_map_member, element_set_requirement, in_stated_enum_order,
    requirement, StatedEnumValueSets,
};
use ::smithy_server_runtime::{Refusal, Refused};

/// The operation input shapes this service hands the shared body to read a MAP member off: the one
/// map this service's model declares (`ListRuleSetsRequest$Filter`; every other collection in it is
/// a list), so this is the whole reading of which of its members is a map.
///
/// The reading matters because the validating walk spells a map entry's KEY where a list element's
/// position goes, so a key written in digits is spelled exactly like a position: which of the two a
/// member is, is a property of the MODEL
/// ([`::service_common::validation_message::declares_map_member`]).
const MAP_DECLARING_INPUT_SHAPES: [&Schema; 1] =
    [crate::ops::types::LIST_RULE_SETS_INPUT_SCHEMA];

/// The ORDER this service states an enumerated type's value set in, for the one set whose recorded
/// refusal states it in an order other than the one the published model declares.
///
/// Each row is the set as the MODEL declares it against the set as the SERVICE states it, matched
/// as a set ([`::service_common::validation_message::stated_enum_value_set`]). `RuleDmarcPolicy` is
/// the one row: the published model declares it `NONE, QUARANTINE, REJECT`
/// (`smithy_query(query="shape",shape="RuleDmarcPolicy")`) while the recorded refusal of a DMARC
/// policy outside the set states `QUARANTINE, NONE, REJECT` (behavioral corpus
/// `simparity-behavioral-aws-v1`, check `mailmanager.rule-set-dmarc-value-in-lower-case-rejected`)
/// — a stable part of that message's fixed text, so it is recorded here rather than taken from the
/// model. Every other value set is stated in the order the model declares it, which is the order
/// the walk hands over.
const STATED_ENUM_VALUE_SETS: &StatedEnumValueSets<'static> = &[(
    &["NONE", "QUARANTINE", "REJECT"],
    &["QUARANTINE", "NONE", "REJECT"],
)];

/// How this service states `refusal`, when it is a value outside a modelled constraint: the
/// workspace's counted report over the clauses this module's rule words.
///
/// `None` for a refusal that is not one of those (an unauthenticated caller), which keeps the
/// framework's own answer.
pub(super) fn restated(refusal: &Refusal) -> Option<Refused> {
    aws_validation_refusal_over_elements_quoting_withholding_violations_stating_clauses(
        refusal,
        &MAP_DECLARING_INPUT_SHAPES,
        unanchored,
        // A clause of this service quotes no collection: it states no value at all.
        |_| None,
        withholds_value,
        element_clause,
    )
}

/// Whether the clause `violation` earns states NO value: every clause of this service does, except
/// the one for a member the request carried no value for at all, which the framework states the
/// `null` of — that is the position holding nothing, not a value read off the request.
fn withholds_value(violation: &Violation) -> bool {
    !matches!(violation.kind, ViolationKind::MissingRequiredMember)
}

/// The clause a constraint broken by one of a COLLECTION's elements earns: the collection's own
/// path, with the requirement the element failed nested inside the element set.
///
/// `None` for every violation that is not a scalar element's — a member of the request, a member
/// inside a structure element, the collection's own `@length` or `@uniqueItems`, an entry of the
/// one member this service's model declares a MAP — each of which keeps the clause the shared body
/// states for it.
///
/// The requirement is the one the VIOLATION carries, through the workspace's own sentence for that
/// constraint ([`requirement`]) and its own nesting ([`element_set_requirement`]) and clause
/// ([`collection_clause`]): the collections whose elements this service constrains are nested
/// inside the structures a request carries (a rule's condition values, a policy statement's
/// values), which the element sets the shared body reads off the operation input shapes cannot be
/// looked up by — those are read by TOP-LEVEL member path.
fn element_clause(violation: &Violation) -> Option<String> {
    let collection = list_of_element(&violation.path)?;
    if declares_map_member(&MAP_DECLARING_INPUT_SHAPES, collection) {
        return None;
    }
    // The value set an element failed is stated in the order this service states that set in,
    // before the sentence around it is built.
    let stated = in_stated_enum_order(violation, STATED_ENUM_VALUE_SETS);
    Some(collection_clause(
        collection,
        None,
        &element_set_requirement(&[requirement(stated.kind)]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One violation as the framework's walk hands it over.
    fn violation(path: &str, kind: ViolationKind, value: Option<&str>) -> Violation {
        Violation {
            path: path.to_string(),
            kind,
            value: value.map(str::to_string),
            sensitive: false,
        }
    }

    /// The report this service states for `violations`.
    fn report(violations: Vec<Violation>) -> Option<String> {
        restated(&Refusal::Invalid(violations)).map(|refused| refused.message)
    }

    /// RULE: the clause names the position and the requirement and never the submitted value; a
    /// pattern is quoted unanchored; an element's constraint is reported at its collection, nested.
    #[test]
    fn a_clause_states_the_position_and_the_requirement_alone() {
        let rows: [(&str, Violation, &str); 6] = [
            (
                "a pattern on a member inside two lists",
                violation(
                    "rules.1.member.actions.1.member.invokeLambda.functionArn",
                    ViolationKind::Pattern("^[a-zA-Z0-9:_/+=,@.#-]+$".to_string()),
                    Some("arn:aws:lambda:us-east-1:111122223333:function:f!1"),
                ),
                "1 validation error detected: Value at \
                 'rules.1.member.actions.1.member.invokeLambda.functionArn' failed to satisfy \
                 constraint: Member must satisfy regular expression pattern: \
                 [a-zA-Z0-9:_/+=,@.#-]+",
            ),
            (
                "an enum element of a list, stated in the order this service states that set in",
                violation(
                    "rules.1.member.unless.1.member.dmarcExpression.values.1.member",
                    ViolationKind::EnumValue(
                        ["NONE", "QUARANTINE", "REJECT"]
                            .map(str::to_string)
                            .to_vec(),
                    ),
                    Some("reject"),
                ),
                "1 validation error detected: Value at \
                 'rules.1.member.unless.1.member.dmarcExpression.values' failed to satisfy \
                 constraint: Member must satisfy constraint: [Member must satisfy enum value set: \
                 [QUARANTINE, NONE, REJECT]]",
            ),
            (
                "an enum member the walk reached itself, in the order the model declares it",
                violation(
                    "filters.include.1.member.booleanExpression.operator",
                    ViolationKind::EnumValue(["IS_TRUE", "IS_FALSE"].map(str::to_string).to_vec()),
                    Some("IS_MAYBE"),
                ),
                "1 validation error detected: Value at \
                 'filters.include.1.member.booleanExpression.operator' failed to satisfy \
                 constraint: Member must satisfy enum value set: [IS_TRUE, IS_FALSE]",
            ),
            (
                "a member the request carried no value for",
                violation("ruleSetId", ViolationKind::MissingRequiredMember, None),
                "1 validation error detected: Value null at 'ruleSetId' failed to satisfy \
                 constraint: Member must not be null",
            ),
            (
                "a length bound on a member of a struct",
                violation("ingressPointName", ViolationKind::MinLength(3), Some("ab")),
                "1 validation error detected: Value at 'ingressPointName' failed to satisfy \
                 constraint: Member must have length greater than or equal to 3",
            ),
            (
                "a length bound on an element of a list",
                violation("tagKeys.2.member", ViolationKind::MaxLength(128), Some("k")),
                "1 validation error detected: Value at 'tagKeys' failed to satisfy constraint: \
                 Member must satisfy constraint: [Member must have length less than or equal to \
                 128]",
            ),
        ];

        for (case, violation, expected) in rows {
            let stated = report(vec![violation]);
            assert_eq!(
                stated.as_deref(),
                Some(expected),
                "case {case:?}: unexpected report, got {stated:?}"
            );
        }
    }

    /// RULE: the report counts its clauses, and the collection a clause is stated at is named ONCE
    /// however many of its elements failed.
    #[test]
    fn the_report_counts_the_clauses_it_states() {
        let two = vec![
            violation("ruleSetId", ViolationKind::MissingRequiredMember, None),
            violation(
                "ingressPointName",
                ViolationKind::Pattern("^[A-Za-z0-9_\\-]+$".to_string()),
                Some("a b"),
            ),
        ];
        assert_eq!(
            report(two).as_deref(),
            Some(
                "2 validation errors detected: Value null at 'ruleSetId' failed to satisfy \
                 constraint: Member must not be null; Value at 'ingressPointName' failed to \
                 satisfy constraint: Member must satisfy regular expression pattern: \
                 [A-Za-z0-9_\\-]+"
            ),
            "two violations are reported as two errors, in the order they were found"
        );

        // Two offending elements of ONE collection are one clause about one member.
        let two_elements = vec![
            violation("tagKeys.1.member", ViolationKind::MinLength(1), Some("")),
            violation("tagKeys.3.member", ViolationKind::MinLength(1), Some("")),
        ];
        assert_eq!(
            report(two_elements).as_deref(),
            Some(
                "1 validation error detected: Value at 'tagKeys' failed to satisfy constraint: \
                 Member must satisfy constraint: [Member must have length greater than or equal \
                 to 1]"
            ),
            "the collection is named once however many of its elements failed"
        );

        assert_eq!(report(Vec::new()), None, "no violation is no report at all");
    }

    /// RULE: a path names an element of a collection only when it ends in a position and the step
    /// into that collection — and only where the model declares that member a LIST.
    #[test]
    fn only_a_list_element_is_stated_at_its_collection() {
        let rows: [(&str, Violation, bool); 5] = [
            (
                "an element of a list",
                violation("tagKeys.2.member", ViolationKind::MinLength(1), Some("")),
                true,
            ),
            (
                "a member of a structure inside a list",
                violation(
                    "rules.1.member.actions.1.member.invokeLambda.functionArn",
                    ViolationKind::Pattern("^[a-z]+$".to_string()),
                    Some("A"),
                ),
                false,
            ),
            (
                "a member of the request itself",
                violation("ruleSetName", ViolationKind::MinLength(1), Some("")),
                false,
            ),
            (
                "an entry of the one member this model declares a map, keyed in digits",
                violation("filter.1.member", ViolationKind::MinLength(1), Some("")),
                false,
            ),
            (
                "the collection's own length",
                violation("rules", ViolationKind::MaxLength(40), Some("41 items")),
                false,
            ),
        ];
        for (case, violation, grouped) in rows {
            let stated = element_clause(&violation);
            assert_eq!(
                stated.is_some(),
                grouped,
                "case {case:?}: expected grouped={grouped}, got {stated:?}"
            );
        }
    }
}
