Issue-Source: trace-sweep-divergence
Issue-Trace: record-change-list-record-name-length-bound
Issue-Step: setup#1
Issue-Severity: MEDIUM
Issue-Corpus: simparity-wire-aws-v1
Issue-Corpus-Kind: wire
Issue-Trace-Ids: record-change-list-record-name-length-bound record-change-list-submitted-time-pattern-bounds record-protection-list-zone-id-and-start-name-length-bounds route53-advanced-zone-change-history-batch-and-record-changes route53-deactivate-ksk-name-length-on-own-zone route53-get-dnssec-zone-id-length-bound route53-hosted-zone-change-batch-id-length-bounds route53-hosted-zone-tier-change-refusals-and-dry-run route53-change-guardrail-occlusion-enable-disable route53-reusable-delegation-set-from-zone-already-reusable-refused route53-unsigned-presigned-and-iso-8859-1-header-requests-to-a-hosted-zone route53-hosted-zone-comment-tags-and-not-found route53-record-geoproximity-location-refusals route53-record-routing-policy-change-batch-refusals
Issue-Shape-Id: com.amazonaws.route53#AWSDnsV20130401
Issue-Key: route53|CreateHostedZone|2xx->2xx|$.CreateHostedZoneResponse.HostedZone.Features.AcceleratedRecoveryStatus
Issue-Key: route53|GetHostedZone|2xx->2xx|$.GetHostedZoneResponse.HostedZone.Features.AcceleratedRecoveryStatus
Issue-Key: route53|UpdateHostedZoneComment|2xx->2xx|$.UpdateHostedZoneCommentResponse.HostedZone.Features.AcceleratedRecoveryStatus
Issue-Related: 20261217T123620Z-route53-hostedzone-features-on-read-and-comment-update.md
Issue-Related: 20261224T153953Z-route53-createhostedzone-and-gethostedzone-render-hostedzone-features-from.md
Issue-Related: 20261226T120447Z-route53-create-responses-announce-a-location-url-rooted.md
Issue-Finder-Service: com.amazonaws.route53#AWSDnsV20130401
Issue-Trace-Services: com.amazonaws.route53#AWSDnsV20130401
Issue-Commit: 31d897935fe7921931d7539c4bc45a890f3852d7

# route53 HostedZone.Features omits AcceleratedRecoveryStatus and serves guardrail statuses from a fixed table

> _Note: this issue was identified against the code base at commit `31d897935fe7921931d7539c4bc45a890f3852d7`. If you are an issue fixer working on this, the code base you are currently working in can have drifted, so you might need to trace the issue back to the current code base._

## Operation
CreateHostedZone

## Description
SIX net-new causes in service route53 sharing one root cause: the HostedZone.Features element is serialized from a hardcoded table rather than projected from the zone's stored feature state, so the AcceleratedRecoveryStatus member is never emitted at all and the ChangeGuardrails statuses are the table's constants rather than the zone's. The fault reaches every path that renders a HostedZone: CreateHostedZone, GetHostedZone and UpdateHostedZoneComment. Two open issues describe the same component — 20261224T153953Z-route53-createhostedzone-and-gethostedzone-render-hostedzone-features-from.md and 20261217T123620Z-route53-hostedzone-features-on-read-and-comment-update.md — but neither carries the replay keys for the clusters below: this replay reports all six with an EMPTY owned_by and divergence_keys that include $...Features.AcceleratedRecoveryStatus, so they are net-new and must each be re-replayed to confirm a fix covers them. Each cause is numbered with its own fixture and step; ALL SIX must be closed before submitting.

