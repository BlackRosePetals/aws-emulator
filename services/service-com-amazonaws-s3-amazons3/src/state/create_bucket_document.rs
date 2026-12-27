// SPDX-License-Identifier: CC0-1.0

//! The schema a `CreateBucketConfiguration` DOCUMENT has to validate against before any of it
//! is read.
//!
//! `CreateBucket`'s payload IS the container, and what it names decides where the bucket is
//! placed, which KIND of bucket it is and which tags it comes into being with. A codec reads an
//! element it does not know by IGNORING it, so a document that misspells, misnests or invents
//! one — or that names a single member of a container twice, or that names another container
//! of this API as its root — parses to a configuration MISSING what that element was meant to
//! carry, and the parsed input no longer says the caller spelled it. What S3 answers such a
//! document is that the document did not validate, not that the configuration it parsed to
//! places the bucket wrongly: a client told its placement is invalid re-sends the same
//! misspelled element forever.
//!
//! Read from the BYTES the request carried (`crate::service::wire::request_document`), which is
//! the only place an element the codec ignored still exists, and walked by the one reading of
//! that question this service has ([`super::document_fault`]) — the same walk every other
//! document of this service is judged by, so none of them drift apart on what "validates"
//! means.

use super::*;

/// Every element the published `CreateBucketConfiguration` schema declares, with the elements
/// each one may contain — the ROOT element FIRST.
///
/// Source: the `CreateBucketConfiguration` shape closure
/// (`smithy_query(query="closure",operation="CreateBucket",
/// model_path="services/service-com-amazonaws-s3-amazons3/smithy-model/com-amazonaws-s3-amazons3.json")`).
/// Each structure's children are its members under the element name restXml spells them with:
/// the four members of the container, the two of `LocationInfo` (`Location`) and the two of
/// `BucketInfo` (`Bucket`), the tag list's entries under its member's `xmlName` (`Tag`), and
/// the two members of a tag. A member whose target is an enum or a plain string is a LEAF, so
/// it declares no child element.
///
/// The ORDER children arrive in is no part of this reading: recorded behaviour serves a create
/// whose `Location` states its two members either way round, and one whose `Bucket` does.
pub const CREATE_BUCKET_DOCUMENT_SCHEMA: &[(&str, &[&str])] = &[
    (
        "CreateBucketConfiguration",
        &["LocationConstraint", "Location", "Bucket", "Tags"],
    ),
    ("Location", &["Type", "Name"]),
    ("Bucket", &["DataRedundancy", "Type"]),
    ("Tags", &["Tag"]),
    ("Tag", &["Key", "Value"]),
];

/// The children [`CREATE_BUCKET_DOCUMENT_SCHEMA`]'s containers REQUIRE.
///
/// `Tag$Key` and `Tag$Value` are the `required` members of a tag in the closure above: a tag
/// naming neither of them states no key-value pair at all. The `Bucket` container's `Type` is
/// required by the PUBLISHED schema rather than by the model — recorded behaviour refuses a
/// configuration whose `Bucket` states no type as a document that did not validate, where one
/// that does state it and leaves the `Location` out is told which element is missing instead
/// (`crate::ops::create_bucket`) — and it is the member that says what kind of bucket the
/// configuration asks for, which nothing else in the document states.
pub const CREATE_BUCKET_DOCUMENT_REQUIRED_ELEMENTS: &[(&str, &str)] =
    &[("Bucket", "Type"), ("Tag", "Key"), ("Tag", "Value")];

/// The one child of [`CREATE_BUCKET_DOCUMENT_SCHEMA`] a container may name MORE THAN ONCE: the
/// tags of the tag list, which are its one LIST member.
///
/// Every other child is a single member of the structure it arrives in, which a document may
/// state once — restXml writes a single member one element, so a second element of that name is
/// a child the published schema does not declare there a second time.
pub const CREATE_BUCKET_DOCUMENT_REPEATABLE_ELEMENTS: &[(&str, &str)] = &[("Tags", "Tag")];

