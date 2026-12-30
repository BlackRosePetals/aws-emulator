// SPDX-License-Identifier: CC0-1.0

//! Resolving a `WorkflowExportConfig`'s Amazon S3 destination before a definition is stored.
//!
//! `WorkflowExportConfig$s3BucketName` is "The name of your Amazon S3 bucket, that Nova
//! Act uses to export your workflow data. Note that the IAM role used to access Nova Act must
//! also have write permissions to this bucket"
//! (`smithy_query(query="shape",shape="com.amazonaws.novaact#WorkflowExportConfig",model_path="services/service-com-amazonaws-novaact-amazonnovaagentsdataplane/smithy-model/com-amazonaws-novaact-amazonnovaagentsdataplane.json")`),
//! so a definition carrying one names a destination this service would have to write to, and
//! a destination it could not write to is an input fault answered at the call that named it
//! rather than a definition that looks healthy and exports nowhere.
//!
//! THREE things about the destination are established, in the order the caller has to fix
//! them in:
//!
//! 1. the NAME has to be one Amazon S3 holds a bucket under at all (the workspace's one
//!    reading of the published naming rules, [`::service_common::s3_bucket_name`]), which is
//!    decided from the request alone;
//! 2. the BUCKET has to be one this account holds, which is asked of Amazon S3;
//! 3. the WRITE under the configured prefix has to be one the permissions in force on that
//!    bucket admit — "the IAM role used to access Nova Act must also have write permissions to
//!    this bucket", so a prefix the destination's own policy denies is a permission the caller
//!    has to correct rather than a definition whose exports could never be stored.
//!
//! All three are the one thing the caller is told — the modelled `ValidationException` (HTTP
//! 400) keyed by the member it has to fix, worded as the failure to validate the export bucket
//! it named ([`export_bucket_message`]), whose own sentence is what the three establish between
//! them: that the bucket EXISTS, that it is ACCESSIBLE, and that it is owned by the calling
//! account.
//!
//! Everything is asked OF Amazon S3 rather than re-decided here, over the workspace's one
//! construction of that hop ([`::service_common::s3_client`]) through the in-process callback
//! ([`smithy_server_runtime::OperationContext::callback`]) in the emulator's own name: the
//! bucket is resolved with `HeadBucket`, the operation S3 documents for it ("You can use this
//! operation to determine if a bucket exists"), and the document in force is the one
//! `GetBucketPolicy` serves. So the
//! destination resolved is the one a client's own `CreateBucket` created, carrying the policy
//! that client's own `PutBucketPolicy` attached, and every per-bucket rule stays the object
//! store's own.
//!
//! ## Where the bucket is asked
//!
//! A `WorkflowExportConfig` names the bucket and nothing about WHERE it lives, while Amazon S3
//! serves a bucket at the endpoint of the Region it was created in and answers a request that
//! reached another Region's endpoint with the permanent redirect naming the Region it is in.
//! So the destination's own Region is resolved from what the object store ANSWERS about it
//! ([`bucket_location`]) and the policy is then read at that Region's endpoint — a definition
//! created in one Region may export to a bucket in another, and asking only at the Region the
//! request was signed for would establish nothing about such a destination.
//!
//! ## What establishes what
//!
//! Only what the object store ANSWERED refuses anything, which is the rule every cross-service
//! precondition in this tree follows. S3 saying it holds no bucket under the name refuses the
//! create; any other failure to resolve the bucket — an assembly with no object store to ask,
//! an answer that could not be read — establishes nothing and refuses nothing. The same order
//! governs the policy: a document the store served that explicitly DENIES the write refuses
//! the call, while a bucket carrying no policy, a document that says nothing about the write
//! and an answer that could not be read leave the question open, because such a grant is
//! routinely made out of band and refusing on evidence this emulator does not have would deny
//! a call AWS permits.
//!
//! Nothing here WRITES: a create that is accepted leaves the destination exactly as the caller
//! left it, and the export objects themselves are not this slice's.

use crate::ops::types::{ValidationException, WorkflowExportConfig};
use crate::service::authorization::RequestPrincipal;

