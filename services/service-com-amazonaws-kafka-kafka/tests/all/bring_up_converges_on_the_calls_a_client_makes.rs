// SPDX-License-Identifier: CC0-1.0

//! What it COSTS a client to walk this service's bring-up: create a cluster, create a
//! topic on it, then take both back down, reading each resource back the way a client
//! waiting on a lifecycle does.
//!
//! RULE under test: the instant this service owes a clock-owed transition is stored
//! AHEAD of the call that starts it — the announcing call answers the transient value
//! and the record carries it — and no further ahead than the round trip of the NEXT
//! call the client that made it takes, so that client reads the terminal value on the
//! next call it makes rather than paying a whole poll interval for it. A client waiting
//! on a lifecycle looks again at an AWS-sized cadence (seconds to tens of seconds), so a
//! transition still in flight at its first look again costs it one whole interval, and a
//! sequence that crosses several transitions in a row costs it one interval EACH until
//! the sequence converges on the wall-clock budget its session has left rather than on
//! the calls it makes.
//!
//! The rows span what the rule generalises over: WHICH transition of the sequence is in
//! flight (a cluster's activation, a topic's activation, a topic's removal, the
//! cluster's own removal) and WHICH kind of cluster is brought up (a `CreateCluster`
//! provisioned one, a `CreateClusterV2` provisioned one, a `CreateClusterV2` serverless
//! one), since the bound belongs to every transition of the sequence rather than to any
//! one of them.
//!
//! Nothing here sleeps for a span or asserts on elapsed time. Each bound is read off the
//! instant the service STORED, measured from after the announcing call answered, so a
//! slower host only leaves that instant closer; and each transient value is read while
//! the stored instant is HELD ahead, so the phase is reported however fast the host
//! runs.

use std::time::Duration;

use serde_json::json;

use service_com_amazonaws_kafka_kafka::state::{
    CLUSTER_ACTIVATION_DELAY, CLUSTER_DELETION_DELAY, TOPIC_ACTIVATION_DELAY, TOPIC_DELETION_DELAY,
};

use crate::kafka_harness::{
    assert_owed_inside_the_next_read, hold_until, pct, v2_provisioned_body, ClusterRequest,
    Emulator, Owed, Reply, HELD_WINDOW,
};

/// The Apache Kafka version and broker type the v2 provisioned row asks for: the pair a
/// client of a standard provisioned cluster submits.
const KAFKA_VERSION: &str = "3.9.x";
const INSTANCE_TYPE: &str = "kafka.m5.large";

/// The shortest cadence a client waiting on an AWS lifecycle looks again at. AWS's own
/// waiters poll a cluster lifecycle every few seconds to every few tens of seconds, so a
/// bring-up whose spans together stay under ONE such interval costs that client at most
/// one look again for the WHOLE sequence instead of one per transition.
const CLIENT_POLL_CADENCE: Duration = Duration::from_secs(5);

/// How one row stands its cluster up, and what the create answers with.
enum Kind {
    /// `CreateCluster`: `POST /v1/clusters`.
    V1Provisioned,
    /// `CreateClusterV2` with a `Provisioned` body.
    V2Provisioned,
    /// `CreateClusterV2` with a `Serverless` body, which provisions its own brokers.
    V2Serverless,
}