/// The three tables above as the one schema a create's configuration document is walked
/// against.
const CREATE_BUCKET_DOCUMENT: DocumentSchema = DocumentSchema {
    elements: CREATE_BUCKET_DOCUMENT_SCHEMA,
    required: CREATE_BUCKET_DOCUMENT_REQUIRED_ELEMENTS,
    repeatable: CREATE_BUCKET_DOCUMENT_REPEATABLE_ELEMENTS,
    numeric: &[],
    // Recorded behaviour SERVES a create whose configuration names one of its members twice
    // over with ONE value: the codec binds that member once and the document says exactly what
    // one occurrence says. Occurrences stating two different values still do not validate.
    repeats_that_agree: true,
};

/// Whether S3 would refuse the create's configuration `document` for its SHAPE: an element the
/// published schema does not declare where it arrived — a root naming another container of this
/// API included — a single member named twice, a container naming none of a child it requires,
/// a `LocationConstraint` stated beside the `Location` that places the bucket in a zone, or bytes
/// no XML reader can walk at all.
///
/// The refusal such a document earns is the one S3 answers every document that does not
/// validate ([`MALFORMED_XML_CODE`] at [`MALFORMED_XML_STATUS`], under that code's own FIXED
/// published sentence), so this reports WHETHER the document validates and the handler words
/// the one refusal — exactly as [`ownership_controls_document_is_malformed`] does.
#[must_use]
pub fn create_bucket_document_is_malformed(document: &[u8]) -> bool {
    document_fault(&CREATE_BUCKET_DOCUMENT, document).is_some()
        || create_bucket_configuration_states_two_locations(document)
}

/// Whether `document` states a `LocationConstraint` BESIDE a `Location`.
///
/// Both elements say WHERE the bucket is created, and they say it of different things: the
/// constraint "specifies the Region where the bucket will be created", and "this functionality is
/// not supported for directory buckets" (`CreateBucketConfiguration$LocationConstraint`), while
/// the `Location` "specifies the location where the bucket will be created" as a ZONE and "is
/// only supported by directory buckets" (`CreateBucketConfiguration$Location`). A document
/// stating both states two placements for one bucket, each of a kind the other is not supported
/// for, which is no configuration the published schema declares — and what S3 answers such a
/// document is that it did not validate (recorded behaviour) rather than something about the
/// placement it parsed to: a codec reads the members it knows and leaves the contradiction
/// invisible to the handler, which is why this reads the document's own elements.
///
/// Read over the root's children alone — both are members of the container the payload IS, and
/// either name nested deeper is an element the schema does not declare there, which
/// [`document_fault`] already reports.
fn create_bucket_configuration_states_two_locations(document: &[u8]) -> bool {
    create_bucket_configuration_states(document, b"LocationConstraint")
        && create_bucket_configuration_states(document, b"Location")
}

/// Whether the create's configuration `document` states `element` among the ROOT's children.
///
/// Read over the root's children alone: every member of the container the payload IS arrives
/// there, and the same name nested deeper is an element the schema does not declare in that
/// position, which [`document_fault`] already reports.
///
/// `pub`: a create whose `LocationConstraint` names a Region the model publishes no value for has
/// that value WITHHELD from the codec, and the stand-in document the codec is handed carries none
/// of the container's members (`crate::service::wire`), so the parsed input cannot say which
/// members the caller spelled — the bytes are the only place they still exist.
#[must_use]
pub fn create_bucket_configuration_states(document: &[u8], element: &[u8]) -> bool {
    let mut stated = false;
    let mut reader = ::quick_xml::Reader::from_reader(document);
    let mut depth = 0usize;
    loop {
        let (name, descends) = match reader.read_event() {
            Ok(::quick_xml::events::Event::Start(start)) => (start.name().as_ref().to_vec(), true),
            Ok(::quick_xml::events::Event::Empty(empty)) => (empty.name().as_ref().to_vec(), false),
            Ok(::quick_xml::events::Event::End(_)) => {
                depth = depth.saturating_sub(1);
                continue;
            }
            Ok(::quick_xml::events::Event::Eof) | Err(_) => return stated,
            Ok(_) => continue,
        };
        if depth == 1 && name.as_slice() == element {
            stated = true;
        }
        if descends {
            depth += 1;
        }
    }
}
