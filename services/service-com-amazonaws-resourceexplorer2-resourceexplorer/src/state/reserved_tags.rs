// SPDX-License-Identifier: CC0-1.0

//! The rule every caller-supplied TAG KEY of this service is judged by, and the error
//! channel the tagging plane carries its refusal of one in.
//!
//! A tag key in the `aws:` namespace is reserved for Amazon Web Services itself, so no
//! customer request may set one. The rule is here, in one place, because more than one
//! operation writes caller-supplied tags — `TagResource` on a view or an index,
//! `CreateIndex` and `CreateView` on the resource they create — and a key one of them
//! refused must not be a key another stored: the tags of a view and of an index are read
//! back by the same `ListTagsForResource` and matched by the same `tag:` filter, so they
//! cannot disagree about which keys can exist.
//!
//! The refusal is answered BEFORE any write, so a request carrying one reserved key leaves
//! none of its pairs behind: a partially applied tag write is a state no retry can reason
//! about.
//!
//! ## The class `TagResource` refuses in
//!
//! `TagResource`, `UntagResource` and `ListTagsForResource` share one route
//! (`/tags/{resourceArn}`, by method) and are answered by the resource-tagging plane in
//! front of this service, which names its refusals with its OWN error vocabulary rather
//! than with the shapes this model declares — `BadRequestException`, which no shape of
//! this model is. That class, its status and the shape its body is written through come
//! from the shared [`::service_common::tagging_refusal`], so two services fronted by that
//! plane cannot drift in the code a client branches on; only the SENTENCE is this
//! service's, and it is fixed text ([`RESERVED_TAG_KEY_MESSAGE`]).
//!
//! An operation that CREATES a resource is not that plane: it judges the tag map as one of
//! its own input members and answers its modelled `ValidationException`, carrying the same
//! sentence, so the same rule reads the same way whichever operation refused it.

use ::aws_smithy_schema::serde::SerializableStruct;
use ::aws_smithy_schema::Schema;
use ::service_common::tagging_refusal::{TaggingRefusal, TAG_BAD_REQUEST};
use ::smithy_server_runtime::OperationError;

use crate::scaffolded::Scaffolded;

/// The tag-key namespace Amazon Web Services reserves for itself.
pub const RESERVED_TAG_KEY_PREFIX: &str = "aws:";

/// How a refusal of a reserved tag key reads: ENTIRELY fixed text, carrying nothing of the
/// request — not the key that was rejected, not the resource it was addressed to.
pub const RESERVED_TAG_KEY_MESSAGE: &str =
    "Invalid tag key. Customers cannot set tag keys starting with aws: (case insensitive)";

/// Whether `key` is in the reserved namespace.
///
/// Compared case-insensitively, like every other Resource Explorer comparison, and on the
/// key's leading BYTES rather than by slicing it, so a key whose first characters are
/// outside ASCII is judged rather than panicking on a character boundary.
#[must_use]
pub fn is_reserved_tag_key(key: &str) -> bool {
    key.get(..RESERVED_TAG_KEY_PREFIX.len())
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case(RESERVED_TAG_KEY_PREFIX))
}

/// Whether any key of `tags` is in the reserved namespace — the question every operation
/// that writes a caller's tag map asks before it writes any of it.
#[must_use]
pub fn holds_reserved_tag_key<'a, I>(keys: I) -> bool
where
    I: IntoIterator<Item = &'a String>,
{
    keys.into_iter().any(|key| is_reserved_tag_key(key))
}

/// The tagging plane's refusal of a reserved tag key: the plane's own error code and
/// status, with this service's fixed sentence.
#[must_use]
fn reserved_tag_key_refusal() -> TaggingRefusal {
    TaggingRefusal::worded(&TAG_BAD_REQUEST, RESERVED_TAG_KEY_MESSAGE)
}

/// The error channel of a tagging-plane operation: the scaffold wrapper every other
/// operation of this crate carries, or a refusal the plane words itself.
///
/// Generic over the operation's modelled error enum, so the second channel is spelled once
/// for every operation the plane fronts. The wrapper is kept so a handler still reaches the
/// modelled errors and the refusals `Scaffolded` offers.
#[derive(Debug)]
pub enum TaggingError<E> {
    /// A modelled error, or a refusal the scaffold channel words.
    Scaffolded(Scaffolded<E>),
    /// A refusal the resource-tagging plane words itself: its code, its status and the
    /// shape its body is written through are the plane's.
    Refused(TaggingRefusal),
}

