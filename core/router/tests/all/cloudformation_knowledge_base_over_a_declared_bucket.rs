// SPDX-License-Identifier: CC0-1.0

//! A CloudFormation stack that declares a plain `AWS::S3::Bucket` BESIDE the Amazon S3 Vectors,
//! IAM and Amazon Bedrock Agent resources of a knowledge base deploys every one of them, and the
//! bucket the data source reads is a bucket Amazon S3 really serves.
//!
//! The rule under test: **each resource of a stack is created by the service that OWNS its type
//! and completes on that service's own answer, independently of the other types the same template
//! declares — so an `AWS::S3::Bucket` stating a `BucketName` is created in Amazon S3 in the Region
//! the stack deploys in, its row reaches `CREATE_COMPLETE` beside every other row, `Ref` of it is
//! that bucket's name, and the stack reaches `CREATE_COMPLETE` with its outputs resolving.** Five
//! crates have to agree for that to hold (CloudFormation makes each create, and Amazon S3, S3
//! Vectors, IAM and Bedrock Agent serve them), so the suite lives here rather than in any one of
//! them.
//!
//! The rows differ along what the rule generalises over: the REGION the stack deploys in — the
//! default Region, whose buckets carry no location constraint, and two others, whose creates
//! carry the stack's Region as that constraint — the FORM of the declared bucket name over the
//! name grammar `S3DataSourceConfiguration$bucketArn` publishes
//! (`^arn:aws(|-cn|-us-gov):s3:::[a-z0-9][a-z0-9.-]{1,61}[a-z0-9]$`: hyphens, dots and digits),
//! and the intrinsic the data source's `BucketArn` is written with (`Fn::GetAtt` of the bucket's
//! `Arn`, and `Fn::Sub` over its `Ref`).
//!
//! Every expected value here is computed from what the row declares, except the knowledge base's
//! and the data source's identifiers, which are the owning service's to mint: what is asserted
//! about those is their FORM (the modelled `^[0-9a-zA-Z]{10}$`), that the stack's outputs carry
//! them, and that the owning service resolves them.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use bytes::Bytes;
use serde_json::{json, Value};
use smithy_server_runtime::MultiServiceRouter;

// The XML readers and the SigV4 presentation this crate writes ONCE (`tests/all/query_wire.rs`):
// "Nothing new should write another one — call this module."
use super::query_wire::{
    authorization, block_of, opt_element, outputs_of, pairs_of, physical_ids_of,
};
// The Region-parameterised CloudFormation caller and the vector-index ARN this crate already
// writes for the stacks that deploy S3 Vectors resources.
use crate::cloudformation_provisions_s3vectors_resources::{cloudformation, index_arn};

/// The account id every ARN this emulator mints carries.
const ACCOUNT: &str = "000000000000";

/// The embedding model each row's knowledge base reads, and how many values its vectors carry:
/// Titan Text Embeddings G1 produces 1536, which is the length the declared index holds.
const TITAN_G1: &str = "amazon.titan-embed-text-v1";
const TITAN_G1_DIMENSION: u32 = 1536;

/// How many characters a minted `knowledgeBaseId` or `dataSourceId` carries: the modelled `Id`
/// shape both target (`@pattern ^[0-9a-zA-Z]{10}$`).
const ID_CHARACTERS: usize = 10;
/// The modelled expression, as the model writes it.
const ID_PATTERN: &str = "^[0-9a-zA-Z]{10}$";

/// The statuses this suite holds the deployment to: the stack's and each resource row's terminal
/// success (`com.amazonaws.cloudformation#StackStatus` / `#ResourceStatus`), the status a created
/// knowledge base settles in (`KnowledgeBaseStatus` `ACTIVE`) and the one a data source ready for
/// ingestion settles in (`DataSourceStatus` `AVAILABLE`).
const CREATE_COMPLETE: &str = "CREATE_COMPLETE";
const KNOWLEDGE_BASE_ACTIVE: &str = "ACTIVE";
const DATA_SOURCE_AVAILABLE: &str = "AVAILABLE";
/// The `IngestionJobStatus` a finished job rests in.
const INGESTION_COMPLETE: &str = "COMPLETE";

