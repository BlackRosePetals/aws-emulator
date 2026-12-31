// SPDX-License-Identifier: CC0-1.0

//! The hosted-zone association of a Route 53 Global Resolver, as this emulator holds it.
//!
//! An association ties a Route 53 private hosted zone to one resource of THIS service, so the
//! resolver answers the zone's names "from anywhere globally"
//! (`smithy_query(query="operation",operation="AssociateHostedZone")`). The record and the two
//! readings every operation of the resource shares — which resource of this service the
//! `resourceArn` addresses, and the refusal of a hosted zone the account does not hold — live
//! here, so the create, the read, the listing, the update and the delete cannot disagree about
//! any of them.
//!
//! The hosted zone ITSELF is not this service's resource and is never recorded here: it belongs
//! to Route 53, and whether the account holds one is read off that service's own live store
//! ([`super::account_hosted_zone`]).

use std::time::SystemTime;

use crate::ops::types::{
    ConflictException, ResourceNotFoundException, ValidationException, ValidationExceptionField,
};

use super::{TaggedResource, TaggedResourceKind};

/// The ARN resource prefix, and the token a quota refusal names the resource by.
pub const HOSTED_ZONE_ASSOCIATION_RESOURCE: &str = "hosted-zone-association";

/// How this service's own refusal messages spell the hosted-zone association resource kind —
/// the API's spelling, as [`super::GLOBAL_RESOLVER_KIND`] is for a resolver.
pub const HOSTED_ZONE_ASSOCIATION_KIND: &str = "HostedZoneAssociation";

/// The leading characters of every hosted-zone association id this service mints, and so of
/// every `ListHostedZoneAssociations` page token.
///
/// AWS publishes no prefix for this id, so it is this emulator's own, in the form its sibling
/// resources' ids take ([`super::DNS_VIEW_ID_PREFIX`] and the others): an id of this shape
/// satisfies `ResourceId`'s `^[-.a-zA-Z0-9]+$` within its 1..64 length.
pub const HOSTED_ZONE_ASSOCIATION_ID_PREFIX: &str = "hzassoc-";

/// The error code this service leads the message of a refusal of a HOSTED ZONE the account does
/// not hold with.
///
/// Resolving the Route 53 zone a request names is its own refusal class — the resource belongs
/// to another service, and the caller's next step is to look at Route 53 rather than at this
/// service's own records — so it carries its own `[GR-ERRnnnnn]` code and its own wording,
/// exactly as the list path's parent lookup does ([`super::listed_global_resolver_not_found`]).
const HOSTED_ZONE_NOT_FOUND_CODE: &str = "GR-ERR03600";

/// The most hosted-zone associations ONE resource of this service holds at once.
///
/// The emulator's own ceiling, for the reason [`super::MAX_DNS_VIEWS_PER_RESOLVER`] states: an
/// association past it is the modelled `ServiceQuotaExceededException` (HTTP 402) rather than
/// unbounded growth of the store.
pub const MAX_HOSTED_ZONE_ASSOCIATIONS_PER_RESOURCE: usize = 100;

/// `HostedZoneAssociationStatus`, the lifecycle status of an association
/// (`smithy_query(query="shape",shape="HostedZoneAssociationStatus")`: CREATING | OPERATIONAL |
/// DELETING). As with [`super::CrResourceStatus`], only the values this slice produces are
/// modelled; the others arrive with the operations that move an association into them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostedZoneAssociationStatus {
    /// Being provisioned: the status a create answers with.
    Creating,
    /// Ready: the zone's names are answered by the resource the association names.
    Operational,
}

impl HostedZoneAssociationStatus {
    /// The value this status serializes as.
    pub fn as_wire(self) -> &'static str {
        match self {
            Self::Creating => "CREATING",
            Self::Operational => "OPERATIONAL",
        }
    }
}

