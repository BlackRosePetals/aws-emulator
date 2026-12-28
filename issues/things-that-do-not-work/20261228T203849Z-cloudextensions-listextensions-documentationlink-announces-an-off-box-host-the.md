Issue-Source: trace-sweep-divergence
Issue-Trace: cloudextensions-profile-update-and-pinned-extension-release
Issue-Step: task#9
Issue-Severity: MEDIUM
Issue-Corpus: simparity-wire-aws-v1
Issue-Corpus-Kind: wire
Issue-Trace-Ids: cloudextensions-profile-update-and-pinned-extension-release
Issue-Shape-Id: com.amazonaws.cloudextensions#ControlPlane
Issue-Key: cloudextensions|ListExtensions|2xx->2xx|$.items[*].documentationLink
Issue-Finder-Service: com.amazonaws.cloudextensions#ControlPlane
Issue-Trace-Services: com.amazonaws.cloudextensions#ControlPlane
Issue-Commit: 636420932b62908ba2ea8bbca1cdb8d7a44c185b

# ListExtensions documentationLink announces an off-box host the emulator does not serve

> _Note: this issue was identified against the code base at commit `636420932b62908ba2ea8bbca1cdb8d7a44c185b`. If you are an issue fixer working on this, the code base you are currently working in can have drifted, so you might need to trace the issue back to the current code base._

## Operation
ListExtensions

## Description
ListExtensions pages the seeded extension catalog and reports, for each item, the extension's latest release. For the one extension whose interface this emulator itself SERVES (aws:appconfig, the first item in id order), the documentationLink it reports names a host outside the emulator entirely, so the page hands a client an address the emulator does not answer on. 1 cause.