Cause 1 of 6: CreateHostedZone never reports AcceleratedRecoveryStatus.
AWS: Smithy (services/service-com-amazonaws-route53-awsdnsv20130401/smithy-model/com-amazonaws-route53-awsdnsv20130401.json): CreateHostedZone POST /2013-04-01/hostedzone, code 201; output HostedZone -> HostedZone, whose Features member targets HostedZoneFeatures {AcceleratedRecoveryStatus -> enum AcceleratedRecoveryStatus [ENABLING, ENABLE_FAILED, ENABLING_HOSTED_ZONE_LOCKED, ENABLED, DISABLING, DISABLE_FAILED, DISABLED, DISABLING_HOSTED_ZONE_LOCKED], PublicDNSFallbackStatus, ChangeHistory, FailureReasons, ChangeGuardrails}. Recorded behavior: a zone created without accelerated recovery reports Features.AcceleratedRecoveryStatus with the zone's current accelerated-recovery state, which for a freshly created zone is the off state DISABLED — the member is present on every create response, not elided.
Emulator: the create response's Features element carries no AcceleratedRecoveryStatus member at all (expected 'DISABLED', got None), because the fixed table it is rendered from has no entry for that feature.
Why: a client that reads the accelerated-recovery posture off the create response — the only response it has before the zone is readable — gets no value for a member AWS always populates, so a deserializer that treats the enum as present fails or silently defaults, and a reconciliation loop cannot tell "accelerated recovery off" from "this zone has no such feature".
Fix: the CreateHostedZone handler's response serializer for HostedZone.Features — project each member, AcceleratedRecoveryStatus included, from the zone's stored feature state.
Traces: record-change-list-record-name-length-bound#setup#1 (cluster covers 8 steps across record-change-list-submitted-time-pattern-bounds, record-protection-list-zone-id-and-start-name-length-bounds, route53-advanced-zone-change-history-batch-and-record-changes, route53-deactivate-ksk-name-length-on-own-zone, route53-get-dnssec-zone-id-length-bound, route53-hosted-zone-change-batch-id-length-bounds, route53-hosted-zone-tier-change-refusals-and-dry-run).

Cause 2 of 6: GetHostedZone never reports AcceleratedRecoveryStatus either, so the omission survives a round trip.
AWS: Smithy: GetHostedZone GET /2013-04-01/hostedzone/{Id}, code 200, output HostedZone -> HostedZone with the same HostedZoneFeatures projection. Recorded behavior: reading a zone back reports Features.AcceleratedRecoveryStatus DISABLED for a zone with accelerated recovery off.
Emulator: the read response omits the member (expected 'DISABLED', got None).
Why: the read path is where a client verifies the posture it believes it set; with the member absent it can never observe the DISABLED->ENABLING->ENABLED progression the enum models, so any wait-for-enabled loop built on GetHostedZone spins or terminates on a wrong assumption.
Fix: the hosted-zone read serializer's Features projection — same zone-state source as cause 1.
Traces: route53-advanced-zone-change-history-batch-and-record-changes#task#3 (cluster covers 11 steps, including route53-change-guardrail-occlusion-enable-disable#task#3/#5/#7/#12, route53-hosted-zone-tier-change-refusals-and-dry-run#task#6, route53-reusable-delegation-set-from-zone-already-reusable-refused#task#3 and four steps of route53-unsigned-presigned-and-iso-8859-1-header-requests-to-a-hosted-zone).

Cause 3 of 6: CreateHostedZone combines the missing AcceleratedRecoveryStatus with wrong guardrail statuses.
AWS: Smithy: ChangeGuardrail {Name @required -> ChangeGuardrailName [NS_FORMAT_CHECK, NS_DELEGATION_AUTHORITY_CHECK, NS_OCCLUSION_CHECK, ALIAS_TARGET_CHECK, ACTIVE_RECORD_CHECK, ACTIVE_DELEGATION_CHECK], Status @required -> ChangeGuardrailStatus [ENABLED, DISABLED]}; CreateHostedZone input accepts an optional ChangeGuardrails list (@length min 1), so the created zone's guardrail statuses are the ones the request established. Recorded behavior: for a zone created without a ChangeGuardrails list, NS_DELEGATION_AUTHORITY_CHECK and NS_FORMAT_CHECK are both reported DISABLED, and AcceleratedRecoveryStatus DISABLED.
Emulator: AcceleratedRecoveryStatus is absent and both guardrails are reported ENABLED — the constants the table holds — so the create response contradicts the request that produced the zone.
Why: a client that records the guardrail posture from the create response believes the name-server checks are armed on a zone where they are not, and skips the enable call it actually needs.
Fix: as cause 1 — the create path must build the guardrail list and the feature statuses from zone state derived from the request, not from a constant.
Traces: route53-hosted-zone-comment-tags-and-not-found#task#1.

