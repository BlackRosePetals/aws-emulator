// SPDX-License-Identifier: CC0-1.0

//! WHAT decides whether a gateway listing serves a `status` filter or refuses it: how many of the
//! filter's entries name a status the listed resource can be in.
//!
//! The rule under test, for the listings of this surface whose `status` filter is a list of that
//! listing's own status enum (`smithy_query(query="operation",operation="ListGateways,\
//! ListGatewayRoutes,ListGatewayClusterAssociations")`):
//!
//! > **A `status` filter names the SET of statuses to report; an entry naming no status the
//! > listed resource is ever in selects none of them, so the listing serves every filter that
//! > names at least ONE status that resource can be in — HTTP 200 with its page member present,
//! > empty where the statuses it read select nothing — and refuses only a filter in which no
//! > entry names one, with `ClientException` (HTTP 400) and `Invalid status filter value: <the
//! > first entry it could not read as one>`.**
//!
//! The rows differ along what the rule generalises over: WHICH listing is filtered, HOW MANY of
//! the filter's entries the listing can read (none, one, several, every one of them), how many it
//! cannot, WHERE those sit, and how the filter's length compares with the maximum its own modelled
//! list admits (`GatewayStatusList` `@length max 5`, `GatewayRouteStatusList` 7,
//! `GatewayClusterAssociationStatusList` 3, each `@uniqueItems`) — below it, at it and past it.
//! The sibling suites span the other halves of the same rule: [`crate::list_status_filter_sets`]
//! that the filter names a SET, [`crate::gateway_status_filter_foreign_enum_tokens`] WHICH tokens
//! each listing's own enum publishes, [`crate::gateway_status_filter_entry_positions`] that the
//! position of an entry outside the enum does not decide the answer, and
//! [`crate::gateway_status_filter_precedes_the_store`] WHEN the judgement happens.
//!
//! Every case goes through the shared wire harness in [`crate::ecs_wire`], the same front door a
//! client uses, so nothing reaches into the state struct.

use crate::ecs_wire::refusal;
use crate::list_status_filter_sets::{
    filter, gateway_environment, selected, ASSOCIATION_STATUSES, GATEWAY_ROUTE_STATUSES,
    GATEWAY_STATUSES,
};

/// The modelled error this surface answers a `status` filter it can read no status of with
/// (`smithy_query(query="operation",operation="ListGatewayClusterAssociations")`:
/// `ClientException`, `errorKind` client, `httpError` 400).
const CLIENT_EXCEPTION: &str = "ClientException";

/// One listing of this surface: the operation, the member its page is reported under, the
/// statuses its own enum publishes, the status the one resource the environment holds for it is
/// in, and how many resources it holds in that status (no gateway route is created, so the route
/// listing reports none whatever the filter says — its rows pin that the filter is SERVED).
struct Listing {
    operation: &'static str,
    member: &'static str,
    published: &'static [&'static str],
    held: &'static str,
    held_count: usize,
}

const LISTINGS: [Listing; 3] = [
    Listing {
        operation: "ListGateways",
        member: "gateways",
        published: &GATEWAY_STATUSES,
        held: "ACTIVE",
        held_count: 1,
    },
    Listing {
        operation: "ListGatewayRoutes",
        member: "gatewayRoutes",
        published: &GATEWAY_ROUTE_STATUSES,
        held: "ACTIVE",
        held_count: 0,
    },
    Listing {
        operation: "ListGatewayClusterAssociations",
        member: "gatewayClusterAssociations",
        published: &ASSOCIATION_STATUSES,
        held: "ACTIVE",
        held_count: 1,
    },
];

/// Entries no gateway listing's enum publishes, each a different way of naming no status of the
/// resource: a value that is no status of this API at all, a published status spelled in the
/// wrong case, and a truncation of one.
const UNREADABLE: [&str; 3] = ["RETIRED", "active", "ACTIV"];

