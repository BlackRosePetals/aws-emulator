Issue-Source: trace-sweep-divergence
Issue-Trace: dynamodb-scan-total-segments-4096-pins-number-partition-keys
Issue-Step: task#6
Issue-Severity: HIGH
Issue-Corpus: simparity-wire-aws-v1
Issue-Corpus-Kind: wire
Issue-Trace-Ids: dynamodb-scan-total-segments-4096-pins-number-partition-keys dynamodb-trajwf-parallel-scan-segment-contract
Issue-Shape-Id: com.amazonaws.dynamodb#DynamoDB_20120810
Issue-Key: dynamodb|Scan|2xx->2xx|$.Count
Issue-Key: dynamodb|Scan|2xx->2xx|$.ScannedCount
Issue-Key: dynamodb|Scan|2xx->2xx|$.Items[*].id.S
Issue-Key: dynamodb|Scan|2xx->2xx|$.Items[*].status.S
Issue-Key: dynamodb|Scan|2xx->2xx|$.Items[*].timestamp.S
Issue-Key: dynamodb|Scan|2xx->2xx|$.Items[*].workflowId.S
Issue-Related: 20261225T043803Z-dynamodb-scan-ignores-partition-key-hash-order-so.md
Issue-Finder-Service: com.amazonaws.dynamodb#DynamoDB_20120810
Issue-Trace-Services: com.amazonaws.dynamodb#DynamoDB_20120810
Issue-Commit: 301a78aae877f6df74ffbe85360f648b90bc8c27

# DynamoDB parallel Scan ignores Segment/TotalSegments, so segments lose and duplicate items (3 causes)

> _Note: this issue was identified against the code base at commit `301a78aae877f6df74ffbe85360f648b90bc8c27`. If you are an issue fixer working on this, the code base you are currently working in can have drifted, so you might need to trace the issue back to the current code base._

## Operation
Scan

## Description
Three root causes with one shared fault: the emulator does not partition a parallel Scan's result set across Segment/TotalSegments the way AWS does, so a worker reading one segment gets items that belong to another segment, and items that belong to its own segment are missing. Because clients reassemble a parallel scan by unioning the segments, the union is simultaneously lossy and duplicated. There are TWO causes to close beyond the representative; all three must be closed before submitting.

AWS: Smithy: Scan.Segment targets ScanSegment (@range min 0 max 999999) and Scan.TotalSegments targets ScanTotalSegments (@range min 1 max 1000000); Scan output carries Items, Count and ScannedCount. AWS assigns every item to exactly one segment as a deterministic function of the item's partition-key hash and TotalSegments, so for a fixed table and a fixed TotalSegments each segment returns a stable, disjoint subset, and the segments' Items concatenate to the whole table with each item appearing exactly once. Recorded behavior supplies the specific expected membership per segment for these tables (the model states only the range bounds, not the assignment function).

Cause 1 of 3 - a 4096-segment scan over numeric partition keys returns an empty segment where AWS returns one item.
Emulator: for the scanned segment it answers 200 with Count 0, ScannedCount 0 and no Items, where AWS returns Count 1, ScannedCount 1 and the item whose numeric partition key hashes into that segment. The same fixture diverges on three of its steps, so the miss is not a single boundary item.
Why: a worker assigned that segment concludes its slice is empty and finishes; the item is never read by any worker, so a full parallel scan silently omits rows. For a numeric partition key this is the common high-cardinality case, so the loss scales with the table.
Fix: the Scan operation's segment-assignment logic - an item's segment must be derived from its partition-key hash modulo TotalSegments, for numeric as well as string key types.
Traces: dynamodb-scan-total-segments-4096-pins-number-partition-keys#task#6 (representative), with #task#8 and #task#9 in the same cluster.

Cause 2 of 3 - a segment that should carry two items returns none.
Emulator: answers 200 with Count 0, ScannedCount 0 and no Items for a segment AWS answers with two items (the two rows of one workflow partition). Expected items are present in the table - the preceding steps of the same fixture wrote them - so this is an assignment fault, not a persistence fault.
Why: same as Cause 1 - the worker for this segment reports an empty slice and the two rows are dropped from the reassembled scan.
Fix: the Scan operation's segment-assignment logic, same component as Cause 1, but exercised with string partition keys.
Traces: dynamodb-trajwf-parallel-scan-segment-contract#task#6.

