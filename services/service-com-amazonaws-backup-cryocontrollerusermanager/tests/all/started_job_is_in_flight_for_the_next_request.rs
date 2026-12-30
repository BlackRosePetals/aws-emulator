// SPDX-License-Identifier: CC0-1.0

//! The backup a client has just asked for has been TAKEN by the time that client's next request
//! arrives.
//!
//! RULE under test: **the backup a `StartBackupJob` accepts is performed by the call that accepts
//! it, so the completion the clock owes the job is due at the instant that call answers: the
//! FIRST `DescribeBackupJob` after the start reports the terminal `COMPLETED` state with all of
//! the backup transferred and the completion instant it was owed at, and the stop of a job that
//! has come to rest is refused 400 `InvalidRequestException` naming the state it would have moved
//! the job into.**
//!
//! Member and value source: `smithy_query(query="shape", shape="BackupJobState")` -> `CREATED |
//! PENDING | RUNNING | ABORTING | ABORTED | COMPLETED | FAILED | EXPIRED | PARTIAL`, and
//! `smithy_query(query="operation", operation="DescribeBackupJob,StopBackupJob")` for the
//! members the read reports and the errors the stop declares.
//!
//! What this suite pins that its siblings do not: the DUE INSTANT the start recorded, read
//! straight off the store beside what the caller's very next request is told — so a completion
//! that is only owed a span later cannot pass here — and the refusal half of the stop observed
//! over the wire ALONE. `backup_job_cancellation.rs` pins the stop's accepted half with a backup
//! held open in the store (`crate::vault_and_backup_job::hold_backup_in_flight`), which is the
//! only way a backup this emulator has already performed can be observed in flight;
//! `core/router/tests/all/backup_ec2_artefact_is_ready_when_the_job_completes.rs` pins the one
//! backup that IS still outstanding when the start answers — the one whose recovery point is an
//! artefact Amazon EC2 is still writing.
//!
//! The rows differ along what the rule generalises over: the type of the protected resource the
//! backup is taken of, including an ARN form that names neither region nor account.
//!
//! No case is decided by how fast the host runs: every assertion is about the state the store
//! itself recorded, and nothing here waits for a span.

use std::time::SystemTime;

use serde_json::Value;
use smithy_server_runtime::MultiServiceRouter;

use crate::vault_and_backup_job::{
    call, create_vault, error_code, router_with_engine, start_job, string_at, ACCOUNT, REGION,
};

/// The `BackupJobState` a backup that was performed comes to rest in, the progress it reports
/// there, and the state a stop would move a job into. Spelled out here rather than imported, so a
/// wrong constant in the implementation cannot make this suite pass.
const JOB_COMPLETED: &str = "COMPLETED";
const PERCENT_DONE_COMPLETE: &str = "100.0";
const ABORTING: &str = "ABORTING";

/// The refusal a stop of a job that has come to rest answers with: the modelled
/// `InvalidRequestException`, whose sentence names the state the stop would have moved the job
/// into.
const REFUSED_STATUS: u16 = 400;
const REFUSED_CODE: &str = "InvalidRequestException";

/// One row: the protected resource the backup is taken of, and the vault it is taken into.
struct Row {
    case: &'static str,
    vault: &'static str,
    resource_arn: String,
}

fn rows() -> Vec<Row> {
    vec![
        Row {
            case: "a DynamoDB table",
            vault: "next-request-ddb",
            resource_arn: format!("arn:aws:dynamodb:{REGION}:{ACCOUNT}:table/orders"),
        },
        Row {
            case: "an EFS file system",
            vault: "next-request-efs",
            resource_arn: format!(
                "arn:aws:elasticfilesystem:{REGION}:{ACCOUNT}:file-system/fs-0123456789abcdef0"
            ),
        },
        Row {
            case: "an EBS volume",
            vault: "next-request-ebs",
            resource_arn: format!("arn:aws:ec2:{REGION}:{ACCOUNT}:volume/vol-0123456789abcdef0"),
        },
        Row {
            case: "an S3 bucket, whose ARN names neither region nor account",
            vault: "next-request-s3",
            resource_arn: "arn:aws:s3:::orders-archive".to_string(),
        },
    ]
}

/// The role every row's backup is performed under.
fn role() -> String {
    format!("arn:aws:iam::{ACCOUNT}:role/service-role/AWSBackupDefaultServiceRole")
}

