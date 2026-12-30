// SPDX-License-Identifier: CC0-1.0

//! What a CLIENT is told when the business-metadata catalog refuses a call about a record it
//! once held, or about a name it holds now: a business glossary, a glossary term or a metadata
//! form type created through this API and then removed through it.
//!
//! Every call goes over the wire through the shared [`crate::wire`] harness, so what is
//! asserted is the HTTP behaviour and not a direct call into a handler.
//!
//! RULE: a refusal the catalog behind this API's front end answers reaches a client as the
//! whole error DOCUMENT that catalog wrote — `{"Message":"<sentence>"}` around the sentence it
//! states ([`crate::wire::catalog_refusal_document`]) — because an SDK reads a JSON error's
//! text out of the lowercase `message` member FIRST (botocore fills `Error.Message` from
//! `body.get("message", body.get("Message", ""))`) and that is what the front end serving the
//! catalog carries there, whichever of the two forms the operation's own modelled `Message`
//! holds ([`crate::wire::catalog_refusal_message`]). Both members state the one sentence, so
//! the two cannot tell a client two different things.
//!
//! The sibling suites `catalog_refusal_as_a_client_reads_it` and
//! `metadata_front_door_refusal_documents` hold that rule over identifiers the catalog NEVER
//! issued and over the boundary the front end answers itself. The rows here differ from theirs
//! along what the rule generalises over: the record EXISTED and was removed, so the refusal is
//! about an identifier this catalog itself minted; the kind of record (a glossary, a glossary
//! term, a metadata form type); the class of refusal (an identifier that resolves to nothing, a
//! name already held, a name outside the expression the surface admits); and which of the two
//! forms the operation's modelled member carries — the document for the reads and creates, the
//! sentence alone for the glossary-term update.

use serde_json::{json, Value};
use smithy_server_runtime::MultiServiceRouter;

use crate::wire::{
    as_an_sdk_reports_it, call, catalog_refusal_document, emulator, error_code, error_message, ok,
};

/// The schema every form type below is registered with: a definition the surface stores as
/// sent (`smithy_query(query="operation", operation="PutFormType")`: `Schema` is text).
const FORM_TYPE_SCHEMA: &str = "structure LifecycleForm { note: String }";

/// `FormTypeName`'s modelled expression (`smithy_query(query="shape", shape="FormTypeName")`:
/// pattern `^[A-Z]\w*$`), quoted in a refusal of a name outside it exactly as the model
/// declares it, anchors included.
const FORM_TYPE_NAME_PATTERN: &str = r"^[A-Z]\w*$";

/// One refusal row: the request that earns it, the class it is answered with, and the sentence
/// the catalog states for it.
struct Row {
    case: &'static str,
    operation: &'static str,
    request: Value,
    error: &'static str,
    sentence: String,
}

/// The `Id` a create of the catalog minted, which the rows address the record by afterwards.
async fn created_id(router: &MultiServiceRouter, operation: &str, request: &Value) -> String {
    let created = ok(router, operation, request).await;
    created
        .get("Id")
        .and_then(Value::as_str)
        .unwrap_or_else(|| panic!("{operation} must report an Id, got {created}"))
        .to_string()
}

/// Remove the record `identifier` names through `operation`, asserting the modelled 200 — so
/// the rows below address a record this catalog held and then dropped.
async fn removed(router: &MultiServiceRouter, operation: &str, identifier: &str) {
    let (status, body) = call(router, operation, &json!({ "Identifier": identifier })).await;
    assert_eq!(
        status, 200,
        "case {operation:?}: removing {identifier:?} must be served, got {status} with {body}"
    );
}

/// The SENTENCE a refusal's modelled `Message` states: the text under that document's own
/// member where the operation's answer carries the catalog's document, and the text itself
/// where it carries the sentence alone.
fn sentence_stated_by(modelled: &str) -> String {
    serde_json::from_str::<Value>(modelled)
        .ok()
        .as_ref()
        .and_then(|document| document.get("Message"))
        .and_then(Value::as_str)
        .unwrap_or(modelled)
        .to_string()
}

