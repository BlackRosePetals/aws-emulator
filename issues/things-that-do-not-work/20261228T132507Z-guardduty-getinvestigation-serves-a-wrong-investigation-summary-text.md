Issue-Source: trace-sweep-divergence
Issue-Trace: guardduty-tagging-created-with-tags
Issue-Step: setup#4
Issue-Severity: MEDIUM
Issue-Corpus: simparity-wire-aws-v1
Issue-Corpus-Kind: wire
Issue-Trace-Ids: guardduty-tagging-created-with-tags guardduty-tagging-round-trip
Issue-Shape-Id: com.amazonaws.guardduty#GuardDutyAPIService
Issue-Key: guardduty|GetInvestigation|2xx->2xx|$.investigation.summary
Issue-Finder-Service: com.amazonaws.guardduty#GuardDutyAPIService
Issue-Trace-Services: com.amazonaws.guardduty#GuardDutyAPIService
Issue-Commit: 377767450de5ffb06deb4260097befd835c1e553

# guardduty: GetInvestigation serves a wrong investigation.summary text for a completed pass

> _Note: this issue was identified against the code base at commit `377767450de5ffb06deb4260097befd835c1e553`. If you are an issue fixer working on this, the code base you are currently working in can have drifted, so you might need to trace the issue back to the current code base._

## Operation
GetInvestigation

## Description
Cause 1 of 1: GetInvestigation answers HTTP 200 with an `investigation.summary` whose text does not match what the recorded step asserts for that member.

AWS: `GetInvestigation` is `GET /detector/{DetectorId}/investigation/{InvestigationId}` with success code 200 and a required `Investigation` output member (Smithy: GetInvestigation -> GetInvestigationResponse$Investigation, jsonName `investigation`). `Investigation$Summary` (jsonName `summary`) targets `InvestigationSummaryText`, a string with @length 0..262144, and is the TEXT projection of the pass's conclusions, served when `SummaryFormat` is `STRING` or absent — `Investigation$SummaryData` is served in its place for `SummaryFormat=STRUCTURED` (Smithy: Investigation$Summary, Investigation$SummaryData, SummaryFormat = STRING | STRUCTURED). The model fixes the member's type and bound but states nothing about the narrative's wording, so for the text itself this is recorded behavior only: the recorded step does not assert the summary literally, it asserts it by shape ('<shaped-not-asserted>' on the expected side), and the emulator's value fails that assertion. The recorded status for the step is 200 and the emulator also answers 200; the ONLY diverging response key is `$.investigation.summary` (divergence_key `service=guardduty|GetInvestigation|status=200->200|keys=$.investigation.summary`) — every other member of the reported investigation (status, triggerPrompt, triggeredBy, metadata, cloud, riskLevel, risk, confidence, startTime, endTime) agrees.

Emulator: for the investigation these fixtures read, it composes and serves its own narrative, verbatim: 'GuardDuty investigated the findings of account <accountId> in the <region> Region, in answer to the request "<triggerPrompt>".' / 'The investigation analysed no findings: GuardDuty had produced none for the subject over the window the pass queried.' / 'No resource was implicated: the investigation analysed no findings, so there was nothing for them to affect.' / 'GuardDuty assessed the activity as <RiskLevel> risk with <Confidence> confidence: No findings available to investigate. No GuardDuty findings had been produced for this account and Region when the investigation ran, so no threat activity could be assessed and the risk is Info.' / 'GuardDuty recommends the following. Keep GuardDuty enabled so later activity is analysed. The pass read no findings, so there is nothing to respond to; coverage is what makes later activity analysable. The priority of this action is STRATEGIC. Its category is ENABLE_PROTECTION.' In the recorded run the account id was the recording's account, the Region `us-west-2`, the risk level `Info` and the confidence `Unknown`, and the prompt 'Analyze findings in my account' — the account id, Region, prompt, level and confidence are values taken from the request and from the emulator's state, the surrounding sentences are the emulator's own fixed text, and it is that fixed text (the no-findings / no-resource / enable-protection narrative) that diverges, not the interpolated values.

