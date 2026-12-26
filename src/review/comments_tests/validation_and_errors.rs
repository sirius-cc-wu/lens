use axum::http::StatusCode;
use serde_json::json;

use crate::review::{
    containment::MAX_REVIEW_FILE_BYTES,
    test_support::{
        file_comment_req, lines_comment_req, section_comment_req, ReviewTestHarness,
        SnapshotBuilder, TempWorktree,
    },
    types::{BranchKey, MAX_SNIPPET_CHARS},
};

fn validation_fixture(prefix: &str) -> (TempWorktree, ReviewTestHarness) {
    let wt = TempWorktree::new(prefix);
    wt.write("docs/spec.md", b"# Alpha\nBody\n");
    wt.write("src/empty.rs", b"");
    wt.write("src/code.rs", b"line 1\nline 2\n");
    wt.write("src/diagram.puml", b"@startuml\nA -> B\n@enduml\n");
    wt.write("src/blob.bin", &[0u8, 1, 2]);
    let ws = SnapshotBuilder::new()
        .tracked([
            "docs/spec.md",
            "src/empty.rs",
            "src/code.rs",
            "src/diagram.puml",
            "src/blob.bin",
            "docs/gone.md",
        ])
        .deleted("docs/gone.md")
        .build(wt.root());
    let harness = ReviewTestHarness::new(ws);
    (wt, harness)
}

#[tokio::test]
async fn invalid_comment_requests_then_return_expected_status_and_error_code() {
    let (_wt, harness) = validation_fixture("comments-validation");

    let matrix = [
        (
            "POST",
            "/review/comments",
            section_comment_req("docs/spec.md", &["Alpha"], 0, "Blocker", "   ", 1),
            StatusCode::BAD_REQUEST,
            "invalid_body",
        ),
        (
            "POST",
            "/review/comments",
            section_comment_req("docs/spec.md", &["Alpha"], 0, "Critical", "ok", 1),
            StatusCode::BAD_REQUEST,
            "invalid_comment",
        ),
        (
            "POST",
            "/review/comments",
            lines_comment_req("docs/spec.md", 1, 1, "Nit", "ok", 1),
            StatusCode::BAD_REQUEST,
            "invalid_anchor",
        ),
        (
            "POST",
            "/review/comments",
            file_comment_req("docs/spec.md", "Nit", "ok", 1),
            StatusCode::BAD_REQUEST,
            "invalid_anchor",
        ),
        (
            "POST",
            "/review/comments",
            section_comment_req("src/code.rs", &["A"], 0, "Nit", "ok", 1),
            StatusCode::BAD_REQUEST,
            "invalid_anchor",
        ),
        (
            "POST",
            "/review/comments",
            section_comment_req("docs/spec.md", &["Missing"], 0, "Nit", "ok", 1),
            StatusCode::BAD_REQUEST,
            "unknown_section",
        ),
        (
            "POST",
            "/review/comments",
            lines_comment_req("src/code.rs", 0, 1, "Nit", "ok", 1),
            StatusCode::BAD_REQUEST,
            "invalid_comment",
        ),
        (
            "POST",
            "/review/comments",
            lines_comment_req("src/code.rs", 2, 1, "Nit", "ok", 1),
            StatusCode::BAD_REQUEST,
            "invalid_comment",
        ),
        (
            "POST",
            "/review/comments",
            lines_comment_req("src/code.rs", 1, 5, "Nit", "ok", 1),
            StatusCode::BAD_REQUEST,
            "invalid_line_range",
        ),
        (
            "POST",
            "/review/comments",
            lines_comment_req("src/empty.rs", 1, 1, "Nit", "ok", 1),
            StatusCode::BAD_REQUEST,
            "invalid_line_range",
        ),
        (
            "POST",
            "/review/comments",
            lines_comment_req("src/blob.bin", 1, 1, "Nit", "ok", 1),
            StatusCode::BAD_REQUEST,
            "invalid_anchor",
        ),
        (
            "POST",
            "/review/comments",
            file_comment_req("src/blob.bin", "Nit", "ok", 1),
            StatusCode::BAD_REQUEST,
            "invalid_anchor",
        ),
        (
            "POST",
            "/review/comments",
            section_comment_req("docs/gone.md", &["A"], 0, "Nit", "ok", 1),
            StatusCode::BAD_REQUEST,
            "invalid_anchor",
        ),
        (
            "POST",
            "/review/comments",
            file_comment_req("../outside.md", "Nit", "ok", 1),
            StatusCode::NOT_FOUND,
            "not_found",
        ),
        (
            "POST",
            "/review/comments",
            file_comment_req(".git/config", "Nit", "ok", 1),
            StatusCode::NOT_FOUND,
            "not_found",
        ),
        (
            "POST",
            "/review/comments",
            file_comment_req("docs/unknown.md", "Nit", "ok", 1),
            StatusCode::NOT_FOUND,
            "not_found",
        ),
        (
            "PATCH",
            "/review/comments/deadbeef",
            json!({ "body": "ok" }),
            StatusCode::NOT_FOUND,
            "not_found",
        ),
        (
            "POST",
            "/review/comments",
            file_comment_req("src/code.rs", "Nit", "ok", 99),
            StatusCode::CONFLICT,
            "snapshot_mismatch",
        ),
    ];

    for (method, uri, body, expected_status, expected_error) in matrix {
        let (status, json) = harness.send_json(method, uri, body.clone()).await;
        assert_eq!(status, expected_status, "{method} {uri} {body}");
        assert_eq!(json["error"], expected_error, "{method} {uri} {body}");
    }
}

