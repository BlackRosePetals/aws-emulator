// SPDX-License-Identifier: CC0-1.0

//! WHAT a client reads off the wire for a Memcached cache cluster placed in the account's VPC, and
//! whether the resolver of that VPC answers it.
//!
//! RULE: every endpoint such a cluster PUBLISHES is a DNS hostname the cluster's own VPC resolves —
//! `Endpoint$Address` is "the DNS hostname of the cache node", and `Endpoint` itself is "the
//! information required for client programs to connect to a cache node" — and the LABELS of that
//! hostname say which endpoint of the cluster it is: the cluster's own `CacheClusterId` is the
//! first label, a label the service generated for that cluster the second, and the third is
//! [`CONFIGURATION_LABEL`] for the configuration endpoint ("the configuration endpoint will always
//! have `.cfg` in it. Example: `mem-3.9dvc4r.cfg.usw2.cache.amazonaws.com:11211`",
//! `CacheCluster$ConfigurationEndpoint`) or that node's own `CacheNodeId` for a node
//! (`mem-3.9dvc4r.0001.usw2.cache.amazonaws.com`). Each published node name answers inside that VPC
//! with exactly ONE address and no two nodes answer the same one; the configuration endpoint's name
//! answers the addresses of the cluster's own nodes and of no others; and a name under the
//! cluster's zone naming a node it does not hold does not exist there — which is what a client
//! reads once a node it named has been taken away.
//!
//! The assertions are made on the value the CONTROL PLANE PUBLISHED, read off
//! `DescribeCacheClusters`' own answer, because that is the value a client parses, hands to its
//! resolver and then dials: a sibling suite ([`crate::memcached_endpoint_name_shape`]) states the
//! same form over the name this service composes, and this one states it over what a client is
//! actually given. An address literal carries none of those labels at all, so a client that keys
//! its behaviour off the `.cfg` form — the AWS ElastiCache Cluster Client does — cannot discover
//! the cluster from one.
//!
//! The rows span what the rule generalises over: how many nodes the cluster holds, so the node id
//! moves through `0001`, `0002`, `0003`; the form of the cluster's own id, with and without the
//! separators an id may carry; and the port its endpoints carry, named and left to the engine's
//! default.
//!
//! Every assertion goes over a wire or through a register another crate reads: the control-plane
//! reads are `awsQuery` requests through the production router, and the in-VPC answers come out of
//! the register the DNS of a VPC resolves a resource name through
//! (`service_common::vpc_resource_names`). Nothing sleeps for a span: a cluster is waited for by
//! LOOKING AGAIN at what it reports.

use std::collections::{BTreeMap, BTreeSet};
use std::net::{IpAddr, Ipv4Addr};
use std::time::Duration;

use service_com_amazonaws_elasticache_amazonelasticachev9::state;
use service_common::vpc_resource_names::{InVpcNameAnswer, VpcResourceNameRegister};

use crate::cache_cluster_lifecycle::{account_subnet_ids, subnet_group_params};
use crate::harness::{
    every_pending_change_due_in, params, poll_until, Emulator, Reply, REGION, TEST_NODE_TYPE,
};

/// The cache subnet group the clusters of this suite sit in, which is what places them in the
/// account's VPC.
const SUBNET_GROUP: &str = "published-label-subnets";

/// The engine whose cluster is reached at a CONFIGURATION endpoint at all: the Memcached
/// configuration endpoint is the one the model documents that name for.
const MEMCACHED: &str = "memcached";

/// The label a configuration endpoint's hostname carries where a node's carries its own id:
/// `CacheCluster$ConfigurationEndpoint` — "the configuration endpoint will always have `.cfg` in
/// it. Example: `mem-3.9dvc4r.cfg.usw2.cache.amazonaws.com:11211`".
const CONFIGURATION_LABEL: &str = "cfg";

/// WHICH label of a cluster's hostname says which endpoint of the cluster it is: the third, after
/// the cluster's own id and the label the service generated for it (the example above, and
/// `mem-3.9dvc4r.0001.usw2.cache.amazonaws.com` for a node).
const ENDPOINT_LABEL: usize = 2;

/// A `CacheNodeId` no cluster of this suite holds — "a 4-digit numeric identifier", per
/// `CacheNode$CacheNodeId` — which is what makes a name carrying it a name that does not exist.
const ABSENT_NODE_ID: &str = "9999";

/// One row: the cluster to stand up, how many nodes it holds and the port its endpoints carry.
struct Row {
    case: &'static str,
    /// The `CacheClusterId` it is created with, already a DNS label so the first label of its
    /// hostnames reads back as the id.
    id: &'static str,
    nodes: usize,
    /// The `Port` the create names, and `None` to leave it to the engine's own default — which
    /// is the port a Memcached cluster's endpoints then carry.
    port: Option<&'static str>,
}

