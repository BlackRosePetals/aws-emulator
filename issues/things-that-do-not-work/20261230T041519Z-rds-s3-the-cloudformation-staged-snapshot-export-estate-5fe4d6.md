Issue-Severity: HIGH
Issue-Corpus: simparity-behavioral-aws-v1
Issue-Corpus-Kind: behavioral
Issue-Trace-Ids: rds__s3.cfn-deploy-rds-s3-export-bucket-missing-negative
Issue-Finder-Service: com.amazonaws.s3#AmazonS3
Issue-Trace-Services: com.amazonaws.rds#AmazonRDSv19 com.amazonaws.s3#AmazonS3
Issue-Commit: 9bd15c0e8c8b7e04a98f2e954bbf0ac1a276a4bc

# rds__s3: the CloudFormation-staged snapshot-export estate never settles, so StartExportTask's InvalidS3BucketFault for a nonexistent destination bucket is never graded

> _Note: this issue was identified against the code base at commit `9bd15c0e8c8b7e04a98f2e954bbf0ac1a276a4bc`. If you are an issue fixer working on this, the code base you are currently working in can have drifted, so you might need to trace the issue back to the current code base._

## Operation
StartExportTask

## Description
Cause 1 of 1: the CloudFormation stack that stages the export role, destination bucket, KMS key and AWS::RDS::DBInstance never reaches a terminal status inside the check budget, so the manual snapshot is never taken and StartExportTask's missing-bucket refusal is never exercised. Failing check: rds__s3.cfn-deploy-rds-s3-export-bucket-missing-negative.

AWS: Smithy: StartExportTask requires ExportTaskIdentifier, SourceArn, S3BucketName, IamRoleArn and KmsKeyId, and models InvalidS3BucketFault as a client error with awsQueryError code InvalidS3BucketFault and HTTP 400. AWS refuses an export whose S3BucketName names no bucket in the current Region synchronously with that code and the sentence 'The S3 bucket <bucket> isn't valid. Either it isn't located in the current AWS Region or it doesn't exist.' — the fixed text is everything but <bucket>, which is the S3BucketName taken verbatim from the request. Because the refusal is synchronous, no export task is created: DescribeExportTasks for that ExportTaskIdentifier returns an empty ExportTasks list (it does not answer with a FAILED task). The identical export pointed at a bucket that does exist is accepted and leaves STARTING without reaching FAILED. Getting there requires the prerequisites AWS also provides: CreateStack over AWS::S3::Bucket + AWS::IAM::Role (trusting export.rds.amazonaws.com) + AWS::KMS::Key + AWS::RDS::DBInstance reaches CREATE_COMPLETE and publishes its Outputs, and CreateDBSnapshot on that instance reaches Status 'available' with a DBSnapshotArn.

Emulator: none of that is reached. The replay reports 'Error: the check timed out: its process outlived its 60s budget and was killed' — the scenario is still waiting for the staged stack/snapshot chain to converge, so the emulator is never asked for the InvalidS3BucketFault refusal, its message, the absence of the rejected task, or the accepted positive control.

Why: a client cannot provision an RDS snapshot-export estate at all against the emulator — CreateStack with a DBInstance never settles, so no SDK waiter, CDK/CloudFormation deploy or integration test over RDS export to S3 can proceed. Downstream, the refusal that protects callers from exporting into a bucket that does not exist is unverified, so a mistyped S3BucketName may be accepted and silently create a task AWS would never create.

Fix: the CloudFormation stack state machine for AWS::RDS::DBInstance (and the RDS CreateDBSnapshot/DescribeDBSnapshots state transitions it feeds) must converge to a terminal status; the RDS StartExportTask handler's validation must then refuse an S3BucketName that resolves to no bucket in the Region with InvalidS3BucketFault/400 and AWS's sentence, creating no export task.

Note: many open issues describe this same scenario reaching no verdict, most recently 20261230T023241Z-rds-s3-the-cloudformation-staged-startexporttask-missing-bucket.md and 20261229T191021Z-rds-s3-2-causes-the-cloudformation-staged-aurora.md. The replay did not mark this check as owned by any of them, so it is filed here and those are named rather than assumed to cover it.

Traces: rds__s3.cfn-deploy-rds-s3-export-bucket-missing-negative.

## Evidence
Expected: CreateStack over the bucket/role/KMS key/DBInstance template reaches CREATE_COMPLETE and publishes ExportRoleArn, ExportKmsKeyArn, GoodBucketName and DbInstanceId; CreateDBSnapshot reaches Status 'available'; StartExportTask with S3BucketName naming a bucket that does not exist raises HTTP 400 InvalidS3BucketFault with Message "The S3 bucket <nonexistent-bucket> isn't valid. Either it isn't located in the current AWS Region or it doesn't exist." (fixed text, with <nonexistent-bucket> copied from the request's S3BucketName); DescribeExportTasks for that identifier returns no task; the same export against the stack's real bucket is accepted and does not end FAILED.

Actual: no assertion is reached. Replay detail: 'Error: the check timed out: its process outlived its 60s budget and was killed' while the staged CloudFormation stack / snapshot chain is still not terminal. The emulator is never asked for the StartExportTask refusal at all.

## Steps to Reproduce
1. CreateStack with AWS::S3::Bucket, AWS::IAM::Role (AssumeRolePolicy trusting export.rds.amazonaws.com, with s3:PutObject*/GetObject*/ListBucket/DeleteObject*/GetBucketLocation on that bucket), AWS::KMS::Key granting that role kms:CreateGrant/kms:DescribeKey, and AWS::RDS::DBInstance (postgres, db.t3.micro, 20 GiB); Capabilities CAPABILITY_IAM, CAPABILITY_NAMED_IAM.
2. Poll DescribeStacks for a terminal status — observe it never reaches CREATE_COMPLETE / CREATE_FAILED / ROLLBACK_COMPLETE.
3. (Blocked) CreateDBSnapshot on the instance and wait for Status 'available'.
4. (Blocked) StartExportTask with S3BucketName set to a bucket name that was never created, and the stack's role ARN and KMS key ARN; expect HTTP 400 InvalidS3BucketFault with AWS's sentence and no task created, then the same call against the stack's bucket to be accepted.
5. Replay: rds__s3.cfn-deploy-rds-s3-export-bucket-missing-negative.