/// A hosted-zone association, as this emulator holds it.
#[derive(Debug, Clone)]
pub struct HostedZoneAssociation {
    /// `id`.
    pub id: String,
    /// `resourceArn` — the resource of this service the zone is tied to, exactly as the request
    /// supplied it.
    pub resource_arn: String,
    /// `hostedZoneId` — the zone's own id, as Route 53 holds it.
    pub hosted_zone_id: String,
    /// `hostedZoneName` — the zone's domain name, as Route 53 holds it.
    pub hosted_zone_name: String,
    /// `name`.
    pub name: String,
    /// `status`.
    pub status: HostedZoneAssociationStatus,
    /// `createdAt`.
    pub created_at: SystemTime,
    /// `updatedAt`.
    pub updated_at: SystemTime,
    /// When the clock owes this association its terminal status.
    pub operational_at: SystemTime,
}

impl HostedZoneAssociation {
    /// The hosted-zone association counterpart of [`super::GlobalResolver::settle`]: an
    /// association being provisioned reports `CREATING` until the instant stored on the record
    /// falls due.
    pub(super) fn settle(&mut self, now: SystemTime) {
        if self.status == HostedZoneAssociationStatus::Creating && now >= self.operational_at {
            self.status = HostedZoneAssociationStatus::Operational;
            self.updated_at = self.operational_at;
        }
    }
}

/// A hosted-zone association id for sequence number `sequence`, under the constraint
/// [`super::resolver_id`] states.
pub fn hosted_zone_association_id(sequence: u64) -> String {
    format!("{HOSTED_ZONE_ASSOCIATION_ID_PREFIX}{sequence:012x}")
}

/// The resource of THIS service a hosted-zone association's `resourceArn` addresses, or `None`
/// when the value addresses none that a hosted zone can be associated to — the one answer that
/// refuses the request naming it ([`unassociable_resource`]).
///
/// The ARN is read through the one reading of a caller-supplied ARN this service has
/// ([`super::tagged_resource`]), and the kinds a hosted zone is tied to are the resolution
/// scopes it can be answered in: the Global Resolver the operation's own documentation names
/// ("the Route 53 Global Resolver the private hosted zone will be associated to"), and a DNS
/// View of one, which is the resource a resolver answers a given set of queries through. An ARN
/// naming any other resource — a firewall domain list, an access source, another vendor's
/// resource, or none at all — addresses nothing a zone can be associated to.
pub fn associated_resource(resource_arn: &str) -> Option<TaggedResource<'_>> {
    let addressed = super::tagged_resource(resource_arn)?;
    matches!(
        addressed.kind,
        TaggedResourceKind::GlobalResolver | TaggedResourceKind::DnsView
    )
    .then_some(addressed)
}

/// The modelled 404 for a `hostedZoneId` naming a hosted zone the account does not hold,
/// stating the id the REQUEST named, verbatim.
///
/// The sentence is the WHOLE body, for the reason [`super::not_found`]'s is: the shape this
/// service puts on the wire for the error carries nothing but its message.
pub fn hosted_zone_not_found(hosted_zone_id: &str) -> ResourceNotFoundException {
    ResourceNotFoundException {
        message: format!("[{HOSTED_ZONE_NOT_FOUND_CODE}] Hosted zone not found: {hosted_zone_id}"),
    }
}

/// The one sentence this service refuses an association whose `resourceArn` it cannot tie a
/// hosted zone to with, and the modelled 400 carrying it.
///
/// ONE refusal for every way the value is unusable — an ARN naming a resource the account does
/// not hold, an ARN naming a resource of this service a zone is never associated to, and an ARN
/// naming another vendor's resource — because the sentence states neither which of those it was
/// nor what the request supplied: a caller is told to check the ARN and the permissions it
/// holds, and nothing about whether the resource exists. It is the association's own wording of
/// the sentence this service states for a resource reference it cannot use
/// ([`super::unusable_resource_reference`]), and like that one it carries the `reason` that
/// carries a `fieldList` and names the member the value arrived on.
pub fn unassociable_resource() -> ValidationException {
    const UNABLE_TO_ASSOCIATE: &str = "[GR-ERR03102] Unable to associate hosted zone. Please \
                                       verify the resource ARN and your permissions.";
    ValidationException {
        message: UNABLE_TO_ASSOCIATE.to_string(),
        reason: "FIELD_VALIDATION_FAILED".to_string(),
        field_list: Some(vec![ValidationExceptionField {
            name: super::RESOURCE_ARN_MEMBER.to_string(),
            message: UNABLE_TO_ASSOCIATE.to_string(),
        }]),
    }
}