const ROWS: &[Row] = &[
    Row {
        case: "two nodes and an id carrying separators",
        id: "pub-label-two",
        nodes: 2,
        port: Some("11211"),
    },
    Row {
        case: "three nodes on a port of the request's own",
        id: "publabelthree",
        nodes: 3,
        port: Some("11222"),
    },
    Row {
        case: "a single node on the engine's default port",
        id: "pub-label-one",
        nodes: 1,
        port: None,
    },
];

/// What one node of a cluster reports, as this suite reads it off the control plane's answer.
#[derive(Debug, Clone)]
struct Node {
    cache_node_id: String,
    /// `CacheNode$Endpoint$Address` — the value a client is handed for this node.
    published: String,
    /// `CacheNode$Endpoint$Port`.
    port: String,
}

/// The nodes `DescribeCacheClusters(ShowCacheNodeInfo=true)` reports, in the order it reports
/// them.
fn nodes_of(case: &str, reply: &Reply) -> Vec<Node> {
    let ids = reply.all("CacheNode/CacheNodeId");
    let addresses = reply.all("CacheNode/Endpoint/Address");
    let ports = reply.all("CacheNode/Endpoint/Port");
    for (what, column) in [
        ("Endpoint/Address", addresses.len()),
        ("Endpoint/Port", ports.len()),
    ] {
        assert_eq!(
            column,
            ids.len(),
            "case {case:?}: every node must report {what}, got {} for {ids:?} in {}",
            column,
            reply.body
        );
    }
    (0..ids.len())
        .map(|index| Node {
            cache_node_id: ids[index].to_string(),
            published: addresses[index].to_string(),
            port: ports[index].to_string(),
        })
        .collect()
}

/// Stand up the cache subnet group the clusters of this suite sit in, and answer the VPC it is in.
async fn placement(emulator: &Emulator) -> String {
    let reported = emulator.account_subnets().await;
    let vpc = reported
        .first()
        .map(|subnet| subnet.vpc.clone())
        .expect("the account must have a subnet to place a cache in");
    let subnets = account_subnet_ids(emulator).await;
    let created = emulator
        .call(
            "CreateCacheSubnetGroup",
            &subnet_group_params(
                SUBNET_GROUP,
                "the subnets the caches of this suite sit in",
                &subnets[..2],
            ),
        )
        .await;
    assert_eq!(
        created.status, 200,
        "setup: CreateCacheSubnetGroup must answer 200, got {} {}",
        created.status, created.body
    );
    vpc
}

/// Create the cluster of `row`, make the transition the clock owes it due, and read it back with
/// its node detail until it reports itself available — the moment a client takes its endpoints.
async fn available_cluster(emulator: &Emulator, row: &Row) -> Reply {
    let nodes = row.nodes.to_string();
    let mut request = params(&[
        ("CacheClusterId", row.id),
        ("CacheNodeType", TEST_NODE_TYPE),
        ("Engine", MEMCACHED),
        ("NumCacheNodes", nodes.as_str()),
        ("CacheSubnetGroupName", SUBNET_GROUP),
    ]);
    if row.nodes > 1 {
        request.extend(params(&[("AZMode", "cross-az")]));
    }
    if let Some(port) = row.port {
        request.extend(params(&[("Port", port)]));
    }
    let created = emulator.call("CreateCacheCluster", &request).await;
    assert_eq!(
        created.status, 200,
        "case {:?}: CreateCacheCluster must answer 200, got {} {}",
        row.case, created.status, created.body
    );
    every_pending_change_due_in(emulator, Duration::ZERO);
    poll_reported(
        emulator,
        row,
        "settling at available with every node reported",
        |reply| {
            reply.text("CacheCluster/CacheClusterStatus") == Some(state::STATUS_AVAILABLE)
                && reply.all("CacheNode/CacheNodeId").len() == row.nodes
        },
    )
    .await
}

/// Read the cluster of `row` back, with its node detail, until `holds` is satisfied: the one place
/// this suite waits for a change the clock owes, which it reaches by LOOKING AGAIN rather than by
/// waiting a fixed time.
async fn poll_reported(
    emulator: &Emulator,
    row: &Row,
    description: &str,
    holds: impl Fn(&Reply) -> bool,
) -> Reply {
    poll_until(
        emulator,
        REGION,
        row.case,
        &format!("the cache cluster {} {description}", row.id),
        "DescribeCacheClusters",
        &params(&[("CacheClusterId", row.id), ("ShowCacheNodeInfo", "true")]),
        holds,
    )
    .await
}

/// The labels of the hostname `host`, which is what a client that parses an endpoint reads.
fn labels(host: &str) -> Vec<&str> {
    host.split('.').collect()
}

