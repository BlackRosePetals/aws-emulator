// SPDX-License-Identifier: CC0-1.0

//! The checks this service makes about a request's VALUES, and the refusals they
//! answer with.
//!
//! A modelled constraint — a `@length`, a `@pattern`, an enumerated value set — is
//! enforced by the centralized request walk before any handler runs, and worded by
//! [`crate::service::validation`]. What is left is the values whose admissibility
//! the model cannot state: a Region code that is shaped like one but names no
//! Region, and a pagination token that is shaped like one but was not issued by
//! the listing that is being resumed. Both are facts about the REQUEST rather than
//! about the store, so a handler asks them BEFORE it resolves the resource the
//! request names — otherwise a caller that mistyped a Region or carried a stale
//! page token is told the resource it named does not exist, and branches on the
//! wrong error class.
//!
//! The refusals are built here, once per class, so every operation carrying the
//! same member states the same sentence: the `ValidationException` (HTTP 400) the
//! model declares for each of these operations, with its `reason` and `fieldList`
//! populated where the service populates them.
//!
//! Split out of the [`crate::state`] module root so each file holds one concern,
//! and re-exported from it, so a handler reaches these as `crate::state::<item>`
//! like every other primitive there.

use std::sync::OnceLock;

use crate::ops::types::{ValidationException, ValidationExceptionField};

/// Every AWS Region that EXISTS, as opposed to text merely shaped like a Region
/// code.
///
/// Neither this service's model nor any of its operations carries a Region
/// catalog — `Region` is constrained by `@length(2..25)` and
/// `@pattern("^([a-z]{1,4})-([a-z]{1,15}-)+([0-9])$")` and by nothing else, and no
/// operation creates a Region — so the catalog is the one this tree already
/// publishes (`emulator_telemetry::policy::KNOWN_REGIONS`, "every AWS region the
/// wire may carry", already sorted for binary search), the same source every other
/// service here checks a caller-supplied Region against, rather than a second
/// hand-written list that would drift from it.
pub const REGION_CATALOG: &[&str] = ::emulator_telemetry::policy::KNOWN_REGIONS;

/// Whether `region` names a Region of [`REGION_CATALOG`]. The catalog is sorted,
/// so one binary search answers it.
pub fn is_catalog_region(region: &str) -> bool {
    REGION_CATALOG.binary_search(&region).is_ok()
}

/// The partition the endpoint this emulator serves belongs to, named as a
/// refusal names it.
///
/// Read off the ARNs this emulator mints (`::engine::emulator_arn`, whose second
/// segment is the partition) rather than written here a second time, so the
/// partition a refusal names cannot disagree with the partition the resources it
/// is refusing about live in.
pub fn endpoint_partition() -> &'static str {
    static PARTITION: OnceLock<String> = OnceLock::new();
    PARTITION
        .get_or_init(|| {
            ::engine::emulator_arn("notifications", "", "partition")
                .split(':')
                .nth(1)
                .unwrap_or_default()
                .to_string()
        })
        .as_str()
}

/// `fieldValidationFailed`, the `ValidationExceptionReason` a refusal about ONE
/// member of the request carries — "the request has one or more validation errors
/// in the fields it carried", as opposed to `other`. It is what makes the
/// accompanying `fieldList` meaningful: the member each entry names is the member
/// that failed.
pub const VALIDATION_REASON_FIELD_VALIDATION_FAILED: &str = "fieldValidationFailed";

/// `regions`, the name a `fieldList` entry about the Region LIST of an EventRule
/// carries: the member the request named, as `CreateEventRule` and
/// `UpdateEventRule` both spell it.
pub const REGIONS_FIELD_NAME: &str = "regions";

/// `region`, the name a `fieldList` entry about a single Region carries.
///
/// The member is `notificationHubRegion`, and the field is named by that member's
/// own noun with the resource's name dropped from it — the same reading
/// [`crate::state::not_found_message`]'s identifier labels follow, where a
/// NotificationHub's `notificationHubRegion` is stated as `region`.
pub const REGION_FIELD_NAME: &str = "region";

