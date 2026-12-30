// SPDX-License-Identifier: CC0-1.0

//! The CLASS the service holds a POLICY DOCUMENT to, where the expression the model declares
//! for one is wider.
//!
//! ## The rule
//!
//! A member's `@pattern` is a rule about the REQUEST: a value outside it is refused in the
//! input-validation plane — the constraint envelope naming the member and quoting the
//! expression — before anything the request names is read. The expression a policy document's
//! shape declares states one collapsed printable range (`policyDocumentType`,
//! `^[\u0009\u000A\u000D\u0020-\u00FF]+$`,
//! `smithy_query(query="shape",shape="policyDocumentType")`), while the class the validator in
//! front of this service holds such a document to SPLITS that range: the printable ASCII
//! characters and the printable half of the Latin-1 Supplement, with the control band between
//! them (`\u007F` through `\u00A0`) outside it, beside the three whitespace characters the
//! shape names. A document carrying a character of that band is therefore one the declared
//! expression admits and the service refuses, so the request-boundary walk — which takes the
//! declared expression — cannot be what refuses it, and a value AWS answers as invalid input
//! would otherwise travel into a handler and be answered as a DECISION over the documents in
//! force.
//!
//! ## Why a class and not a second expression
//!
//! The class is stated as the pass over the value it is ([`AdmittedValues`]) and applied
//! through the shared entry point for exactly this gap
//! ([`::service_common::unapplied_patterns::violations_outside_the_applied_class`]): the
//! positions it reaches come from the operation's own INPUT SCHEMA rather than from a list of
//! members named here, and each violation is reported as the member's DECLARED expression, so
//! which expression a clause quotes stays with the layer that words one
//! ([`super::refusal_clauses`]) and a clause about one member cannot differ with which layer
//! found the value.
//!
//! ## Which operations apply it
//!
//! The two SIMULATIONS, which are wrapped in the shared layer that applies a class
//! ([`super::management_events`]). The class is keyed by the expression's own text, and that
//! text is the one several OTHER shapes of this model declare — a password, an uploaded
//! certificate, an SSH public key, a SAML provider's private key — whose own recorded class is
//! not this one (the private key's is recorded as `\u0020-\u007E\u0080-\u00FF`, which admits
//! the band a policy document's refuses). So the expression alone cannot say which class a
//! member is held to, and the class is applied where that expression IS a policy document's:
//! every member of a simulation's input declaring it is one (`PolicyInputList`,
//! `PermissionsBoundaryPolicyInputList`, the `ServiceControlPolicyInputList` of each
//! organization level, and `ResourcePolicy`). An operation whose recordings show the class at
//! another of its members is wrapped the same way when there is a recording for it.

use ::service_common::unapplied_patterns::{AdmittedValues, NestedBodyShapes};

/// The structures a simulation's body carries BELOW its top-level members, which no member
/// schema can name ([`NestedBodyShapes`]): the Organizations LEVEL a simulation carries its
/// service control policies in, named by the member it sits at
/// (`OrderedOrganizationPolicyInputList`, a list of `OrderedOrganizationPolicyType`). Every
/// other document a simulation takes is a member of the input itself, which the walk reaches
/// off the input schema alone.
pub(crate) const NESTED_DOCUMENT_SHAPES: NestedBodyShapes = &[(
    "OrderedOrganizationPolicyInputList",
    &crate::ops::types::OrderedOrganizationPolicyType::SCHEMA,
)];

/// The expression a policy document's shape declares, as the model writes it: the key the
/// class below is answered for.
const DECLARED_POLICY_DOCUMENT_CLASS: &str = r"^[\u0009\u000A\u000D\u0020-\u00FF]+$";

/// Which values the class this service's validator applies for `declared` admits, or `None`
/// for an expression it applies as the model publishes it.
///
/// Keyed by the expression's own text, so the class answered for a member is the one its model
/// declares; which OPERATIONS ask is the module docs' own subject, because this model declares
/// that one expression on members of several classes.
pub(crate) fn applied_class(declared: &str) -> Option<AdmittedValues> {
    match declared {
        DECLARED_POLICY_DOCUMENT_CLASS => Some(admits_policy_document),
        _ => None,
    }
}

/// Whether the class the service holds a policy document to admits `document`: tab, line feed
/// and carriage return, the printable ASCII characters (`\u0020` through `\u007E`) and the
/// printable half of the Latin-1 Supplement (`\u00A1` through `\u00FF`) — and nothing of the
/// control band between the two printable ranges.
fn admits_policy_document(document: &str) -> bool {
    document.chars().all(|glyph| {
        matches!(
            glyph,
            '\u{0009}' | '\u{000A}' | '\u{000D}' | '\u{0020}'..='\u{007E}' | '\u{00A1}'..='\u{00FF}'
        )
    })
}

#[cfg(test)]
mod tests {
    use super::{applied_class, DECLARED_POLICY_DOCUMENT_CLASS};

    /// RULE: the class answered for the expression a policy document declares admits the
    /// printable ASCII characters, the printable half of Latin-1 and the three whitespace
    /// characters the shape names, and nothing of the control band between the two printable
    /// ranges.
    ///
    /// Source: the class itself — the rows are each published bound of each range, one
    /// character inside it and one past it.
    #[test]
    fn the_applied_class_is_the_two_printable_ranges_and_three_whitespace_characters() {
        let class = applied_class(DECLARED_POLICY_DOCUMENT_CLASS)
            .expect("a policy document's expression must state a class");
        // (the case, the character a document carries, whether the class admits it)
        let rows = [
            ("tab", '\u{0009}', true),
            ("line feed", '\u{000A}', true),
            ("carriage return", '\u{000D}', true),
            ("the vertical tab beside them", '\u{000B}', false),
            ("the first printable ASCII character", '\u{0020}', true),
            ("the last printable ASCII character", '\u{007E}', true),
            ("the delete character past it", '\u{007F}', false),
            ("the middle of the control band", '\u{0090}', false),
            ("the last character of the control band", '\u{00A0}', false),
            ("the first printable Latin-1 character", '\u{00A1}', true),
            ("the last printable Latin-1 character", '\u{00FF}', true),
            ("a character past Latin-1", '\u{0100}', false),
        ];
        for (case, glyph, admitted) in rows {
            let document = format!("{{\"Statement\":[]}}{glyph}");
            assert_eq!(
                class(&document),
                admitted,
                "case {case:?}: expected the class to admit it: {admitted}, got {:?}",
                class(&document)
            );
        }
        // A document of nothing but the characters the class names is admitted whole.
        let whole = "{\"Statement\":[]}\t\r\n\u{00ff}";
        assert!(
            class(whole),
            "expected the class to admit a document carrying only characters it names"
        );
    }

    /// RULE: a class is answered for the expression a policy document declares and for no
    /// other, so every other expression of this model stays with the engines that compile it.
    #[test]
    fn another_expression_states_no_class_of_this_services_own() {
        for declared in [
            // An entity name, a path, a pagination marker and a description: each names the
            // characters it admits, and none is a policy document's.
            r"^[\w+=,.@-]+$",
            r"^(\u002F)|(\u002F[\u0021-\u007E]+\u002F)$",
            r"^[\u0020-\u00FF]+$",
            r"^[\u0009\u000A\u000D\u0020-\u007E\u00A1-\u00FF]*$",
        ] {
            assert!(
                applied_class(declared).is_none(),
                "expression {declared:?}: expected no class of this service's own"
            );
        }
    }
}