/// `labels` with the label that says WHICH endpoint it is replaced by `endpoint`, as the one
/// hostname a cluster's endpoints are all spelled from.
fn host_of(parts: &[&str], endpoint: &str) -> String {
    parts
        .iter()
        .enumerate()
        .map(|(index, label)| match index {
            ENDPOINT_LABEL => endpoint,
            _ => label,
        })
        .collect::<Vec<&str>>()
        .join(".")
}

/// What the DNS of the VPC `vpc_id` answers for `name`, out of the register the resolvers of this
/// emulator read a resource name through.
fn answered(emulator: &Emulator, vpc_id: &str, name: &str) -> Option<InVpcNameAnswer> {
    VpcResourceNameRegister::of(&**emulator.engine())
        .expect("the engine vends the register of in-VPC resource names")
        .answer(vpc_id, name)
}

/// The addresses `name` answers with inside `vpc_id`.
fn resolved(emulator: &Emulator, case: &str, vpc_id: &str, name: &str) -> Vec<Ipv4Addr> {
    match answered(emulator, vpc_id, name) {
        Some(InVpcNameAnswer::Addresses(addresses)) => addresses,
        other => panic!(
            "case {case:?}: the VPC's resolver must answer {name} with the address(es) of the \
             node(s) it names, got {other:?}"
        ),
    }
}

/// Assert that `published` is a NAME a client inside the cluster's VPC can resolve rather than an
/// address literal, and that it names the interface this emulator's listeners are bound on — the
/// one host a client of this emulator reaches a cache at.
fn assert_published_name(case: &str, what: &str, published: &str) {
    assert!(
        published.parse::<IpAddr>().is_err(),
        "case {case:?}: {what} must be published as a DNS hostname, got the address {published:?}"
    );
    assert!(
        ::service_common::data_plane_addressing::names_the_loopback_interface(published),
        "case {case:?}: {what} must be a name under the zone this emulator announces its own \
         names in, got {published:?}"
    );
}

#[tokio::test]
async fn a_published_memcached_endpoint_names_the_cluster_the_cfg_label_and_each_node() {
    let emulator = Emulator::new();
    let vpc = placement(&emulator).await;
    // Every address a node of this suite's clusters answers at, so no two of them share one.
    let mut across: BTreeMap<Ipv4Addr, String> = BTreeMap::new();

    for row in ROWS {
        let described = available_cluster(&emulator, row).await;
        let configuration = described
            .text("CacheCluster/ConfigurationEndpoint/Address")
            .unwrap_or_else(|| {
                panic!(
                    "case {:?}: the cluster must publish a configuration endpoint, got {}",
                    row.case, described.body
                )
            })
            .to_string();
        assert_published_name(row.case, "the configuration endpoint", &configuration);
        let parts = labels(&configuration);
        assert!(
            parts.len() > ENDPOINT_LABEL + 1,
            "case {:?}: the configuration endpoint must carry the cluster's id, the generated \
             label, {CONFIGURATION_LABEL:?} and the zone its names sit under, got \
             {configuration:?}",
            row.case
        );
        assert_eq!(
            parts[0], row.id,
            "case {:?}: the cluster's own id is the first label of {configuration:?}",
            row.case
        );
        assert_eq!(
            parts[ENDPOINT_LABEL], CONFIGURATION_LABEL,
            "case {:?}: {CONFIGURATION_LABEL:?} is the label a configuration endpoint carries, \
             got {configuration:?}",
            row.case
        );
        let port = described.text("CacheCluster/ConfigurationEndpoint/Port");
        if let Some(asked) = row.port {
            assert_eq!(
                port,
                Some(asked),
                "case {:?}: the configuration endpoint must carry the port the request named, \
                 got {}",
                row.case,
                described.body
            );
        }

        let nodes = nodes_of(row.case, &described);
        assert_eq!(
            nodes.len(),
            row.nodes,
            "case {:?}: the cluster must report {} node(s), got {nodes:?}",
            row.case,
            row.nodes
        );
        // Every address the cluster's own nodes answer at, which is what its configuration
        // endpoint has to answer with and nothing else.
        let mut held: BTreeSet<Ipv4Addr> = BTreeSet::new();
        for node in &nodes {
            let what = format!("the endpoint of node {}", node.cache_node_id);
            assert_published_name(row.case, &what, &node.published);
            assert_eq!(
                Some(node.port.as_str()),
                port,
                "case {:?}: {what} must carry the port the cluster's endpoints do, got {:?}",
                row.case,
                node.port
            );
            assert_eq!(
                node.published,
                host_of(&parts, &node.cache_node_id),
                "case {:?}: {what} must be the cluster's hostname with this node's id where the \
                 configuration endpoint carries {CONFIGURATION_LABEL:?}",
                row.case
            );

            // And the published name answers, inside the cluster's VPC, with exactly one address
            // that leads to this node alone.
            let answers = resolved(&emulator, row.case, &vpc, &node.published);
            assert_eq!(
                answers.len(),
                1,
                "case {:?}: {} must answer with exactly one address, got {answers:?}",
                row.case,
                node.published
            );
            if let Some(other) = across.insert(answers[0], node.published.clone()) {
                panic!(
                    "case {:?}: {} answers for {} and for {other}",
                    row.case, answers[0], node.published
                );
            }
            held.insert(answers[0]);
        }

        // The configuration endpoint answers with the addresses of this cluster's own nodes.
        let answers: BTreeSet<Ipv4Addr> = resolved(&emulator, row.case, &vpc, &configuration)
            .into_iter()
            .collect();
        assert_eq!(
            answers, held,
            "case {:?}: {configuration} must answer with the addresses of this cluster's nodes",
            row.case
        );

        // A name under the cluster's own zone naming a node it does not hold does not exist.
        let absent = host_of(&parts, ABSENT_NODE_ID);
        assert_eq!(
            answered(&emulator, &vpc, &absent),
            Some(InVpcNameAnswer::Nonexistent),
            "case {:?}: {absent} names no node of this cluster",
            row.case
        );
    }
}

