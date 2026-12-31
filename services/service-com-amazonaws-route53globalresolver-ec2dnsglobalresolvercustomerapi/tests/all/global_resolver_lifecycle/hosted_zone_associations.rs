// SPDX-License-Identifier: CC0-1.0

//! The HOSTED ZONE a hosted-zone association ties to a resolution scope of this service,
//! resolved against the service that owns hosted zones.
//!
//! A Route 53 hosted zone is Route 53's resource: its control plane mints it, holds its record
//! sets and answers every read of it. `AssociateHostedZone` takes that resource's id as an
//! input, so the reference is resolved where it is used — and BEFORE the resource the zone is
//! tied to is looked up, because the association is a reference to the zone and the zone is the
//! half the caller named by id.
//!
//! The rules under test, each asserted over a SET of inputs rather than one recorded request:
//!
//! 1. An id naming a zone the account holds is served: the association is minted, reports the
//!    zone's OWN id and domain name as the owning service holds them, and reads back through
//!    `GetHostedZoneAssociation`.
//! 2. An id naming no zone of the account is refused the modelled `ResourceNotFoundException`
//!    (HTTP 404) stating the id the request supplied — whatever else the request gets wrong, the
//!    resource the zone would have been tied to included.
//! 3. Once the zone resolves, the `resourceArn` is resolved too: an ARN naming a resolution
//!    scope the store does not hold is that resource's own 404, and an ARN naming no resolution
//!    scope of this service at all is the bad-value refusal (HTTP 400).
//! 4. The call is `@idempotent` with no token, keyed by the pair a disassociation addresses, so
//!    the same request answers with the association it already made and a differently named
//!    second association of the same pair conflicts.
//! 5. The association's terminal status is owed by the CLOCK, as every other resource of this
//!    service's is.
//!
//! Both services are mounted on ONE shared engine, exactly as `router/src/lib.rs` mounts them,
//! so the hosted zone this suite creates through Route 53's own `CreateHostedZone` is the record
//! the reference resolves against. Nothing here writes another service's store.

use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use smithy_server_runtime::MultiServiceRouter;

use super::{not_found_by_id, Answer, REGION};

/// This service's SigV4 signing name, which is also the router's route key.
const GLOBAL_RESOLVER: &str = "route53globalresolver";

/// Route 53's signing name. Its control plane is global and a client signs it in one Region;
/// which Region that is makes no difference to the zone a request names.
const ROUTE53: &str = "route53";

/// The Region Route 53's own requests are signed in.
const ROUTE53_REGION: &str = "us-east-1";

/// How long the suite waits for a status the clock owes before it calls the wait failed. Far
/// above the provisioning span itself, so a loaded host settles well inside it; the span is
/// never waited for with a fixed sleep.
const SETTLE_DEADLINE: Duration = Duration::from_secs(60);

/// How long one poll of a status the clock owes waits before looking again.
const SETTLE_POLL: Duration = Duration::from_millis(20);

/// Route 53 and this service over ONE shared engine, as `router/src/lib.rs` mounts them — so the
/// zone a hosted-zone association names resolves against the very store Route 53 minted it in.
fn emulator_with_route53() -> MultiServiceRouter {
    let engine: Arc<engine::InMemoryEngine> = Arc::new(engine::InMemoryEngine::new());
    let mut router = MultiServiceRouter::new();
    router.set_request_authentication(false);
    router.register_service(
        service_com_amazonaws_route53_awsdnsv20130401::EmulatedService::new(Arc::clone(&engine)),
    );
    router.register_service(
        service_com_amazonaws_route53globalresolver_ec2dnsglobalresolvercustomerapi::EmulatedService::new(
            engine,
        ),
    );
    router
}

/// One JSON call to THIS service through `router`, signed so the router hands it over.
async fn call(router: &MultiServiceRouter, method: &str, path: &str, body: Option<Value>) -> Answer {
    let authorization = format!(
        "AWS4-HMAC-SHA256 Credential=AKIDEMULATOR/20260101/{REGION}/{GLOBAL_RESOLVER}/aws4_request, \
         SignedHeaders=host;x-amz-date, Signature=0000000000000000000000000000000000000000000000000000000000000000"
    );
    let payload = body.map_or_else(Vec::new, |value| {
        serde_json::to_vec(&value).expect("a serializable request body")
    });
    let request = http::Request::builder()
        .method(method)
        .uri(path)
        .header("host", format!("{GLOBAL_RESOLVER}.{REGION}.amazonaws.com"))
        .header("authorization", authorization)
        .header("content-type", "application/json")
        .body(bytes::Bytes::from(payload))
        .expect("a well-formed request");
    let response = router.dispatch(request).await;
    let status = response.status().as_u16();
    let error_type = response
        .headers()
        .get("x-amzn-errortype")
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default()
        .to_string();
    let bytes = response.body();
    let body = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(bytes).unwrap_or(Value::Null)
    };
    Answer {
        status,
        error_type,
        body,
    }
}

