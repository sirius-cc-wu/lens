use std::time::Duration;

use axum::http::StatusCode;
use serde_json::json;

use crate::review::{
    snapshot::build_review_snapshot,
    state::ReviewEvent,
    test_support::{
        file_comment_req, lines_comment_req, section_comment_req, ReviewTestHarness,
        SnapshotBuilder, TempWorktree,
    },
    types::BranchKey,
};

fn resolve_fixture(prefix: &str) -> (TempWorktree, ReviewTestHarness) {
    let wt = TempWorktree::new(prefix);
    wt.write("docs/spec.md", b"# One\nOriginal text.\n");
    wt.write("src/app.rs", b"fn one() {}\nfn two() {}\n");
    let ws = SnapshotBuilder::new()
        .tracked(["docs/spec.md", "src/app.rs"])
        .modified("docs/spec.md")
        .modified("src/app.rs")
        .build(wt.root());
    let harness = ReviewTestHarness::new(ws);
    (wt, harness)
}

#[tokio::test]
async fn resolve_and_reopen_then_toggle_idempotently_and_emit_events_only_on_change() {
    let (_wt, harness) = resolve_fixture("comments-resolve-idemp");
    let (_, created) = harness
        .post_json(
            "/review/comments",
            lines_comment_req("src/app.rs", 1, 2, "Question", "check logic", 1),
        )
        .await;
    let id = created["id"].as_str().unwrap().to_owned();
    let (_, published) = harness
        .post_json(
            &format!("/review/comments/{id}/publish"),
            json!({ "snapshot_id": 1 }),
        )
        .await;
    assert_eq!(published["resolved"], false);

    let saves_before = harness.store().saved_records().len();
    let mut events_rx = harness.state().subscribe_events();

    let (noop_status, noop_body) = harness
        .post_json(
            &format!("/review/comments/{id}/resolve"),
            json!({ "resolved": false }),
        )
        .await;
    assert_eq!(noop_status, StatusCode::OK);
    assert_eq!(noop_body["resolved"], false);
    assert_eq!(harness.store().saved_records().len(), saves_before);
    assert!(
        tokio::time::timeout(Duration::from_millis(50), events_rx.recv())
            .await
            .is_err()
    );

    let (resolve_status, resolved_body) = harness
        .post_json(
            &format!("/review/comments/{id}/resolve"),
            json!({ "resolved": true }),
        )
        .await;
    assert_eq!(resolve_status, StatusCode::OK);
    assert_eq!(resolved_body["resolved"], true);
    assert_eq!(resolved_body["snapshot_sha"], published["snapshot_sha"]);
    assert_eq!(resolved_body["snippet"], published["snippet"]);
    assert_eq!(resolved_body["anchor"], published["anchor"]);
    assert_eq!(resolved_body["body"], published["body"]);
    assert_eq!(resolved_body["severity"], published["severity"]);
    assert_eq!(resolved_body["created_at"], published["created_at"]);
    assert_eq!(resolved_body["orphaned"], published["orphaned"]);
    assert_eq!(harness.store().saved_records().len(), saves_before + 1);
    assert_eq!(events_rx.recv().await.unwrap(), ReviewEvent::StateSynced);

    let (repeat_status, repeat_body) = harness
        .post_json(
            &format!("/review/comments/{id}/resolve"),
            json!({ "resolved": true }),
        )
        .await;
    assert_eq!(repeat_status, StatusCode::OK);
    assert_eq!(repeat_body["resolved"], true);
    assert_eq!(harness.store().saved_records().len(), saves_before + 1);
    assert!(
        tokio::time::timeout(Duration::from_millis(50), events_rx.recv())
            .await
            .is_err()
    );

    let (repub_status, repub_body) = harness
        .post_json(
            &format!("/review/comments/{id}/publish"),
            json!({ "snapshot_id": 1 }),
        )
        .await;
    assert_eq!(repub_status, StatusCode::OK);
    assert_eq!(repub_body["resolved"], true);

    let (reopen_status, reopened_body) = harness
        .post_json(
            &format!("/review/comments/{id}/resolve"),
            json!({ "resolved": false }),
        )
        .await;
    assert_eq!(reopen_status, StatusCode::OK);
    assert_eq!(reopened_body["resolved"], false);
    assert_eq!(harness.store().saved_records().len(), saves_before + 2);
    assert_eq!(events_rx.recv().await.unwrap(), ReviewEvent::StateSynced);
}