/// The Region whose buckets carry NO location constraint: "if you don't specify a Region, the
/// bucket is created in the US East (N. Virginia) Region (us-east-1) by default"
/// (`CreateBucketConfiguration$LocationConstraint`), which is also the Region
/// `GetBucketLocation` reports as an empty constraint.
const DEFAULT_BUCKET_REGION: &str = "us-east-1";

/// How long a case gives a stack's operation, and an ingestion job, to settle, and how often it
/// looks again: far longer than the spans those take, so a loaded host cannot fail a case — the
/// STATUS appearing is what ends each wait, never the clock.
const SETTLE_DEADLINE: Duration = Duration::from_secs(60);
/// See [`SETTLE_DEADLINE`].
const POLL_INTERVAL: Duration = Duration::from_millis(50);

/// The logical ids every row's template declares.
const DATA_BUCKET: &str = "DataBucket";
const VECTOR_BUCKET: &str = "VectorBucket";
const VECTOR_INDEX: &str = "VectorIndex";
const KNOWLEDGE_BASE_ROLE: &str = "KnowledgeBaseRole";
const KNOWLEDGE_BASE: &str = "KnowledgeBaseResource";
const DATA_SOURCE: &str = "DataSourceResource";

/// The output keys every row's template publishes.
const KNOWLEDGE_BASE_ID_OUTPUT: &str = "KnowledgeBaseId";
const DATA_SOURCE_ID_OUTPUT: &str = "DataSourceId";
const DATA_BUCKET_NAME_OUTPUT: &str = "DataBucketName";

/// The one source document each row stages in its declared bucket, so the ingestion the deployed
/// estate exists for has something to read.
const DOCUMENT_KEY: &str = "documents/overview.txt";
const DOCUMENT_BODY: &str = "the deployed corpus's only document";

/// The emulator with the five services this suite exercises, mounted on ONE engine exactly as
/// `core/router/src/lib.rs` mounts them. Request authentication is off, as in every other suite
/// here; the in-process callback CloudFormation makes signs its request either way (the credential
/// scope is what routes it).
fn build_router() -> MultiServiceRouter {
    let engine: Arc<engine::InMemoryEngine> = Arc::new(engine::InMemoryEngine::new());
    let mut router = MultiServiceRouter::new();
    router.set_request_authentication(false);
    router.register_service(
        service_com_amazonaws_cloudformation_cloudformation::EmulatedService::new(Arc::clone(
            &engine,
        )),
    );
    router.register_service(service_com_amazonaws_s3_amazons3::EmulatedService::new(
        Arc::clone(&engine),
    ));
    router.register_service(
        service_com_amazonaws_s3vectors_s3vectors::EmulatedService::new(Arc::clone(&engine)),
    );
    router.register_service(
        service_com_amazonaws_iam_awsidentitymanagementv20100508::EmulatedService::new(Arc::clone(
            &engine,
        )),
    );
    router.register_service(
        service_com_amazonaws_bedrockagent_amazonbedrockagentbuildtimelambda::EmulatedService::new(
            engine,
        ),
    );
    router
}

/// One request against Amazon S3's REST surface, path-style — the addressing the emulated object
/// store routes on — at the endpoint of `region`, signed for that same Region.
async fn s3(
    router: &MultiServiceRouter,
    region: &str,
    method: &str,
    path: &str,
    body: &str,
) -> (u16, String) {
    let host = format!("s3.{region}.amazonaws.com");
    let request = http::Request::builder()
        .method(method)
        .uri(format!("https://{host}{path}"))
        .header("host", host)
        .header("authorization", authorization("s3", region))
        .header("content-type", "application/octet-stream")
        .body(Bytes::from(body.to_owned()))
        .expect("a well-formed request");
    let response = router.dispatch(request).await;
    (
        response.status().as_u16(),
        String::from_utf8_lossy(response.body()).into_owned(),
    )
}