/// RULE: whichever call starts it, a cluster's activation is announced as `CREATING`,
/// the record carries that state while the stored instant is ahead, and the first read
/// taken once that instant is due reports `ACTIVE` — with the instant itself inside the
/// round trip of the client's next read.
#[tokio::test]
async fn every_cluster_kind_settles_on_the_next_read_a_client_takes() {
    let emulator = Emulator::new();
    for (case, name, kind) in [
        (
            "a provisioned cluster created by CreateCluster",
            "converge-v1-provisioned",
            Kind::V1Provisioned,
        ),
        (
            "a provisioned cluster created by CreateClusterV2",
            "converge-v2-provisioned",
            Kind::V2Provisioned,
        ),
        (
            "a serverless cluster created by CreateClusterV2",
            "converge-v2-serverless",
            Kind::V2Serverless,
        ),
    ] {
        let created = match kind {
            Kind::V1Provisioned => emulator.create(&ClusterRequest::named(name)).await,
            Kind::V2Provisioned => {
                emulator
                    .create_cluster_v2(v2_provisioned_body(name, KAFKA_VERSION, INSTANCE_TYPE))
                    .await
            }
            Kind::V2Serverless => {
                emulator
                    .create_cluster_v2(json!({
                        "clusterName": name,
                        "serverless": {
                            "vpcConfigs": [{ "subnetIds": ["subnet-0a1b2c3d", "subnet-0a1b2c3e"] }],
                            "clientAuthentication": { "sasl": { "iam": { "enabled": true } } },
                        },
                    }))
                    .await
            }
        };
        assert_eq!(
            created.status, 200,
            "case {case:?}: expected the create to be accepted, got {} {}",
            created.status, created.body
        );
        assert_eq!(
            created.at("/state").as_str(),
            Some("CREATING"),
            "case {case:?}: expected the create to answer the state it starts the cluster in, got \
             {}",
            created.body
        );
        let arn = created
            .at("/clusterArn")
            .as_str()
            .unwrap_or_else(|| panic!("case {case:?}: the create returned no clusterArn"))
            .to_string();

        // The bound: the activation is owed inside the round trip of the client's next
        // read, so that read is the one that finds the cluster up.
        assert_owed_inside_the_next_read(&emulator, Owed::ClusterActivation(&arn), case);

        // The phase is still a phase: held ahead, the record reports it.
        hold_until(&emulator, Owed::ClusterActivation(&arn), HELD_WINDOW);
        assert_eq!(
            reported_state(&emulator, &arn).await,
            "CREATING",
            "case {case:?}: a cluster whose activation is still ahead must report CREATING"
        );

        // And once it is due, the FIRST read reports the terminal value.
        hold_until(&emulator, Owed::ClusterActivation(&arn), Duration::ZERO);
        assert_eq!(
            reported_state(&emulator, &arn).await,
            "ACTIVE",
            "case {case:?}: the first read taken once the activation is due must report ACTIVE"
        );
    }
}

/// RULE: the same bound for the three transitions the rest of the sequence crosses — a
/// topic's activation, the topic's removal and the cluster's own removal — each
/// announced as its transient value and terminal on the next read the client takes.
#[tokio::test]
async fn the_rest_of_the_sequence_settles_on_the_next_read_a_client_takes() {
    let case = "a topic created and taken down on a provisioned cluster";
    let topic = "orders";
    let emulator = Emulator::new();
    let arn = emulator
        .create_ok(&ClusterRequest::named("converge-sequence"))
        .await;
    hold_until(&emulator, Owed::ClusterActivation(&arn), Duration::ZERO);
    assert_eq!(
        reported_state(&emulator, &arn).await,
        "ACTIVE",
        "case {case:?}: the cluster must be ACTIVE before its topics are created"
    );

    // A topic's activation.
    let created = emulator
        .call(
            "POST",
            &format!("/v1/clusters/{}/topics", pct(&arn)),
            Some(json!({
                "topicName": topic,
                "partitionCount": 1,
                "replicationFactor": 1,
            })),
        )
        .await;
    assert_eq!(
        (created.status, created.at("/status").as_str()),
        (200, Some("CREATING")),
        "case {case:?}: expected CreateTopic to answer the status it starts the topic in, got {} \
         {}",
        created.status,
        created.body
    );
    assert_owed_inside_the_next_read(
        &emulator,
        Owed::TopicActivation(&arn, topic),
        "a topic's activation",
    );
    hold_until(&emulator, Owed::TopicActivation(&arn, topic), HELD_WINDOW);
    assert_eq!(
        reported_topic_status(&emulator, &arn, topic).await,
        "CREATING",
        "case {case:?}: a topic whose activation is still ahead must report CREATING"
    );
    hold_until(&emulator, Owed::TopicActivation(&arn, topic), Duration::ZERO);
    assert_eq!(
        reported_topic_status(&emulator, &arn, topic).await,
        "ACTIVE",
        "case {case:?}: the first read taken once the activation is due must report ACTIVE"
    );

    // The topic's removal.
    let deleted = emulator
        .call(
            "DELETE",
            &format!("/v1/clusters/{}/topics/{}", pct(&arn), pct(topic)),
            None,
        )
        .await;
    assert_eq!(
        deleted.status, 200,
        "case {case:?}: expected DeleteTopic to be accepted, got {} {}",
        deleted.status, deleted.body
    );
    assert_owed_inside_the_next_read(
        &emulator,
        Owed::TopicRemoval(&arn, topic),
        "a topic's removal",
    );
    hold_until(&emulator, Owed::TopicRemoval(&arn, topic), HELD_WINDOW);
    assert_eq!(
        reported_topic_status(&emulator, &arn, topic).await,
        "DELETING",
        "case {case:?}: a topic whose removal is still ahead must report DELETING"
    );
    hold_until(&emulator, Owed::TopicRemoval(&arn, topic), Duration::ZERO);
    let gone = read_topic(&emulator, &arn, topic).await;
    assert_eq!(
        (gone.status, gone.error_code()),
        (404, "NotFoundException"),
        "case {case:?}: the first read taken once the removal is due must answer not-found, got \
         {} {}",
        gone.status,
        gone.body
    );

    // And the cluster's own removal.
    let deleted = emulator
        .call("DELETE", &format!("/v1/clusters/{}", pct(&arn)), None)
        .await;
    assert_eq!(
        (deleted.status, deleted.at("/state").as_str()),
        (200, Some("DELETING")),
        "case {case:?}: expected DeleteCluster to answer the state it leaves the cluster in, got \
         {} {}",
        deleted.status,
        deleted.body
    );
    assert_owed_inside_the_next_read(
        &emulator,
        Owed::ClusterRemoval(&arn),
        "a cluster's removal",
    );
    hold_until(&emulator, Owed::ClusterRemoval(&arn), HELD_WINDOW);
    assert_eq!(
        reported_state(&emulator, &arn).await,
        "DELETING",
        "case {case:?}: a cluster whose removal is still ahead must report DELETING"
    );
    hold_until(&emulator, Owed::ClusterRemoval(&arn), Duration::ZERO);
    let gone = emulator.describe_v2(&arn).await;
    assert_eq!(
        (gone.status, gone.error_code()),
        (404, "NotFoundException"),
        "case {case:?}: the first read taken once the removal is due must answer not-found, got \
         {} {}",
        gone.status,
        gone.body
    );
}