/// RULE: every refusal of this catalog about a record it minted, or about a name it holds,
/// tells a client the DOCUMENT that catalog wrote around the refusal's sentence.
#[tokio::test]
async fn a_refusal_about_a_catalog_record_tells_a_client_the_answered_document() {
    let router = emulator();

    // A glossary the catalog minted an identifier for and then dropped.
    let gone_glossary = created_id(
        &router,
        "CreateGlossary",
        &json!({ "Name": "DroppedGlossary" }),
    )
    .await;
    removed(&router, "DeleteGlossary", &gone_glossary).await;

    // A glossary that stays, holding one term that stays and one that is dropped.
    let held_glossary = created_id(&router, "CreateGlossary", &json!({ "Name": "HeldGlossary" })).await;
    let held_term = created_id(
        &router,
        "CreateGlossaryTerm",
        &json!({ "GlossaryIdentifier": &held_glossary, "Name": "HeldTerm" }),
    )
    .await;
    let gone_term = created_id(
        &router,
        "CreateGlossaryTerm",
        &json!({ "GlossaryIdentifier": &held_glossary, "Name": "DroppedTerm" }),
    )
    .await;
    removed(&router, "DeleteGlossaryTerm", &gone_term).await;

    // A metadata form type registered under its own name and then dropped.
    let gone_form_type = "DroppedForm";
    ok(
        &router,
        "PutFormType",
        &json!({ "Name": gone_form_type, "Schema": FORM_TYPE_SCHEMA }),
    )
    .await;
    removed(&router, "DeleteFormType", gone_form_type).await;

    let rows: Vec<Row> = vec![
        Row {
            case: "a read of the glossary identifier the catalog dropped",
            operation: "GetGlossary",
            request: json!({ "Identifier": &gone_glossary }),
            error: "EntityNotFoundException",
            sentence: format!("Business glossary {gone_glossary} not found."),
        },
        Row {
            case: "a term create under the glossary identifier the catalog dropped",
            operation: "CreateGlossaryTerm",
            request: json!({ "GlossaryIdentifier": &gone_glossary, "Name": "Orphan" }),
            error: "EntityNotFoundException",
            sentence: format!("Business glossary {gone_glossary} not found."),
        },
        Row {
            case: "a read of the glossary term identifier the catalog dropped",
            operation: "GetGlossaryTerm",
            request: json!({ "Identifier": &gone_term }),
            error: "EntityNotFoundException",
            sentence: format!("Business glossary term {gone_term} not found."),
        },
        Row {
            // The one operation here whose modelled member carries the sentence ALONE, so this
            // row is what shows the client is told the document either way.
            case: "an update addressing the glossary term identifier the catalog dropped",
            operation: "UpdateGlossaryTerm",
            request: json!({ "Identifier": &gone_term, "Name": "RenamedTerm" }),
            error: "EntityNotFoundException",
            sentence: format!("Business glossary term {gone_term} not found."),
        },
        Row {
            case: "a read of the form type name the catalog dropped",
            operation: "GetFormType",
            request: json!({ "Identifier": gone_form_type }),
            error: "EntityNotFoundException",
            sentence: format!("Metadata form type {gone_form_type} not found."),
        },
        Row {
            case: "a create of the glossary name this account still holds",
            operation: "CreateGlossary",
            request: json!({ "Name": "HeldGlossary" }),
            error: "AlreadyExistsException",
            sentence: "A glossary with name 'HeldGlossary' already exists.".to_string(),
        },
        Row {
            case: "a create of the term name the held glossary still holds",
            operation: "CreateGlossaryTerm",
            request: json!({ "GlossaryIdentifier": &held_glossary, "Name": "HeldTerm" }),
            error: "AlreadyExistsException",
            sentence: format!(
                "A glossary term with name 'HeldTerm' already exists in glossary \
                 '{held_glossary}'."
            ),
        },
        Row {
            case: "a form type name outside the expression the surface admits",
            operation: "PutFormType",
            request: json!({ "Name": "lowercase", "Schema": FORM_TYPE_SCHEMA }),
            error: "InvalidInputException",
            sentence: format!(
                "1 validation error detected: Value at 'name' failed to satisfy constraint: \
                 Member must satisfy regular expression pattern: {FORM_TYPE_NAME_PATTERN}"
            ),
        },
    ];

    for row in &rows {
        let (status, body) = call(&router, row.operation, &row.request).await;
        assert_eq!(
            status, 400,
            "case {:?}: expected 400 from {}, got {status} with {body}",
            row.case, row.operation
        );
        assert!(
            error_code(&body).ends_with(row.error),
            "case {:?}: expected {}, got {} in {body}",
            row.case,
            row.error,
            error_code(&body)
        );
        // What every SDK reports as the error's message: the catalog's whole document.
        let told = as_an_sdk_reports_it(&body);
        let document = catalog_refusal_document(&row.sentence);
        assert_eq!(
            told, document,
            "case {:?}: expected the client to be told {document:?}, got {told:?} in {body}",
            row.case
        );
        // It is a JSON document, so a client that decodes it reads the sentence out of it.
        assert_eq!(
            serde_json::from_str::<Value>(&told)
                .ok()
                .as_ref()
                .and_then(|decoded| decoded.get("Message"))
                .and_then(Value::as_str),
            Some(row.sentence.as_str()),
            "case {:?}: the document a client is told must state {:?}, got {told:?}",
            row.case,
            row.sentence
        );
        // The modelled member states that same one sentence, in whichever of the two forms
        // this operation's own answer carries, so the two members cannot disagree.
        let modelled = error_message(&body);
        assert_eq!(
            sentence_stated_by(&modelled),
            row.sentence,
            "case {:?}: the modelled Message must state {:?}, got {body}",
            row.case,
            row.sentence
        );
    }

    // The records the rows did NOT drop still read back, so every refusal above is a miss of a
    // dropped record and not a catalog that stopped resolving anything.
    let read_glossary = ok(
        &router,
        "GetGlossary",
        &json!({ "Identifier": &held_glossary }),
    )
    .await;
    assert_eq!(
        read_glossary.get("Name").and_then(Value::as_str),
        Some("HeldGlossary"),
        "the held glossary must still read back, got {read_glossary}"
    );
    let read_term = ok(
        &router,
        "GetGlossaryTerm",
        &json!({ "Identifier": &held_term }),
    )
    .await;
    assert_eq!(
        read_term.get("Name").and_then(Value::as_str),
        Some("HeldTerm"),
        "the held glossary term must still read back, got {read_term}"
    );
}
