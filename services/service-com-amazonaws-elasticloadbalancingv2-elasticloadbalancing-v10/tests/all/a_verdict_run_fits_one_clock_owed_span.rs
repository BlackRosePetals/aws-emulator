// SPDX-License-Identifier: CC0-1.0

//! That the WHOLE run of health checks a registration's verdict is counted from is owed inside
//! ONE span this emulator owes a clock-owed move — whatever cadence and whatever thresholds the
//! target group carries — so a client reaches `healthy` several times over inside one session.
//!
//! RULE under test: **a target-health verdict is a state this emulator moves on its own clock,
//! so the run of `HealthyThresholdCount`/`UnhealthyThresholdCount` consecutive checks it is
//! counted from is owed within one such span, end to end. `HealthCheckIntervalSeconds` ("the
//! approximate amount of time, in seconds, between health checks of an individual target", range
//! 5-300) decides the SPACING of the checks inside that run and is the value a read of the group
//! answers; it never decides how long the client waits for the verdict.**
//!
//! Why it matters: `DescribeTargetHealth` is the one signal a deployment gate has for whether
//! the load balancer will route to a target, and a client reaches it REPEATEDLY in one session —
//! a rollout registers a task, waits for its verdict, replaces that task and waits again. A run
//! held at seconds apiece is that client's whole poll budget spent on this one signal, with the
//! rollout, the service's steady state and the bytes the published address serves never reached
//! at all; a client that asked for the SHORTEST cadence the member admits would wait longest of
//! all, which is the opposite of what it asked for.
//!
//! The rows differ along what the rule generalises over: the cadence the create asks for (none
//! at all, both published bounds of the member and one in between that no recording of this
//! emulator cites) crossed with the run its thresholds count (both published bounds, "the range
//! is 2-10", and one between them) — so a row is the longest cadence at the most checks as well
//! as the shortest at the fewest.
//!
//! Nothing here asserts on elapsed time: the SCHEDULE is read out of the one store the handlers
//! write and held against the span a clock-owed move is owed in, stated by this suite rather
//! than read back from the handler; and the verdict itself is POLLED for until it holds or a
//! generous deadline passes, so what a row asserts is that the verdict ARRIVES, never how fast
//! this host ran.
//!
//! What the suites beside this one hold: [`crate::health_verdict_lands_inside_a_transient_span`]
//! asserts the spacing a group of any cadence is checked at and that the read reports the cadence
//! its create asked for, and [`crate::an_unhealthy_verdict_is_no_sooner_than_its_threshold_run`]
//! the FLOOR under the negative verdict. This suite is about the CEILING over the whole run.

use std::sync::Arc;
use std::time::{Duration, Instant};

use service_com_amazonaws_elasticloadbalancingv2_elasticloadbalancing_v10::state as elb;
use smithy_server_runtime::MultiServiceRouter;

use crate::listener_rules::{create_listener, create_load_balancer};
use crate::provisioning_loop::{action, call, emulator, first_text, health_block, members, p};

/// The span a move this emulator owes on its own clock is owed in, stated HERE rather than read
/// back from the handler so the bound below is the rule's and not a restatement of the code's.
/// The whole run of checks a verdict is counted from has to fit inside it.
const CLOCK_OWED_SPAN: Duration = Duration::from_secs(3);

/// How long a verdict is waited for, and how often it is looked for. Many times the longest run
/// any row below is owed, because the deadline is only here so a run that never reaches its
/// verdict FAILS the row instead of hanging it.
const DEADLINE: Duration = Duration::from_secs(60);
const POLL: Duration = Duration::from_millis(50);

/// The `TargetHealthStateEnum` value the checks of these registrations reach, and the transient
/// one they are reported in on the way there
/// (`smithy_query(query="shape", shape="TargetHealthStateEnum")`).
const HEALTHY: &str = "healthy";
const INITIAL: &str = "initial";

/// The network every group below is created in, and the instance each one registers. Only this
/// service is mounted, so the account holds no Amazon EC2 record contradicting the registration
/// and the checks pass — which is what makes the `healthy` each row polls for the finding of
/// checks that were really made.
const VPC: &str = "vpc-0ceiling0000000a1";
const TARGET: &str = "i-0aaaaaaaaaaaaac01";

/// One row: the cadence its create carries (`None` for a create that names none) and the run
/// its thresholds count.
struct Row {
    case: &'static str,
    slug: &'static str,
    interval: Option<&'static str>,
    threshold: &'static str,
}

/// The rows: the cadence crossed with the run, over both published bounds of each.
const ROWS: [Row; 6] = [
    Row {
        case: "no cadence asked for, at the fewest consecutive checks the threshold admits",
        slug: "none2",
        interval: None,
        threshold: "2",
    },
    Row {
        case: "no cadence asked for, at the most consecutive checks the threshold admits",
        slug: "none10",
        interval: None,
        threshold: "10",
    },
    Row {
        case: "the shortest cadence the member admits, at the fewest consecutive checks",
        slug: "low2",
        interval: Some("5"),
        threshold: "2",
    },
    Row {
        case: "a cadence between the bounds, at a run between the bounds",
        slug: "mid5",
        interval: Some("42"),
        threshold: "5",
    },
    Row {
        case: "the longest cadence the member admits, at the most consecutive checks",
        slug: "high10",
        interval: Some("300"),
        threshold: "10",
    },
    Row {
        case: "the longest cadence the member admits, at the fewest consecutive checks",
        slug: "high2",
        interval: Some("300"),
        threshold: "2",
    },
];

impl Row {
    /// How many consecutive checks this row's verdict is counted from.
    fn checks(&self) -> u32 {
        self.threshold
            .parse::<u32>()
            .expect("the row states a threshold")
    }
}