/// A list of Region codes as this service renders one into a sentence: the entries
/// in the order the request listed them, separated by a comma and a space, inside
/// square brackets.
fn rendered_region_list(regions: &[&str]) -> String {
    format!("[{}]", regions.join(", "))
}

/// The refusal of a `regions` list naming something that is not a Region, or
/// `None` when every entry of it is one.
///
/// The message states the Regions that are not of this partition and the partition
/// they are not of; the `fieldList` names the member that carried them beside the
/// same list, so a client that reads `fieldList` to point at the offending member
/// is pointed at `regions`.
pub fn regions_outside_the_partition(regions: &[String]) -> Option<ValidationException> {
    let outside: Vec<&str> = regions
        .iter()
        .map(String::as_str)
        .filter(|region| !is_catalog_region(region))
        .collect();
    if outside.is_empty() {
        return None;
    }
    let rendered = rendered_region_list(&outside);
    let partition = endpoint_partition();
    Some(ValidationException {
        message: format!("Regions '{rendered}' are not supported in the {partition} partition"),
        reason: Some(VALIDATION_REASON_FIELD_VALIDATION_FAILED.to_string()),
        field_list: Some(vec![ValidationExceptionField {
            name: REGIONS_FIELD_NAME.to_string(),
            message: rendered,
        }]),
    })
}

/// The refusal of a single Region member naming something that is not a Region, or
/// `None` when it names one. The singular counterpart of
/// [`regions_outside_the_partition`], worded in the singular because one Region is
/// what the member carries.
pub fn region_outside_the_partition(region: &str) -> Option<ValidationException> {
    if is_catalog_region(region) {
        return None;
    }
    let partition = endpoint_partition();
    Some(ValidationException {
        message: format!("Region '{region}' is not supported in the {partition} partition"),
        reason: Some(VALIDATION_REASON_FIELD_VALIDATION_FAILED.to_string()),
        field_list: Some(vec![ValidationExceptionField {
            name: REGION_FIELD_NAME.to_string(),
            message: region.to_string(),
        }]),
    })
}

/// `Invalid nextToken`, the whole sentence a listing refuses a `nextToken` it did
/// not issue with.
///
/// ONE fixed sentence with nothing interpolated: the token a caller submitted is
/// not rendered back out, so a 4 KB token produces the same four words a garbled
/// short one does.
pub const INVALID_PAGE_TOKEN_MESSAGE: &str = "Invalid nextToken";

/// The refusal every paginated listing of this service answers a `nextToken` that
/// is shaped like a token but was not issued by this listing with — a token from
/// another process, a forged cursor, or one whose bytes were mangled in transit.
///
/// Spelled once, so the listings cannot drift apart, and asked BEFORE the resource
/// a listing is scoped to is resolved: whether the token is one this service issued
/// does not depend on which resource the request named, so a caller holding a stale
/// page token is told its token is stale rather than that the resource is gone.
///
/// It carries the message alone: this refusal is about the pagination the caller is
/// resuming rather than about a field of the request it could correct, so no
/// `reason` and no `fieldList` travel with it.
pub fn invalid_page_token() -> ValidationException {
    ValidationException {
        message: INVALID_PAGE_TOKEN_MESSAGE.to_string(),
        reason: None,
        field_list: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// RULE: the catalog is the shared one, sorted, so the lookup that reads it is
    /// a binary search and every entry of it is found.
    #[test]
    fn every_catalog_region_is_a_catalog_region() {
        let mut sorted = REGION_CATALOG.to_vec();
        sorted.sort_unstable();
        assert_eq!(
            sorted, REGION_CATALOG,
            "the catalog must stay sorted for the binary search that reads it"
        );
        for region in REGION_CATALOG {
            assert!(
                is_catalog_region(region),
                "case {region:?}: a catalog Region is a Region, got false"
            );
        }
    }

    /// RULE: the partition a refusal names is the one the emulator's own ARNs
    /// carry.
    #[test]
    fn the_partition_is_the_one_the_emulators_arns_carry() {
        let arn = ::engine::emulator_arn("notifications", "", "configuration/x");
        let stated = endpoint_partition();
        assert!(
            arn.starts_with(&format!("arn:{stated}:")),
            "the partition must be the one the minted arn {arn:?} carries, got {stated:?}"
        );
    }
}