/// The wire path of the export bucket member a refusal about it is keyed by
/// (`WorkflowExportConfig$s3BucketName` inside `exportConfig`).
pub const EXPORT_BUCKET_MEMBER: &str = "exportConfig.s3BucketName";

/// The Amazon S3 action this service performs on an export destination: the write of one
/// exported object.
///
/// `WorkflowExportConfig$s3BucketName` states the requirement in full — "the IAM role used to
/// access Nova Act must also have write permissions to this bucket" — and the refusal of a
/// destination that withholds it names this same action, so what is asked about and what the
/// caller is told are one value.
pub const EXPORT_WRITE_ACTION: &str = "s3:PutObject";

/// The service principal a bucket policy opens an export destination to this service by
/// naming, beside the caller's own spellings: this service's `arnNamespace`
/// (`smithy_query(query="service_info")`, which is also its `sigv4Name`) under the AWS service
/// domain, which is how AWS publishes a service's principal.
pub const EXPORT_SERVICE_PRINCIPAL: &str = "nova-act.amazonaws.com";

/// The partition an Amazon S3 ARN of the destination carries when the caller's own principal
/// names none this emulator can read.
const DEFAULT_PARTITION: &str = "aws";

/// The field Amazon S3 reports a bucket's own Region in — the modelled binding of
/// `HeadBucketOutput$BucketRegion` (`smithy_query(query="operation",operation="HeadBucket")`
/// reports `BucketRegion: {httpHeader: "x-amz-bucket-region"}`) — which is also what the
/// redirect for a bucket another Region's endpoint serves carries, so a caller learns where to
/// address the bucket without parsing a sentence.
const BUCKET_REGION_FIELD: &str = "x-amz-bucket-region";

/// The refusal text for an export bucket this account's object store does not hold: what
/// the caller has to put right, with the bucket it named and the account the call was made
/// for in it.
///
/// Request-derived (the `s3BucketName` the caller sent) plus the account the emulator
/// serves, because those are what the caller fixes the call by changing — by naming a
/// bucket that exists in this account, or by creating that one.
pub fn export_bucket_message(bucket: &str) -> String {
    format!(
        "Failed to validate export bucket '{bucket}'. Ensure the bucket exists, is \
         accessible, and is owned by the calling account ({}).",
        ::engine::emulator_account_id()
    )
}

/// `None` when nothing establishes that this service could not export to `export_config`'s
/// destination; otherwise the refusal that answers the create (see the module docs for what
/// establishes what).
///
/// A request carrying no `exportConfig` names no destination and has nothing to resolve.
/// `principal` is who the request speaks for
/// ([`crate::service::authorization::request_principal`]).
///
/// LOCK ORDER: every question is put to Amazon S3 over the in-process callback with NO guard
/// of this service's store held — the object store's front door must not wait on this
/// service's lock — so this is called before the store is locked.
pub async fn unusable_export_destination(
    ctx: &::smithy_server_runtime::OperationContext<'_>,
    region: &str,
    principal: &RequestPrincipal,
    export_config: Option<&WorkflowExportConfig>,
) -> Option<ValidationException> {
    let export_config = export_config?;
    let bucket = &export_config.s3_bucket_name;
    let unusable = || {
        super::paging::field_validation_failed(EXPORT_BUCKET_MEMBER, export_bucket_message(bucket))
    };
    // A value outside the published Amazon S3 bucket naming rules names no bucket in any
    // account, so no provisioning could make such a destination usable: it is settled from
    // the request alone, through the workspace's one reading of those rules, before S3 is
    // asked about it. The modelled `@length`/`@pattern` on this member already refuses most
    // of that domain at the boundary; what is left (a reserved prefix or suffix, adjacent
    // periods, an IP-address form) is refused here.
    if !::service_common::s3_bucket_name::is_well_formed(bucket) {
        return Some(unusable());
    }
    let served_at = match bucket_location(ctx, region, bucket).await {
        // S3 says this account holds no such bucket: the refusal is grounded in its answer.
        BucketLocation::Absent => return Some(unusable()),
        // Nothing was established about the destination, so nothing about it refuses the
        // create.
        BucketLocation::Unresolved => return None,
        BucketLocation::ServedAt(served_at) => served_at,
    };
    // The permissions in force on the destination decide the write BEFORE the definition is
    // stored, so a destination they close is refused rather than accepted into a definition
    // whose exports could never be written.
    write_is_withheld(ctx, &served_at, principal, export_config)
        .await
        .then(unusable)
}