#[tokio::test]
async fn a_removed_nodes_published_name_stops_resolving_and_the_retained_one_keeps_answering() {
    let emulator = Emulator::new();
    let vpc = placement(&emulator).await;
    // The row holding the most nodes, so a node can be taken away and more than one kept.
    let row = ROWS
        .iter()
        .max_by_key(|row| row.nodes)
        .expect("this suite holds a row");
    let described = available_cluster(&emulator, row).await;
    let nodes = nodes_of(row.case, &described);
    assert!(
        nodes.len() > 1,
        "setup: the cluster must hold several nodes, got {nodes:?}"
    );
    let removed = nodes.last().expect("the cluster holds a last node").clone();
    let kept: Vec<Node> = nodes[..nodes.len() - 1].to_vec();
    let kept_addresses: BTreeSet<Ipv4Addr> = kept
        .iter()
        .flat_map(|node| resolved(&emulator, row.case, &vpc, &node.published))
        .collect();

    let remaining = (row.nodes - 1).to_string();
    let modified = emulator
        .call(
            "ModifyCacheCluster",
            &params(&[
                ("CacheClusterId", row.id),
                ("NumCacheNodes", remaining.as_str()),
                ("CacheNodeIdsToRemove.CacheNodeId.1", &removed.cache_node_id),
                ("ApplyImmediately", "true"),
            ]),
        )
        .await;
    assert_eq!(
        modified.status, 200,
        "case {:?}: ModifyCacheCluster must answer 200, got {} {}",
        row.case, modified.status, modified.body
    );
    every_pending_change_due_in(&emulator, Duration::ZERO);
    let after = poll_reported(&emulator, row, "settling with the removed node gone", |reply| {
        reply.text("CacheCluster/CacheClusterStatus") == Some(state::STATUS_AVAILABLE)
            && reply.all("CacheNode/CacheNodeId").len() == row.nodes - 1
    })
    .await;
    assert!(
        !after
            .all("CacheNode/CacheNodeId")
            .contains(&removed.cache_node_id.as_str()),
        "case {:?}: the removed node must be gone from the cluster, got {}",
        row.case,
        after.body
    );

    // The removed node's published name does not exist inside the VPC any longer, while every
    // retained node's keeps answering its own address and the configuration endpoint answers the
    // retained nodes' addresses and no others.
    assert_eq!(
        answered(&emulator, &vpc, &removed.published),
        Some(InVpcNameAnswer::Nonexistent),
        "case {:?}: the removed node's name {} must stop resolving",
        row.case,
        removed.published
    );
    for node in &kept {
        let answers = resolved(&emulator, row.case, &vpc, &node.published);
        assert_eq!(
            answers.len(),
            1,
            "case {:?}: the retained node {} must keep answering one address, got {answers:?}",
            row.case,
            node.cache_node_id
        );
        assert!(
            kept_addresses.contains(&answers[0]),
            "case {:?}: the retained node {} must keep the address it answered before the \
             removal, got {}",
            row.case,
            node.cache_node_id,
            answers[0]
        );
    }
    let configuration = after
        .text("CacheCluster/ConfigurationEndpoint/Address")
        .unwrap_or_else(|| {
            panic!(
                "case {:?}: the shrunk cluster must still publish a configuration endpoint, got {}",
                row.case, after.body
            )
        });
    assert_eq!(
        resolved(&emulator, row.case, &vpc, configuration)
            .into_iter()
            .collect::<BTreeSet<Ipv4Addr>>(),
        kept_addresses,
        "case {:?}: {configuration} must answer the retained nodes' addresses",
        row.case
    );
}
