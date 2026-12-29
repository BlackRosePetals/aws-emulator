Issue-Severity: MEDIUM
Issue-Corpus: simparity-behavioral-aws-v1
Issue-Corpus-Kind: behavioral
Issue-Trace-Ids: s3__sagemaker.sagemaker-processing-job-missing-s3-list-permission-negative
Issue-Key: s3__sagemaker.sagemaker-processing-job-missing-s3-list-permission-negative|_create_processing_job_with_retry#11|Timeout|time.sleep(5)
Issue-Finder-Service: com.amazonaws.sagemaker#SageMaker
Issue-Trace-Services: com.amazonaws.s3#AmazonS3 com.amazonaws.sagemaker#SageMaker
Issue-Commit: 1781c76032057eb3a60d0d91d8df0dd6352207a2

# s3__sagemaker: the processing-job missing-s3:ListBucket scenario reaches no verdict — the check is killed at its 60 s budget with no assertion reached

> _Note: this issue was identified against the code base at commit `1781c76032057eb3a60d0d91d8df0dd6352207a2`. If you are an issue fixer working on this, the code base you are currently working in can have drifted, so you might need to trace the issue back to the current code base._

## Operation
CreateProcessingJob

## Description
Cause 1 of 1: the S3-permission differential for CreateProcessingJob never produces an answer — the replay is terminated at the 60 s budget before the first assertion runs, so neither the negative refusal nor the positive control can be graded. Failing check: s3__sagemaker.sagemaker-processing-job-missing-s3-list-permission-negative.

AWS: Smithy (services/service-com-amazonaws-sagemaker-sagemaker/smithy-model/com-amazonaws-sagemaker-sagemaker.json) does not model the permission check, so this is recorded behavior only. The recording shows the whole flow completing well inside the budget: SageMaker enumerates an S3Prefix ProcessingInput with the execution role AT CreateProcessingJob TIME, so a role holding s3:GetObject but NOT s3:ListBucket on the input bucket is refused SYNCHRONOUSLY with HTTP 400, code ValidationException and the message `No S3 objects found under S3 URL "s3://<input bucket>/<prefix>/" given in input data source. Please ensure that the bucket exists in the selected region (<region>), that objects exist under that S3 prefix, and that the role "<role arn>" has "s3:ListBucket" permissions on bucket "<input bucket>". Error message from S3: User: arn:aws:sts::<account>:assumed-role/<role name>/AnalyticsValidation is not authorized to perform: s3:ListBucket on resource: "arn:aws:s3:::<input bucket>" because no identity-based policy allows the s3:ListBucket action` — fixed text is every word outside the substitutions; the variable parts are the input bucket and prefix, the Region, the execution role ARN and its role-name tail, and the account id, all taken from the request and the caller's identity. The otherwise-identical role that DOES hold s3:ListBucket is accepted, its job reaches ProcessingJobStatus Completed, and the declared output object appears in the output bucket byte-for-byte; the refused job's output prefix stays empty.

Emulator: the check produced no verdict at all — "Check timed out after 60.0s", with no traceback and no assertion reached. Nothing in the flow settled: neither the synchronous refusal of the no-ListBucket role nor a terminal status for the positive-control processing job was observable inside the budget.

Why: a client cannot tell a missing permission from a slow service. The whole point of this control-plane refusal is that it is synchronous — it tells the caller immediately that the execution role cannot enumerate its input — and against the emulator the caller instead hangs, so permission mistakes surface as latency rather than as the ValidationException AWS returns.

Fix: the processing-job path must settle inside a normal client budget: CreateProcessingJob must perform the S3Prefix enumeration under the execution role synchronously and refuse with the ValidationException above when s3:ListBucket is denied (leaving no job behind), and an accepted processing job must progress to a terminal ProcessingJobStatus and write its declared output rather than leaving the caller polling. Related open issue 20261024T160943Z-sagemaker-runs-no-job-work-processing-pipeline-step.md records that processing jobs never execute at all; the report marks this check neither ALREADY FILED nor OWNED, so that issue does not cover it, and the missing synchronous refusal of the no-ListBucket role is a separate requirement from running the job.

Traces: the failing check listed in trace_ids.

## Evidence
Check s3__sagemaker.sagemaker-processing-job-missing-s3-list-permission-negative:
  Error: "Check timed out after 60.0s" — no traceback, no assertion line, so nothing in the scenario was graded.
  The assertions that never ran are: (a) check line 11330 — CreateProcessingJob with the role that lacks s3:ListBucket must RAISE, otherwise "CreateProcessingJob accepted a role that cannot s3:ListBucket its input prefix"; (b) check line 11334 — that refusal must be ('ValidationException', 'No S3 objects found under S3 URL "s3://<bucket>/input/" given in input data source. Please ensure that the bucket exists in the selected region (<region>), that objects exist under that S3 prefix, and that the role "<role arn>" has "s3:ListBucket" permissions on bucket "<bucket>". Error message from S3: User: arn:aws:sts::<account>:assumed-role/<role name>/AnalyticsValidation is not authorized to perform: s3:ListBucket on resource: "arn:aws:s3:::<bucket>" because no identity-based policy allows the s3:ListBucket action'); (c) check line 11346 — the positive-control job must reach ProcessingJobStatus 'Completed'; (d) check line 11348 — its output object must hold the input bytes; (e) check line 11353 — the refused job's output prefix must hold no objects.
  Bucket names, role names and the account id are per-run values filling the message template, not part of it.

## Steps to Reproduce
1. Create input and output buckets for a positive control, put an object under input/, and create an IAM role SageMaker may assume holding s3:GetObject on <input>/* , s3:ListBucket on <input>, s3:PutObject on <output>/* and s3:ListBucket on <output>.
2. CreateProcessingJob with that role, an S3Prefix ProcessingInput of s3://<input>/input/, a ProcessingOutput to s3://<output>/output/ and an entrypoint that copies the input file to the output path.
3. Create a second pair of buckets and an otherwise-identical role that deliberately OMITS s3:ListBucket on its input bucket, and call CreateProcessingJob the same way.
4. Expected: step 3 is refused immediately with HTTP 400 ValidationException and the 'No S3 objects found under S3 URL ... s3:ListBucket ...' sentence, and step 2's job reaches Completed with the copied object present, all within a normal client timeout. Observed: the flow never settles and the replay is killed at 60 s with no refusal and no terminal job status.