/// Call one Amazon Bedrock Agent operation over the `restJson1` wire its model declares, on the
/// method and URI that operation's own `@http` binding names, signed for `bedrock` — the signing
/// name every Bedrock-family model declares.
async fn bedrock_agent(
    router: &MultiServiceRouter,
    region: &str,
    method: &str,
    uri: &str,
    body: Option<Value>,
) -> (u16, Value) {
    let payload = match &body {
        Some(document) => Bytes::from(document.to_string()),
        None => Bytes::new(),
    };
    let request = http::Request::builder()
        .method(method)
        .uri(uri)
        .header("host", format!("bedrock.{region}.amazonaws.com"))
        .header("content-type", "application/json")
        .header("authorization", authorization("bedrock", region))
        .body(payload)
        .expect("a well-formed request");
    let response = router.dispatch(request).await;
    let status = response.status().as_u16();
    let document: Value = serde_json::from_slice(response.body()).unwrap_or(Value::Null);
    (status, document)
}

/// Poll `DescribeStacks` the way a client's waiter does and answer the body that reported the
/// status the stack SETTLED on — the first status that is not an operation in flight.
async fn settled_stack(
    router: &MultiServiceRouter,
    case: &str,
    region: &str,
    stack: &str,
) -> String {
    let deadline = Instant::now() + SETTLE_DEADLINE;
    loop {
        let (status, body) =
            cloudformation(router, region, "DescribeStacks", &[("StackName", stack)]).await;
        assert_eq!(
            status, 200,
            "case {case:?}: expected HTTP 200 from DescribeStacks, got {status} with {body}"
        );
        if !opt_element(&body, "StackStatus")
            .unwrap_or_default()
            .ends_with("_IN_PROGRESS")
        {
            return body;
        }
        assert!(
            Instant::now() < deadline,
            "case {case:?}: the stack's operation never settled: {body}"
        );
        tokio::time::sleep(POLL_INTERVAL).await;
    }
}

/// The text one member of an answered structure carries, or the empty string where the answer
/// carries none — quoted in every assertion below, so a missing member reads as such.
fn text_at(document: &Value, path: &[&str]) -> String {
    let mut current = document;
    for segment in path {
        current = match current.get(segment) {
            Some(value) => value,
            None => return String::new(),
        };
    }
    current.as_str().unwrap_or_default().to_string()
}

/// Whether `value` is an identifier of the form the owning service mints: exactly
/// [`ID_CHARACTERS`] alphanumeric characters, the whole of the modelled [`ID_PATTERN`].
fn is_minted_id(value: &str) -> bool {
    value.len() == ID_CHARACTERS && value.chars().all(|c| c.is_ascii_alphanumeric())
}

/// How a row's template writes the data source's `BucketArn` — the two intrinsics a template
/// names the bucket it declared with, both resolving to that bucket's ARN.
enum BucketArn {
    /// `Fn::GetAtt` of the bucket's own `Arn` attribute.
    GetAtt,
    /// `Fn::Sub` over the bucket's `Ref`, which is the bucket NAME.
    SubOverRef,
}

/// One row: the Region it deploys in, the names it declares, and how it names the bucket its data
/// source reads.
struct Row {
    case: &'static str,
    region: &'static str,
    stack: &'static str,
    /// The `BucketName` the `AWS::S3::Bucket` declares, which is the name Amazon S3 must then
    /// serve the bucket under.
    bucket: &'static str,
    vector_bucket: &'static str,
    index: &'static str,
    role: &'static str,
    bucket_arn: BucketArn,
}

