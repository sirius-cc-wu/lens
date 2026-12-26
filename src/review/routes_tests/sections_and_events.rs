use std::time::Duration;

use axum::{body::HttpBody, http::StatusCode};
use serde_json::json;

use crate::review::{
    containment::MAX_REVIEW_FILE_BYTES,
    state::ReviewEvent,
    test_support::{
        mark_file_req, mark_section_req, ReviewTestHarness, SnapshotBuilder, TempWorktree,
    },
    types::BranchKey,
};

fn mark_reviewed_fixture(prefix: &str) -> (TempWorktree, ReviewTestHarness) {
    let wt = TempWorktree::new(prefix);
    wt.write("docs/spec.md", b"# One\nA\n# Two\nB\n");
    wt.write(
        "docs/big.md",
        &vec![b'x'; MAX_REVIEW_FILE_BYTES as usize + 1],
    );
    wt.write("docs/bin.md", &[0u8, 1, 2]);
    wt.write("src/lib.rs", b"fn main() {}\n");
    let ws = SnapshotBuilder::new()
        .tracked(["docs/spec.md", "docs/big.md", "docs/bin.md", "src/lib.rs"])
        .modified("docs/spec.md")
        .deleted("docs/deleted.md")
        .modified("docs/big.md")
        .modified("docs/bin.md")
        .modified("src/lib.rs")
        .build(wt.root());
    let harness = ReviewTestHarness::new(ws);
    (wt, harness)
}

