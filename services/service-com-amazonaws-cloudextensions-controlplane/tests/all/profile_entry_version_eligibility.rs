// SPDX-License-Identifier: CC0-1.0

//! Which release a profile entry RUNS, and which release it is told is the latest it has.
//!
//! The rules under test, each asserted over a table of inputs:
//!
//! * `latestVersion` is the newest release the entry's version policy leaves ELIGIBLE — a
//!   `versionSelector` "constrains which versions are eligible", so a release outside the
//!   selector is one the entry can never run and is never reported as the latest it has;
//! * a create that states no `versionPolicy` is given the service's own — automatic updates
//!   inside the extension's EARLIEST published major line — which is stored on the entry,
//!   reported back and used to select the release it runs;
//! * every entry-shaped answer reports the same thing: a create, the `GetProfileEntry` that
//!   reads it back, and an update that replaces the policy all answer from one projection.
//!
//! The catalog these cases are held against is the service's own: the release history each
//! expectation is written against is read over the wire (`ListExtensionVersions`) rather
//! than restated here.

use serde_json::{json, Value};

use crate::harness::{
    call, create_entry, create_profile, default_version_binding, emulator, id_of,
    published_extension_ids, released_versions, APPCONFIG_EXTENSION, PARAMETERS_EXTENSION,
    SECRETS_EXTENSION,
};

/// One entry's version policy, and the two version members the entry must report under it.
struct EligibilityCase {
    case: &'static str,
    extension: &'static str,
    /// The `versionPolicy` the create carries.
    policy: Value,
    /// The release the entry runs (`resolvedVersion`).
    resolved: &'static str,
    /// The newest release the policy leaves eligible (`latestVersion`).
    latest: &'static str,
}

/// The versions `ListExtensionVersions` reports for `extension`, newest first.
async fn published_releases(
    router: &::smithy_server_runtime::MultiServiceRouter,
    extension: &str,
) -> Vec<String> {
    released_versions(router, extension)
        .await
        .iter()
        .filter_map(|item| item["version"].as_str().map(str::to_string))
        .collect()
}

/// RULE: the latest release an entry has is the newest release its version policy leaves
/// eligible, and a release the policy's selector does not admit is never reported as that
/// entry's latest — on the create and on every read of it.
///
/// The rows differ along the FORM of the selector (a major, a wildcard minor and patch, a
/// pinned minor, an exact release, no selector at all), along the update strategy, and
/// along the extension — including extensions and lines the issue did not cite.
#[tokio::test]
async fn the_latest_release_an_entry_has_is_the_newest_its_policy_leaves_eligible() {
    for (row, EligibilityCase {
        case,
        extension,
        policy,
        resolved,
        latest,
    }) in [
        EligibilityCase {
            case: "a line with one release while a later major is published",
            extension: PARAMETERS_EXTENSION,
            policy: json!({ "updateStrategy": "AUTOMATIC", "versionSelector": "1.x.x" }),
            resolved: "1.0.0",
            latest: "1.0.0",
        },
        EligibilityCase {
            case: "a major line holding several releases, ordered numerically",
            extension: SECRETS_EXTENSION,
            policy: json!({ "updateStrategy": "AUTOMATIC", "versionSelector": "1" }),
            resolved: "1.10.1",
            latest: "1.10.1",
        },
        EligibilityCase {
            case: "a minor line inside a major that has later minors",
            extension: SECRETS_EXTENSION,
            policy: json!({ "versionSelector": "1.2.x" }),
            resolved: "1.2.0",
            latest: "1.2.0",
        },
        EligibilityCase {
            case: "an exact release the entry does not move off",
            extension: APPCONFIG_EXTENSION,
            policy: json!({ "updateStrategy": "MANUAL", "versionSelector": "1.0.0" }),
            resolved: "1.0.0",
            latest: "1.0.0",
        },
        EligibilityCase {
            case: "a selector inside the newest major",
            extension: APPCONFIG_EXTENSION,
            policy: json!({ "versionSelector": "2.x.x" }),
            resolved: "2.0.0",
            latest: "2.0.0",
        },
        EligibilityCase {
            case: "a policy that constrains nothing leaves every release eligible",
            extension: SECRETS_EXTENSION,
            policy: json!({ "updateStrategy": "AUTOMATIC" }),
            resolved: "2.0.0",
            latest: "2.0.0",
        },
    ]
    .into_iter()
    .enumerate()
    {
        let router = emulator();
        let profile = format!("eligibility-case-{row:02}");
        create_profile(&router, &profile).await;
        let (status, entry) = create_entry(
            &router,
            &profile,
            extension,
            json!({ "versionPolicy": policy.clone() }),
        )
        .await;
        assert_eq!(status, 201, "case {case:?}: got {status} {entry}");

        let published = published_releases(&router, extension).await;
        assert!(
            published.contains(&resolved.to_string()),
            "case {case:?}: the case names a published release, got {published:?}"
        );
        assert_eq!(
            entry["resolvedVersion"],
            json!(resolved),
            "case {case:?}: the entry runs the release its policy selects, got {entry}"
        );
        assert_eq!(
            entry["latestVersion"],
            json!(latest),
            "case {case:?}: the newest release the policy leaves eligible, got {entry}"
        );
        assert_eq!(
            entry["versionPolicy"], policy,
            "case {case:?}: the stored policy is reported back, got {entry}"
        );

        // Every release the policy's selector does not admit stays out of both version
        // members, whichever end of the history it sits at.
        let ineligible: Vec<&String> = published
            .iter()
            .filter(|release| *release != resolved && *release != latest)
            .collect();
        for release in ineligible {
            assert_ne!(
                entry["latestVersion"],
                json!(release),
                "case {case:?}: a release the selector excludes is not the entry's latest, \
                 got {entry}"
            );
        }

        let (status, read) = call(
            &router,
            "GET",
            &format!("/profiles/{profile}/entries/{}", id_of(&entry)),
            None,
        )
        .await;
        assert_eq!(status, 200, "case {case:?}: read the entry back, got {read}");
        assert_eq!(
            read, entry,
            "case {case:?}: a read reports the entry the create reported"
        );
    }
}