fn rows() -> Vec<Row> {
    vec![
        Row {
            case: "the recorded estate in the default Region, the connector reading GetAtt Arn",
            region: DEFAULT_BUCKET_REGION,
            stack: "kbdsbucket-default",
            bucket: "kbdsbucket-default-documents",
            vector_bucket: "kbdsbucket-default-vectors",
            index: "kbdsbucket-default-index",
            role: "kbdsbucket-default-role",
            bucket_arn: BucketArn::GetAtt,
        },
        Row {
            case: "the same estate in another Region, with a dotted bucket name and Fn::Sub",
            region: "us-west-2",
            stack: "kbdsbucket-west",
            bucket: "kbdsbucket.west.documents",
            vector_bucket: "kbdsbucket-west-vectors",
            index: "kbdsbucket-west-index",
            role: "kbdsbucket-west-role",
            bucket_arn: BucketArn::SubOverRef,
        },
        Row {
            case: "a third Region, with digits in the bucket name and GetAtt Arn",
            region: "eu-central-1",
            stack: "kbdsbucket-central",
            bucket: "kbdsbucket-central-documents-2",
            vector_bucket: "kbdsbucket-central-vectors",
            index: "kbdsbucket-central-index",
            role: "kbdsbucket-central-role",
            bucket_arn: BucketArn::GetAtt,
        },
    ]
}

/// The ARN Amazon S3 publishes for a bucket, which carries neither Region nor account:
/// `S3DataSourceConfiguration$bucketArn`'s own pattern spells it `arn:aws:s3:::<name>`.
fn bucket_arn(bucket: &str) -> String {
    format!("arn:aws:s3:::{bucket}")
}

/// The template of one row: the declared bucket, the vector store the knowledge base writes into,
/// the role Amazon Bedrock assumes, the knowledge base itself and the data source reading the
/// bucket — with the three handles a client deploys this estate for published as outputs.
fn template(row: &Row) -> String {
    let declared_bucket_arn = match row.bucket_arn {
        BucketArn::GetAtt => json!({ "Fn::GetAtt": [DATA_BUCKET, "Arn"] }),
        BucketArn::SubOverRef => json!({ "Fn::Sub": "arn:aws:s3:::${DataBucket}" }),
    };
    json!({
        "AWSTemplateFormatVersion": "2010-09-09",
        "Resources": {
            DATA_BUCKET: {
                "Type": "AWS::S3::Bucket",
                "Properties": { "BucketName": row.bucket }
            },
            VECTOR_BUCKET: {
                "Type": "AWS::S3Vectors::VectorBucket",
                "Properties": { "VectorBucketName": row.vector_bucket }
            },
            VECTOR_INDEX: {
                "Type": "AWS::S3Vectors::Index",
                "Properties": {
                    "VectorBucketArn": { "Ref": VECTOR_BUCKET },
                    "IndexName": row.index,
                    "DataType": "float32",
                    "Dimension": TITAN_G1_DIMENSION,
                    "DistanceMetric": "cosine"
                }
            },
            KNOWLEDGE_BASE_ROLE: {
                "Type": "AWS::IAM::Role",
                "Properties": {
                    "RoleName": row.role,
                    "AssumeRolePolicyDocument": {
                        "Version": "2012-10-17",
                        "Statement": [{
                            "Effect": "Allow",
                            "Principal": { "Service": "bedrock.amazonaws.com" },
                            "Action": "sts:AssumeRole"
                        }]
                    }
                }
            },
            KNOWLEDGE_BASE: {
                "Type": "AWS::Bedrock::KnowledgeBase",
                "Properties": {
                    "Name": format!("{}-corpus", row.stack),
                    "RoleArn": { "Fn::GetAtt": [KNOWLEDGE_BASE_ROLE, "Arn"] },
                    "KnowledgeBaseConfiguration": {
                        "Type": "VECTOR",
                        "VectorKnowledgeBaseConfiguration": {
                            "EmbeddingModelArn": format!(
                                "arn:aws:bedrock:{}::foundation-model/{TITAN_G1}",
                                row.region
                            )
                        }
                    },
                    "StorageConfiguration": {
                        "Type": "S3_VECTORS",
                        "S3VectorsConfiguration": { "IndexArn": { "Ref": VECTOR_INDEX } }
                    }
                }
            },
            DATA_SOURCE: {
                "Type": "AWS::Bedrock::DataSource",
                "Properties": {
                    "KnowledgeBaseId": { "Ref": KNOWLEDGE_BASE },
                    "Name": format!("{}-source", row.stack),
                    "DataSourceConfiguration": {
                        "Type": "S3",
                        "S3Configuration": { "BucketArn": declared_bucket_arn }
                    }
                }
            }
        },
        "Outputs": {
            KNOWLEDGE_BASE_ID_OUTPUT: {
                "Value": { "Fn::GetAtt": [KNOWLEDGE_BASE, "KnowledgeBaseId"] }
            },
            DATA_SOURCE_ID_OUTPUT: {
                "Value": { "Fn::GetAtt": [DATA_SOURCE, "DataSourceId"] }
            },
            DATA_BUCKET_NAME_OUTPUT: { "Value": { "Ref": DATA_BUCKET } }
        }
    })
    .to_string()
}

