use axum::http::{header, StatusCode};
use serde_json::Value;

use crate::review::{
    test_support::{
        response_text, CommentBuilder, ReviewTestHarness, SnapshotBuilder, TempWorktree,
    },
    types::{ReviewRecord, SectionKey, Severity},
};

fn export_http_fixture(prefix: &str) -> (TempWorktree, ReviewTestHarness) {
    let wt = TempWorktree::new(prefix);
    wt.write(
        "docs/guide.md",
        b"# First\nfirst body\n# Second\nsecond body\n",
    );
    let ws = SnapshotBuilder::new()
        .branch("refs/heads/feat")
        .tracked(["docs/guide.md"])
        .modified("docs/guide.md")
        .build(wt.root());
    let sha = "a".repeat(40);
    let mut record = ReviewRecord::new(wt.root(), ws.branch.clone());
    record.section_orders.insert(
        "docs/guide.md".to_owned(),
        vec![
            SectionKey {
                heading_path: vec!["Second".to_owned()],
                occurrence: 0,
            },
            SectionKey {
                heading_path: vec!["First".to_owned()],
                occurrence: 0,
            },
        ],
    );
    record.comments = vec![
        CommentBuilder::new("d1")
            .severity(Severity::Blocker)
            .body("draft hidden")
            .section("docs/guide.md", &["First"], 0)
            .anchor_hash("hd")
            .snippet("draft")
            .created_at("2026-12-26T00:00:01Z")
            .build(),
        CommentBuilder::new("02")
            .severity(Severity::Blocker)
            .published(&sha)
            .section("docs/guide.md", &["Second"], 0)
            .anchor_hash("h2")
            .snippet("second body")
            .created_at("2026-12-26T00:00:02Z")
            .build(),
        CommentBuilder::new("01")
            .severity(Severity::Blocker)
            .published(&sha)
            .section("docs/guide.md", &["First"], 0)
            .anchor_hash("h1")
            .snippet("first body")
            .created_at("2026-12-26T00:00:03Z")
            .build(),
    ];
    let harness = ReviewTestHarness::with_record(ws, record);
    (wt, harness)
}

#[tokio::test]
async fn export_http_route_then_rejects_unauthenticated_and_invalid_format() {
    let (_wt, harness) = export_http_fixture("export-http-errors");

    let unauth = harness.unauthed_get("/review/export").await;
    assert_eq!(unauth.status(), StatusCode::UNAUTHORIZED);

    let (bad_status, bad_json) = harness.get_json("/review/export?format=yaml").await;
    assert_eq!(bad_status, StatusCode::BAD_REQUEST);
    assert_eq!(bad_json["error"], "invalid_format");
}

#[tokio::test]
async fn export_http_route_then_serves_markdown_and_json_in_live_section_order() {
    let (_wt, harness) = export_http_fixture("export-http-formats");

    let mut default_md = None;
    for (uri, expected_ct) in [
        ("/review/export", "text/markdown; charset=utf-8"),
        (
            "/review/export?format=markdown",
            "text/markdown; charset=utf-8",
        ),
        ("/review/export?format=json", "application/json"),
    ] {
        let res = harness.get(uri).await;
        assert_eq!(res.status(), StatusCode::OK, "uri {uri}");
        assert_eq!(
            res.headers()
                .get(header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok()),
            Some(expected_ct),
            "uri {uri}"
        );
        let body = response_text(res).await;
        if expected_ct == "application/json" {
            let json: Value = serde_json::from_str(&body).unwrap();
            assert_eq!(json["schema_version"], 1);
            let ids: Vec<&str> = json["comments"]
                .as_array()
                .unwrap()
                .iter()
                .map(|c| c["id"].as_str().unwrap())
                .collect();
            assert_eq!(ids, vec!["01", "02"]);
        } else {
            assert!(body.starts_with("# Review Comments\n"));
            assert!(!body.contains("draft hidden"));
            assert!(body.find("§ First").unwrap() < body.find("§ Second").unwrap());
            if let Some(expected) = &default_md {
                assert_eq!(&body, expected);
            } else {
                default_md = Some(body);
            }
        }
    }
}