impl<E> TaggingError<E> {
    /// The plane's refusal of a request that would set a tag key in the reserved
    /// namespace.
    #[must_use]
    pub fn reserved_tag_key() -> Self {
        Self::Refused(reserved_tag_key_refusal())
    }
}

impl<E: ::std::fmt::Display> ::std::fmt::Display for TaggingError<E> {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match self {
            Self::Scaffolded(error) => write!(f, "{error}"),
            Self::Refused(refusal) => write!(f, "{refusal}"),
        }
    }
}

/// `source()` forwards to the wrapped error rather than taking the default `None`, so a
/// modelled error's own `source()` is preserved through the channel.
impl<E: ::std::error::Error + 'static> ::std::error::Error for TaggingError<E> {
    fn source(&self) -> Option<&(dyn ::std::error::Error + 'static)> {
        match self {
            Self::Scaffolded(error) => error.source(),
            Self::Refused(refusal) => refusal.source(),
        }
    }
}

/// Every method delegates to the channel the active variant belongs to, so a modelled
/// error renders exactly as it does for every other operation and only the plane's own
/// variant answers the plane's code.
impl<E: OperationError> OperationError for TaggingError<E> {
    fn as_serializable(&self) -> &dyn SerializableStruct {
        match self {
            Self::Scaffolded(error) => error.as_serializable(),
            Self::Refused(refusal) => refusal,
        }
    }

    fn variant_schema(&self) -> &'static Schema {
        match self {
            Self::Scaffolded(error) => error.variant_schema(),
            Self::Refused(refusal) => refusal.schema(),
        }
    }

    fn shape_name(&self) -> &'static str {
        match self {
            Self::Scaffolded(error) => error.shape_name(),
            Self::Refused(refusal) => refusal.error_code(),
        }
    }

    fn http_status(&self) -> u16 {
        match self {
            Self::Scaffolded(error) => error.http_status(),
            Self::Refused(refusal) => refusal.http_status(),
        }
    }

    fn query_error_code(&self) -> Option<&'static str> {
        match self {
            Self::Scaffolded(error) => error.query_error_code(),
            // No `awsQueryError` trait to honour: the plane's class is in no model, and
            // this service speaks restJson1 in any case.
            Self::Refused(_) => None,
        }
    }
}

/// Lets a refusal the scaffold channel words lift into this channel, so a handler keeps
/// writing `?` and `.into()`.
impl<E> From<Scaffolded<E>> for TaggingError<E> {
    fn from(scaffolded: Scaffolded<E>) -> Self {
        Self::Scaffolded(scaffolded)
    }
}

#[cfg(test)]
mod tests {
    use super::{is_reserved_tag_key, RESERVED_TAG_KEY_PREFIX};

    /// RULE: a tag key is reserved exactly when it BEGINS with the reserved namespace,
    /// compared without regard to case — not when it merely contains or ends with it.
    ///
    /// The rows span what the rule generalises over: the casing of the prefix, what
    /// follows it (a name, nothing at all, another prefix), where in the key it occurs,
    /// and keys outside ASCII or shorter than the prefix itself.
    #[test]
    fn a_reserved_tag_key_is_one_that_begins_with_the_reserved_namespace() {
        let rows: &[(&str, bool)] = &[
            ("aws:team", true),
            ("AWS:team", true),
            ("Aws:Team", true),
            ("aWs:", true),
            ("aws:aws:team", true),
            ("aws", false),
            ("aws-team", false),
            ("awsteam", false),
            ("team:aws:", false),
            ("stage", false),
            ("", false),
            ("aw", false),
            ("ключ", false),
            ("\u{1f511}aws:", false),
            (" aws:team", false),
        ];
        for (key, reserved) in rows {
            assert_eq!(
                is_reserved_tag_key(key),
                *reserved,
                "case {key:?}: expected reserved={reserved}, got {}",
                is_reserved_tag_key(key)
            );
        }
        assert!(
            is_reserved_tag_key(RESERVED_TAG_KEY_PREFIX),
            "the reserved namespace itself is a reserved key"
        );
    }
}