/// Start an ingestion job for the deployed data source and poll `GetIngestionJob` until the clock
/// has completed it, answering the completed job.
async fn run_ingestion_job(
    router: &MultiServiceRouter,
    case: &str,
    region: &str,
    knowledge_base_id: &str,
    data_source_id: &str,
) -> Value {
    let jobs =
        format!("/knowledgebases/{knowledge_base_id}/datasources/{data_source_id}/ingestionjobs");
    let (status, started) =
        bedrock_agent(router, region, "PUT", &format!("{jobs}/"), Some(json!({}))).await;
    assert_eq!(
        status, 202,
        "case {case:?}: expected HTTP 202 from StartIngestionJob on the published handles, got \
         {status} with {started}"
    );
    let job_id = text_at(&started, &["ingestionJob", "ingestionJobId"]);
    let deadline = Instant::now() + SETTLE_DEADLINE;
    loop {
        let (status, read) =
            bedrock_agent(router, region, "GET", &format!("{jobs}/{job_id}"), None).await;
        assert_eq!(
            status, 200,
            "case {case:?}: expected HTTP 200 from GetIngestionJob({job_id:?}), got {status} with \
             {read}"
        );
        if text_at(&read, &["ingestionJob", "status"]) == INGESTION_COMPLETE {
            return read;
        }
        assert!(
            Instant::now() < deadline,
            "case {case:?}: the ingestion job never completed, last read {read}"
        );
        tokio::time::sleep(POLL_INTERVAL).await;
    }
}

