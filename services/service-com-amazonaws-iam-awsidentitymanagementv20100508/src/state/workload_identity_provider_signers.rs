// SPDX-License-Identifier: CC0-1.0

//! The outbound signing material a workload identity provider publishes: the JWT signing
//! keys IAM mints WITH the provider, the two addresses it publishes them at, and the
//! documents this emulator serves there.
//!
//! "IAM creates one JSON Web Token (JWT) outbound signer for each supported signing
//! algorithm along with the provider" (`CreateWorkloadIdentityProvider`), and what a create
//! or a read reports of each is "which algorithm each key signs under, and since when"
//! (`WorkloadIdentityJwtOutboundSignerDetail`). The keys behind those reports are REAL key
//! pairs, taken from the workspace's one JOSE signing seam
//! ([`::service_common::jws_signing`]), because both addresses the provider publishes are
//! SERVED out of exactly them: a relying party that fetches either one is handed the public
//! half of the keys the reported signers name, rather than an address that resolves to
//! nothing.
//!
//! Signing material belongs to a provider that HAS a trust domain. `BundleEndpointUrl` is
//! "the SPIFFE trust bundle endpoint for the provider's trust domain" and `OidcIssuerUri`
//! "matches the `iss` claim of the JWT SPIFFE Verifiable Identity Document (SVID) credentials
//! that the provider issues" (`WorkloadIdentityOutboundSigners`), so a provider that roots no
//! identifier at a domain — one whose scheme "renders the path alone, with neither the
//! `spiffe://` prefix nor the domain" (`workloadIdentityProviderSchemeType`) — issues no such
//! credential, is minted no signing material and reports no `OutboundSigners` member at all.

#[allow(unused_imports)]
use super::*;
use crate::ops::types::{
    WorkloadIdentityJwtOutboundSignerDetail, WorkloadIdentityJwtSignerConfiguration,
    WorkloadIdentityOutboundSigners,
};

/// The JWT outbound signers IAM creates WITH a provider that has a trust domain: "IAM creates
/// one JSON Web Token (JWT) outbound signer for each supported signing algorithm along with
/// the provider" (`CreateWorkloadIdentityProvider`).
///
/// Each row is the pair one signer reports — the JWS algorithm its key signs under, which
/// "matches both the `alg` header of the credentials this key issues and the `alg` of its JWKS
/// entry" (`WorkloadIdentityJwtOutboundSignerDetail$SigningAlgorithm`), and the algorithm of
/// the key itself (`WorkloadIdentityJwtSignerConfiguration$KeyAlgorithm`, documented "for
/// example `ECC_NIST_P384`").
///
/// WHICH algorithms are supported is the set this emulator's IAM signs a JWT under, which is
/// the set its own issuer admits ([`JWT_SIGNING_ALGORITHMS`], taken from
/// `GetWebIdentityTokenRequest$SigningAlgorithm` in the STS model: "valid values are RS256
/// (RSA with SHA-256) and ES384 (ECDSA using P-384 curve with SHA-384)"), named here through
/// the signing seam's own constants so a published entry and the key behind it cannot
/// disagree. The key algorithm names that key's family and width as the member's
/// `^[A-Z0-9_]+$` form spells it: the modulus width the seam generates an RSA key at, and the
/// NIST curve `ES384` is defined over (RFC 7518 §3.4, "ECDSA using P-384 and SHA-384").
pub const WORKLOAD_IDENTITY_JWT_SIGNERS: &[WorkloadIdentityJwtSigner] = &[
    WorkloadIdentityJwtSigner {
        signing_algorithm: ::service_common::jws_signing::RS256,
        key_algorithm: "RSA_2048",
    },
    WorkloadIdentityJwtSigner {
        signing_algorithm: ::service_common::jws_signing::ES384,
        key_algorithm: "ECC_NIST_P384",
    },
];

/// One supported JWT signing algorithm, as [`WORKLOAD_IDENTITY_JWT_SIGNERS`] records it.
#[derive(Debug, Clone, Copy)]
pub struct WorkloadIdentityJwtSigner {
    /// The JWS `alg` the key signs under.
    pub signing_algorithm: &'static str,
    /// The algorithm of the key itself.
    pub key_algorithm: &'static str,
}

/// The JWT signing keys ONE provider holds: a real key pair per row of
/// [`WORKLOAD_IDENTITY_JWT_SIGNERS`], minted with the provider and never regenerated, so a
/// relying party that fetched the provider's published keys keeps finding the key that signed
/// the credentials it holds.
///
/// There is no partial value: a provider holds a key for every supported algorithm or none at
/// all, so nothing can report a signer whose key the provider does not publish.
#[derive(Debug, Clone)]
pub struct WorkloadIdentityOutboundSigningKeys {
    /// Each supported algorithm beside the key minted for it, in the order
    /// [`WORKLOAD_IDENTITY_JWT_SIGNERS`] declares them — which is the order the signers are
    /// reported and the keys are published in.
    keys: Vec<(
        &'static WorkloadIdentityJwtSigner,
        ::service_common::jws_signing::SigningKey,
    )>,
}