Why: `Investigation$Summary` is the whole result of the operation for the text format — a client that reads an investigation to report or act on its conclusions reads this member and nothing else. It is served a canned 'analysed no findings, Info risk, keep GuardDuty enabled' report that is not the summary the recorded pass produced, so every consumer of a completed investigation — console text, an operator triaging the investigation, or any assertion over the summary — sees an assessment the service never reached.

Hypothesis: the emulator derives the narrative only from the findings the detector holds at the instant the clock ends the pass, so a pass whose evidence set resolves empty always renders the fixed no-findings narrative instead of the summary the recorded investigation carries; nothing in the model states that an investigation with no analysed findings is summarized that way.

Fix: the text-summary composition for this operation's reported investigation — the renderer that builds `Investigation$Summary` from the stored pass, and the handler/state that decides which evidence that pass covered and when it has concluded. Not a serializer problem: the member is emitted at the right path with the right type, its content is wrong.

Traces: guardduty-tagging-created-with-tags#setup#4 (representative) and guardduty-tagging-round-trip#setup#4 — the two members of this cluster, both GetInvestigation, both 200->200 with `$.investigation.summary` the only diverging key.

## Evidence
Replay of trace set simparity-wire-aws-v1 (88 fixtures, 562 steps, 560 passed). One divergence cluster, verdict `mismatch`, affected_count 2:

  fixture_id: guardduty-tagging-created-with-tags
  step_key:   setup#4
  service:    guardduty, operation GetInvestigation
  expected_status: 200, actual_status: 200
  divergence_key: service=guardduty|GetInvestigation|status=200->200|keys=$.investigation.summary
  affected: guardduty-tagging-created-with-tags#setup#4, guardduty-tagging-round-trip#setup#4
  detail: $.investigation.summary: value_mismatch (expected '<shaped-not-asserted>', got 'GuardDuty investigated the findings of account 000000000000 in the us-west-2 Region, in answer to the request "Analyze findings in my account".\n\nThe investigation analysed no findings: GuardDuty had produced none for the subject over the window the pass queried.\n\nNo resource was implicated: the investigation analysed no findings, so there was nothing for them to affect.\n\nGuardDuty assessed the activity as Info risk with Unknown confidence: No findings available to investigate. No GuardDuty findings had been produced for this account and Region when the investigation ran, so no threat activity could be assessed and the risk is Info.\n\nGuardDuty recommends the following. Keep GuardDuty enabled so later activity is analysed. The pass read no findings, so there is nothing to respond to; coverage is what makes later activity analysable. The priority of this action is STRATEGIC. Its category is ENABLE_PROTECTION.')

Expected: an `investigation.summary` that satisfies the recorded step's shape assertion for that member (the summary of the pass the investigation actually ran).
Actual: HTTP 200 carrying the emulator's fixed no-findings narrative quoted above; no other response key diverges, and the status matches.

Model evidence used (services/service-com-amazonaws-guardduty-guarddutyapiservice/smithy-model/com-amazonaws-guardduty-guarddutyapiservice.json): GetInvestigation http GET /detector/{DetectorId}/investigation/{InvestigationId}, code 200, output GetInvestigationResponse$Investigation (jsonName `investigation`, required); Investigation$Summary jsonName `summary` -> InvestigationSummaryText (string, @length 0..262144); Investigation$SummaryData jsonName `summaryData`; SummaryFormat enum = STRING | STRUCTURED. Emulator code paths: services/service-com-amazonaws-guardduty-guarddutyapiservice/src/ops/get_investigation.rs:265-268 (summary served from the stored analysis), src/state/investigation_summary_text.rs:58-79 and :442-446 (the no-findings sentence), src/state/investigations.rs:416-467 (the pass that decides the evidence and the conclusions).

## Steps to Reproduce
1. Clone the repo and boot the emulator built from it.
2. Replay fixture `guardduty-tagging-created-with-tags`, step `setup#4` (same divergence on `guardduty-tagging-round-trip` step `setup#4`).
3. The step issues GetInvestigation (GET /detector/{DetectorId}/investigation/{InvestigationId}) against the investigation the fixture's setup created and reads `$.investigation.summary` from the 200 response.
4. Observe the response body carries the emulator's fixed 'The investigation analysed no findings ... Keep GuardDuty enabled so later activity is analysed ... ENABLE_PROTECTION.' narrative, which fails the step's shape assertion on that member while the status (200) and every other investigation member match.
