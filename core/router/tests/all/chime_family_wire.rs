// SPDX-License-Identifier: CC0-1.0

//! What a CHIME FAMILY suite in this test crate needs to drive the family over HTTP: the
//! members mounted on ONE engine ([`router`], [`router_and_engine`]), the signed request a
//! suite sends ([`call`], [`call_as`]), the answer it reads ([`Reply`]), and the three generic
//! tagging routes the family binds in five of its six models ([`tagging_routes`]).
//!
//! They live here, ONCE, for the reason [`crate::query_wire`]'s encoders do: a suite that
//! writes its own drifts from the suite beside it — a router that mounts a different set of
//! members, or a reader that resolves the error type from a different place, changes what the
//! suite is actually asserting — and every copy of an async helper is another copy of its
//! compiled future in the one integration-test target this crate links, which has to stay
//! inside the link budget.

use std::sync::Arc;

use bytes::Bytes;
use serde_json::{json, Value};
use smithy_server_runtime::MultiServiceRouter;

type Identity = service_com_amazonaws_chimesdkidentity_chimeidentityservice::EmulatedService<
    engine::InMemoryEngine,
>;
type Messaging = service_com_amazonaws_chimesdkmessaging_chimemessagingservice::EmulatedService<
    engine::InMemoryEngine,
>;
type Meetings = service_com_amazonaws_chimesdkmeetings_chimemeetingssdkservice::EmulatedService<
    engine::InMemoryEngine,
>;
type MediaPipelines =
    service_com_amazonaws_chimesdkmediapipelines_chimesdkmediapipelinesservice::EmulatedService<
        engine::InMemoryEngine,
    >;
type Voice = service_com_amazonaws_chimesdkvoice_chimesdktelephonyservice::EmulatedService<
    engine::InMemoryEngine,
>;

/// A SigV4 `Authorization` header whose credential scope names the signing name every Chime
/// service shares, which is what routes a request to the family.
pub(crate) const AUTHORIZATION: &str = "AWS4-HMAC-SHA256 \
     Credential=AKIDTESTCHIME/20260101/us-east-1/chime/aws4_request, \
     SignedHeaders=host;x-amz-date, Signature=0000";

/// The Chime SDK Identity endpoint host: the family's declared tagging owner, and the member
/// that owns its app instances, users and bots.
pub(crate) const IDENTITY_HOST: &str = "identity-chime.us-east-1.amazonaws.com";

/// The Chime SDK Messaging endpoint host: the member that owns channels and channel flows.
pub(crate) const MESSAGING_HOST: &str = "messaging-chime.us-east-1.amazonaws.com";

/// The Chime SDK Meetings endpoint host: the member that owns meetings.
pub(crate) const MEETINGS_HOST: &str = "meetings-chime.us-east-1.amazonaws.com";

/// The Chime SDK Voice endpoint host.
pub(crate) const VOICE_HOST: &str = "voice-chime.us-east-1.amazonaws.com";

/// The Chime SDK Media Pipelines endpoint host.
pub(crate) const MEDIA_PIPELINES_HOST: &str = "media-pipelines-chime.us-east-1.amazonaws.com";

/// The emulator's own address: a request naming it names no family endpoint, so the family's
/// declared tagging owner serves its `/tags` calls.
pub(crate) const EMULATOR_HOST: &str = "localhost:9297";

/// Every address a call on the family's shared tagging routes can be made at: the five
/// endpoints whose models bind those routes, and the emulator's own address.
pub(crate) const SERVING_HOSTS: [&str; 6] = [
    IDENTITY_HOST,
    MESSAGING_HOST,
    MEETINGS_HOST,
    VOICE_HOST,
    MEDIA_PIPELINES_HOST,
    EMULATOR_HOST,
];

/// The five members that bind the family's shared tagging routes, mounted on ONE engine
/// exactly as `build_router` mounts them, so every directory they share is one directory —
/// and that engine, for a suite that seeds or reads a shared directory itself.
pub(crate) fn router_and_engine() -> (MultiServiceRouter, Arc<engine::InMemoryEngine>) {
    let engine: Arc<engine::InMemoryEngine> = Arc::new(engine::InMemoryEngine::new());
    let mut router = MultiServiceRouter::new();
    router.set_request_authentication(false);
    router.register_service(Identity::new(Arc::clone(&engine)));
    router.register_service(Messaging::new(Arc::clone(&engine)));
    router.register_service(Meetings::new(Arc::clone(&engine)));
    router.register_service(MediaPipelines::new(Arc::clone(&engine)));
    router.register_service(Voice::new(Arc::clone(&engine)));
    (router, engine)
}

