use axum::http::StatusCode;
use serde_json::json;

use crate::review::{
    comments::{hash_sha256_hex, normalize_newlines, split_normalized_lines},
    test_support::{
        file_comment_req, lines_comment_req, section_comment_req, FixedClock, ReviewTestHarness,
        SnapshotBuilder, TempWorktree,
    },
};

fn auth_fixture(prefix: &str) -> (TempWorktree, ReviewTestHarness) {
    let wt = TempWorktree::new(prefix);
    wt.write("docs/auth.md", b"# One\nFirst body.\n# Two\nSecond body.\n");
    wt.write("lib/auth.rs", b"fn one() {}\r\nfn two() {}\r\n");
    let ws = SnapshotBuilder::new()
        .tracked(["docs/auth.md", "lib/auth.rs"])
        .modified("docs/auth.md")
        .modified("lib/auth.rs")
        .build(wt.root());
    let harness = ReviewTestHarness::with_clock(ws, FixedClock::new("2026-12-26T01:02:03Z"));
    (wt, harness)
}

#[test]
fn split_normalized_lines_then_handles_empty_trailing_newline_and_crlf() {
    assert_eq!(
        split_normalized_lines(&normalize_newlines("")),
        Vec::<&str>::new()
    );
    assert_eq!(split_normalized_lines(&normalize_newlines("\n")), vec![""]);
    assert_eq!(
        split_normalized_lines(&normalize_newlines("a\n")),
        vec!["a"]
    );
    assert_eq!(
        split_normalized_lines(&normalize_newlines("a\nb")),
        vec!["a", "b"]
    );
    assert_eq!(
        split_normalized_lines(&normalize_newlines("a\nb\n")),
        vec!["a", "b"]
    );
    assert_eq!(
        split_normalized_lines(&normalize_newlines("a\r\nb\r\n")),
        vec!["a", "b"]
    );
}

#[tokio::test]
async fn creating_section_and_lines_drafts_then_trims_body_and_captures_hash_and_snippet() {
    let (_wt, harness) = auth_fixture("comments-create");

    let (sec_status, sec) = harness
        .post_json(
            "/review/comments",
            section_comment_req(
                "docs/auth.md",
                &["Two"],
                0,
                "Blocker",
                "  clarify auth  ",
                1,
            ),
        )
        .await;
    assert_eq!(sec_status, StatusCode::CREATED);
    assert_eq!(sec["state"], "draft");
    assert_eq!(sec["body"], "clarify auth");
    assert_eq!(sec["created_at"], "2026-12-26T01:02:03Z");
    assert!(sec["snapshot_sha"].is_null());
    assert_eq!(sec["orphaned"], false);

    let (lines_status, lines) = harness
        .post_json(
            "/review/comments",
            lines_comment_req("lib/auth.rs", 1, 2, "Question", "check lines", 1),
        )
        .await;
    assert_eq!(lines_status, StatusCode::CREATED);
    assert_eq!(lines["snippet"], "fn one() {}\nfn two() {}");
    assert_eq!(
        lines["anchor_hash"].as_str().unwrap(),
        hash_sha256_hex("fn one() {}\nfn two() {}")
    );
}

#[tokio::test]
async fn editing_and_deleting_draft_then_updates_or_removes_comment() {
    let (_wt, harness) = auth_fixture("comments-edit-del");
    let (_, created) = harness
        .post_json(
            "/review/comments",
            section_comment_req("docs/auth.md", &["Two"], 0, "Blocker", "initial", 1),
        )
        .await;
    let id = created["id"].as_str().unwrap();

    let (patch_status, patched) = harness
        .patch_json(
            &format!("/review/comments/{id}"),
            json!({ "body": "updated text", "severity": "Nit" }),
        )
        .await;
    assert_eq!(patch_status, StatusCode::OK);
    assert_eq!(patched["body"], "updated text");
    assert_eq!(patched["severity"], "Nit");

    let (del_status, deleted) = harness.delete(&format!("/review/comments/{id}")).await;
    assert_eq!(del_status, StatusCode::OK);
    assert_eq!(deleted["deleted"], id);

    let (list_status, listed) = harness.get_json("/review/comments").await;
    assert_eq!(list_status, StatusCode::OK);
    assert_eq!(listed.as_array().unwrap().len(), 0);
}