Cause 3 of 3 - the complementary segment returns the WHOLE table instead of its own share.
Emulator: for the segment AWS answers with a single item (Count 1, ScannedCount 1), it answers with all three rows of the table (Count 3, ScannedCount 3), including the two rows that belong to the segment of Cause 2. So the emulator is not splitting at all: one segment absorbs every item and the others come back empty.
Why: unioning the segments now yields each row twice from the over-full segment's perspective and the per-segment Count/ScannedCount a client uses to size or checkpoint its workers is wrong. A client that trusts Segment/TotalSegments to be disjoint will double-process rows - for an idempotency-sensitive consumer (counters, billing, downstream writes) that is a correctness failure, not just a performance one.
Fix: the Scan operation's segment-assignment logic - the per-segment filter must be applied to the candidate set before paging, so that the segments are disjoint and exhaustive.
Traces: dynamodb-trajwf-parallel-scan-segment-contract#task#7.

Adjacent but not covering: the open issue 20261225T043803Z-dynamodb-scan-ignores-partition-key-hash-order-so.md describes Scan ignoring partition-key hash order and notes that parallel-scan segment shares diverge; it owns other clusters in this replay but carries no replay key for these three, so they are filed here.

## Evidence
All three from the simparity-wire-aws-v1 replay (emulator up, 35 divergence clusters; these three carry an empty owned_by and an empty stub_path). All are Scan, status 200 -> 200.

Cause 1 - dynamodb-scan-total-segments-4096-pins-number-partition-keys#task#6 (3 affected steps: #task#6, #task#8, #task#9):
  $.Count:        expected 1, got 0
  $.ScannedCount: expected 1, got 0
  $.Items[0]:     expected {'pk': {'N': '300300'}}, got None (missing)

Cause 2 - dynamodb-trajwf-parallel-scan-segment-contract#task#6:
  $.Count:        expected 2, got 0
  $.ScannedCount: expected 2, got 0
  $.Items[0]:     expected {'workflowId': {'S': 'wf-alpha'}, 'id': {'S': 'web-003'}, ...}, got None (missing)
  $.Items[1]:     expected {'workflowId': {'S': 'wf-alpha'}, 'id': {'S': 'web-001'}, ...}, got None (missing)

Cause 3 - dynamodb-trajwf-parallel-scan-segment-contract#task#7 (the complementary segment of Cause 2):
  $.Count:        expected 1, got 3
  $.ScannedCount: expected 1, got 3
  $.Items[0]:     expected the wf-beta/web-002 row, got the wf-alpha/web-001 row
  $.Items[1]:     extra (expected None, got the wf-alpha/web-003 row)
  $.Items[2]:     extra (expected None, got the wf-beta/web-002 row)

Causes 2 and 3 are two segments of the same table in the same fixture, and together show the shape of the fault directly: the rows AWS places in segment #task#6 are absent there and present in segment #task#7, which returns the entire table.

Model grounding (services/service-com-amazonaws-dynamodb-dynamodb-20120810/smithy-model/com-amazonaws-dynamodb-dynamodb-20120810.json): Scan.Segment -> ScanSegment, integer @range {min 0, max 999999}; Scan.TotalSegments -> ScanTotalSegments, integer @range {min 1, max 1000000}; ScanOutput members Items (ItemList), Count (Integer, default 0), ScannedCount (Integer, default 0).

## Steps to Reproduce
1. git clone the repo and boot the emulator built from it.
2. Replay the simparity-wire-aws-v1 wire corpus.
3. Cause 1: replay fixture dynamodb-scan-total-segments-4096-pins-number-partition-keys steps task#6, task#8 and task#9 - a Scan with TotalSegments 4096 over a table with numeric partition keys. The segment that should carry the item answers Count 0 with no Items.
4. Cause 2: replay fixture dynamodb-trajwf-parallel-scan-segment-contract step task#6 - a parallel Scan segment that should carry two rows answers Count 0 with no Items.
5. Cause 3: replay the same fixture's step task#7 - the complementary segment answers Count 3 with every row of the table instead of its own single row.
6. Union the segments of steps 4 and 5: rows are both missing from one segment and duplicated into the other, so the reassembled parallel scan does not equal the table.