/// The modelled 409 for a second association of one hosted zone to one resource under a
/// DIFFERENT name.
///
/// A zone is associated to a resource at most once — `DisassociateHostedZone` addresses the
/// association by that pair alone
/// (`smithy_query(query="operation",operation="DisassociateHostedZone")`) — so a request
/// repeating the pair is either the `@idempotent` replay of the call that made it, answered with
/// the association it minted, or a request asking for a second, differently named association of
/// the same pair, which conflicts with the one the store holds.
pub fn hosted_zone_already_associated(
    hosted_zone_id: &str,
    resource_arn: &str,
    association_id: &str,
) -> ConflictException {
    ConflictException {
        message: format!(
            "hosted zone {hosted_zone_id} is already associated with {resource_arn} \
             by {association_id}"
        ),
        resource_id: Some(association_id.to_string()),
        resource_type: HOSTED_ZONE_ASSOCIATION_RESOURCE.to_string(),
    }
}

impl super::ComAmazonawsRoute53globalresolverEc2dnsglobalresolvercustomerapiState {
    /// The instant the resource `addressed` is itself ready, or `None` when this store holds no
    /// such resource.
    ///
    /// What an association needs of the resource it is made on: it exists, and — because an
    /// association reaches its own terminal status only once the resource it ties a zone to is
    /// ready — the instant that resource's status falls due.
    pub fn associated_resource_ready_at(
        &self,
        addressed: TaggedResource<'_>,
    ) -> Option<SystemTime> {
        match addressed.kind {
            TaggedResourceKind::GlobalResolver => self
                .global_resolvers
                .get(addressed.id)
                .map(|resolver| resolver.operational_at),
            TaggedResourceKind::DnsView => self
                .dns_views
                .get(addressed.id)
                .map(|view| view.operational_at),
            // The two kinds an association is never made on ([`associated_resource`]) are
            // resolved by nothing here.
            TaggedResourceKind::FirewallDomainList | TaggedResourceKind::AccessSource => None,
        }
    }

    /// The association this store holds for the hosted zone `hosted_zone_id` on the resource
    /// `addressed`, or `None` when it holds none.
    ///
    /// The resource is compared as the resource it ADDRESSES rather than as the ARN text, so an
    /// ARN differing only in its Region or account — fields no resource of this service is held
    /// under ([`super::tagged_resource`]) — names the association it already made.
    pub fn hosted_zone_association_of(
        &self,
        hosted_zone_id: &str,
        addressed: TaggedResource<'_>,
    ) -> Option<&HostedZoneAssociation> {
        self.hosted_zone_associations.values().find(|association| {
            association.hosted_zone_id == hosted_zone_id
                && associated_resource(&association.resource_arn)
                    .is_some_and(|held| held == addressed)
        })
    }

