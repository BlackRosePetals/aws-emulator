// SPDX-License-Identifier: CC0-1.0

//! The documented bring-up of a graph DB cluster and its WRITER, driven ONCE against the
//! emulator a customer STARTS: the built binary on its own TLS port, each call signed and
//! addressed the way that service's own SDK client sends it.
//!
//! RULE: an accepted create of a DB instance is answered in the TRANSIENT status its own
//! response carries (`DBInstance$DBInstanceStatus`, "Specifies the current state of this
//! database"), and the service's own clock then takes it to the terminal `available` — no call
//! of the caller's performs the promotion, a REPORT is what materialises it, and a client that
//! polls nothing but `DescribeDBInstances` sees it inside its first few reads, with the cluster
//! it joins reaching that status on the same clock and still publishing the address its create
//! allocated.
//!
//! The axis THIS leg exists for, and the only one it drives: the emulator a customer starts.
//! Two things about this flow exist only there — the front door is resolved from the request's
//! own SigV4 credential scope, which only a process that VERIFIES that signature resolves the
//! way a client's does (an AWS SDK Neptune client signs the shared `rds` name, because this
//! engine's model gives it no other), and the network the cluster is placed in belongs to a
//! second service, Amazon EC2. So the suite performs the recorded bring-up once — a VPC, two
//! zonal subnets, a security group admitting the graph port, a DB subnet group over those
//! subnets, the cluster, its writer — and makes the one convergence assertion.
//!
//! Everything else about this rule is pinned where the handler that owns the lifecycle lives,
//! over a table spanning the engines, the classes, the member counts, the orders the creates
//! arrive in and what the convergence costs the client:
//! `services/service-com-amazonaws-rds-amazonrdsv19/tests/all/`
//! `available_within_a_clients_first_reads.rs`. This crate's ONE integration-test target links
//! every service crate, so no ROW of that table is re-driven here — one flow, one convergence
//! assertion. The poll harness below (a client cadence, a read count, a give-up count, the loop
//! over them) is deliberately the same SHAPE as that suite's, because it is the same rule being
//! waited on; test code cannot be shared across crates, so the two are two copies of that shape
//! and a change to what a client may spend has to be made in both.
//!
//! What a graph cluster PUBLISHES as its address, and the exact host and port that is, is a rule
//! of its own, pinned by [`crate::neptune_cluster_endpoint_serves_the_graph_api`]; this leg only
//! asserts that an available cluster still publishes a well-formed one.
//!
//! Nothing here asserts how fast the host runs. The quantity under test is a COUNT of reads at
//! a provisioning client's own cadence; the wait is a poll loop that looks again until the
//! status holds, and the give-up count is generously above the count asserted.
//!
//! Sources: `smithy_query(query="doc", shape="DBInstance", member="DBInstanceStatus")` and
//! `smithy_query(query="operation", operation="CreateDBInstance,DescribeDBInstances")` on
//! `services/service-com-amazonaws-neptune-amazonrdsv19/smithy-model/`
//! `com-amazonaws-neptune-amazonrdsv19.json`.

use std::time::Duration;

use crate::query_wire::{element, form_encode, opt_element};
use crate::started_emulator::Started;

/// The case every assertion below names, since this leg drives one flow.
const CASE: &str = "the recorded graph bring-up on the started binary";

/// The Region the whole estate below lives in, and the scope every call is signed for.
const REGION: &str = "us-east-1";

/// The API versions the two wires this suite speaks take.
const CONTROL_PLANE_VERSION: &str = "2014-10-31";
const EC2_VERSION: &str = "2016-11-15";

/// The SigV4 signing names the two wires are scoped to. The control plane's is the name an AWS
/// SDK Neptune client signs, because this engine's model gives it no other, and so the name
/// that resolves the front door serving it.
const CONTROL_PLANE_SIGNING_NAME: &str = "rds";
const EC2_SIGNING_NAME: &str = "ec2";

/// The graph engine the cluster and its writer run.
/// `CreateDBClusterMessage$Engine`: "Valid Values: neptune".
const ENGINE: &str = "neptune";

/// The class the writer is ordered in — the shape a graph client provisions one with.
const CLASS: &str = "db.t4g.medium";

/// The port a graph cluster's clients reach it on, which the security group admits.
/// `CreateDBClusterMessage$Port`: "Default: 8182".
const GRAPH_PORT: &str = "8182";

/// The TRANSIENT status an accepted create of either resource is answered in.
const CREATING: &str = "creating";

/// The terminal status the clock owes both of them.
const AVAILABLE: &str = "available";

/// The gap this suite's client leaves between two reads of the same resource: a provisioning
/// script's own cadence, and far tighter than the 30 s an AWS SDK `DBInstanceAvailable` waiter
/// leaves between its attempts.
const CLIENT_POLL_INTERVAL: Duration = Duration::from_secs(2);

/// How many reads a client may need before the writer reports [`AVAILABLE`]. The bound is the
/// quantity under test, so it is the one limit here that is tight — a convergence a client
/// cannot see inside its first few reads leaves every behaviour behind that gate unreachable.
const READS_ALLOWED: usize = 3;