#[tokio::test]
async fn mark_reviewed_section_and_file_then_update_counts_and_rollback_on_save_failure() {
    let (_wt, harness) = mark_reviewed_fixture("routes-mark-ok");

    let (status, sec_json) = harness
        .post_json(
            "/review/sections/reviewed",
            mark_section_req("docs/spec.md", &["One"], 0, 1),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(sec_json["section_counts"]["reviewed"], 1);
    assert_eq!(sec_json["section_counts"]["unreviewed"], 1);

    let (_, files_json) = harness.get_json("/review/files").await;
    let spec_entry = files_json["specs_and_docs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["path"] == "docs/spec.md")
        .expect("docs/spec.md should appear in specs_and_docs");
    assert_eq!(spec_entry["section_counts"]["reviewed"], 1);

    harness.store().set_fail_save(true);
    let (fail_status, _) = harness
        .post_json(
            "/review/sections/reviewed",
            mark_file_req("docs/spec.md", 1),
        )
        .await;
    assert_eq!(fail_status, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(
        harness
            .state()
            .record_snapshot()
            .sections
            .get("docs/spec.md")
            .unwrap()
            .len(),
        1
    );
    harness.store().set_fail_save(false);

    let (file_status, file_json) = harness
        .post_json(
            "/review/sections/reviewed",
            mark_file_req("docs/spec.md", 1),
        )
        .await;
    assert_eq!(file_status, StatusCode::OK);
    assert_eq!(file_json["section_counts"]["reviewed"], 2);
}

#[tokio::test]
async fn mark_reviewed_invalid_requests_then_return_expected_status_and_error_code() {
    let (_wt, harness) = mark_reviewed_fixture("routes-mark-errors");

    let matrix = [
        (
            "POST",
            "/review/sections/reviewed",
            mark_file_req("src/lib.rs", 1),
            StatusCode::BAD_REQUEST,
            "invalid_scope",
        ),
        (
            "POST",
            "/review/sections/reviewed",
            mark_file_req("docs/deleted.md", 1),
            StatusCode::BAD_REQUEST,
            "invalid_scope",
        ),
        (
            "POST",
            "/review/sections/reviewed",
            mark_file_req("docs/big.md", 1),
            StatusCode::BAD_REQUEST,
            "invalid_scope",
        ),
        (
            "POST",
            "/review/sections/reviewed",
            mark_file_req("docs/bin.md", 1),
            StatusCode::BAD_REQUEST,
            "invalid_scope",
        ),
        (
            "POST",
            "/review/sections/reviewed",
            mark_section_req("docs/spec.md", &["Missing"], 0, 1),
            StatusCode::BAD_REQUEST,
            "unknown_section",
        ),
        (
            "POST",
            "/review/sections/reviewed",
            json!({ "path": "docs/spec.md", "scope": { "kind": "lines" }, "snapshot_id": 1 }),
            StatusCode::BAD_REQUEST,
            "invalid_scope",
        ),
        (
            "POST",
            "/review/sections/reviewed",
            mark_file_req("../x.md", 1),
            StatusCode::NOT_FOUND,
            "not_found",
        ),
        (
            "POST",
            "/review/sections/reviewed",
            mark_file_req("docs/missing.md", 1),
            StatusCode::NOT_FOUND,
            "not_found",
        ),
        (
            "POST",
            "/review/sections/reviewed",
            mark_file_req("docs/spec.md", 99),
            StatusCode::CONFLICT,
            "snapshot_mismatch",
        ),
    ];

    for (method, uri, body, expected_status, expected_error) in matrix {
        let (status, json) = harness.send_json(method, uri, body.clone()).await;
        assert_eq!(status, expected_status, "payload {body}");
        assert_eq!(json["error"], expected_error, "payload {body}");
    }

    let (malformed_status, malformed_json) = harness
        .post_raw("/review/sections/reviewed", "{not-json")
        .await;
    assert_eq!(malformed_status, StatusCode::BAD_REQUEST);
    assert_eq!(malformed_json["error"], "invalid_scope");

    harness
        .state()
        .freeze_branch(0, BranchKey::named("refs/heads/other").unwrap());
    let (frozen_status, frozen_json) = harness
        .post_json(
            "/review/sections/reviewed",
            mark_file_req("docs/spec.md", 1),
        )
        .await;
    assert_eq!(frozen_status, StatusCode::CONFLICT);
    assert_eq!(frozen_json["error"], "branch_changed");
}

#[tokio::test]
async fn marking_older_snapshot_then_reports_updated_on_head_and_enforces_viewed_cache() {
    let wt = TempWorktree::new("routes-old-snapshot");
    wt.write("docs/spec.md", b"# One\nVersion 1\n");
    wt.write("docs/cached.md", b"# Cached\nUnchanged\n");
    wt.write("docs/uncached.md", b"# Uncached\nUnchanged\n");
    let snap1 = SnapshotBuilder::new()
        .tracked(["docs/spec.md", "docs/cached.md", "docs/uncached.md"])
        .modified("docs/spec.md")
        .build(wt.root());
    let harness = ReviewTestHarness::new(snap1.clone());

    let (cached_status, _) = harness
        .get_json("/review/view/docs/cached.md?snapshot_id=1&format=json")
        .await;
    assert_eq!(cached_status, StatusCode::OK);

    wt.write("docs/spec.md", b"# One\nVersion 2\n");
    harness.push_snapshot(snap1);

    let (mark_status, _) = harness
        .post_json(
            "/review/sections/reviewed",
            mark_section_req("docs/spec.md", &["One"], 0, 1),
        )
        .await;
    assert_eq!(mark_status, StatusCode::OK);

    let (_, head_json) = harness
        .get_json("/review/view/docs/spec.md?format=json")
        .await;
    assert_eq!(head_json["sections"][0]["status"], "updated");

    let (still_ok, _) = harness
        .get_json("/review/view/docs/cached.md?snapshot_id=1&format=json")
        .await;
    assert_eq!(still_ok, StatusCode::OK);

    let (uncached_status, _) = harness
        .get_json("/review/view/docs/uncached.md?snapshot_id=1&format=json")
        .await;
    assert_eq!(uncached_status, StatusCode::CONFLICT);

    let (unauth_status, _) = harness
        .get_json("/review/view/docs/secret.md?snapshot_id=1&format=json")
        .await;
    assert_eq!(unauth_status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn events_stream_then_emits_formatted_sse_frames_for_worktree_branch_and_sync() {
    let wt = TempWorktree::new("routes-sse-frames");
    let ws = SnapshotBuilder::new()
        .branch("refs/heads/feat-a")
        .build(wt.root());
    let harness = ReviewTestHarness::new(ws);

    let response = harness.get("/review/events").await;
    assert_eq!(response.status(), StatusCode::OK);
    let mut body = response.into_body();

    harness.state().publish_event(ReviewEvent::WorktreeUpdated {
        snapshot_id: 2,
        head_sha: "b".repeat(40),
        short_head: "bbbbbbb".to_owned(),
        head_changed: true,
        changed_file_count: 3,
        updated_section_count: 2,
    });
    harness.state().publish_event(ReviewEvent::BranchChanged {
        old_branch: "refs/heads/feat-a".to_owned(),
        new_branch: "refs/heads/feat-b".to_owned(),
    });
    harness.state().publish_event(ReviewEvent::StateSynced);

    let mut collected = String::new();
    while !collected.contains("event:state_synced\n") {
        let chunk = tokio::time::timeout(Duration::from_secs(2), body.data())
            .await
            .expect("sse frame should arrive within timeout")
            .expect("sse stream should remain open")
            .expect("sse chunk should decode");
        collected.push_str(&String::from_utf8_lossy(&chunk));
    }

    assert!(collected.contains("event:worktree_updated\n"));
    assert!(collected.contains(&format!(
        r#"data:{{"snapshot_id":2,"head_sha":"{}","short_head":"bbbbbbb","head_changed":true,"changed_file_count":3,"updated_section_count":2}}"#,
        "b".repeat(40)
    )));
    assert!(collected.contains("event:branch_changed\n"));
    assert!(collected
        .contains(r#"data:{"old_branch":"refs/heads/feat-a","new_branch":"refs/heads/feat-b"}"#));
    assert!(collected.contains("event:state_synced\ndata:{}"));
}