/// Create one row's HTTP target group and answer `(its ARN, the cadence a read reports for it)`.
async fn target_group(router: &MultiServiceRouter, row: &Row) -> (String, String) {
    let mut form = action("CreateTargetGroup");
    form.push(p("Name", &format!("verdict-ceiling-{}-tg", row.slug)));
    form.push(p("Protocol", "HTTP"));
    form.push(p("Port", "80"));
    form.push(p("TargetType", "instance"));
    form.push(p("VpcId", VPC));
    if let Some(interval) = row.interval {
        form.push(p("HealthCheckIntervalSeconds", interval));
    }
    form.push(p("HealthCheckTimeoutSeconds", "2"));
    form.push(p("HealthyThresholdCount", row.threshold));
    form.push(p("UnhealthyThresholdCount", row.threshold));
    let reply = call(router, &form).await;
    assert_eq!(
        reply.status, 200,
        "case {:?}: expected 200 from CreateTargetGroup, got {} body {}",
        row.case, reply.status, reply.body
    );
    let arn = reply
        .text("TargetGroupArn")
        .unwrap_or_else(|| panic!("case {:?}: no TargetGroupArn in {}", row.case, reply.body));
    let reported = first_text(&reply.body, "HealthCheckIntervalSeconds").unwrap_or_else(|| {
        panic!(
            "case {:?}: no HealthCheckIntervalSeconds in {}",
            row.case, reply.body
        )
    });
    (arn, reported)
}

/// Put a load balancer in front of `group` — which is what starts the checks of its
/// registrations — and register [`TARGET`] with it.
async fn attach_and_register(router: &MultiServiceRouter, row: &Row, group: &str, port: i32) {
    let balancer = create_load_balancer(router, &format!("verdict-ceiling-{}-alb", row.slug)).await;
    create_listener(router, &balancer, group, port).await;
    let mut form = action("RegisterTargets");
    form.push(p("TargetGroupArn", group));
    form.push(p("Targets.member.1.Id", TARGET));
    let reply = call(router, &form).await;
    assert_eq!(
        reply.status, 200,
        "case {:?}: expected 200 from RegisterTargets, got {} body {}",
        row.case, reply.status, reply.body
    );
}

/// The `TargetHealth$State` of every registration of `group`, as a client reads it.
async fn states(router: &MultiServiceRouter, case: &str, group: &str) -> Vec<String> {
    let mut form = action("DescribeTargetHealth");
    form.push(p("TargetGroupArn", group));
    let reply = call(router, &form).await;
    assert_eq!(
        reply.status, 200,
        "case {case:?}: expected 200 from DescribeTargetHealth, got {} body {}",
        reply.status, reply.body
    );
    members(&reply.body, "TargetHealthDescriptions")
        .iter()
        .map(|description| first_text(&health_block(description), "State").unwrap_or_default())
        .collect()
}

/// RULE: the whole run of checks a registration's verdict is counted from is owed inside one span
/// this emulator owes a clock-owed move, whatever cadence and thresholds its group carries — and
/// the cadence a read of the group reports is still the one its create asked for.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_verdict_is_owed_inside_one_clock_owed_span_at_any_schedule() {
    let (router, engine) = emulator();

    // Every group is stood up and registered before any verdict is waited for, so their checks
    // run on the one clock rather than one row waiting out the next row's setup.
    let mut groups: Vec<(&Row, String, String)> = Vec::new();
    for (index, row) in ROWS.iter().enumerate() {
        let (group, reported) = target_group(&router, row).await;
        let port = 80 + i32::try_from(index).expect("the row count fits an i32");
        attach_and_register(&router, row, &group, port).await;
        groups.push((row, group, reported));
    }

    for (row, group, reported) in &groups {
        let case = row.case;

        // What a READ answers for the member is untouched by the bound below: it is the cadence
        // the create asked for, and the documented default for a create that asked for none.
        if let Some(interval) = row.interval {
            assert_eq!(
                reported, interval,
                "case {case:?}: expected the group to report the cadence its create asked for, \
                 got {reported:?}"
            );
        }

        // THE CEILING: the spacing the handler stored, times the checks the verdict counts, is
        // the whole run — and it fits one span a clock-owed move is owed in.
        let spacing = {
            let state =
                elb::service_state(&*engine).expect("the shared engine holds the ELBv2 store");
            let store = state.lock();
            let held = store
                .target_groups
                .get(group)
                .unwrap_or_else(|| panic!("case {case:?}: the store holds the target group"));
            elb::health_check_interval(held)
        };
        let run = spacing * row.checks();
        assert!(
            run <= CLOCK_OWED_SPAN,
            "case {case:?}: expected the run of {} checks the verdict counts to be owed inside \
             {CLOCK_OWED_SPAN:?}, got {} checks {spacing:?} apart, which is {run:?}",
            row.checks(),
            row.checks()
        );

        // THE CONDITION: the verdict those checks reach is really reached, for every row.
        let deadline = Instant::now() + DEADLINE;
        loop {
            let found = states(&router, case, group).await;
            let settled = found.iter().any(|state| state == HEALTHY);
            if settled || Instant::now() >= deadline {
                assert!(
                    settled,
                    "case {case:?}: expected the registration to leave {INITIAL} for the verdict \
                     its run of {} checks makes, got {found:?}",
                    row.checks()
                );
                break;
            }
            ::tokio::time::sleep(POLL).await;
        }
    }

    // Nothing above depends on the engine outliving the router; naming it keeps the store the
    // schedule was read from alive for the whole run.
    drop::<Arc<engine::InMemoryEngine>>(engine);
}