#[tokio::test]
async fn publishing_comment_twice_then_is_idempotent_and_blocks_edit_and_delete() {
    let (wt, harness) = auth_fixture("comments-publish-idemp");
    let (_, created) = harness
        .post_json(
            "/review/comments",
            section_comment_req("docs/auth.md", &["Two"], 0, "Nit", "updated text", 1),
        )
        .await;
    let id = created["id"].as_str().unwrap();

    let (pub1_status, published) = harness
        .post_json(
            &format!("/review/comments/{id}/publish"),
            json!({ "snapshot_id": 1 }),
        )
        .await;
    assert_eq!(pub1_status, StatusCode::OK);
    assert_eq!(published["state"], "published");
    assert_eq!(published["snapshot_sha"], "a".repeat(40));

    let next_ws = SnapshotBuilder::new()
        .head_sha("b".repeat(40))
        .tracked(["docs/auth.md", "lib/auth.rs"])
        .modified("docs/auth.md")
        .build(wt.root());
    harness.push_snapshot(next_ws);

    let (pub2_status, republished) = harness
        .post_json(
            &format!("/review/comments/{id}/publish"),
            json!({ "snapshot_id": 2 }),
        )
        .await;
    assert_eq!(pub2_status, StatusCode::OK);
    assert_eq!(republished["snapshot_sha"], "a".repeat(40));
    assert_eq!(republished["snippet"], published["snippet"]);

    let (edit_status, _) = harness
        .patch_json(&format!("/review/comments/{id}"), json!({ "body": "nope" }))
        .await;
    assert_eq!(edit_status, StatusCode::CONFLICT);
    let (del_status, _) = harness.delete(&format!("/review/comments/{id}")).await;
    assert_eq!(del_status, StatusCode::CONFLICT);

    let (_, listed) = harness.get_json("/review/comments").await;
    assert_eq!(listed.as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn concurrent_publish_and_edit_then_preserve_idempotency_lww_and_conflict() {
    let wt = TempWorktree::new("comments-concurrency");
    wt.write("lib/app.rs", b"fn run() {}\n");
    let ws = SnapshotBuilder::new()
        .tracked(["lib/app.rs"])
        .modified("lib/app.rs")
        .build(wt.root());
    let harness = ReviewTestHarness::new(ws);

    let (_, created) = harness
        .post_json(
            "/review/comments",
            file_comment_req("lib/app.rs", "Blocker", "initial", 1),
        )
        .await;
    let id = created["id"].as_str().unwrap().to_owned();

    let edit_uri = format!("/review/comments/{id}");
    let ((e1, _), (e2, _)) = tokio::join!(
        harness.patch_json(&edit_uri, json!({ "body": "edit one" })),
        harness.patch_json(&edit_uri, json!({ "body": "edit two" })),
    );
    assert_eq!(e1, StatusCode::OK);
    assert_eq!(e2, StatusCode::OK);
    let body_after = harness.state().record.read().unwrap().comments[0]
        .body
        .as_str()
        .to_owned();
    assert!(body_after == "edit one" || body_after == "edit two");

    let publish_uri = format!("/review/comments/{id}/publish");
    let ((p1, _), (p2, _)) = tokio::join!(
        harness.post_json(&publish_uri, json!({ "snapshot_id": 1 })),
        harness.post_json(&publish_uri, json!({ "snapshot_id": 1 })),
    );
    assert_eq!(p1, StatusCode::OK);
    assert_eq!(p2, StatusCode::OK);
    assert_eq!(harness.state().record.read().unwrap().comments.len(), 1);

    let (late_status, _) = harness
        .patch_json(
            &format!("/review/comments/{id}"),
            json!({ "body": "too late" }),
        )
        .await;
    assert_eq!(late_status, StatusCode::CONFLICT);
}

#[tokio::test]
async fn publish_all_then_transitions_only_drafts_and_preserves_existing_published_sha() {
    let wt = TempWorktree::new("comments-publish-all");
    wt.write("lib/a.rs", b"fn a() {}\n");
    let ws1 = SnapshotBuilder::new()
        .tracked(["lib/a.rs"])
        .modified("lib/a.rs")
        .build(wt.root());
    let harness = ReviewTestHarness::new(ws1);

    let (_, c1) = harness
        .post_json(
            "/review/comments",
            file_comment_req("lib/a.rs", "Blocker", "first", 1),
        )
        .await;
    let c1_id = c1["id"].as_str().unwrap().to_owned();
    harness
        .post_json(
            &format!("/review/comments/{c1_id}/publish"),
            json!({ "snapshot_id": 1 }),
        )
        .await;

    let (_, c2) = harness
        .post_json(
            "/review/comments",
            lines_comment_req("lib/a.rs", 1, 1, "Nit", "second", 1),
        )
        .await;
    let c2_id = c2["id"].as_str().unwrap().to_owned();

    let ws2 = SnapshotBuilder::new()
        .head_sha("b".repeat(40))
        .tracked(["lib/a.rs"])
        .modified("lib/a.rs")
        .build(wt.root());
    harness.push_snapshot(ws2);

    let (status, payload) = harness
        .post_json("/review/comments/publish-all", json!({ "snapshot_id": 2 }))
        .await;
    assert_eq!(status, StatusCode::OK);
    let published = payload["published"].as_array().unwrap();
    assert_eq!(published.len(), 1);
    assert_eq!(published[0]["id"], c2_id);
    assert_eq!(published[0]["snapshot_sha"], "b".repeat(40));

    let saved = harness
        .store()
        .last_saved()
        .expect("store should persist publish-all");
    let first = saved
        .comments
        .iter()
        .find(|c| c.id.as_str() == c1_id)
        .unwrap();
    assert_eq!(first.snapshot_sha().unwrap().as_str(), "a".repeat(40));
}
