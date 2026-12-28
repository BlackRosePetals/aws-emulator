Issue-Source: trace-sweep-divergence
Issue-Trace: resource-api-key-provider-name-validation
Issue-Step: task#7
Issue-Severity: LOW
Issue-Corpus: simparity-wire-aws-v1
Issue-Corpus-Kind: wire
Issue-Trace-Ids: resource-api-key-provider-name-validation
Issue-Shape-Id: com.amazonaws.bedrockagentcore#AmazonBedrockAgentCore
Issue-Key: bedrock-agentcore|GetResourceApiKey|4xx->4xx|$headers.x-amzn-errortype
Issue-Finder-Service: com.amazonaws.bedrockagentcore#AmazonBedrockAgentCore
Issue-Trace-Services: com.amazonaws.bedrockagentcore#AmazonBedrockAgentCore
Issue-Commit: 7e7da31a0ee218f13aecb4e4886048a1a065ebff

# GetResourceApiKey 401 refusal emits an x-amzn-errortype whose form diverges from AWS

> _Note: this issue was identified against the code base at commit `7e7da31a0ee218f13aecb4e4886048a1a065ebff`. If you are an issue fixer working on this, the code base you are currently working in can have drifted, so you might need to trace the issue back to the current code base._

## Operation
GetResourceApiKey

## Description
1 cause. The emulator's 401 refusal of GetResourceApiKey carries an `x-amzn-errortype` response header whose VALUE FORM does not match the one the recording carries, while the HTTP status and the response body of the same refusal do match.

Cause 1 of 1: GetResourceApiKey — the identity-plane refusal of a call whose presented credential/`resourceCredentialProviderName` combination AWS answers 401 for.
  AWS: Smithy: GetResourceApiKey (POST /identities/api-key, restJson1) models UnauthorizedException with @httpError 401 alongside AccessDeniedException 403, ResourceNotFoundException 404, ThrottlingException 429 and ValidationException 400; its input members are workloadIdentityToken (@sensitive, @length 1..131072) and resourceCredentialProviderName (@length 1..128, @pattern ^[a-zA-Z0-9\-_]+$). Recorded behavior only for the header: the recorded response is HTTP 401 and carries an `x-amzn-errortype` header whose literal value the fixture does not assert but whose SHAPE it does, and the emulator's value does not conform to that shape (replay verdict `shape_mismatch` on `$headers.x-amzn-errortype`). The requirement is that the error-type header name the refusal exactly as AWS emits it for this operation's 401 class, in the same form, so error dispatch keyed on the header resolves the same error shape as the body does. Hypothesis: AWS emits the Coral-qualified `<ShapeName>:<namespace URI>` form of the error type on this endpoint, which is a different shape from a bare shape name; neither the model nor the fixture states the literal, so only the shape difference is established.
  Emulator: HTTP 401 (correct) with `x-amzn-errortype: UnauthorizedException` — a bare exception name whose shape the replay reports as not matching the recorded header's. No other field of the step diverges: the status matches and no body member (message/__type) is reported divergent.
  Why: an SDK/client maps a restJson1 error to its modeled shape from `x-amzn-errortype` BEFORE it looks at the body, so a client reading a differently-formed value either fails to resolve the error shape and surfaces a generic/unknown service error, or resolves it by a different code path than it does against AWS; retry and credential-refresh logic hung off UnauthorizedException then does not run the way it does in production, even though the status and the message are right.
  Fix: the restJson1 error serializer on this service's refusal path (the component that writes the `x-amzn-errortype` header for a modeled error), as reached by the GetResourceApiKey 401 path — see services/service-com-amazonaws-bedrockagentcore-amazonbedrockagentcore/src/ops/get_resource_api_key.rs (handler refusal paths, lines 175-262) for the operation side. It is NOT the status or the message that must change, only the header value's form.
  Traces: resource-api-key-provider-name-validation#task#7.

Not covered by an existing issue: open issue 20261217T033722Z-bedrock-agentcore-request-validation-preempts-authorization-payments-and-cross-account.md owns the same header verdict on the PAYMENTS operations (its replay key covers payment-balance-chain-and-token-enum-edges#task#4) but names neither GetResourceApiKey nor this fixture step; open issue 20261227T170729Z-bedrock-agentcore-lambda-an-unsigned-mcp-call-to.md concerns the gateway MCP endpoint's 401 BODY envelope, not this operation's error-type header.

## Evidence
Replay of resource-api-key-provider-name-validation#task#7 (operation GetResourceApiKey, service bedrock-agentcore): expected status 401, got 401 (match). Divergence: `$headers.x-amzn-errortype: shape_mismatch (expected '<shaped-not-asserted>', got 'UnauthorizedException')` — divergence_key `service=bedrock-agentcore|GetResourceApiKey|status=401->401|keys=$headers.x-amzn-errortype`, verdict `mismatch`, affected_count 1. The recorded header's literal value is not asserted by the fixture (it is a shaped value); the emulator's bare `UnauthorizedException` does not conform to that shape. Fixed text of the requirement: the header must name the operation's 401 error shape in AWS's own form; no part of it is taken from the request.

## Steps to Reproduce
1. Build and boot the emulator from this checkout.
2. Replay wire fixture `resource-api-key-provider-name-validation` and stop at step `task#7` (a GetResourceApiKey call whose presented workloadIdentityToken / resourceCredentialProviderName combination is refused 401).
3. Compare the response's `x-amzn-errortype` header with the recording's: the status (401) and the body agree, but the header value's form does not — the emulator sends the bare name `UnauthorizedException`.
4. The remaining assertions of the step pass, so the header is the only field to re-check after a fix.
