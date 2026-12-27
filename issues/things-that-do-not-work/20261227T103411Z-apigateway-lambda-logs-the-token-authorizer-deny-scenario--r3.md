Issue-Severity: HIGH
Issue-Corpus: simparity-behavioral-aws-v1
Issue-Corpus-Kind: behavioral
Issue-Trace-Ids: apigateway__lambda__logs.apigw-lambda-authorizer-deny-blocks-backend-invocation
Issue-Key: apigateway__lambda__logs.apigw-lambda-authorizer-deny-blocks-backend-invocation|_stays_absent#22|Timeout|time.sleep(interval_s)
Issue-Finder-Service: com.amazonaws.cloudwatchlogs#Logs_20140328
Issue-Trace-Services: com.amazonaws.apigateway#BackplaneControlService com.amazonaws.cloudwatchlogs#Logs_20140328 com.amazonaws.lambda#AWSGirApiService
Issue-Commit: 7eb41f2d50c5fac9c1e2886826dea6e49096a683

# apigateway__lambda__logs: the TOKEN-authorizer Deny scenario still reaches no verdict — the 403 explicit-deny refusal and the "backend never ran" evidence are never both observable

> _Note: this issue was identified against the code base at commit `7eb41f2d50c5fac9c1e2886826dea6e49096a683`. If you are an issue fixer working on this, the code base you are currently working in can have drifted, so you might need to trace the issue back to the current code base._

## Operation
Invoke (execute-api data plane, CUSTOM/TOKEN authorizer Deny)

## Description
Cause 1 of 1: the scenario that proves a Lambda TOKEN authorizer's Deny decision stops a request before the backend integration runs never reaches an assertion against this emulator — the check is killed at the harness budget (60 s in this run) with no status, no error code and no log evidence produced.

  AWS: Smithy (apigateway): CreateAuthorizer's AuthorizerType enum includes TOKEN ("a Lambda function using a single authorization token submitted in a custom header"), and GatewayResponseType models ACCESS_DENIED as the gateway response class for an authorizer that refuses a request. On real AWS a method with authorizationType=CUSTOM bound to a TOKEN authorizer whose returned policy document carries Effect=Deny for the request's methodArn is refused AT THE STAGE: HTTP 403 with header x-amzn-ErrorType: AccessDeniedException and the ACCESS_DENIED gateway-response body, whose fixed text is "User is not authorized to access this resource with an explicit deny" (the check only requires the body to contain "not authorized"); the AWS_PROXY integration is NOT dispatched, which AWS makes observable as the permanent ABSENCE of the backend function's invocation record in its /aws/lambda/<function> log group, while the stage's access log DOES record the request with $context.status "403" and the stage-qualified $context.path "/<stage>/<resource>". The resource name, stage name, marker string and request id in any one recording are values taken from the request and the emulator's state, not part of the requirement; the 403, the x-amzn-ErrorType value and the fixed deny sentence are. Recorded behavior only for the exact delivery latencies.
  Emulator: the replay produces `Error: Check timed out after 60.0s` — the check makes no progress to any of its assertions, so neither the 403 refusal, nor the deny message, nor the "backend log group stayed empty" observation, nor the 403 access-log record is ever established. The check's own waits (a 120 s absence window over the backend log group, a 120 s confirmed-delivery control, and polling of the invoke URL until it answers 200/401/403) never settle: against a working front door the first accepted status arrives in seconds, so the hang is on the execute-api authorizer/integration path and/or on CloudWatch Logs delivery for the two functions, not on a single slow assertion.
  Why: a client cannot verify the single most important property of a custom authorizer — that a Deny stops the request before the backend runs. An authorizer-protected API is unverifiable against this emulator, and a scenario that hangs is worse than a wrong answer because the caller gets no status at all; if the emulator is in fact ignoring the policy document, the over-permissive 200 is invisible for the same reason.
  Fix: the execute-api data-plane handler for a CUSTOM/TOKEN authorizer must reach a terminal decision (invoke the authorizer, honour Effect=Deny for the methodArn by answering 403 ACCESS_DENIED with the x-amzn-ErrorType header and the explicit-deny sentence, and never dispatch the integration), and the stage access-log + Lambda execution-log delivery into CloudWatch Logs must settle so the backend group can be read and shown empty.
  Note: open issue 20261107T191316Z-apigateway-lambda-logs-the-lambda-authorizer-deny-check.md describes the same check hanging at an earlier commit and a different budget (180 s) with a different failure key; the replay did not mark this failure as owned by it, so it is filed here and that issue is named rather than relied on. It is a different work item and does not cover this replay key.
  Traces: apigateway__lambda__logs.apigw-lambda-authorizer-deny-blocks-backend-invocation.

## Evidence
Behavioral replay (simparity-behavioral-aws-v1), check apigateway__lambda__logs.apigw-lambda-authorizer-deny-blocks-backend-invocation, verdict mismatch.

Expected: GET <stage invoke url>/secure with Authorization: deny-me answers HTTP 403, x-amzn-ErrorType: AccessDeniedException, body containing the ACCESS_DENIED sentence "User is not authorized to access this resource with an explicit deny"; the backend function's /aws/lambda/<name> log group never receives its BACKEND-INVOKED line; the stage access log receives a JSON record whose "status" is "403" and whose "path" is the stage-qualified "/test/secure" with a non-empty "requestId"; and the control request with Authorization: allow-me answers 200 with the backend marker and its BACKEND-INVOKED line appears.

Actual: Error: Check timed out after 60.0s — no HTTP status, no error code, no access-log record and no backend-log observation were produced.

(The generated function names, api id, stage name and marker string are per-run values and not part of the requirement; the 403 status, the AccessDeniedException error type, the explicit-deny sentence, the suppressed integration dispatch and the access-log record's stage-qualified path are.)

## Steps to Reproduce
1. Clone the repo, build and boot the emulator, point a client at it.
2. Create two Lambda functions: an authorizer returning a policy with Effect=Allow only for authorizationToken == "allow-me" (Deny otherwise) for event["methodArn"], and a backend that prints a BACKEND-INVOKED marker.
3. CreateRestApi(REGIONAL); CreateResource(pathPart="secure"); CreateAuthorizer(type="TOKEN", identitySource="method.request.header.Authorization", authorizerResultTtlInSeconds=0); PutMethod(httpMethod=GET, authorizationType="CUSTOM", authorizerId=<id>); PutIntegration(type="AWS_PROXY" to the backend); AddPermission for both functions; set the account cloudwatchRoleArn; CreateDeployment + UpdateStage with accessLogSettings naming a log group and a format containing $context.requestId, $context.status and $context.path.
4. GET <invoke url>/secure with header Authorization: deny-me.
5. Observe that no terminal answer is produced: the request never settles on 200/401/403 and the check is killed at the harness budget, so neither the 403 explicit-deny refusal nor the empty backend log group nor the 403 access-log record can be read.