/// Where Amazon S3 serves the export destination's bucket, as IT answers for the name.
#[derive(Debug, Clone, PartialEq, Eq)]
enum BucketLocation {
    /// The store holds the bucket and serves it at this Region's endpoint.
    ServedAt(String),
    /// The store answered that it holds no bucket under the name.
    Absent,
    /// Nothing was established: there is no object store mounted to ask, or it answered
    /// something that says nothing about where this bucket is.
    Unresolved,
}

/// Resolve where `bucket` is served, asking at `region` — the Region the request that named
/// the destination was signed for.
///
/// `HeadBucket` is the operation Amazon S3 documents for the question, and its answer reports
/// the bucket's own Region (`HeadBucketOutput$BucketRegion`). A bucket another Region's
/// endpoint serves is answered with the redirect that NAMES that Region in
/// [`BUCKET_REGION_FIELD`] instead, so the Region a later call has to be addressed to is read
/// off the store's own answer either way — never guessed here, and never assumed to be the
/// Region of the request.
///
/// Call it with NO store guard held — it awaits.
async fn bucket_location(
    ctx: &::smithy_server_runtime::OperationContext<'_>,
    region: &str,
    bucket: &str,
) -> BucketLocation {
    let answer = ::service_common::s3_client::s3_client(ctx.callback(), region)
        .head_bucket()
        .bucket(bucket)
        .send()
        .await;
    let error = match answer {
        // The endpoint asked serves the bucket; it reports the bucket's own Region, which is
        // that same Region for an answer that was served at all.
        Ok(answer) => {
            return BucketLocation::ServedAt(answer.bucket_region().unwrap_or(region).to_string())
        }
        Err(error) => error,
    };
    // Whether the store ANSWERED that it holds no bucket under the name is the workspace's one
    // reading of such an answer, so this service and every other one that resolves a
    // destination refuse on the same answer and on no other.
    if ::service_common::s3_object_read::answered_refusal(&error)
        == ::service_common::s3_object_read::ObjectRead::Absent
    {
        return BucketLocation::Absent;
    }
    // An answer naming the Region the bucket IS in — the redirect a request that reached
    // another Region's endpoint earns — is the store telling this service where to ask.
    let answered_region = error
        .raw_response()
        .and_then(|response| response.headers().get(BUCKET_REGION_FIELD))
        .map(str::trim)
        .filter(|answered| !answered.is_empty());
    match answered_region {
        Some(answered) => BucketLocation::ServedAt(answered.to_string()),
        // Any other answer is this emulator failing to ask rather than S3 reporting anything
        // about the bucket. The bucket's own value is rendered in its escaped `Debug` form, so
        // a name carrying a newline cannot forge a log line.
        None => {
            ::tracing::debug!(
                bucket = ?bucket,
                error = %::aws_smithy_types::error::display::DisplayErrorContext(&error),
                "the export configuration's bucket could not be resolved against Amazon S3, \
                 so the create is not refused for it"
            );
            BucketLocation::Unresolved
        }
    }
}