/// RULE: the spans the WHOLE bring-up crosses cost a client that polls at an AWS-sized
/// cadence at most one look again between them — not one per transition.
#[test]
fn the_spans_one_bring_up_crosses_fit_inside_one_poll_of_a_waiting_client() {
    let crossed = [
        ("a cluster's activation", CLUSTER_ACTIVATION_DELAY),
        ("a topic's activation", TOPIC_ACTIVATION_DELAY),
        ("a topic's removal", TOPIC_DELETION_DELAY),
        ("a cluster's removal", CLUSTER_DELETION_DELAY),
    ];
    let total: Duration = crossed.iter().map(|(_, span)| *span).sum();
    assert!(
        total <= CLIENT_POLL_CADENCE,
        "case {:?}: expected the spans one bring-up crosses to total at most \
         {CLIENT_POLL_CADENCE:?}, so a client polling at an AWS-sized cadence pays one look \
         again for the whole sequence rather than one per transition, got {total:?} over \
         {crossed:?}",
        "the whole bring-up"
    );
}

/// The state `DescribeClusterV2` reports for `arn` — the reader that serves both cluster
/// kinds.
async fn reported_state(emulator: &Emulator, arn: &str) -> String {
    emulator
        .describe_v2(arn)
        .await
        .at("/clusterInfo/state")
        .as_str()
        .unwrap_or_default()
        .to_string()
}

/// `DescribeTopic` for one topic of `cluster`.
async fn read_topic(emulator: &Emulator, cluster: &str, topic: &str) -> Reply {
    emulator
        .call(
            "GET",
            &format!("/v1/clusters/{}/topics/{}", pct(cluster), pct(topic)),
            None,
        )
        .await
}

/// The status `DescribeTopic` reports for one topic of `cluster`.
async fn reported_topic_status(emulator: &Emulator, cluster: &str, topic: &str) -> String {
    read_topic(emulator, cluster, topic)
        .await
        .at("/status")
        .as_str()
        .unwrap_or_default()
        .to_string()
}