#[tokio::test]
async fn resolve_invalid_requests_then_reject_with_expected_status_codes() {
    let (_wt, harness) = resolve_fixture("comments-resolve-errors");
    let (_, draft) = harness
        .post_json(
            "/review/comments",
            file_comment_req("src/app.rs", "Nit", "draft note", 1),
        )
        .await;
    let draft_id = draft["id"].as_str().unwrap().to_owned();

    let (create_resolved_status, create_resolved_err) = harness
        .post_json(
            "/review/comments",
            json!({
                "anchor": { "kind": "file", "path": "src/app.rs" },
                "severity": "Nit",
                "body": "should fail",
                "snapshot_id": 1,
                "resolved": true
            }),
        )
        .await;
    assert_eq!(create_resolved_status, StatusCode::BAD_REQUEST);
    assert_eq!(create_resolved_err["error"], "invalid_comment");

    let (edit_resolved_status, edit_resolved_err) = harness
        .patch_json(
            &format!("/review/comments/{draft_id}"),
            json!({ "body": "updated", "resolved": true }),
        )
        .await;
    assert_eq!(edit_resolved_status, StatusCode::BAD_REQUEST);
    assert_eq!(edit_resolved_err["error"], "invalid_comment");

    let (_, published) = harness
        .post_json(
            "/review/comments",
            section_comment_req("docs/spec.md", &["One"], 0, "Blocker", "pub note", 1),
        )
        .await;
    let pub_id = published["id"].as_str().unwrap().to_owned();
    harness
        .post_json(
            &format!("/review/comments/{pub_id}/publish"),
            json!({ "snapshot_id": 1 }),
        )
        .await;

    for invalid_payload in [
        json!({}),
        json!({ "resolved": null }),
        json!({ "resolved": "true" }),
        json!({ "resolved": 1 }),
        json!({ "resolved": true, "extra": true }),
    ] {
        let (status, err) = harness
            .post_json(
                &format!("/review/comments/{pub_id}/resolve"),
                invalid_payload.clone(),
            )
            .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "payload {invalid_payload}");
        assert_eq!(err["error"], "invalid_comment", "payload {invalid_payload}");
    }

    let (draft_status, draft_err) = harness
        .post_json(
            &format!("/review/comments/{draft_id}/resolve"),
            json!({ "resolved": true }),
        )
        .await;
    assert_eq!(draft_status, StatusCode::CONFLICT);
    assert_eq!(draft_err["error"], "comment_not_published");

    let (draft_reopen_status, draft_reopen_err) = harness
        .post_json(
            &format!("/review/comments/{draft_id}/resolve"),
            json!({ "resolved": false }),
        )
        .await;
    assert_eq!(draft_reopen_status, StatusCode::CONFLICT);
    assert_eq!(draft_reopen_err["error"], "comment_not_published");

    let (resolve_status, _) = harness
        .post_json(
            &format!("/review/comments/{pub_id}/resolve"),
            json!({ "resolved": true }),
        )
        .await;
    assert_eq!(resolve_status, StatusCode::OK);

    let (patch_status, patch_err) = harness
        .patch_json(
            &format!("/review/comments/{pub_id}"),
            json!({ "body": "cannot edit resolved" }),
        )
        .await;
    assert_eq!(patch_status, StatusCode::CONFLICT);
    assert_eq!(patch_err["error"], "comment_published");

    let (delete_status, delete_err) = harness.delete(&format!("/review/comments/{pub_id}")).await;
    assert_eq!(delete_status, StatusCode::CONFLICT);
    assert_eq!(delete_err["error"], "comment_published");

    let unauth_res = harness
        .unauthed_post_json(
            &format!("/review/comments/{pub_id}/resolve"),
            json!({ "resolved": false }),
        )
        .await;
    assert_eq!(unauth_res.status(), StatusCode::UNAUTHORIZED);
    ReviewTestHarness::assert_security_headers(&unauth_res);

    for missing_id in ["deadbeef", "INVALID-ID"] {
        let (status, err) = harness
            .post_json(
                &format!("/review/comments/{missing_id}/resolve"),
                json!({ "resolved": true }),
            )
            .await;
        assert_eq!(status, StatusCode::NOT_FOUND, "id {missing_id}");
        assert_eq!(err["error"], "not_found", "id {missing_id}");
    }

    harness
        .state()
        .freeze_branch(0, BranchKey::named("refs/heads/other").unwrap());
    let (frozen_status, frozen_err) = harness
        .post_json(
            &format!("/review/comments/{pub_id}/resolve"),
            json!({ "resolved": true }),
        )
        .await;
    assert_eq!(frozen_status, StatusCode::CONFLICT);
    assert_eq!(frozen_err["error"], "branch_changed");
}