/// [`router_and_engine`] for a suite that drives the members over HTTP alone.
pub(crate) fn router() -> MultiServiceRouter {
    router_and_engine().0
}

/// One answer: the HTTP status, the restJson1 error type a client resolves the shape from,
/// and the parsed body.
pub(crate) struct Reply {
    pub(crate) status: u16,
    pub(crate) error_type: String,
    pub(crate) body: Value,
}

impl Reply {
    /// The `Code` and `Message` of a refusal, as a client reads them.
    pub(crate) fn refusal(&self) -> (u16, String, String, String) {
        (
            self.status,
            self.error_type.clone(),
            self.body["Code"].as_str().unwrap_or_default().to_string(),
            self.body["Message"].as_str().unwrap_or_default().to_string(),
        )
    }
}

/// Send one request to `host` through `router` and read the answer.
pub(crate) async fn call(
    router: &MultiServiceRouter,
    method: &str,
    host: &str,
    path: &str,
    body: Option<&Value>,
) -> Reply {
    call_as(router, method, host, path, body, None).await
}

/// [`call`] made AS an app instance identity, for the Chime SDK Messaging operations whose
/// model binds that identity to the `x-amz-chime-bearer` header.
pub(crate) async fn call_as(
    router: &MultiServiceRouter,
    method: &str,
    host: &str,
    path: &str,
    body: Option<&Value>,
    bearer: Option<&str>,
) -> Reply {
    let payload = body.map_or_else(Vec::new, |value| {
        serde_json::to_vec(value).expect("a request body serializes")
    });
    let mut builder = http::Request::builder()
        .method(method)
        .uri(format!("https://{host}{path}"))
        .header("host", host)
        .header("authorization", AUTHORIZATION)
        .header("content-type", "application/json");
    if let Some(bearer) = bearer {
        builder = builder.header("x-amz-chime-bearer", bearer);
    }
    let request = builder
        .body(Bytes::from(payload))
        .expect("the test request is well formed");

    let response = router.dispatch(request).await;
    let status = response.status().as_u16();
    let header_type = response
        .headers()
        .get("x-amzn-errortype")
        .and_then(|value| value.to_str().ok())
        .map(str::to_string);
    let bytes = response.into_body();
    let body = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap_or(Value::Null)
    };
    let error_type = header_type
        .or_else(|| {
            body.get("__type")
                .and_then(Value::as_str)
                .map(|wire| wire.rsplit('#').next().unwrap_or(wire).to_string())
        })
        .unwrap_or_default();
    Reply {
        status,
        error_type,
        body,
    }
}

/// The three tagging routes, as `(name, method, path, body)` for `resource_arn`.
///
/// The list route carries the ARN in a query parameter, percent-encoded with this test
/// crate's one encoder ([`crate::query_wire::form_encode`]) rather than a copy of it.
pub(crate) fn tagging_routes(
    resource_arn: &str,
) -> Vec<(&'static str, &'static str, String, Option<Value>)> {
    vec![
        (
            "ListTagsForResource",
            "GET",
            format!("/tags?arn={}", crate::query_wire::form_encode(resource_arn)),
            None,
        ),
        (
            "TagResource",
            "POST",
            "/tags?operation=tag-resource".to_string(),
            Some(json!({
                "ResourceARN": resource_arn,
                "Tags": [{ "Key": "env", "Value": "dev" }],
            })),
        ),
        (
            "UntagResource",
            "POST",
            "/tags?operation=untag-resource".to_string(),
            Some(json!({ "ResourceARN": resource_arn, "TagKeys": ["env"] })),
        ),
    ]
}

/// The `Tags` member of a request, from key/value pairs.
pub(crate) fn tag_list(pairs: &[(String, String)]) -> Value {
    Value::Array(
        pairs
            .iter()
            .map(|(key, value)| json!({ "Key": key, "Value": value }))
            .collect(),
    )
}

/// Create an app instance through Chime SDK Identity and answer its ARN.
pub(crate) async fn app_instance(router: &MultiServiceRouter, name: &str) -> String {
    let created = call(
        router,
        "POST",
        IDENTITY_HOST,
        "/app-instances",
        Some(&json!({ "Name": name, "ClientRequestToken": format!("tok-{name}") })),
    )
    .await;
    assert_eq!(
        created.status, 201,
        "case {name:?}: expected CreateAppInstance to answer 201, got {} {:?}",
        created.status, created.body
    );
    created.body["AppInstanceArn"]
        .as_str()
        .unwrap_or_else(|| panic!("case {name:?}: no AppInstanceArn in {:?}", created.body))
        .to_string()
}