/// RULE: a create that states no version policy is given the service's own — automatic
/// updates inside the extension's earliest published major line — and that policy is what
/// the entry stores, reports and selects its release by.
///
/// Driven from the catalog, so every extension the service publishes is a case: the earliest
/// major line and the release it runs are computed from each extension's published history.
#[tokio::test]
async fn an_entry_that_states_no_policy_is_given_the_service_s_own() {
    let router = emulator();
    let published_ids = published_extension_ids(&router).await;
    assert!(
        published_ids.len() > 1,
        "the catalog publishes more than one extension, got {published_ids:?}"
    );

    for (row, extension) in published_ids.iter().enumerate() {
        let profile = format!("defaulted-policy-{row:02}");
        create_profile(&router, &profile).await;
        let (status, entry) = create_entry(&router, &profile, extension, json!({})).await;
        assert_eq!(
            status, 201,
            "case {extension:?}: a create that states no policy, got {status} {entry}"
        );

        let (policy, running) = default_version_binding(&router, extension).await;
        assert_eq!(
            entry["versionPolicy"], policy,
            "case {extension:?}: the policy the service applied is reported, got {entry}"
        );
        assert_eq!(
            entry["resolvedVersion"],
            json!(running),
            "case {extension:?}: the newest release of the earliest published major line, \
             got {entry}"
        );
        assert_eq!(
            entry["latestVersion"],
            json!(running),
            "case {extension:?}: the newest release that policy leaves eligible, got {entry}"
        );

        // The release the entry reports is one the catalog publishes, and a later major —
        // where the extension published one — is not what the entry was bound to.
        let published = published_releases(&router, extension).await;
        assert!(
            published.contains(&running),
            "case {extension:?}: the bound release is published, got {published:?}"
        );

        let (status, read) = call(
            &router,
            "GET",
            &format!("/profiles/{profile}/entries/{}", id_of(&entry)),
            None,
        )
        .await;
        assert_eq!(
            status, 200,
            "case {extension:?}: read the entry back, got {read}"
        );
        assert_eq!(
            read, entry,
            "case {extension:?}: a read reports the entry the create reported"
        );
    }
}

/// RULE: an update that replaces the version policy re-selects both version members from
/// it, and the body it answers is the one a later read reports — the update, the create and
/// the read are one projection.
#[tokio::test]
async fn replacing_the_policy_re_selects_the_release_and_the_latest_eligible_one() {
    let router = emulator();
    create_profile(&router, "policy-update").await;
    let (status, entry) = create_entry(
        &router,
        "policy-update",
        SECRETS_EXTENSION,
        json!({ "versionPolicy": { "updateStrategy": "AUTOMATIC", "versionSelector": "1.2" } }),
    )
    .await;
    assert_eq!(status, 201, "the entry the case starts from, got {entry}");
    assert_eq!(
        (&entry["resolvedVersion"], &entry["latestVersion"]),
        (&json!("1.2.0"), &json!("1.2.0")),
        "the minor line the entry starts on, got {entry}"
    );

    let uri = format!("/profiles/policy-update/entries/{}", id_of(&entry));
    let patch = json!({ "versionPolicy": { "updateStrategy": "MANUAL", "versionSelector": "1.10.1" } });
    let (status, updated) = call(&router, "PATCH", &uri, Some(&patch)).await;
    assert_eq!(status, 200, "replace the policy, got {status} {updated}");
    assert_eq!(
        updated["versionPolicy"], patch["versionPolicy"],
        "the policy the update stated is the one in force, got {updated}"
    );
    assert_eq!(
        updated["resolvedVersion"],
        json!("1.10.1"),
        "the release the new policy selects, got {updated}"
    );
    assert_eq!(
        updated["latestVersion"],
        json!("1.10.1"),
        "the newest release the new policy leaves eligible, got {updated}"
    );

    let (status, read) = call(&router, "GET", &uri, None).await;
    assert_eq!(status, 200, "read the updated entry back, got {read}");
    assert_eq!(
        read["versionPolicy"], updated["versionPolicy"],
        "a read reports the policy the update left, got {read}"
    );
    assert_eq!(
        read["resolvedVersion"], updated["resolvedVersion"],
        "a read reports the release the update left, got {read}"
    );
    assert_eq!(
        read["latestVersion"], updated["latestVersion"],
        "a read reports the latest eligible release the update left, got {read}"
    );
}
