Issue-Severity: MEDIUM
Issue-Corpus: simparity-behavioral-aws-v1
Issue-Corpus-Kind: behavioral
Issue-Trace-Ids: batch__s3.batch-array-24-shards-write-own-object-and-out-of-scope-put-denied
Issue-Finder-Service: com.amazonaws.s3#AmazonS3
Issue-Trace-Services: com.amazonaws.batch#AWSBatchV20160810 com.amazonaws.s3#AmazonS3
Issue-Commit: 2396f6455a10da867f6627dcb8dc4f0da5d4ada9

# batch__s3: a 24-shard Batch array job never settles, so the per-shard object writes and the out-of-scope PutObject denial are never observed

> _Note: this issue was identified against the code base at commit `2396f6455a10da867f6627dcb8dc4f0da5d4ada9`. If you are an issue fixer working on this, the code base you are currently working in can have drifted, so you might need to trace the issue back to the current code base._

## Operation
SubmitJob

## Description
1 net-new root cause in this service, grounded in 1 failing check.

Cause 1 of 1: an AWS Batch array job of 24 children makes no observable progress against the emulator — the check outlives its whole budget without any child job reaching a terminal state.
AWS: SubmitJob with an ArrayProperties size of 24 creates the parent and its 24 children; DescribeJobs reports each child moving SUBMITTED -> RUNNABLE -> STARTING -> RUNNING -> SUCCEEDED, each child writes the one S3 object scoped to its own AWS_BATCH_JOB_ARRAY_INDEX, and a PutObject to a key outside the job role's resource scope is refused with AccessDenied. The whole array settles well inside the check's budget. Recorded behavior only: no model states a latency bound, so the requirement is that the array progresses to a terminal state at all.
Emulator: the check's process outlives its 60 s budget and is killed — 'the check timed out: its process outlived its 60s budget and was killed'. No shard object write and no denial are ever observed, so neither the happy path nor the negative class is graded. The replay does not record which call stalls; the fixer should re-replay and read which request never returns or which job state never advances.
Why: a client that submits an array job and polls DescribeJobs waits forever: the job neither succeeds nor fails, no output object appears, and the IAM scoping the job depends on is never exercised.
Fix: the Batch job-state machine for array jobs — the transition of array children out of SUBMITTED/RUNNABLE and the container work that writes each shard's S3 object — in this service's job handlers and state.
Traces: batch__s3.batch-array-24-shards-write-own-object-and-out-of-scope-put-denied

## Evidence
batch__s3.batch-array-24-shards-write-own-object-and-out-of-scope-put-denied:
  expected: all 24 array children reach SUCCEEDED, each writes the object for its own array index, and a PutObject outside the job role's resource scope is refused AccessDenied
  actual:   Error: the check timed out: its process outlived its 60s budget and was killed — no shard reached a terminal state

## Steps to Reproduce
Register a job definition and submit a job with ArrayProperties.size = 24 whose container writes one S3 object keyed by AWS_BATCH_JOB_ARRAY_INDEX and then attempts a PutObject outside its role's resource scope; poll DescribeJobs for the array children. No child leaves its initial state and the run never terminates.