/// One `restXml` call to Route 53 through `router`, answered with its status and body text.
async fn route53_call(
    router: &MultiServiceRouter,
    method: &str,
    path: &str,
    body: &str,
) -> (u16, String) {
    let authorization = format!(
        "AWS4-HMAC-SHA256 Credential=AKIDEMULATOR/20260101/{ROUTE53_REGION}/{ROUTE53}/aws4_request, \
         SignedHeaders=host, Signature=0000"
    );
    let request = http::Request::builder()
        .method(method)
        .uri(path)
        .header("host", "route53.amazonaws.com")
        .header("authorization", authorization)
        .header("content-type", "application/xml")
        .body(bytes::Bytes::from(body.to_owned()))
        .expect("a well-formed request");
    let response = router.dispatch(request).await;
    let status = response.status().as_u16();
    let text = String::from_utf8_lossy(response.body()).to_string();
    (status, text)
}

/// The text of the first `<tag>` element inside `xml`, or the empty string for a document
/// carrying none.
fn tag_text(xml: &str, tag: &str) -> String {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let Some(start) = xml.find(&open) else {
        return String::new();
    };
    let rest = &xml[start + open.len()..];
    let Some(end) = rest.find(&close) else {
        return String::new();
    };
    rest[..end].to_string()
}

/// A hosted zone Route 53 holds, minted through its own `CreateHostedZone`: the bare id the zone
/// is held under and the domain name Route 53 reports for it.
async fn created_hosted_zone(router: &MultiServiceRouter, name: &str, reference: &str) -> (String, String) {
    let (status, body) = route53_call(
        router,
        "POST",
        "/2013-04-01/hostedzone",
        &format!(
            "<CreateHostedZoneRequest xmlns=\"https://route53.amazonaws.com/doc/2013-04-01/\">\
             <Name>{name}</Name><CallerReference>{reference}</CallerReference>\
             </CreateHostedZoneRequest>"
        ),
    )
    .await;
    assert_eq!(
        status, 201,
        "setup: CreateHostedZone expected 201, got {status} with body {body}"
    );
    let zone = tag_text(&body, "HostedZone");
    let id = tag_text(&zone, "Id")
        .trim_start_matches("/hostedzone/")
        .to_string();
    let reported = tag_text(&zone, "Name");
    assert!(
        !id.is_empty() && !reported.is_empty(),
        "setup: expected the zone's id and name, got body {body}"
    );
    (id, reported)
}

/// A Global Resolver and a DNS View under it, answered as `(resolver ARN, DNS view ARN)`: the two
/// resolution scopes a hosted zone is associated to.
async fn created_scopes(router: &MultiServiceRouter) -> (String, String) {
    let resolver = call(
        router,
        "POST",
        "/global-resolver",
        Some(json!({ "name": "associated", "regions": [REGION] })),
    )
    .await;
    assert_eq!(
        resolver.status, 200,
        "setup: CreateGlobalResolver expected 200, got {} with {}",
        resolver.status, resolver.body
    );
    let view = call(
        router,
        "POST",
        &format!("/dns-views/{}", resolver.text("id")),
        Some(json!({ "name": "associated-view" })),
    )
    .await;
    assert_eq!(
        view.status, 200,
        "setup: CreateDNSView expected 200, got {} with {}",
        view.status, view.body
    );
    (resolver.text("arn"), view.text("arn"))
}

/// One `AssociateHostedZone` call.
async fn associate(
    router: &MultiServiceRouter,
    hosted_zone_id: &str,
    resource_arn: &str,
    name: &str,
) -> Answer {
    call(
        router,
        "POST",
        &format!("/hosted-zone-associations/{hosted_zone_id}"),
        Some(json!({ "resourceArn": resource_arn, "name": name })),
    )
    .await
}

/// One `GetHostedZoneAssociation` call.
async fn get_association(router: &MultiServiceRouter, id: &str) -> Answer {
    call(router, "GET", &format!("/hosted-zone-associations/{id}"), None).await
}