#[tokio::test]
async fn one_readable_entry_is_enough_for_a_gateway_listing_to_serve_its_status_filter() {
    let case = "filters carrying entries the listing cannot read";
    let router = gateway_environment(case).await;

    for listing in &LISTINGS {
        let held = listing.held;
        // A published status the resource is NOT in: a readable entry that selects nothing, so a
        // served row with it proves the page was filtered by what the listing read rather than
        // simply unfiltered.
        let unheld = listing
            .published
            .iter()
            .copied()
            .find(|status| *status != held)
            .expect("every one of these enums publishes more than one status");
        // Every published status with one entry the listing cannot read behind them: one entry
        // past the maximum its own modelled list admits.
        let past_the_ceiling: Vec<&str> = listing
            .published
            .iter()
            .copied()
            .chain([UNREADABLE[0]])
            .collect();

        // (the shape, the filter, how many resources it selects)
        let served: [(&str, Vec<&str>, usize); 6] = [
            (
                "one readable entry, one it cannot read",
                vec![held, UNREADABLE[0]],
                listing.held_count,
            ),
            (
                "one readable entry behind three it cannot read",
                vec![UNREADABLE[0], UNREADABLE[1], UNREADABLE[2], held],
                listing.held_count,
            ),
            (
                "one readable entry the resource is not in, beside two it cannot read",
                vec![UNREADABLE[1], unheld, UNREADABLE[2]],
                0,
            ),
            (
                "two readable entries around one it cannot read",
                vec![held, UNREADABLE[2], unheld],
                listing.held_count,
            ),
            (
                "every published status with one it cannot read, past the modelled maximum",
                past_the_ceiling,
                listing.held_count,
            ),
            (
                "every published status twice over with two it cannot read",
                listing
                    .published
                    .iter()
                    .copied()
                    .chain(listing.published.iter().copied())
                    .chain([UNREADABLE[0], UNREADABLE[1]])
                    .collect(),
                listing.held_count,
            ),
        ];

        for (shape, statuses, expected) in served {
            let row = format!("{}: {shape}", listing.operation);
            assert_eq!(
                selected(
                    &router,
                    listing.operation,
                    listing.member,
                    filter(&statuses),
                    &row,
                )
                .await,
                expected,
                "case {row:?}: expected the filter {statuses:?} to be served and to select \
                 {expected} resource(s)"
            );
        }

        // And a filter the listing can read NO status of leaves it nothing to filter by, however
        // many entries carry those values and wherever in the filter they sit: it is refused,
        // naming the first entry the listing could not read.
        let siblings_own: Vec<&str> = GATEWAY_STATUSES
            .iter()
            .chain(GATEWAY_ROUTE_STATUSES.iter())
            .chain(ASSOCIATION_STATUSES.iter())
            .copied()
            .filter(|status| !listing.published.contains(status))
            .collect();
        let first_sibling = *siblings_own
            .first()
            .expect("every gateway listing's enum leaves a sibling status out");
        let refused: [(&str, Vec<&str>, &str); 3] = [
            ("one entry it cannot read", vec![UNREADABLE[0]], UNREADABLE[0]),
            (
                "three entries it cannot read",
                vec![UNREADABLE[1], UNREADABLE[0], UNREADABLE[2]],
                UNREADABLE[1],
            ),
            (
                "every status of the SIBLING listings its own enum does not publish",
                siblings_own,
                first_sibling,
            ),
        ];

        for (shape, statuses, named) in refused {
            let row = format!("{}: {shape}", listing.operation);
            let (code, message) = refusal(&router, listing.operation, filter(&statuses), &row).await;
            assert_eq!(
                (code.as_str(), message.as_str()),
                (
                    CLIENT_EXCEPTION,
                    format!("Invalid status filter value: {named}").as_str()
                ),
                "case {row:?}: expected the filter {statuses:?} to be refused naming {named:?}, \
                 got {code} with {message:?}"
            );
        }
    }
}
