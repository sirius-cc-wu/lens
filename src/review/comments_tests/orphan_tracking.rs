use axum::http::StatusCode;
use serde_json::json;

use crate::review::test_support::{
    lines_comment_req, section_comment_req, ReviewTestHarness, SnapshotBuilder, TempWorktree,
};

#[tokio::test]
async fn non_head_comments_then_mark_orphaned_against_head_and_propagate_to_sidebar_and_export() {
    let wt = TempWorktree::new("comments-non-head-orphan");
    wt.write(
        "docs/spec.md",
        b"# One\nFirst body.\n# Two\nOriginal section.\n",
    );
    wt.write("lib/unchanged.rs", b"fn original() {}\n");
    let ws1 = SnapshotBuilder::new()
        .tracked(["docs/spec.md", "lib/unchanged.rs"])
        .modified("docs/spec.md")
        .modified("lib/unchanged.rs")
        .build(wt.root());
    let harness = ReviewTestHarness::new(ws1);

    wt.write(
        "docs/spec.md",
        b"# One\nFirst body.\n# Two\nModified section.\n# Three\nAdded.\n",
    );
    wt.write("lib/unchanged.rs", b"fn rewritten() {}\n");
    let ws2 = SnapshotBuilder::new()
        .head_sha("b".repeat(40))
        .tracked(["docs/spec.md", "lib/unchanged.rs"])
        .modified("docs/spec.md")
        .build(wt.root());
    harness.push_snapshot(ws2);

    let (sec_status, sec) = harness
        .post_json(
            "/review/comments",
            section_comment_req("docs/spec.md", &["Two"], 0, "Blocker", "section note", 1),
        )
        .await;
    assert_eq!(sec_status, StatusCode::CREATED);
    let sec_id = sec["id"].as_str().unwrap().to_owned();
    let sec_snippet = sec["snippet"].as_str().unwrap().to_owned();
    assert_eq!(sec["orphaned"], true);
    assert!(sec_snippet.contains("Original section."));

    let (line_status, line) = harness
        .post_json(
            "/review/comments",
            lines_comment_req("lib/unchanged.rs", 1, 1, "Question", "line note", 1),
        )
        .await;
    assert_eq!(line_status, StatusCode::CREATED);
    let line_id = line["id"].as_str().unwrap().to_owned();
    assert_eq!(line["orphaned"], true);
    assert_eq!(line["snippet"], "fn original() {}");

    let section_order = harness
        .state()
        .record_snapshot()
        .section_orders
        .get("docs/spec.md")
        .cloned()
        .unwrap();
    assert_eq!(section_order.len(), 3);
    assert_eq!(section_order[2].heading_path, vec!["Three".to_owned()]);

    for comment_id in [&sec_id, &line_id] {
        let (pub_status, body) = harness
            .post_json(
                &format!("/review/comments/{comment_id}/publish"),
                json!({ "snapshot_id": 1 }),
            )
            .await;
        assert_eq!(pub_status, StatusCode::OK);
        assert_eq!(body["snapshot_sha"], "a".repeat(40));
        assert_eq!(body["orphaned"], true);
    }

    assert_orphan_visibility(&harness, &sec_snippet).await;
}

async fn assert_orphan_visibility(harness: &ReviewTestHarness, sec_snippet: &str) {
    let (_, listed) = harness.get_json("/review/comments").await;
    let listed_items = listed.as_array().unwrap();
    assert_eq!(listed_items.len(), 2);
    for item in listed_items {
        assert_eq!(item["orphaned"], true);
        assert_eq!(item["snapshot_sha"], "a".repeat(40));
    }
    assert_eq!(listed_items[0]["snippet"], sec_snippet);
    assert_eq!(listed_items[1]["snippet"], "fn original() {}");

    let (_, files) = harness.get_json("/review/files").await;
    assert_eq!(files["specs_and_docs"][0]["path"], "docs/spec.md");
    assert_eq!(files["specs_and_docs"][0]["orphaned_count"], 1);

    let (_, exported) = harness.get_json("/review/export?format=json").await;
    let exported_comments = exported["comments"].as_array().unwrap();
    assert_eq!(exported_comments.len(), 2);
    for item in exported_comments {
        assert_eq!(item["orphaned"], true);
        assert_eq!(item["snapshot_sha"], "a".repeat(40));
    }
    assert_eq!(exported_comments[0]["snippet"], sec_snippet);
    assert_eq!(exported_comments[1]["snippet"], "fn original() {}");
}