/// The ids no zone of the account is held under, built from the id of one it IS held under so
/// the rows differ along the FORM of the id rather than along one recorded value: the recorded
/// shape, a held id with one more character, the same id in lower case (a zone is held under the
/// id's own spelling) and the shortest id the member admits (`HostedZoneId`, `@length` 1..32).
fn unheld_zone_ids(held: &str) -> Vec<(String, String)> {
    vec![
        (
            "an id of the form Route 53 issues".to_string(),
            "Z00000000A1627F7161AB".to_string(),
        ),
        (
            "a held id with one more character".to_string(),
            format!("{held}A"),
        ),
        (
            "the held id in lower case".to_string(),
            held.to_ascii_lowercase(),
        ),
        ("the shortest id the member admits".to_string(), "Z".to_string()),
    ]
}

#[tokio::test]
async fn a_hosted_zone_association_is_made_on_the_zone_the_owning_service_holds() {
    let router = emulator_with_route53();
    let (held_zone, zone_name) = created_hosted_zone(&router, "example.com", "assoc-suite-1").await;
    let (resolver_arn, view_arn) = created_scopes(&router).await;

    // Rule 1: the two resolution scopes a zone is associated to, each served and each reading
    // back through the single read.
    for (case, resource_arn) in [
        ("a Global Resolver", resolver_arn.as_str()),
        ("a DNS View", view_arn.as_str()),
    ] {
        let name = format!("zone-on-{}", case.replace(' ', "-"));
        let created = associate(&router, &held_zone, resource_arn, &name).await;
        assert_eq!(
            created.status, 200,
            "case {case:?}: expected the association to be minted, got {} with {}",
            created.status, created.body
        );
        for (member, expected) in [
            ("hostedZoneId", held_zone.clone()),
            ("hostedZoneName", zone_name.clone()),
            ("resourceArn", resource_arn.to_string()),
            ("name", name.clone()),
            ("status", "CREATING".to_string()),
        ] {
            assert_eq!(
                created.text(member),
                expected,
                "case {case:?}: expected {member} {expected:?}, got {:?}",
                created.text(member)
            );
        }
        let id = created.text("id");
        assert!(
            !id.is_empty(),
            "case {case:?}: expected an association id, got {}",
            created.body
        );

        // The round trip: the create is state, so the single read answers the same record.
        let fetched = get_association(&router, &id).await;
        assert_eq!(
            fetched.status, 200,
            "case {case:?}: expected the association to read back, got {} with {}",
            fetched.status, fetched.body
        );
        for member in [
            "id",
            "hostedZoneId",
            "hostedZoneName",
            "resourceArn",
            "name",
            "createdAt",
        ] {
            assert_eq!(
                fetched.member(member),
                created.member(member),
                "case {case:?}: expected the get to report the stored {member} {}, got {}",
                created.member(member),
                fetched.member(member)
            );
        }
    }

    // Rule 4: the call is idempotent on the pair a disassociation addresses.
    let first = associate(&router, &held_zone, &resolver_arn, "zone-on-a-Global-Resolver").await;
    assert_eq!(
        first.status, 200,
        "case {:?}: expected the replay to be served, got {} with {}",
        "the same request replayed", first.status, first.body
    );
    let replayed_ids: Vec<String> = vec![first.text("id")];
    let again = associate(&router, &held_zone, &resolver_arn, "zone-on-a-Global-Resolver").await;
    assert_eq!(
        vec![again.text("id")],
        replayed_ids,
        "case {:?}: expected one association for the pair, got {}",
        "the same request replayed",
        again.body
    );
    let renamed = associate(&router, &held_zone, &resolver_arn, "another-name").await;
    assert_eq!(
        renamed.status, 409,
        "case {:?}: expected the modelled conflict, got {} with {}",
        "a second association of the same pair", renamed.status, renamed.body
    );
    assert!(
        renamed.error_type.contains("ConflictException"),
        "case {:?}: expected a ConflictException, got {:?} with {}",
        "a second association of the same pair",
        renamed.error_type,
        renamed.body
    );
}

