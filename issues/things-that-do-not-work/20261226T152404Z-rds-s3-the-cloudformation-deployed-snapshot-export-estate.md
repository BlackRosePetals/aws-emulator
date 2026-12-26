Issue-Severity: MEDIUM
Issue-Corpus: simparity-behavioral-aws-v1
Issue-Corpus-Kind: behavioral
Issue-Trace-Ids: rds__s3.cfn-deploy-rds-s3-export-bucket-missing-negative
Issue-Finder-Service: com.amazonaws.rds#AmazonRDSv19
Issue-Trace-Services: com.amazonaws.rds#AmazonRDSv19 com.amazonaws.s3#AmazonS3
Issue-Commit: c10de5e3fecfedd1bf08ad75b036d28d66a20e37

# rds__s3: the CloudFormation-deployed snapshot-export estate never converges — the bucket-missing StartExportTask negative is killed at its 60 s budget without any response

> _Note: this issue was identified against the code base at commit `c10de5e3fecfedd1bf08ad75b036d28d66a20e37`. If you are an issue fixer working on this, the code base you are currently working in can have drifted, so you might need to trace the issue back to the current code base._

## Operation
StartExportTask

## Description
Cause 1 of 1: the cross-service flow that deploys an RDS+S3 export estate with CloudFormation and then exercises StartExportTask against a nonexistent bucket never reaches a verdict — the check's process is killed at the runner's 60 s budget with no response from the emulator recorded at all. Failing check: rds__s3.cfn-deploy-rds-s3-export-bucket-missing-negative.

AWS: Smithy (com.amazonaws.rds#AmazonRDSv19) binds StartExportTask to InvalidS3BucketFault among its errors; recorded behavior is that an export whose S3BucketName names a bucket that does not exist in the current Region is refused SYNCHRONOUSLY with error code InvalidS3BucketFault and the message whose fixed text is "The S3 bucket " + <the S3BucketName from the request> + " isn't valid. Either it isn't located in the current AWS Region or it doesn't exist." — only the bucket name is taken from the request — and that the refused call creates no export task (DescribeExportTasks answers not-found for the identifier). The positive control, the identical export pointed at the bucket the same stack created, is accepted and leaves STARTING without reaching FAILED. Reaching that assertion requires the preceding steps to complete: cloudformation.CreateStack of a template holding an AWS::S3::Bucket, an AWS::IAM::Role trusted by export.rds.amazonaws.com and an AWS::RDS::DBInstance reaching CREATE_COMPLETE, then a DB snapshot reaching 'available'.
Emulator: the check never gets that far. Its process outlived its 60 s budget and was killed, so no status, error code or error message was ever produced for StartExportTask here. Sibling flows show the emulator is capable of answering both pieces inside that budget — other rds__s3 CloudFormation deploys and other StartExportTask negatives in the same suite return responses and fail on content, not on the clock — so a step of this flow is not converging rather than merely being slow. Hypothesis: one of CreateStack's resources (the DB instance, the named IAM role, or the bucket) never leaves its in-progress state, or CreateDBSnapshot never reaches 'available', so the check sits in its 5 s/15 s poll loops until it is killed.
Why: a client cannot learn from this emulator whether a mis-pointed export is refused synchronously and leaves no task behind — the whole negative class is unobservable — and a CloudFormation-driven consumer of the same estate hangs instead of converging.
Fix: whichever stage of the flow fails to converge — the CloudFormation resource provisioning for AWS::RDS::DBInstance/AWS::IAM::Role/AWS::S3::Bucket in this template, the CreateDBSnapshot state machine, or the StartExportTask handler's bucket validation. The replay in trace_ids pinpoints it; note that the broader export-task defects in this service are already carried by the open issues 20261204T225048Z-rds-s3-the-whole-rds-snapshot-export-to.md and 20261219T011455Z-rds-s3-startexporttask-against-a-bucket-the-export--r4.md, which this check is NOT marked as owned by.
Traces: rds__s3.cfn-deploy-rds-s3-export-bucket-missing-negative.

## Evidence
Expected (AWS): the flow completes — CreateStack reaches CREATE_COMPLETE, CreateDBSnapshot reaches 'available', then StartExportTask(SourceArn=<snapshot ARN>, S3BucketName=<a bucket that does not exist>, IamRoleArn=<the stack's export role>, KmsKeyId=<key>) is refused synchronously with Error.Code 'InvalidS3BucketFault' and Error.Message "The S3 bucket <bucket> isn't valid. Either it isn't located in the current AWS Region or it doesn't exist.", DescribeExportTasks shows no task for that identifier, and the identical export against the stack's real bucket is accepted and leaves STARTING without FAILED.

Actual (emulator): "the check timed out: its process outlived its 60s budget and was killed" — no HTTP status, error code or message was returned for any step, so the refusal class is never exercised. The only grounding is the process kill; no emulator response was captured.

Context that makes this an emulator-side non-convergence rather than a check that cannot fit its budget: the check has no unconditional long sleep (its waits are poll loops that return as soon as the condition holds), and other CloudFormation deploys and export-task negatives in this same service returned responses within the same 60 s budget.

## Steps to Reproduce
1. Build and boot the emulator from this checkout.
2. cloudformation.CreateStack with a template containing an AWS::S3::Bucket (named by a parameter), an AWS::IAM::Role whose AssumeRolePolicyDocument trusts Service 'export.rds.amazonaws.com', and an AWS::RDS::DBInstance (Capabilities CAPABILITY_IAM, CAPABILITY_NAMED_IAM); poll DescribeStacks until StackStatus is CREATE_COMPLETE.
3. rds.CreateDBSnapshot of the stack's DB instance and poll until the snapshot is 'available'.
4. rds.StartExportTask(ExportTaskIdentifier=<id>, SourceArn=<snapshot ARN>, S3BucketName=<a bucket name that was never created>, IamRoleArn=<the stack's export role ARN>, KmsKeyId=<a KMS key ARN>) and read Error.Code/Error.Message.
5. Observe that the sequence does not converge within 60 s and the client is killed before any of those responses arrive; time each step to find the stage that never settles.
6. Replay rds__s3.cfn-deploy-rds-s3-export-bucket-missing-negative to confirm.