    /// How many hosted-zone associations this store holds on the resource `addressed` — the
    /// count a create measures against [`MAX_HOSTED_ZONE_ASSOCIATIONS_PER_RESOURCE`].
    pub fn hosted_zone_associations_on(&self, addressed: TaggedResource<'_>) -> usize {
        self.hosted_zone_associations
            .values()
            .filter(|association| {
                associated_resource(&association.resource_arn)
                    .is_some_and(|held| held == addressed)
            })
            .count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One row of the reading table: the case, the ARN read, and the resource it addresses.
    ///
    /// Named rather than written inline so the row type stays readable as the table grows, as
    /// the sibling reading's own table names its row.
    type ArnRow = (
        &'static str,
        &'static str,
        Option<(TaggedResourceKind, &'static str)>,
    );

    /// RULE: a hosted-zone association's `resourceArn` addresses a resolution scope of this
    /// service — a Global Resolver or a DNS View — and nothing else.
    ///
    /// The rows span what the reading generalises over: the two kinds it admits, the two kinds
    /// of this service it does not, another vendor's resource and a value that is no ARN.
    #[test]
    fn an_association_addresses_a_resolution_scope_of_this_service() {
        let rows: [ArnRow; 6] = [
            (
                "a Global Resolver",
                "arn:aws:route53globalresolver:us-east-2:000000000000:global-resolver/gr-1",
                Some((TaggedResourceKind::GlobalResolver, "gr-1")),
            ),
            (
                "a DNS View",
                "arn:aws:route53globalresolver:us-east-2:000000000000:dns-view/dnsv-2",
                Some((TaggedResourceKind::DnsView, "dnsv-2")),
            ),
            (
                "a firewall domain list",
                "arn:aws:route53globalresolver:us-east-2:000000000000:firewall-domain-list/fdl-3",
                None,
            ),
            (
                "an access source",
                "arn:aws:route53globalresolver:us-east-2:000000000000:access-source/as-4",
                None,
            ),
            ("another vendor's resource", "arn:aws:s3:::a-bucket", None),
            ("not an ARN at all", "not-an-arn", None),
        ];
        for (case, arn, expected) in rows {
            let actual = associated_resource(arn).map(|addressed| (addressed.kind, addressed.id));
            assert_eq!(
                actual, expected,
                "case {case:?}: expected {expected:?}, got {actual:?}"
            );
        }
    }

    /// RULE: the refusal of a hosted zone the account does not hold states the id the request
    /// named, verbatim, behind this service's code for that class.
    ///
    /// The rows span the forms a hosted zone id arrives in: the one Route 53 issues, one of
    /// another length, and the longest the member admits (`HostedZoneId`, `@length` 1..32).
    #[test]
    fn the_hosted_zone_refusal_states_the_id_the_request_named() {
        for id in ["Z00000000A1627F7161AB", "Z1", &"Z".repeat(32)] {
            let refusal = hosted_zone_not_found(id);
            assert_eq!(
                refusal.message,
                format!("[GR-ERR03600] Hosted zone not found: {id}"),
                "case {id:?}: expected the id stated back, got {:?}",
                refusal.message
            );
        }
    }

    /// RULE: the refusal of a resource a hosted zone cannot be associated to is one FIXED
    /// sentence that names neither the value supplied nor which way it was unusable, attributed
    /// to the member the value arrived on.
    #[test]
    fn the_unusable_resource_refusal_states_one_sentence_and_the_member() {
        let refusal = unassociable_resource();
        assert_eq!(
            refusal.message,
            "[GR-ERR03102] Unable to associate hosted zone. Please verify the resource ARN and \
             your permissions.",
            "expected the one sentence, got {:?}",
            refusal.message
        );
        assert_eq!(
            refusal.reason, "FIELD_VALIDATION_FAILED",
            "expected the reason that carries a field list, got {:?}",
            refusal.reason
        );
        let named: Vec<String> = refusal
            .field_list
            .unwrap_or_default()
            .into_iter()
            .map(|field| field.name)
            .collect();
        assert_eq!(
            named,
            vec![super::super::RESOURCE_ARN_MEMBER.to_string()],
            "expected the field list to name the member, got {named:?}"
        );
    }

    /// RULE: a freshly minted association reports `CREATING` until the instant stored on the
    /// record falls due, and `OPERATIONAL` from then on; nothing sleeps for it.
    ///
    /// The rows span the clock's positions around that instant: before it, exactly at it and
    /// after it.
    #[test]
    fn an_association_settles_when_the_clock_owes_it_its_terminal_status() {
        let created = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
        let due = created + super::super::PROVISIONING_DELAY;
        let rows = [
            ("before the instant", created, "CREATING"),
            ("at the instant", due, "OPERATIONAL"),
            (
                "after the instant",
                due + std::time::Duration::from_secs(60),
                "OPERATIONAL",
            ),
        ];
        for (case, now, expected) in rows {
            let mut association = HostedZoneAssociation {
                id: hosted_zone_association_id(1),
                resource_arn:
                    "arn:aws:route53globalresolver:us-east-2:000000000000:global-resolver/gr-1"
                        .to_string(),
                hosted_zone_id: "Z00000000A1627F7161AB".to_string(),
                hosted_zone_name: "example.com.".to_string(),
                name: "zone-association".to_string(),
                status: HostedZoneAssociationStatus::Creating,
                created_at: created,
                updated_at: created,
                operational_at: due,
            };
            association.settle(now);
            assert_eq!(
                association.status.as_wire(),
                expected,
                "case {case:?}: expected {expected}, got {}",
                association.status.as_wire()
            );
        }
    }
}