#[tokio::test]
async fn resolving_orphaned_comment_then_excludes_from_sidebar_count_until_reopened() {
    let wt = TempWorktree::new("comments-resolve-orphan-count");
    wt.write("docs/spec.md", b"# One\nOriginal text.\n");
    let ws1 = SnapshotBuilder::new()
        .tracked(["docs/spec.md"])
        .modified("docs/spec.md")
        .build(wt.root());
    let harness = ReviewTestHarness::new(ws1);

    wt.write("docs/spec.md", b"# One\nChanged text.\n");
    let ws2 = SnapshotBuilder::new()
        .head_sha("b".repeat(40))
        .tracked(["docs/spec.md"])
        .modified("docs/spec.md")
        .build(wt.root());
    harness.push_snapshot(ws2);

    let (_, created) = harness
        .post_json(
            "/review/comments",
            section_comment_req("docs/spec.md", &["One"], 0, "Blocker", "check spec", 1),
        )
        .await;
    let id = created["id"].as_str().unwrap().to_owned();
    assert_eq!(created["orphaned"], true);
    harness
        .post_json(
            &format!("/review/comments/{id}/publish"),
            json!({ "snapshot_id": 1 }),
        )
        .await;

    let (_, before_files) = harness.get_json("/review/files").await;
    assert_eq!(before_files["specs_and_docs"][0]["orphaned_count"], 1);

    let (resolve_status, resolved) = harness
        .post_json(
            &format!("/review/comments/{id}/resolve"),
            json!({ "resolved": true }),
        )
        .await;
    assert_eq!(resolve_status, StatusCode::OK);
    assert_eq!(resolved["orphaned"], true);
    assert_eq!(resolved["resolved"], true);

    let (_, resolved_files) = harness.get_json("/review/files").await;
    assert_eq!(resolved_files["specs_and_docs"][0]["orphaned_count"], 0);

    let (reopen_status, reopened) = harness
        .post_json(
            &format!("/review/comments/{id}/resolve"),
            json!({ "resolved": false }),
        )
        .await;
    assert_eq!(reopen_status, StatusCode::OK);
    assert_eq!(reopened["orphaned"], true);
    assert_eq!(reopened["resolved"], false);

    let (_, reopened_files) = harness.get_json("/review/files").await;
    assert_eq!(reopened_files["specs_and_docs"][0]["orphaned_count"], 1);
}

#[tokio::test]
async fn resolving_active_comment_then_anchor_mutation_marks_orphaned_without_counting_until_reopened(
) {
    let wt = TempWorktree::new("comments-resolve-then-orphan");
    wt.write("docs/spec.md", b"# One\nOriginal text.\n");
    let ws1 = SnapshotBuilder::new()
        .tracked(["docs/spec.md"])
        .modified("docs/spec.md")
        .build(wt.root());
    let harness = ReviewTestHarness::new(ws1);

    let (_, created) = harness
        .post_json(
            "/review/comments",
            section_comment_req("docs/spec.md", &["One"], 0, "Blocker", "check spec", 1),
        )
        .await;
    let id = created["id"].as_str().unwrap().to_owned();
    assert_eq!(created["orphaned"], false);
    harness
        .post_json(
            &format!("/review/comments/{id}/publish"),
            json!({ "snapshot_id": 1 }),
        )
        .await;

    let (resolve_status, resolved) = harness
        .post_json(
            &format!("/review/comments/{id}/resolve"),
            json!({ "resolved": true }),
        )
        .await;
    assert_eq!(resolve_status, StatusCode::OK);
    assert_eq!(resolved["resolved"], true);
    assert_eq!(resolved["orphaned"], false);

    let (_, before_files) = harness.get_json("/review/files").await;
    assert_eq!(before_files["specs_and_docs"][0]["orphaned_count"], 0);

    wt.write("docs/spec.md", b"# One\nChanged text.\n");
    let ws2 = SnapshotBuilder::new()
        .head_sha("b".repeat(40))
        .tracked(["docs/spec.md"])
        .modified("docs/spec.md")
        .build(wt.root());
    let expected_gen = harness.state().read_poll_context().generation;
    let next_id = harness.state().allocate_snapshot_id();
    let committed = harness
        .state()
        .commit_coalesced_snapshot(
            expected_gen,
            build_review_snapshot(next_id, ws2),
            |_prev, next| ReviewEvent::WorktreeUpdated {
                snapshot_id: next.id.get(),
                head_sha: next.head_sha.as_str().to_owned(),
                short_head: next.head_sha.short().to_owned(),
                head_changed: true,
                changed_file_count: 1,
                updated_section_count: 1,
            },
        )
        .await;
    assert!(committed);

    let (_, after_comments) = harness.get_json("/review/comments").await;
    let comment = after_comments
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["id"] == id)
        .unwrap();
    assert_eq!(comment["resolved"], true);
    assert_eq!(comment["orphaned"], true);

    let (_, after_files) = harness.get_json("/review/files").await;
    assert_eq!(after_files["specs_and_docs"][0]["orphaned_count"], 0);

    let (reopen_status, reopened) = harness
        .post_json(
            &format!("/review/comments/{id}/resolve"),
            json!({ "resolved": false }),
        )
        .await;
    assert_eq!(reopen_status, StatusCode::OK);
    assert_eq!(reopened["resolved"], false);
    assert_eq!(reopened["orphaned"], true);

    let (_, reopened_files) = harness.get_json("/review/files").await;
    assert_eq!(reopened_files["specs_and_docs"][0]["orphaned_count"], 1);
}