/// Every row: the stack completes with every resource row complete, the declared bucket is a
/// bucket Amazon S3 serves in the stack's Region, and the knowledge base and data source the stack
/// published are the ones Amazon Bedrock Agent holds over that bucket.
#[tokio::test]
async fn a_declared_bucket_completes_beside_the_knowledge_base_it_feeds() {
    let router = build_router();

    for row in rows() {
        let case = row.case;
        let region = row.region;
        let (status, body) = cloudformation(
            &router,
            region,
            "CreateStack",
            &[
                ("StackName", row.stack),
                ("TemplateBody", &template(&row)),
                // The template declares a NAMED IAM resource, which a deployment has to
                // acknowledge: "If you have IAM resources with custom names, you must specify
                // CAPABILITY_NAMED_IAM".
                ("Capabilities.member.1", "CAPABILITY_NAMED_IAM"),
            ],
        )
        .await;
        assert_eq!(
            status, 200,
            "case {case:?}: expected HTTP 200 from CreateStack, got {status} with body {body}"
        );

        let described = settled_stack(&router, case, region, row.stack).await;
        assert_eq!(
            opt_element(&described, "StackStatus").as_deref(),
            Some(CREATE_COMPLETE),
            "case {case:?}: expected the stack to reach {CREATE_COMPLETE}, got {described}"
        );

        // Every resource of the template completed, the declared bucket among them — the row the
        // whole deployment turns on, since a resource the owning service refuses rolls the rest
        // back.
        let (status, resources) = cloudformation(
            &router,
            region,
            "DescribeStackResources",
            &[("StackName", row.stack)],
        )
        .await;
        assert_eq!(
            status, 200,
            "case {case:?}: expected HTTP 200 from DescribeStackResources, got {status} with \
             {resources}"
        );
        let statuses: BTreeMap<String, String> =
            pairs_of(&resources, "LogicalResourceId", "ResourceStatus");
        for logical_id in [
            DATA_BUCKET,
            VECTOR_BUCKET,
            VECTOR_INDEX,
            KNOWLEDGE_BASE_ROLE,
            KNOWLEDGE_BASE,
            DATA_SOURCE,
        ] {
            let reported = statuses.get(logical_id);
            assert_eq!(
                reported.map(String::as_str),
                Some(CREATE_COMPLETE),
                "case {case:?}: expected {logical_id} to reach {CREATE_COMPLETE}, got \
                 {reported:?} in {resources}"
            );
        }
        // "Ref returns the bucket name" for this type, so the physical id a client takes to
        // Amazon S3 is the name the template declared.
        let physical_ids = physical_ids_of(&resources);
        let reported_bucket = physical_ids.get(DATA_BUCKET);
        assert_eq!(
            reported_bucket.map(String::as_str),
            Some(row.bucket),
            "case {case:?}: expected the bucket's physical id to be the declared name, got \
             {reported_bucket:?}"
        );

        // ...and Amazon S3 really holds that bucket, in the Region the stack deployed in: a
        // bucket is served only at the endpoint of its own Region, so a read at that endpoint
        // answers it and reports that Region as its location constraint (and the default Region
        // as the empty one).
        let (status, held) = s3(&router, region, "HEAD", &format!("/{}", row.bucket), "").await;
        assert_eq!(
            status, 200,
            "case {case:?}: expected HTTP 200 from HeadBucket on the deployed bucket, got \
             {status} with {held}"
        );
        let (status, located) = s3(
            &router,
            region,
            "GET",
            &format!("/{}?location", row.bucket),
            "",
        )
        .await;
        assert_eq!(
            status, 200,
            "case {case:?}: expected HTTP 200 from GetBucketLocation, got {status} with {located}"
        );
        // The element carries this service's XML namespace attribute, so it is read as a BLOCK
        // rather than by its bare tag text.
        let constraint = block_of(&located, "LocationConstraint").unwrap_or_default();
        let expected_constraint = match region == DEFAULT_BUCKET_REGION {
            true => String::new(),
            false => region.to_string(),
        };
        assert_eq!(
            constraint, expected_constraint,
            "case {case:?}: expected the bucket's location constraint to be \
             {expected_constraint:?}, got {constraint:?} in {located}"
        );

        // The three handles the estate is deployed for resolve: the bucket's name, and the two
        // identifiers the owning service minted.
        let outputs = outputs_of(&described);
        let published_bucket = outputs.get(DATA_BUCKET_NAME_OUTPUT);
        assert_eq!(
            published_bucket.map(String::as_str),
            Some(row.bucket),
            "case {case:?}: expected output {DATA_BUCKET_NAME_OUTPUT} to be the declared bucket \
             name, got {published_bucket:?} in {described}"
        );
        let knowledge_base_id = outputs
            .get(KNOWLEDGE_BASE_ID_OUTPUT)
            .cloned()
            .unwrap_or_default();
        let data_source_id = outputs
            .get(DATA_SOURCE_ID_OUTPUT)
            .cloned()
            .unwrap_or_default();
        for (key, published) in [
            (KNOWLEDGE_BASE_ID_OUTPUT, &knowledge_base_id),
            (DATA_SOURCE_ID_OUTPUT, &data_source_id),
        ] {
            assert!(
                is_minted_id(published),
                "case {case:?}: expected output {key} to be an identifier of the modelled \
                 {ID_PATTERN} form, got {published:?} in {described}"
            );
        }

        // Amazon Bedrock Agent resolves the published knowledge base to the one bound to the
        // index the same template created...
        let (status, answered) = bedrock_agent(
            &router,
            region,
            "GET",
            &format!("/knowledgebases/{knowledge_base_id}"),
            None,
        )
        .await;
        assert_eq!(
            status, 200,
            "case {case:?}: expected HTTP 200 from GetKnowledgeBase on the published id, got \
             {status} with {answered}"
        );
        let reported_status = text_at(&answered, &["knowledgeBase", "status"]);
        assert_eq!(
            reported_status, KNOWLEDGE_BASE_ACTIVE,
            "case {case:?}: expected the knowledge base to be {KNOWLEDGE_BASE_ACTIVE}, got \
             {reported_status:?} in {answered}"
        );
        let bound = text_at(
            &answered,
            &[
                "knowledgeBase",
                "storageConfiguration",
                "s3VectorsConfiguration",
                "indexArn",
            ],
        );
        let declared_index = index_arn(region, row.vector_bucket, row.index);
        assert_eq!(
            bound, declared_index,
            "case {case:?}: expected the knowledge base to be bound to {declared_index:?}, got \
             {bound:?} in {answered}"
        );
        let role_arn = format!("arn:aws:iam::{ACCOUNT}:role/{}", row.role);
        let reported_role = text_at(&answered, &["knowledgeBase", "roleArn"]);
        assert_eq!(
            reported_role, role_arn,
            "case {case:?}: expected the knowledge base to act as {role_arn:?}, got \
             {reported_role:?} in {answered}"
        );

        // ...and the published data source to the connector reading the declared bucket.
        let (status, answered) = bedrock_agent(
            &router,
            region,
            "GET",
            &format!("/knowledgebases/{knowledge_base_id}/datasources/{data_source_id}"),
            None,
        )
        .await;
        assert_eq!(
            status, 200,
            "case {case:?}: expected HTTP 200 from GetDataSource on the published id, got \
             {status} with {answered}"
        );
        let reported_status = text_at(&answered, &["dataSource", "status"]);
        assert_eq!(
            reported_status, DATA_SOURCE_AVAILABLE,
            "case {case:?}: expected the data source to be {DATA_SOURCE_AVAILABLE}, got \
             {reported_status:?} in {answered}"
        );
        let read_bucket = text_at(
            &answered,
            &[
                "dataSource",
                "dataSourceConfiguration",
                "s3Configuration",
                "bucketArn",
            ],
        );
        let declared_arn = bucket_arn(row.bucket);
        assert_eq!(
            read_bucket, declared_arn,
            "case {case:?}: expected the data source to read {declared_arn:?}, got \
             {read_bucket:?} in {answered}"
        );

        // The deployed estate does what it was deployed for: an object written into the declared
        // bucket is ingested by the data source the stack published.
        let (status, written) = s3(
            &router,
            region,
            "PUT",
            &format!("/{}/{DOCUMENT_KEY}", row.bucket),
            DOCUMENT_BODY,
        )
        .await;
        assert_eq!(
            status, 200,
            "case {case:?}: expected HTTP 200 from PutObject into the deployed bucket, got \
             {status} with {written}"
        );
        let job = run_ingestion_job(&router, case, region, &knowledge_base_id, &data_source_id)
            .await;
        for (member, expected) in [
            ("numberOfDocumentsScanned", 1),
            ("numberOfNewDocumentsIndexed", 1),
            ("numberOfDocumentsFailed", 0),
        ] {
            let counted = job["ingestionJob"]["statistics"][member].as_i64();
            assert_eq!(
                counted,
                Some(expected),
                "case {case:?}: expected statistics.{member} to be {expected}, got {counted:?} \
                 in {job}"
            );
        }
    }
}
