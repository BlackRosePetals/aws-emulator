Issue-Source: trace-sweep-divergence
Issue-Trace: lambda-web-create-web-function-tag-count-stops-at-50-below-the-model-maximum
Issue-Step: task#6
Issue-Severity: MEDIUM
Issue-Corpus: simparity-wire-aws-v1
Issue-Corpus-Kind: wire
Issue-Trace-Ids: lambda-web-create-web-function-tag-count-stops-at-50-below-the-model-maximum lambda-web-create-web-function-tag-key-length-1-to-128 lambda-web-create-web-function-tag-value-character-set lambda-web-create-web-function-tag-value-length-0-to-256 lambda-web-create-web-function-timeout-seconds-range-3-to-900
Issue-Shape-Id: com.amazonaws.lambdaweb#LambdaWeb
Issue-Key: lambda-web|CreateWebFunction|2xx->2xx|$.revision.stateReason
Issue-Finder-Service: com.amazonaws.lambdaweb#LambdaWeb
Issue-Trace-Services: com.amazonaws.lambdaweb#LambdaWeb
Issue-Commit: 66de1c10cccd10ec3c5c88bc1484a5bcb0c250a2

# lambda-web CreateWebFunction serves the wrong revision.stateReason text for a Pending revision

> _Note: this issue was identified against the code base at commit `66de1c10cccd10ec3c5c88bc1484a5bcb0c250a2`. If you are an issue fixer working on this, the code base you are currently working in can have drifted, so you might need to trace the issue back to the current code base._

## Operation
CreateWebFunction

## Description
Cause 1 of 1: the 202 CreateWebFunction response body carries a `revision.stateReason` whose text does not match what the service reports for a freshly created (Pending) revision.

AWS: Smithy (com.amazonaws.lambdaweb) — CreateWebFunction PUT /2025-03-07/web-functions, http code 202; output member `revision` targets FunctionRevisionSummary, whose member `stateReason` targets String and is @required, documented as "The reason for the current state of the revision." The sibling `state` member targets the RevisionState enum (Pending | Active | Failed), whose documentation describes Pending as "The revision is being built." — that sentence is the documentation of the STATE, not the value of the stateReason field. The fixture records a stateReason value at this step that the corpus shape-matches rather than value-asserts (reported as `<shaped-not-asserted>`), so the literal AWS text for this state is recorded behavior only and is not reproduced here; what the recording does establish is that the value the emulator returns is not the recorded one. Message rule as it applies here: `revision.stateReason` is a human-readable reason string whose fixed text is fixed by the revision's state and whose variable parts (revision id/ARN, failure detail) come from the request and the emulator's own state — it must not be a literal lifted from the model's enum documentation.

Emulator: on every CreateWebFunction that is accepted (HTTP 202, which matches), the emulator emits `$.revision.stateReason` = "The revision is being built." — verbatim the RevisionState `Pending` documentation sentence from the Smithy model. Replay reports `$.revision.stateReason: value_mismatch (expected '<shaped-not-asserted>', got 'The revision is being built.')` with expected_status 202 and actual_status 202, i.e. the status, the rest of the envelope and all other asserted members are correct; only this one required string diverges. The cluster covers 6 steps across 5 fixtures, so it is not specific to one request shape — it fires for every create, independent of tags, tag key/value length and timeout.

Hypothesis: the response builder derives `stateReason` by stringifying the RevisionState enum's documentation instead of holding a per-revision reason on the revision record, so every Pending revision gets the same doc sentence and a revision that later fails or activates has no distinct reason to report either.

Why: `revision.stateReason` is @required and is the only field that explains a revision's state to a caller. A client polling a newly created web function reads a reason string the service never emits; any client that branches on, logs, surfaces or asserts on the reason text (waiters, console/CLI output, CI assertions on build progress and build failure) sees text that does not correspond to anything AWS returns, and a build-failure reason can never be distinguished from the generic pending text.

Fix: the CreateWebFunction handler's response construction for the FunctionRevisionSummary — the revision record's state machine should carry its own stateReason string, set when the revision is created and updated when it transitions to Active/Failed, and the serializer should emit that stored value rather than a constant derived from the RevisionState enum documentation.

Traces: lambda-web-create-web-function-tag-count-stops-at-50-below-the-model-maximum#task#6 (representative); also lambda-web-create-web-function-tag-key-length-1-to-128#task#6, lambda-web-create-web-function-tag-value-character-set#task#6, lambda-web-create-web-function-tag-value-length-0-to-256#task#6, lambda-web-create-web-function-timeout-seconds-range-3-to-900#task#6 and #task#7.

Related but distinct open issues (they do NOT cover this cause): 20261230T202629Z-lambda-web-createwebfunction-accepts-more-than-50-tags.md owns the tag-count 400/404 divergences in the same fixtures; 20261230T120751Z-lambda-web-createwebfunction-a-65-character-endpointconfig-endpointname.md covers endpointName validation wording.

## Evidence
Replay cluster divergence_key `service=lambda-web|CreateWebFunction|status=202->202|keys=$.revision.stateReason`, verdict mismatch, affected_count 6.

Expected (recorded): HTTP 202, `$.revision.stateReason` = the service's own reason text for the revision's current state (recorded as `<shaped-not-asserted>` by the corpus, so its literal text is withheld).
Actual (emulator): HTTP 202, `$.revision.stateReason` = "The revision is being built." — identical to the RevisionState `Pending` documentation sentence in the Smithy model.

Detail line, verbatim: `$.revision.stateReason: value_mismatch (expected '<shaped-not-asserted>', got 'The revision is being built.')`

Model citation: com.amazonaws.lambdaweb#FunctionRevisionSummary$stateReason -> String, @required, doc "The reason for the current state of the revision."; com.amazonaws.lambdaweb#RevisionState values [Pending, Active, Failed], doc for Pending: "The revision is being built." Status/code are correct (202 expected, 202 served); no error code is involved.

## Steps to Reproduce
1. Boot the emulator from this checkout and replay the wire corpus (replay_wire_corpus).
2. Replay fixture `lambda-web-create-web-function-tag-count-stops-at-50-below-the-model-maximum`, step `task#6`: a CreateWebFunction call (PUT /2025-03-07/web-functions) with a valid functionName, revisionConfig and endpointConfig.
3. The emulator answers 202 as recorded. Read `$.revision.stateReason` in the response body.
4. Observe it is the constant "The revision is being built." rather than the revision reason the recording carries for the newly created Pending revision.
5. The same mismatch reproduces on every accepted create in the cluster: lambda-web-create-web-function-tag-key-length-1-to-128#task#6, lambda-web-create-web-function-tag-value-character-set#task#6, lambda-web-create-web-function-tag-value-length-0-to-256#task#6, lambda-web-create-web-function-timeout-seconds-range-3-to-900#task#6 and #task#7.
