Issue-Severity: HIGH
Issue-Corpus: simparity-behavioral-aws-v1
Issue-Corpus-Kind: behavioral
Issue-Trace-Ids: batch__s3.batch-array-24-shards-write-own-object-and-out-of-scope-put-denied
Issue-Finder-Service: com.amazonaws.batch#AWSBatchV20160810
Issue-Trace-Services: com.amazonaws.batch#AWSBatchV20160810 com.amazonaws.s3#AmazonS3
Issue-Commit: e5358f9cf159a87648ff8b3770194622d629bd9b

# batch__s3: a 24-wide Batch array job never settles, so the per-shard S3 writes and the jobRole out-of-scope PutObject denial are never graded

> _Note: this issue was identified against the code base at commit `e5358f9cf159a87648ff8b3770194622d629bd9b`. If you are an issue fixer working on this, the code base you are currently working in can have drifted, so you might need to trace the issue back to the current code base._

## Operation
SubmitJob

## Description
Cause 1 of 1: a 24-child Batch array job submitted to a Fargate queue never reaches a terminal status (and its children never settle), so the whole array/S3 scenario is killed at the check's budget without reaching a single assertion.

AWS: recorded behavior only for the end-to-end timing; the modelled surface is Smithy: SubmitJob takes arrayProperties.size (an array job of 2..10000 children), and JobStatus = SUBMITTED | PENDING | RUNNABLE | STARTING | RUNNING | SUCCEEDED | FAILED, with JobDetail$arrayProperties.statusSummary counting children per status. On AWS, a 24-wide array over a Fargate compute environment expands into 24 child jobs, drains in waves bounded by the environment's maxvCpus, and the parent settles with statusSummary SUCCEEDED == 24 / FAILED == 0; ListJobs over the parent enumerates exactly 24 children with indexes 0..23, each with its own distinct container.taskArn and exitCode 0. The recording shows this completing well inside the check's budget, and the jobRole-scoped probe job getting AccessDenied on a PutObject outside `out/*` while its in-scope PUT succeeds.

Emulator: the array job never settles. The check polls DescribeJobs for the parent to reach SUCCEEDED/FAILED (or any FAILED in statusSummary) and the poll never satisfies; the process outlives its 60 s budget and is killed, so no assertion about children, task ARNs, exit codes, the 24 written S3 objects or the out-of-scope PUT denial is ever evaluated. The scenario yields no verdict at all rather than a wrong value.

Why: a client that submits an array job and waits on it hangs forever — the parent never becomes terminal, statusSummary never converges, and no child is ever placed, so nothing the children would do (the per-shard S3 objects, the per-child ECS tasks, the IAM jobRole scoping of their writes) ever happens. Array-job workloads are unusable and every downstream assertion about them is unobservable.

Fix: the Batch array-job expansion and scheduling path in the batch service crate — the component that expands arrayProperties.size into child jobs, places them in waves against the compute environment's maxvCpus, runs each child's container and rolls child statuses up into the parent's arrayProperties.statusSummary and terminal status.

Traces: behavioral check batch__s3.batch-array-24-shards-write-own-object-and-out-of-scope-put-denied (mismatch: "the check timed out: its process outlived its 60s budget and was killed"). The suite did not mark this check as filed or owned by any open issue. Similar-looking open issues exist for the same scenario (most recently 20261227T171109Z-batch-s3-a-24-shard-batch-array-job-c6f7aa.md, 20261227T144634Z-batch-s3-a-24-wide-batch-array-job-993ba5.md and 20261227T130357Z-batch-s3-a-24-wide-batch-array-job-32a513.md) — none of them carries this check's replay key, so this is filed and names them for the fixer to consolidate.

## Evidence
Expected (AWS): the parent array job reaches a terminal status with arrayProperties.statusSummary SUCCEEDED == 24, FAILED == 0; ListJobs enumerates 24 children with indexes 0..23, each with a distinct container.taskArn and exitCode 0; 24 shard objects are written under out/ and the probe job's PutObject outside the jobRole's out/* prefix is refused AccessDenied while its in-scope PUT succeeds.
Actual (emulator): DescribeJobs on the parent never reports SUCCEEDED/FAILED and statusSummary never records a terminal child; the check's process is killed at its 60 s budget before the first assertion, so the array expansion, the per-child tasks, the S3 writes and the prefix-scope denial are all ungraded.

## Steps to Reproduce
1. Create a bucket and PUT 24 input shards under in/shard-0 .. in/shard-23.
2. Create an IAM jobRole scoped to s3:GetObject on in/* and s3:PutObject on out/*, plus an ECS task execution role and a log group.
3. Create a MANAGED FARGATE compute environment with a small maxvCpus and a job queue bound to it (wait for VALID).
4. RegisterJobDefinition for the shard program and SubmitJob with arrayProperties={"size": 24}; also submit a single probe job under the same jobRole.
5. Poll DescribeJobs on the array parent for a terminal status / statusSummary.
6. Observe the parent never settles: no child is placed, statusSummary never converges, and the scenario is killed at its budget.