/// How many reads this suite makes before it gives up, deliberately above [`READS_ALLOWED`] so
/// a failure reports the status the writer was actually stuck in.
const READS_BEFORE_GIVING_UP: usize = 12;

/// One signed awsQuery call on the started emulator's HTTPS port, as that service's own SDK
/// client sends one: its own endpoint host, its own credential scope, and the status and XML
/// body it is answered with.
fn query(
    started: &Started,
    signing_name: &str,
    version: &str,
    action: &str,
    params: &[(&str, &str)],
) -> (u16, String) {
    let host = format!("{signing_name}.{REGION}.amazonaws.com");
    let mut body = format!("Action={action}&Version={version}");
    for (name, value) in params {
        body.push('&');
        body.push_str(name);
        body.push('=');
        body.push_str(&form_encode(value));
    }
    let request = ::http::Request::builder()
        .method("POST")
        .uri(format!("https://127.0.0.1:{}/", started.port()))
        .header("host", &host)
        .header("content-type", "application/x-www-form-urlencoded")
        .body(body.into_bytes())
        .expect("the test request is well formed");
    let request = started.signed(request, signing_name, REGION);
    let request: reqwest::blocking::Request = request.try_into().expect("the request converts");
    let response = started
        .client()
        .execute(request)
        .expect("the started emulator answers");
    let status = response.status().as_u16();
    (status, response.text().unwrap_or_default())
}

/// One call that must be served, on either wire; answers its XML body.
fn served(
    started: &Started,
    signing_name: &str,
    version: &str,
    action: &str,
    params: &[(&str, &str)],
) -> String {
    let (status, body) = query(started, signing_name, version, action, params);
    assert_eq!(
        status, 200,
        "case {CASE:?}: {signing_name} {action} must be served, got {status} with {body}"
    );
    body
}

/// One Amazon EC2 call of the bring-up, which owns the network the cluster is placed in.
fn ec2(started: &Started, action: &str, params: &[(&str, &str)]) -> String {
    served(started, EC2_SIGNING_NAME, EC2_VERSION, action, params)
}

/// One control-plane call of the bring-up, through the front door a graph client reaches.
fn control_plane(started: &Started, action: &str, params: &[(&str, &str)]) -> String {
    served(
        started,
        CONTROL_PLANE_SIGNING_NAME,
        CONTROL_PLANE_VERSION,
        action,
        params,
    )
}

/// The network a graph client brings up before its cluster: a VPC, one subnet per zone, and a
/// security group admitting the graph port from inside it. Answers `(subnet ids, group id)`.
fn network(started: &Started) -> (Vec<String>, String) {
    let cidr = "10.90.0.0/16";
    let vpc = element(&ec2(started, "CreateVpc", &[("CidrBlock", cidr)]), "vpcId");
    let mut subnets: Vec<String> = Vec::new();
    for (position, zone) in [format!("{REGION}a"), format!("{REGION}b")]
        .iter()
        .enumerate()
    {
        let subnet_cidr = format!("10.90.{position}.0/24");
        subnets.push(element(
            &ec2(
                started,
                "CreateSubnet",
                &[
                    ("VpcId", vpc.as_str()),
                    ("CidrBlock", subnet_cidr.as_str()),
                    ("AvailabilityZone", zone.as_str()),
                ],
            ),
            "subnetId",
        ));
    }
    let group = element(
        &ec2(
            started,
            "CreateSecurityGroup",
            &[
                ("GroupName", "emu-graph-writer"),
                ("GroupDescription", "the group the graph cluster is reached in"),
                ("VpcId", vpc.as_str()),
            ],
        ),
        "groupId",
    );
    ec2(
        started,
        "AuthorizeSecurityGroupIngress",
        &[
            ("GroupId", group.as_str()),
            ("IpPermissions.1.IpProtocol", "tcp"),
            ("IpPermissions.1.FromPort", GRAPH_PORT),
            ("IpPermissions.1.ToPort", GRAPH_PORT),
            ("IpPermissions.1.IpRanges.1.CidrIp", cidr),
        ],
    );
    (subnets, group)
}

/// The `DBInstanceStatus` an identifier-scoped `DescribeDBInstances` reports right now.
fn reported_instance_status(started: &Started, identifier: &str) -> String {
    let body = control_plane(
        started,
        "DescribeDBInstances",
        &[("DBInstanceIdentifier", identifier)],
    );
    element(&body, "DBInstanceStatus")
}