impl WorkloadIdentityOutboundSigningKeys {
    /// One freshly generated key pair per supported signing algorithm, or `None` when the
    /// signing seam could not produce one for any of them — in which case the caller mints no
    /// provider at all, rather than one advertising signers it holds no key for.
    ///
    /// Generating a key pair is CPU-bound work measured in milliseconds, so the CALLER runs
    /// this on the blocking pool with NO state guard held, as every key-minting operation of
    /// this crate does. It runs once per provider, at the create that mints it.
    #[must_use]
    pub fn generate() -> Option<Self> {
        let keys = WORKLOAD_IDENTITY_JWT_SIGNERS
            .iter()
            .map(|signer| {
                let key = ::service_common::jws_signing::SigningKey::generate(
                    signer.signing_algorithm,
                )?;
                Some((signer, key))
            })
            .collect::<Option<Vec<_>>>()?;
        Some(Self { keys })
    }

    /// The `OutboundSigners` block a create or a read of the provider reports: the JWT signers
    /// these keys are, each "signing from the moment the provider exists, with no propagation
    /// wait" (`$StartSigningTime`) — so `start_signing_time` is the instant the provider was
    /// created — and the two addresses the keys are published at, under `issuer_uri`.
    ///
    /// `Jwt` is a LIST with one entry per supported algorithm, as
    /// `workloadIdentityJwtOutboundSignerListType` (@length 0..10) and the member's own
    /// documentation have it. The X.509 list is reported EMPTY rather than omitted, because
    /// "a format with no signer reports an empty list" (`WorkloadIdentityOutboundSigners`) and
    /// nothing attaches a certificate authority to a provider yet.
    #[must_use]
    pub fn reported(
        &self,
        start_signing_time: ::aws_smithy_types::DateTime,
        issuer_uri: &str,
    ) -> WorkloadIdentityOutboundSigners {
        WorkloadIdentityOutboundSigners {
            x509: Some(Vec::new()),
            jwt: Some(
                self.keys
                    .iter()
                    .map(|(signer, _)| WorkloadIdentityJwtOutboundSignerDetail {
                        signing_algorithm: Some(signer.signing_algorithm.to_string()),
                        configuration: Some(WorkloadIdentityJwtSignerConfiguration {
                            key_algorithm: signer.key_algorithm.to_string(),
                        }),
                        start_signing_time: Some(start_signing_time),
                    })
                    .collect(),
            ),
            bundle_endpoint_url: Some(workload_identity_bundle_endpoint_url(issuer_uri)),
            oidc_issuer_uri: Some(issuer_uri.to_string()),
        }
    }

    /// The PUBLIC half of every key these signers sign under, as the JSON Web Key Set (RFC
    /// 7517 §5) rendered by the workspace's one key-set writer.
    ///
    /// This is the document served at BOTH addresses the provider publishes: the key set at
    /// its OIDC discovery root, which is what makes the root "the OpenID Connect (OIDC)
    /// discovery root for the provider's JSON Web Key Set (JWKS)" (`$OidcIssuerUri`), and the
    /// trust bundle of its trust domain, which is a key set of the keys that verify the
    /// credentials the domain issues — for a provider no certificate authority is attached to,
    /// exactly these keys.
    #[must_use]
    pub fn published_key_set(&self) -> ::serde_json::Value {
        ::service_common::jws_signing::key_set(self.keys.iter().map(|(_, key)| key))
    }
}

/// A document a workload identity provider publishes under its own issuer root, which this
/// service serves on an anonymous `GET` (`crate::service`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkloadIdentityProviderDocument {
    /// The SPIFFE trust bundle of the provider's trust domain, published at the address the
    /// provider reports as its `BundleEndpointUrl`.
    TrustBundle,
    /// The provider's JSON Web Key Set, published under the discovery root the provider
    /// reports as its `OidcIssuerUri`.
    KeySet,
}