#[tokio::test]
async fn a_zone_the_account_does_not_hold_is_refused_ahead_of_the_resource_it_names() {
    let router = emulator_with_route53();
    let (held_zone, _) = created_hosted_zone(&router, "ahead.example.com", "assoc-suite-2").await;
    let (resolver_arn, view_arn) = created_scopes(&router).await;

    // Rule 2: the zone is resolved first, so every row is answered about the ZONE — including
    // the rows whose `resourceArn` names no resource of this service at all.
    let unheld_resource = format!(
        "arn:aws:route53globalresolver:{REGION}:000000000000:global-resolver/gr-not-held"
    );
    for (case, zone_id) in unheld_zone_ids(&held_zone) {
        for (arn_case, resource_arn) in [
            ("with a resolver the store holds", resolver_arn.as_str()),
            ("with a DNS view the store holds", view_arn.as_str()),
            ("with a resolver it does not", unheld_resource.as_str()),
            ("with another vendor's resource", "arn:aws:s3:::a-bucket"),
        ] {
            let case = format!("{case} {arn_case}");
            let refused = associate(&router, &zone_id, resource_arn, "zone-association").await;
            assert_eq!(
                refused.status, 404,
                "case {case:?}: expected 404, got {} with {}",
                refused.status, refused.body
            );
            assert!(
                refused.error_type.contains("ResourceNotFoundException"),
                "case {case:?}: expected a ResourceNotFoundException, got {:?} with {}",
                refused.error_type,
                refused.body
            );
            assert_eq!(
                refused.text("message"),
                format!("[GR-ERR03600] Hosted zone not found: {zone_id}"),
                "case {case:?}: expected the hosted-zone miss naming the id, got {}",
                refused.body
            );
        }
    }

    // Rule 3: with the zone resolved, the `resourceArn` is resolved too — and every way that
    // value can be unusable is the ONE refusal this service states for it, which names neither
    // which way it was nor the value supplied. The rows span those ways: a resolution scope of
    // each kind the store does not hold, the two kinds of this service a zone is never
    // associated to, and another vendor's resource.
    let unheld_view =
        format!("arn:aws:route53globalresolver:{REGION}:000000000000:dns-view/dnsv-not-held");
    let unusable = [
        (
            "a Global Resolver the store does not hold",
            unheld_resource.clone(),
        ),
        ("a DNS View the store does not hold", unheld_view),
        (
            "a firewall domain list of this service",
            format!(
                "arn:aws:route53globalresolver:{REGION}:000000000000:firewall-domain-list/fdl-1"
            ),
        ),
        (
            "an access source of this service",
            format!("arn:aws:route53globalresolver:{REGION}:000000000000:access-source/as-1"),
        ),
        (
            "another vendor's resource",
            "arn:aws:s3:::a-bucket".to_string(),
        ),
    ];
    for (case, resource_arn) in unusable {
        let refused = associate(&router, &held_zone, &resource_arn, "zone-association").await;
        assert_eq!(
            refused.status, 400,
            "case {case:?}: expected 400, got {} with {}",
            refused.status, refused.body
        );
        assert!(
            refused.error_type.contains("ValidationException"),
            "case {case:?}: expected a ValidationException, got {:?} with {}",
            refused.error_type,
            refused.body
        );
        assert_eq!(
            refused.text("message"),
            "[GR-ERR03102] Unable to associate hosted zone. Please verify the resource ARN and \
             your permissions.",
            "case {case:?}: expected the one sentence stated for an unusable resource, got {}",
            refused.body
        );
        assert!(
            !refused.text("message").contains(&resource_arn),
            "case {case:?}: expected the sentence to state no value, got {}",
            refused.body
        );
    }

    // A read of an association the store does not hold is the same class of refusal, naming the
    // association kind.
    let missing = get_association(&router, "hzassoc-000000000000").await;
    assert_eq!(
        missing.text("message"),
        not_found_by_id("HostedZoneAssociation", "hzassoc-000000000000"),
        "case {:?}: expected the association's own miss, got {}",
        "a read of an association nothing holds",
        missing.body
    );
}

#[tokio::test]
async fn the_clock_alone_turns_a_creating_association_operational() {
    let router = emulator_with_route53();
    let (held_zone, _) = created_hosted_zone(&router, "clock.example.com", "assoc-suite-3").await;
    let (resolver_arn, _) = created_scopes(&router).await;
    let created = associate(&router, &held_zone, &resolver_arn, "settling").await;
    assert_eq!(
        created.text("status"),
        "CREATING",
        "case {:?}: the create answers the non-terminal status, got {:?}",
        "create",
        created.text("status")
    );
    let id = created.text("id");

    // The transition is owed by the clock, not by the read: the suite looks again until the
    // status it owes shows up, rather than waiting a fixed time for it.
    let deadline = Instant::now() + SETTLE_DEADLINE;
    let settled = loop {
        let fetched = get_association(&router, &id).await;
        if fetched.text("status") == "OPERATIONAL" {
            break fetched;
        }
        assert!(
            Instant::now() < deadline,
            "case {:?}: expected OPERATIONAL once the provisioning span has passed, got {:?}",
            "get after the span",
            fetched.text("status")
        );
        std::thread::sleep(SETTLE_POLL);
    };
    assert_eq!(
        settled.text("hostedZoneId"),
        held_zone,
        "case {:?}: expected the settled record to keep its zone, got {}",
        "get after the span",
        settled.body
    );
}