/// Read `identifier`'s status until it reports [`AVAILABLE`], looking again
/// [`CLIENT_POLL_INTERVAL`] later: it must do so within [`READS_ALLOWED`] reads of a client
/// that makes no other call of its own.
fn await_available(started: &Started, identifier: &str) {
    let mut last = String::new();
    for read in 1..=READS_BEFORE_GIVING_UP {
        last = reported_instance_status(started, identifier);
        if last == AVAILABLE {
            assert!(
                read <= READS_ALLOWED,
                "case {CASE:?}: {identifier:?} cost {read} reads of DescribeDBInstances spaced \
                 {CLIENT_POLL_INTERVAL:?} apart before it answered {AVAILABLE:?}, more than the \
                 {READS_ALLOWED} a client that polls nothing else can spend"
            );
            return;
        }
        if read < READS_BEFORE_GIVING_UP {
            std::thread::sleep(CLIENT_POLL_INTERVAL);
        }
    }
    panic!(
        "case {CASE:?}: {identifier:?} must report {AVAILABLE:?} within {READS_ALLOWED} reads of \
         DescribeDBInstances spaced {CLIENT_POLL_INTERVAL:?} apart, and \
         {READS_BEFORE_GIVING_UP} of them all reported {last:?}; the emulator's log:\n{}",
        started.log()
    );
}

#[test]
fn a_graph_clusters_writer_reaches_available_on_the_started_binary() {
    let started = Started::start("neptune-writer-converges");
    let (subnets, security_group) = network(&started);

    let subnet_group = "emu-graph-writer-subnets";
    let mut members: Vec<(String, String)> = vec![
        ("DBSubnetGroupName".to_string(), subnet_group.to_string()),
        (
            "DBSubnetGroupDescription".to_string(),
            "the subnets the graph cluster is placed on".to_string(),
        ),
    ];
    for (position, subnet) in subnets.iter().enumerate() {
        members.push((
            format!("SubnetIds.SubnetIdentifier.{}", position + 1),
            subnet.clone(),
        ));
    }
    let borrowed: Vec<(&str, &str)> = members
        .iter()
        .map(|(name, value)| (name.as_str(), value.as_str()))
        .collect();
    control_plane(&started, "CreateDBSubnetGroup", &borrowed);

    // The cluster, with the members the recorded bring-up carries: encrypted storage, IAM
    // database authentication, no deletion protection, placed on that network.
    let cluster = "emu-graph-writer";
    let created = control_plane(
        &started,
        "CreateDBCluster",
        &[
            ("DBClusterIdentifier", cluster),
            ("Engine", ENGINE),
            ("DBSubnetGroupName", subnet_group),
            (
                "VpcSecurityGroupIds.VpcSecurityGroupId.1",
                security_group.as_str(),
            ),
            ("EnableIAMDatabaseAuthentication", "true"),
            ("StorageEncrypted", "true"),
            ("DeletionProtection", "false"),
        ],
    );
    let answered = element(&created, "Status");
    assert_eq!(
        answered, CREATING,
        "case {CASE:?}: an accepted CreateDBCluster must answer the transient {CREATING:?} it \
         stored, got {answered:?} in {created}"
    );

    // ... and its writer, ordered straight after it, as the recorded bring-up does.
    let writer = format!("{cluster}-w");
    let created = control_plane(
        &started,
        "CreateDBInstance",
        &[
            ("DBInstanceIdentifier", writer.as_str()),
            ("DBClusterIdentifier", cluster),
            ("Engine", ENGINE),
            ("DBInstanceClass", CLASS),
            ("PubliclyAccessible", "false"),
        ],
    );
    let answered = element(&created, "DBInstanceStatus");
    assert_eq!(
        answered, CREATING,
        "case {CASE:?}: an accepted CreateDBInstance must answer the transient {CREATING:?} it \
         stored — the span a provisioning instance is owed is not zero — got {answered:?} in \
         {created}"
    );

    await_available(&started, &writer);
    // And a REPORT does not move a status that has settled: the next read answers the same
    // thing, so a client that keeps polling is never told the writer left the state it reached.
    let again = reported_instance_status(&started, &writer);
    assert_eq!(
        again, AVAILABLE,
        "case {CASE:?}: {writer:?} must stay {AVAILABLE:?} once it is there, the next report \
         answered {again:?}"
    );

    // The cluster a client reads the connection endpoint off has reached the same terminal
    // status by then, with no read of its own, and still publishes the address its create
    // allocated — which is what the caller dials once the writer is available. WHICH address
    // that is belongs to the publishing rule and is pinned by
    // `neptune_cluster_endpoint_serves_the_graph_api`; what matters here is that an available
    // cluster publishes a dialable pair at all: a host, and a port in the range a TCP port
    // falls in.
    let described = control_plane(
        &started,
        "DescribeDBClusters",
        &[("DBClusterIdentifier", cluster)],
    );
    let status = element(&described, "Status");
    assert_eq!(
        status, AVAILABLE,
        "case {CASE:?}: the cluster {cluster:?} must report {AVAILABLE:?} once a member of it \
         has, and it reported {status:?} in {described}"
    );
    let host = opt_element(&described, "Endpoint").unwrap_or_default();
    assert!(
        !host.is_empty(),
        "case {CASE:?}: the available cluster must publish an <Endpoint> host for the client to \
         dial, got {described}"
    );
    let port = opt_element(&described, "Port").unwrap_or_default();
    assert!(
        port.parse::<u16>().is_ok_and(|named| named > 0),
        "case {CASE:?}: the available cluster must publish a <Port> the client can dial \
         {host:?} on, got {port:?} in {described}"
    );
}