/// Whether the export destination cannot be written to under the permissions its own bucket
/// policy puts in force — `false` when nothing established that it cannot (see the module
/// docs).
///
/// `served_at` is the Region the bucket is served at ([`bucket_location`]), which is where its
/// policy is read. The write Nova Act makes for a definition is the CALLER's, so the policy is
/// decided for that principal's spellings beside this service's own
/// ([`EXPORT_SERVICE_PRINCIPAL`]) — the two a document written to close (or open) a destination
/// names the writer by.
///
/// The decision is the tree's one evaluation of a bucket policy
/// ([`::service_common::s3_object_authorization`]). Nothing about the caller's own
/// identity-based documents is asked here: those bound what the CALLER may do, which is the
/// gate's question ([`crate::service::authorization`]), so the destination is withheld only
/// where the bucket's own policy explicitly denies the write.
///
/// Call it with NO store guard held — it awaits.
async fn write_is_withheld(
    ctx: &::smithy_server_runtime::OperationContext<'_>,
    served_at: &str,
    principal: &RequestPrincipal,
    export_config: &WorkflowExportConfig,
) -> bool {
    let document = ::service_common::s3_object_authorization::bucket_policy_document(
        ctx.callback(),
        served_at,
        &export_config.s3_bucket_name,
    )
    .await;
    let resource = exported_objects_arn(
        &principal.arn,
        &export_config.s3_bucket_name,
        export_config.s3_key_prefix.as_deref().unwrap_or_default(),
    );
    let mut spellings = principal.spellings.clone();
    spellings.push(EXPORT_SERVICE_PRINCIPAL.to_string());
    let from_bucket = ::service_common::s3_object_authorization::bucket_policy_decision(
        document.as_deref(),
        &principal.arn,
        &spellings,
        EXPORT_WRITE_ACTION,
        &resource,
    );
    // Nothing is established about the caller's own identity-based documents here, so the
    // bucket's policy is the only thing in force: what it SAYS decides, and a bucket that says
    // nothing withholds nothing (`s3_object_authorization::withholds` carries that reading).
    ::service_common::s3_object_authorization::withholds(None, from_bucket)
}

/// The ARN of the objects the export write is decided for: the place under `prefix` of
/// `bucket` the exported objects are stored at, in the partition the caller's own principal
/// carries.
///
/// A destination names a PLACE rather than one object — each export writes its own keys under
/// it — so what the policy is asked about is that place, composed by the workspace's one join
/// of a name under a destination's path
/// ([`::service_common::s3_access_check::check_object_key`]) with no name under it: a prefix
/// written with the separator and one written without it name the same place, and a
/// configuration carrying no prefix names the bucket's root.
fn exported_objects_arn(principal_arn: &str, bucket: &str, prefix: &str) -> String {
    let partition = ::service_common::arn::parse(principal_arn)
        .map_or(DEFAULT_PARTITION, |parsed| parsed.partition);
    let path = ::service_common::s3_access_check::check_object_key(prefix, "");
    format!("arn:{partition}:s3:::{bucket}/{path}")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// RULE: the place the export write is decided for is the path under the destination's
    /// prefix, in the partition the caller's own principal carries — whatever that prefix is
    /// spelled with, and the bucket's root for a configuration carrying none.
    ///
    /// The rows span the forms `WorkflowExportConfig$s3KeyPrefix` admits for a place (its
    /// `@pattern` writes path components separated by `/`, with no trailing separator, and the
    /// member is optional), the partitions a principal ARN may name, and a value that is no ARN
    /// at all.
    #[test]
    fn the_decided_place_is_the_path_under_the_destinations_prefix() {
        for (principal, bucket, prefix, expected) in [
            (
                "arn:aws:iam::000000000000:user/emulator",
                "nova-act-exports",
                "",
                "arn:aws:s3:::nova-act-exports/",
            ),
            (
                "arn:aws:iam::000000000000:user/emulator",
                "nova-act-exports",
                "exports",
                "arn:aws:s3:::nova-act-exports/exports/",
            ),
            (
                "arn:aws:iam::000000000000:user/emulator",
                "nova-act-exports",
                "exports/workflow-data",
                "arn:aws:s3:::nova-act-exports/exports/workflow-data/",
            ),
            (
                "arn:aws:iam::000000000000:user/emulator",
                "nova-act-exports",
                "exports/",
                "arn:aws:s3:::nova-act-exports/exports/",
            ),
            (
                "arn:aws-us-gov:sts::210987654321:assumed-role/exporter/session",
                "bucket.with.dots",
                "runs",
                "arn:aws-us-gov:s3:::bucket.with.dots/runs/",
            ),
            (
                "an expired session credential",
                "nova-act-exports",
                "runs",
                "arn:aws:s3:::nova-act-exports/runs/",
            ),
        ] {
            let built = exported_objects_arn(principal, bucket, prefix);
            assert_eq!(
                built, expected,
                "case {principal:?}/{bucket:?}/{prefix:?}: expected {expected:?}, got {built:?}"
            );
        }
    }
}