#[tokio::test]
async fn puml_line_comment_then_creates_draft() {
    let (_wt, harness) = validation_fixture("comments-puml");

    let (created_status, created) = harness
        .post_json(
            "/review/comments",
            lines_comment_req("src/diagram.puml", 1, 2, "Question", "check sequence", 1),
        )
        .await;
    assert_eq!(created_status, StatusCode::CREATED);
    assert_eq!(created["state"], "draft");
}

#[tokio::test]
async fn frozen_branch_comment_creation_then_returns_409_branch_changed() {
    let (_wt, harness) = validation_fixture("comments-frozen");
    harness
        .state()
        .freeze_branch(0, BranchKey::named("refs/heads/other").unwrap());

    let (frozen_status, frozen) = harness
        .post_json(
            "/review/comments",
            file_comment_req("src/code.rs", "Nit", "ok", 1),
        )
        .await;
    assert_eq!(frozen_status, StatusCode::CONFLICT);
    assert_eq!(frozen["error"], "branch_changed");
}

#[tokio::test]
async fn utf8_section_snippet_then_truncates_on_char_boundary_and_rolls_back_on_store_error() {
    let wt = TempWorktree::new("comments-utf8-rollback");
    let long_body = format!("# Intro\n{}\n", "é".repeat(300));
    wt.write("docs/utf8.md", long_body.as_bytes());
    let ws = SnapshotBuilder::new()
        .tracked(["docs/utf8.md"])
        .modified("docs/utf8.md")
        .build(wt.root());
    let harness = ReviewTestHarness::new(ws);

    let (status, created) = harness
        .post_json(
            "/review/comments",
            section_comment_req("docs/utf8.md", &["Intro"], 0, "Nit", "check length", 1),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(
        created["snippet"].as_str().unwrap().chars().count(),
        MAX_SNIPPET_CHARS
    );

    harness.store().set_fail_save(true);
    let (fail_status, _) = harness
        .post_json(
            "/review/comments",
            section_comment_req(
                "docs/utf8.md",
                &["Intro"],
                0,
                "Blocker",
                "should rollback",
                1,
            ),
        )
        .await;
    assert_eq!(fail_status, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(harness.state().record_snapshot().comments.len(), 1);
    assert_eq!(harness.store().saved_records().len(), 1);
}

#[tokio::test]
async fn oversized_file_comment_then_returns_400_invalid_anchor() {
    let wt = TempWorktree::new("comments-oversized");
    wt.write(
        "lib/huge.rs",
        &vec![b'a'; MAX_REVIEW_FILE_BYTES as usize + 1],
    );
    let ws = SnapshotBuilder::new()
        .tracked(["lib/huge.rs"])
        .modified("lib/huge.rs")
        .build(wt.root());
    let harness = ReviewTestHarness::new(ws);

    let (oversized_status, oversized) = harness
        .post_json(
            "/review/comments",
            file_comment_req("lib/huge.rs", "Blocker", "too big", 1),
        )
        .await;
    assert_eq!(oversized_status, StatusCode::BAD_REQUEST);
    assert_eq!(oversized["error"], "invalid_anchor");
}

#[tokio::test]
async fn unknown_snapshot_publish_then_returns_409_snapshot_mismatch() {
    let wt = TempWorktree::new("comments-publish-mismatch");
    wt.write("lib/a.rs", b"fn a() {}\n");
    let ws = SnapshotBuilder::new()
        .tracked(["lib/a.rs"])
        .modified("lib/a.rs")
        .build(wt.root());
    let harness = ReviewTestHarness::new(ws);

    let (_, created) = harness
        .post_json(
            "/review/comments",
            file_comment_req("lib/a.rs", "Nit", "draft", 1),
        )
        .await;
    let id = created["id"].as_str().unwrap();

    for uri in [
        format!("/review/comments/{id}/publish"),
        "/review/comments/publish-all".to_owned(),
    ] {
        let (status, json) = harness.post_json(&uri, json!({ "snapshot_id": 99 })).await;
        assert_eq!(status, StatusCode::CONFLICT, "uri {uri}");
        assert_eq!(json["error"], "snapshot_mismatch", "uri {uri}");
    }
}
