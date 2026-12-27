Issue-Severity: HIGH
Issue-Corpus: simparity-behavioral-aws-v1
Issue-Corpus-Kind: behavioral
Issue-Trace-Ids: events__s3__sqs.cfn-s3-eventbridge-sqs-deploy
Issue-Key: events__s3__sqs.cfn-s3-eventbridge-sqs-deploy|_deploy_cfn#3|AssertionError|raise AssertionError(f"Stack {name} ended in {stack['StackStatus']}")
Issue-Finder-Service: com.amazonaws.eventbridge#AWSEvents
Issue-Trace-Services: com.amazonaws.eventbridge#AWSEvents com.amazonaws.s3#AmazonS3 com.amazonaws.sqs#AmazonSQS
Issue-Commit: 2bd5833a4ee66a507aea42d100d7c28c2e5a80cc

# events__s3__sqs: the S3→EventBridge→SQS CloudFormation deploy rolls back — a stack whose SourceBucket is an AWS::S3::Bucket never reaches CREATE_COMPLETE

> _Note: this issue was identified against the code base at commit `2bd5833a4ee66a507aea42d100d7c28c2e5a80cc`. If you are an issue fixer working on this, the code base you are currently working in can have drifted, so you might need to trace the issue back to the current code base._

## Operation
CreateStack

## Description
Cause 1 of 1: deploying deployments/s3-sqs-notification.yaml (NotifyQueue + NotifyQueuePolicy + SourceBucket, an AWS::S3::Bucket with a QueueConfigurations NotificationConfiguration and an explicit BucketName parameter) ends in ROLLBACK_COMPLETE, so the S3→SQS notification edge the check grades end-to-end is never reached.

  AWS: Smithy (s3): CreateBucket is `PUT /{Bucket}` with success code 200 and models only `BucketAlreadyExists` (409) and `BucketAlreadyOwnedByYou` (409) as errors; on AWS the queue, its policy and the bucket all create (the DependsOn ordering makes the queue policy exist before the notification configuration is applied) and the stack reaches CREATE_COMPLETE, publishing BucketName/QueueUrl/QueueArn. HTTP 400 `AuthorizationHeaderMalformed` is AWS's answer only when the request's SigV4 credential-scope region disagrees with the receiving endpoint's region, with the fixed sentence "The authorization header is malformed; the region '<signed-region>' is wrong; expecting '<endpoint-region>'" whose two values come from the request's scope and from the endpoint.
  Emulator: the stack settles ROLLBACK_COMPLETE. This check does not surface the failing resource's reason; sibling checks in the same replay that do surface it for an AWS::S3::Bucket show `Resource handler returned message: "The authorization header is malformed; the region 'us-west-2' is wrong; expecting 'us-east-1' (Service: S3, Status Code: 400 ...)"` with HandlerErrorCode InvalidRequest, the rollback Delete of that bucket refused identically. Hypothesis: the same cause — the CloudFormation AWS::S3::Bucket provider addresses the global/us-east-1 S3 endpoint while signing with the stack's own region, and/or the S3 front door derives the expected credential-scope region from the request host and defaults it to us-east-1. Direct boto3 S3 traffic in us-west-2 succeeds against this emulator, so the refusal is confined to the CloudFormation-internal S3 path.
  Why: a client cannot provision an S3-notification estate by CloudFormation outside us-east-1; CreateStack is accepted and then rolled back, and the reason blames the caller's own correct region.
  Fix: the S3 client/endpoint resolution the CloudFormation AWS::S3::Bucket resource provider uses on Create and on the rollback Delete, and/or the S3 front door's credential-scope region check (expected region from the request, not a us-east-1 default). Re-deploy the template afterwards and attribute any remaining rollback to the resource DescribeStackEvents then names.
  Traces: events__s3__sqs.cfn-s3-eventbridge-sqs-deploy.

## Evidence
Behavioral replay (simparity-behavioral-aws-v1), check events__s3__sqs.cfn-s3-eventbridge-sqs-deploy, verdict mismatch:

AssertionError: Stack sim2real-xsvc-stk-ec7bf2ddb2f2 ended in ROLLBACK_COMPLETE (raised from `_deploy_cfn(ctx, template, parameters={"BucketName": bucket_name})`).

Expected on AWS: StackStatus CREATE_COMPLETE for deployments/s3-sqs-notification.yaml, then an ObjectCreated write is observed on the NotifyQueue.

Resource-level reason recorded for the same resource type elsewhere in this replay: `"The authorization header is malformed; the region 'us-west-2' is wrong; expecting 'us-east-1' (Service: S3, Status Code: 400 ...)" (HandlerErrorCode: InvalidRequest)`. Stack/bucket names and request ids are per-run values, not requirements.

## Steps to Reproduce
1. Clone the repo, build and boot the emulator; use a client in the suite's default region (us-west-2).
2. CreateStack with deployments/s3-sqs-notification.yaml, passing BucketName=<unique>, and poll DescribeStacks.
3. Observe StackStatus ROLLBACK_COMPLETE instead of CREATE_COMPLETE.
4. DescribeStackEvents: the SourceBucket (AWS::S3::Bucket) row is CREATE_FAILED with the S3 400 AuthorizationHeaderMalformed reason naming us-west-2 wrong and us-east-1 expected.
5. Contrast with s3:CreateBucket issued directly by a us-west-2-signed client (LocationConstraint us-west-2): it succeeds.