Cause 4 of 6: GetHostedZone reports the same combination on read.
AWS: Smithy as above; recorded behavior: reading that zone back reports AcceleratedRecoveryStatus DISABLED and NS_DELEGATION_AUTHORITY_CHECK / NS_FORMAT_CHECK DISABLED, matching the zone's actual configuration.
Emulator: AcceleratedRecoveryStatus absent, both guardrails ENABLED.
Why: the divergence is not a create-time echo bug — the stored zone genuinely has no feature state behind it, so every subsequent read misreports the posture a client reconciles against.
Fix: the hosted-zone read serializer's Features/ChangeGuardrails projection.
Traces: route53-hosted-zone-comment-tags-and-not-found#task#3 (cluster also covers route53-hosted-zone-comment-tags-and-not-found#task#13).

Cause 5 of 6: UpdateHostedZoneComment returns the same mis-rendered Features.
AWS: Smithy: UpdateHostedZoneComment POST /2013-04-01/hostedzone/{Id}, code 200, output HostedZone @required -> HostedZone — the comment update returns the whole zone, so its Features element must carry the same projection as the read path. Recorded behavior: AcceleratedRecoveryStatus DISABLED; NS_DELEGATION_AUTHORITY_CHECK and NS_FORMAT_CHECK DISABLED.
Emulator: AcceleratedRecoveryStatus absent; both guardrails ENABLED.
Why: a client that refreshes its cached zone from the comment-update response — the documented reason that response carries the full HostedZone — adopts a feature posture the zone does not have, and a comment edit silently rewrites the client's view of unrelated features.
Fix: the UpdateHostedZoneComment handler must reuse the hosted-zone serializer fixed in causes 1-4 rather than the table.
Traces: route53-hosted-zone-comment-tags-and-not-found#task#12.

Cause 6 of 6: the create path's missing AcceleratedRecoveryStatus also shows up on the record-policy fixtures.
AWS: Smithy as in cause 1 — AcceleratedRecoveryStatus is emitted on every CreateHostedZone response. Recorded behavior: 'DISABLED' for these zones.
Emulator: the member is absent (expected 'DISABLED', got None). The same cluster additionally reports a Location header rooted at a loopback base; that part of the step is the subject of open issue 20261226T120447Z-route53-create-responses-announce-a-location-url-rooted.md and is not restated as a cause here — this cause is the missing feature member only, which that issue's replay key does not cover.
Why: as cause 1; this cluster is listed separately because its divergence_key differs and a fix validated only on cause 1's fixture would leave it unexercised.
Fix: as cause 1 — the CreateHostedZone Features serializer.
Traces: route53-record-geoproximity-location-refusals#task#1 (cluster also covers route53-record-routing-policy-change-batch-refusals#task#1).

## Evidence
Wire corpus simparity-wire-aws-v1 replayed against the emulator built from this checkout: emulator_up=true, bootstrap_signal=false, 133 fixtures replayed, 894 steps total / 842 passed / 45 mismatched / 7 blocked, score 94.2%, 18 divergence clusters. All six clusters below carry owned_by: [] and stub_path: "".