/// The instants the store holds for the job `job_id`: when it was created, and when the clock
/// owes it the state its work comes to.
fn stored_instants(engine: &engine::InMemoryEngine, job_id: &str) -> (SystemTime, SystemTime) {
    use service_com_amazonaws_backup_cryocontrollerusermanager::state as backup;

    let state = backup::service_state(engine).expect("the backup store of this engine");
    let store = state.lock();
    let job = store
        .backup_jobs
        .get(job_id)
        .unwrap_or_else(|| panic!("the started job {job_id:?} is stored"));
    (job.creation_date, job.settles_at)
}

/// `DescribeBackupJob` for one job id.
async fn describe_job(router: &MultiServiceRouter, job_id: &str) -> (u16, Value) {
    call(router, "GET", &format!("/backup-jobs/{job_id}"), None).await
}

/// `StopBackupJob` for one job id (`POST /backup-jobs/{BackupJobId}`, no body).
async fn stop_job(router: &MultiServiceRouter, job_id: &str) -> (u16, Value) {
    call(router, "POST", &format!("/backup-jobs/{job_id}"), None).await
}

/// RULE: the very next request after a start is told the backup it asked for has been taken, and
/// the stop of that job, which has come to rest, is refused.
#[tokio::test]
async fn the_request_after_a_start_sees_the_backup_already_taken() {
    for row in rows() {
        let case = row.case;
        let (router, engine) = router_with_engine();
        let (status, created) = create_vault(&router, row.vault, "{}").await;
        assert_eq!(
            status, 200,
            "setup {case:?}: expected CreateBackupVault 200, got {status} {created:?}"
        );

        let payload = serde_json::json!({
            "BackupVaultName": row.vault,
            "ResourceArn": row.resource_arn,
            "IamRoleArn": role(),
        });
        let (status, started) = start_job(&router, &payload.to_string()).await;
        assert_eq!(
            status, 200,
            "case {case:?}: expected StartBackupJob 200, got {status} {started:?}"
        );
        let job_id = string_at(&started, "BackupJobId");

        // THE DUE INSTANT THE START RECORDED, read off the store the start wrote: the backup was
        // performed by that call, so its completion is owed at the instant the call answered and
        // not a span later.
        let (created_at, due_at) = stored_instants(&engine, &job_id);
        assert_eq!(
            due_at, created_at,
            "case {case:?}: a backup this service performs inside the start is owed its terminal \
             state at the instant that call answered, got created {created_at:?} due {due_at:?}"
        );

        // THE NEXT REQUEST, with nothing held open: the job reports the backup that was taken.
        let (status, taken) = describe_job(&router, &job_id).await;
        assert_eq!(
            status, 200,
            "case {case:?}: expected DescribeBackupJob 200, got {status} {taken:?}"
        );
        assert_eq!(
            (
                taken.get("State").and_then(Value::as_str),
                taken.get("PercentDone").and_then(Value::as_str),
                taken.get("CompletionDate").and_then(Value::as_f64),
                taken.get("ExpectedCompletionDate"),
            ),
            (
                Some(JOB_COMPLETED),
                Some(PERCENT_DONE_COMPLETE),
                taken.get("CreationDate").and_then(Value::as_f64),
                None,
            ),
            "case {case:?}: the request after the start reports the backup already taken, \
             completed at the instant it was created at, got {taken:?}"
        );
        assert_eq!(
            taken.get("BytesTransferred"),
            taken.get("BackupSizeInBytes"),
            "case {case:?}: a completed job has moved the whole backup, got {taken:?}"
        );

        // AND THE STOP OF A JOB AT REST IS REFUSED, in the one sentence that condition carries,
        // leaving the job exactly as it was.
        let resting = string_at(&taken, "State");
        let (status, refused) = stop_job(&router, &job_id).await;
        assert_eq!(
            (
                status,
                error_code(&refused),
                string_at(&refused, "Message")
            ),
            (
                REFUSED_STATUS,
                REFUSED_CODE.to_string(),
                format!("Cannot update the backup job to {ABORTING} state")
            ),
            "case {case:?}: expected the stop of a job at rest in {resting:?} to be refused, \
             got {status} {refused:?}"
        );
        let (status, described) = describe_job(&router, &job_id).await;
        assert_eq!(
            (status, string_at(&described, "State")),
            (200, resting.clone()),
            "case {case:?}: a refused stop leaves the job as it was, got {status} {described:?}"
        );
    }
}