Cause 1 of 1: a 200 ListExtensions page reports $.items[0].documentationLink as an address on a host the emulator does not serve (fixture cloudextensions-profile-update-and-pinned-extension-release, step task#9, ListExtensions, 200 -> 200, verdict mismatch / host_not_own).

AWS: Smithy (com.amazonaws.cloudextensions#ControlPlane): ListExtensions GET /extensions, success 200, output items: ExtensionSummaries (required), paginated(items=items, inputToken/outputToken=nextToken, pageSize=maxResults); ExtensionSummary.documentationLink targets Url, @length 12..256, @pattern ^https://([a-zA-Z0-9]([a-zA-Z0-9-]*[a-zA-Z0-9])?\.)+[a-zA-Z]{2,63}(/[a-zA-Z0-9._~-]+)*/?$, documented as 'A link to external documentation for this extension.' The recording does not assert the member's literal text (the step's expectation for it is '<shaped-not-asserted>'), so the requirement on the VALUE is recorded behavior only: the link a page reports must be an address that resolves inside the environment the response is served from, i.e. the endpoint the emulator announces for that extension, not a third-party host. The model constrains only the envelope — https, a DNS host, no port — which both the recorded value and the emulator's value satisfy.

Emulator: for the item whose id is aws:appconfig, the page reports documentationLink = 'https://docs.aws.amazon.com/systems-manager/latest/userguide/cloud-extensions-ext-appconfig.html'. That is the public AWS documentation host, which this emulator neither serves nor is reached on; replay classifies it host_not_own on $.items[0].documentationLink. The value is seeded catalog data, not derived from the request: services/service-com-amazonaws-cloudextensions-controlplane/src/state/catalog.rs declares the macro cloud_extension_documentation! (lines 416-424) that concatenates 'https://docs.aws.amazon.com/systems-manager/latest/userguide/cloud-extensions-ext-' with the extension name, APPCONFIG_DOCUMENTATION at line 428, and attaches it to every aws:appconfig release (lines 475, 485, 498); the handler copies it straight through at services/service-com-amazonaws-cloudextensions-controlplane/src/ops/list_extensions.rs line 207 (release.summary(extension)), and the module header (lines 11-13) states the link is deliberately taken from the record and never from the announced endpoint.

Why: a client that follows the link it is handed leaves the emulated environment: in a sealed run the fetch is refused outright, and in an unsealed one it silently reaches the real AWS documentation host, so the emulator has announced an address other than the one it is reached on. A client or console that renders the catalog for the extension the emulator actually serves therefore points its user off-box, and nothing in the emulated deployment is reachable from the link the catalog publishes for it. The fixed part of the requirement is that every absolute URL a 2xx body announces is on the address the emulator serves; the host, port and scheme of that address are per-run and are NOT part of the requirement.

Fix: the ListExtensions item projection and the catalog data behind it — the documentation address for an extension this emulator serves must be the base it announces for that extension rather than a constant off-box host, so the seeded record in src/state/catalog.rs (or the summary projection it feeds in src/state.rs, called from src/ops/list_extensions.rs) resolves the link against the emulator's announced base for the aws:appconfig extension instead of the hard-coded docs host.

Related open issue, which does NOT cover this: 20261224T041936Z-cloudextensions-listextensionversions-serves-emulator-authored-release-text-and.md is filed against ListExtensionVersions (its Issue-Key lines name ListExtensionVersions only) and against the opposite defect there (a link composed from the reached listener for aws:parameterstore). The replay marks this ListExtensions cluster owned_by nothing, so it is filed here.

Traces: cloudextensions-profile-update-and-pinned-extension-release#task#9.

## Evidence
Replay of trace set simparity-wire-aws-v1 (emulator_up true; /__admin/health answered 200 and the :33459 data listener accepts; 112 steps, 100 passed, 12 mismatched, score 89.3%; 7 divergence clusters, 6 of them owned by open issues). The single net-new cluster, service=cloudextensions, stub_path empty, owned_by empty:

cloudextensions-profile-update-and-pinned-extension-release#task#9 — ListExtensions, expected status 200, actual status 200, verdict mismatch:
  $.items[0].documentationLink: host_not_own — expected '<shaped-not-asserted>' (the recording asserts the member's shape, not its text), got 'https://docs.aws.amazon.com/systems-manager/latest/userguide/cloud-extensions-ext-appconfig.html'.
  divergence_key: service=cloudextensions|ListExtensions|status=200->200|keys=$.items[0].documentationLink
  affected_count: 1.

Fixed vs variable: the fixed requirement is that the link is an https, DNS-hosted, portless URL served by the emulator that answered the request (the address it is reached on / announces for that extension). Variable and NOT part of the requirement: the concrete host, port and scheme of the emulator's listener in any one run, and the per-run request id.

Model evidence (smithy_query on services/service-com-amazonaws-cloudextensions-controlplane/smithy-model/com-amazonaws-cloudextensions-controlplane.json):
  ListExtensions: http GET /extensions, code 200 (defaulted), output items: ExtensionSummaries (required), nextToken: NextToken @length 1..1024 @pattern ^[A-Za-z0-9_-]+$; errors ValidationException(400), AccessDeniedException(403), ThrottlingException(429), InternalServerException(500).
  ExtensionSummary.documentationLink -> Url, @length 12..256, @pattern ^https://([a-zA-Z0-9]([a-zA-Z0-9-]*[a-zA-Z0-9])?\.)+[a-zA-Z]{2,63}(/[a-zA-Z0-9._~-]+)*/?$, doc 'A link to external documentation for this extension.'

Serving code: services/service-com-amazonaws-cloudextensions-controlplane/src/ops/list_extensions.rs line 207 (release.summary(extension)) and module header lines 11-13; services/service-com-amazonaws-cloudextensions-controlplane/src/state/catalog.rs lines 400-404 (APPCONFIG_EXTENSION is the extension whose HTTP interface this emulator serves), lines 416-424 (cloud_extension_documentation! macro), line 428 (APPCONFIG_DOCUMENTATION) and lines 475/485/498 (every aws:appconfig release carries it).

## Steps to Reproduce
1. Boot the cloudextensions control-plane emulator from this checkout (/__admin/health answers 200 and the data listener accepts).
2. Replay fixture cloudextensions-profile-update-and-pinned-extension-release up to step task#9: GET /extensions.
3. Read $.items[0] of the 200 response — the catalog is paged in ExtensionId order, so this is aws:appconfig, the extension whose interface this emulator itself serves.
4. Observe $.items[0].documentationLink is 'https://docs.aws.amazon.com/systems-manager/latest/userguide/cloud-extensions-ext-appconfig.html': a host the emulator does not serve and is not reached on (replay verdict host_not_own).
5. Attempt to fetch that link from inside the emulated environment: it leaves the environment entirely rather than reaching the emulator, confirming the page announced an address other than the one it is reached on.