Cause 1 — record-change-list-record-name-length-bound#setup#1, CreateHostedZone, expected 201 / actual 201, verdict mismatch, divergence_key `service=route53|CreateHostedZone|status=201->201|keys=$.CreateHostedZoneResponse.HostedZone.Features.AcceleratedRecoveryStatus`:
  $.CreateHostedZoneResponse.HostedZone.Features.AcceleratedRecoveryStatus: missing (expected 'DISABLED', got None)
  affected_count 8: record-change-list-record-name-length-bound#setup#1, record-change-list-submitted-time-pattern-bounds#setup#1, record-protection-list-zone-id-and-start-name-length-bounds#setup#1, route53-advanced-zone-change-history-batch-and-record-changes#task#1, route53-deactivate-ksk-name-length-on-own-zone#setup#1, route53-get-dnssec-zone-id-length-bound#setup#1, route53-hosted-zone-change-batch-id-length-bounds#setup#1, route53-hosted-zone-tier-change-refusals-and-dry-run#setup#1.

Cause 2 — route53-advanced-zone-change-history-batch-and-record-changes#task#3, GetHostedZone, expected 200 / actual 200, verdict mismatch, divergence_key `service=route53|GetHostedZone|status=200->200|keys=$.GetHostedZoneResponse.HostedZone.Features.AcceleratedRecoveryStatus`:
  $.GetHostedZoneResponse.HostedZone.Features.AcceleratedRecoveryStatus: missing (expected 'DISABLED', got None)
  affected_count 11 (route53-change-guardrail-occlusion-enable-disable#task#3/#5/#7/#12, route53-hosted-zone-tier-change-refusals-and-dry-run#task#6, route53-reusable-delegation-set-from-zone-already-reusable-refused#task#3, route53-unsigned-presigned-and-iso-8859-1-header-requests-to-a-hosted-zone#task#5/#8/#9/#10).

Cause 3 — route53-hosted-zone-comment-tags-and-not-found#task#1, CreateHostedZone, expected 201 / actual 201, verdict mismatch, divergence_key `service=route53|CreateHostedZone|status=201->201|keys=$.CreateHostedZoneResponse.HostedZone.Features.AcceleratedRecoveryStatus,$...ChangeGuardrail[Name="NS_DELEGATION_AUTHORITY_CHECK"].Status,$...ChangeGuardrail[Name="NS_FORMAT_CHECK"].Status`:
  $.CreateHostedZoneResponse.HostedZone.Features.AcceleratedRecoveryStatus: missing (expected 'DISABLED', got None)
  $...Features.ChangeGuardrails.ChangeGuardrail[Name="NS_DELEGATION_AUTHORITY_CHECK"].Status: value_mismatch (expected 'DISABLED', got 'ENABLED')
  $...Features.ChangeGuardrails.ChangeGuardrail[Name="NS_FORMAT_CHECK"].Status: value_mismatch (expected 'DISABLED', got 'ENABLED')
  affected_count 1.

Cause 4 — route53-hosted-zone-comment-tags-and-not-found#task#3, GetHostedZone, expected 200 / actual 200, verdict mismatch, divergence_key `service=route53|GetHostedZone|status=200->200|keys=$.GetHostedZoneResponse.HostedZone.Features.AcceleratedRecoveryStatus,$...ChangeGuardrail[Name="NS_DELEGATION_AUTHORITY_CHECK"].Status,$...ChangeGuardrail[Name="NS_FORMAT_CHECK"].Status`: same three deltas as cause 3 on the GetHostedZoneResponse. affected_count 2 (#task#3, #task#13).

Cause 5 — route53-hosted-zone-comment-tags-and-not-found#task#12, UpdateHostedZoneComment, expected 200 / actual 200, verdict mismatch, divergence_key `service=route53|UpdateHostedZoneComment|status=200->200|keys=$.UpdateHostedZoneCommentResponse.HostedZone.Features.AcceleratedRecoveryStatus,$...ChangeGuardrail[Name="NS_DELEGATION_AUTHORITY_CHECK"].Status,$...ChangeGuardrail[Name="NS_FORMAT_CHECK"].Status`: same three deltas on the UpdateHostedZoneCommentResponse. affected_count 1.

Cause 6 — route53-record-geoproximity-location-refusals#task#1, CreateHostedZone, expected 201 / actual 201, verdict mismatch, divergence_key `service=route53|CreateHostedZone|status=201->201|keys=$.CreateHostedZoneResponse.HostedZone.Features.AcceleratedRecoveryStatus,$headers.location`:
  $.CreateHostedZoneResponse.HostedZone.Features.AcceleratedRecoveryStatus: missing (expected 'DISABLED', got None)
  ($headers.location shape_mismatch in the same cluster is the loopback-Location fault already filed as 20261226T120447Z-route53-create-responses-announce-a-location-url-rooted.md; the host:port in that value is environment-specific and is not a requirement.)
  affected_count 2 (route53-record-geoproximity-location-refusals#task#1, route53-record-routing-policy-change-batch-refusals#task#1).

Model evidence (services/service-com-amazonaws-route53-awsdnsv20130401/smithy-model/com-amazonaws-route53-awsdnsv20130401.json): HostedZone.Features -> HostedZoneFeatures {AcceleratedRecoveryStatus -> enum [ENABLING, ENABLE_FAILED, ENABLING_HOSTED_ZONE_LOCKED, ENABLED, DISABLING, DISABLE_FAILED, DISABLED, DISABLING_HOSTED_ZONE_LOCKED], PublicDNSFallbackStatus -> FeatureStatus, ChangeHistory -> ChangeHistoryFeature, FailureReasons, ChangeGuardrails (list, @length min 1)}; ChangeGuardrail {Name @required -> ChangeGuardrailName, Status @required -> ChangeGuardrailStatus [ENABLED, DISABLED]}; CreateHostedZone POST /2013-04-01/hostedzone code 201 with input member ChangeGuardrails; GetHostedZone GET /2013-04-01/hostedzone/{Id} code 200; UpdateHostedZoneComment POST /2013-04-01/hostedzone/{Id} code 200 with required output HostedZone.

Related open issues that do NOT carry these replay keys: 20261224T153953Z-route53-createhostedzone-and-gethostedzone-render-hostedzone-features-from.md, 20261217T123620Z-route53-hostedzone-features-on-read-and-comment-update.md.

## Steps to Reproduce
1. git_clone the project repository and boot the emulator built from that checkout.
2. Replay the wire corpus simparity-wire-aws-v1 (replay_wire_corpus).
3. Cause 1: fixture record-change-list-record-name-length-bound, step setup#1 — create a hosted zone; the 201 CreateHostedZoneResponse's HostedZone.Features must carry AcceleratedRecoveryStatus with the zone's accelerated-recovery state (DISABLED for a new zone), not omit the member.
4. Cause 2: fixture route53-advanced-zone-change-history-batch-and-record-changes, step task#3 — GetHostedZone on that zone and apply the same AcceleratedRecoveryStatus check.
5. Cause 3: fixture route53-hosted-zone-comment-tags-and-not-found, step task#1 — create that fixture's zone; the echoed Features must carry AcceleratedRecoveryStatus DISABLED and report NS_DELEGATION_AUTHORITY_CHECK and NS_FORMAT_CHECK with the zone's actual statuses (DISABLED here), not ENABLED.
6. Cause 4: same fixture, step task#3 — GetHostedZone and apply the cause-3 checks (cluster also covers task#13).
7. Cause 5: same fixture, step task#12 — UpdateHostedZoneComment and apply the cause-3 checks to the UpdateHostedZoneCommentResponse's HostedZone.
8. Cause 6: fixture route53-record-geoproximity-location-refusals, step task#1 — create the zone and apply the cause-1 check (cluster also covers route53-record-routing-policy-change-batch-refusals#task#1).
9. Re-replay all five fixtures and confirm no step reports a HostedZone.Features divergence.