/// The provider id and the document `uri` addresses, and `None` for every other path.
///
/// A provider publishes its documents under its own issuer root, which is this emulator's
/// endpoint followed by the provider's resource type and its id
/// ([`workload_identity_oidc_issuer_uri`]) — so the paths read here are
/// `/workload-identity-provider/<ProviderId>/bundle` and
/// `/workload-identity-provider/<ProviderId>/.well-known/jwks.json`. Only the FORM is read:
/// WHICH provider holds that id is decided by the store when the document is served.
///
/// The locator may carry a query or a fragment, and an absolute request target carries a
/// scheme and authority before the path; both are dropped by the shared reading of a request
/// path ([`::service_common::openid_discovery::request_path`]).
#[must_use]
pub fn workload_identity_provider_document_route(
    uri: &str,
) -> Option<(&str, WorkloadIdentityProviderDocument)> {
    let under = ::service_common::openid_discovery::request_path(uri)?
        .strip_prefix('/')?
        .strip_prefix(WORKLOAD_IDENTITY_PROVIDER_RESOURCE_TYPE)?
        .strip_prefix('/')?;
    let (provider_id, tail) = under.split_once('/')?;
    if provider_id.is_empty() {
        return None;
    }
    let document = match tail {
        WORKLOAD_IDENTITY_BUNDLE_PATH_SEGMENT => WorkloadIdentityProviderDocument::TrustBundle,
        ::service_common::openid_discovery::JWKS_DOCUMENT_PATH => {
            WorkloadIdentityProviderDocument::KeySet
        }
        _ => return None,
    };
    Some((provider_id, document))
}

/// The provider's issuer URI: "it matches the `iss` claim of the JWT SPIFFE Verifiable
/// Identity Document (SVID) credentials that the provider issues, and it is the OpenID
/// Connect (OIDC) discovery root for the provider's JSON Web Key Set (JWKS)"
/// (`WorkloadIdentityOutboundSigners$OidcIssuerUri`).
///
/// An address of THIS emulator, rooted at the endpoint the request was served at, under the
/// provider's own id — which is what a caller resolving the JWKS has to be able to reach. The
/// id rather than the name, because the id "does not change for the life of the provider"
/// (`$ProviderId`).
#[must_use]
pub fn workload_identity_oidc_issuer_uri(endpoint: &str, provider_id: &str) -> String {
    format!(
        "{}/{WORKLOAD_IDENTITY_PROVIDER_RESOURCE_TYPE}/{provider_id}",
        endpoint.trim_end_matches('/')
    )
}

/// The provider's "SPIFFE trust bundle endpoint for the provider's trust domain"
/// (`WorkloadIdentityOutboundSigners$BundleEndpointUrl`): the bundle published under the
/// provider's own issuer root ([`workload_identity_oidc_issuer_uri`]), so it too is an address
/// of this emulator — and the one this service answers the bundle at
/// ([`workload_identity_provider_document_route`]).
#[must_use]
pub fn workload_identity_bundle_endpoint_url(issuer_uri: &str) -> String {
    format!("{issuer_uri}/{WORKLOAD_IDENTITY_BUNDLE_PATH_SEGMENT}")
}

/// The segment [`workload_identity_bundle_endpoint_url`] publishes the trust bundle under,
/// which is the resource this emulator serves that bundle at: the bundle sits BESIDE the
/// issuer's discovery root rather than at it, so the two addresses a provider reports are
/// distinct.
const WORKLOAD_IDENTITY_BUNDLE_PATH_SEGMENT: &str = "bundle";

/// The sentence a fetch of a provider document at an address no provider of this account
/// publishes is answered with, beside the 404 it is answered as. These documents are not
/// modelled operations, so the refusal is not one of IAM's API errors: it is the plain JSON
/// an anonymous fetch of a document that is not published gets.
pub const WORKLOAD_IDENTITY_PROVIDER_DOCUMENT_NOT_PUBLISHED: &str =
    "No workload identity provider publishes a document at this address.";

impl ComAmazonawsIamAwsidentitymanagementv20100508State {
    /// The provider `provider_id` publishes `document`, or `None` when this account holds no
    /// provider under that id or that provider publishes nothing — which is every provider
    /// with no trust domain, since those are minted no signing material.
    ///
    /// The provider is resolved by its ID rather than its name, because the id is what the
    /// published addresses carry ([`workload_identity_oidc_issuer_uri`]).
    ///
    /// A READ: nothing is written whichever way it answers, and only the PUBLIC half of a key
    /// is in what it answers with.
    #[must_use]
    pub fn workload_identity_provider_document(
        &self,
        provider_id: &str,
        document: WorkloadIdentityProviderDocument,
    ) -> Option<::serde_json::Value> {
        let keys = self
            .workload_identity_providers
            .values()
            .find(|provider| provider.provider_id == provider_id)?
            .outbound_signing_keys
            .as_ref()?;
        // Both documents are the key set of the keys the provider signs under: the trust
        // bundle of its trust domain is the set of keys that verify the credentials the domain
        // issues, and the discovery root publishes the same keys as the provider's JWKS.
        match document {
            WorkloadIdentityProviderDocument::TrustBundle
            | WorkloadIdentityProviderDocument::KeySet => Some(keys.published_key_set()),
        }
    }
}
