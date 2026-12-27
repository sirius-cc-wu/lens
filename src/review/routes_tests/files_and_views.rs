use std::{ffi::CString, fs, os::unix::ffi::OsStrExt, os::unix::fs::symlink};

use axum::http::StatusCode;

use crate::review::{
    containment::MAX_REVIEW_FILE_BYTES,
    page::diagram_key,
    test_support::{response_text, ReviewTestHarness, SnapshotBuilder, TempWorktree, TEST_TOKEN},
    BaseObject, BaseUnavailableReason,
};

#[tokio::test]
async fn unauthenticated_requests_including_unknown_paths_then_return_401_with_headers() {
    let wt = TempWorktree::new("routes-unauth");
    let harness = ReviewTestHarness::new(SnapshotBuilder::new().build(wt.root()));
    for path in [
        "/",
        "/review/files",
        "/review/view/docs/a.md",
        "/review/diagrams/1/0123456789abcdef",
        "/review/events",
        "/review-ui.js",
        "/review-diff.js",
        "/review-lightbox.js",
        "/review.js",
        "/review-preservation.js",
        "/review-sse.js",
        "/review-comments.js",
        "/review-export-modal.js",
        "/review.css",
        "/viewer-media.js",
        "/document-content.css",
        "/katex.css",
        "/katex.js",
        "/mermaid.js",
        "/no-such-route",
    ] {
        let res = harness.unauthed_get(path).await;
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED, "path {path}");
        ReviewTestHarness::assert_security_headers(&res);
    }
}

#[tokio::test]
async fn review_files_then_sorts_docs_first_with_renamed_old_path() {
    let wt = TempWorktree::new("routes-docs-first");
    let ws = SnapshotBuilder::new()
        .branch("refs/heads/feat")
        .added("tests/app.rs")
        .modified("src/lib.rs")
        .modified("README.MD")
        .added("docs/proposals/p.md")
        .modified("docs/decisions/adr-001.md")
        .modified("docs/architecture/a.md")
        .renamed("docs/requirements/z.md", "docs/old.md")
        .deleted("docs/requirements/a.md")
        .added("diagrams/flow.PUML")
        .build(wt.root());
    let harness = ReviewTestHarness::new(ws);
    let res = harness.get("/review/files").await;
    assert_eq!(res.status(), StatusCode::OK);
    ReviewTestHarness::assert_security_headers(&res);
    let json: serde_json::Value = serde_json::from_str(&response_text(res).await).unwrap();
    assert_eq!(json["base"], "origin/main");
    assert_eq!(json["branch"], "refs/heads/feat");
    assert_eq!(json["snapshot_id"], 1);
    assert_eq!(json["short_head"], "aaaaaaa");
    assert_eq!(json["branch_frozen"], false);
    let docs: Vec<&str> = json["specs_and_docs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["path"].as_str().unwrap())
        .collect();
    assert_eq!(
        docs,
        vec![
            "docs/requirements/a.md",
            "docs/requirements/z.md",
            "docs/architecture/a.md",
            "docs/decisions/adr-001.md",
            "docs/proposals/p.md",
            "README.MD",
            "diagrams/flow.PUML",
        ]
    );
    assert_eq!(json["specs_and_docs"][1]["status"], "renamed");
    assert_eq!(json["specs_and_docs"][1]["old_path"], "docs/old.md");
    assert_eq!(json["specs_and_docs"][0]["status"], "deleted");
    assert!(json["specs_and_docs"][0].get("old_path").is_none());
    let code: Vec<&str> = json["code_and_tests"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["path"].as_str().unwrap())
        .collect();
    assert_eq!(code, vec!["src/lib.rs", "tests/app.rs"]);
}

#[tokio::test]
async fn review_files_with_snapshot_id_then_returns_requested_snapshot_and_rejects_unknown() {
    let wt = TempWorktree::new("routes-files-snapshot");
    wt.write("docs/spec.md", b"# One\nVersion 1\n");
    let snap1 = SnapshotBuilder::new()
        .tracked(["docs/spec.md"])
        .modified("docs/spec.md")
        .build(wt.root());
    let harness = ReviewTestHarness::new(snap1);
    wt.write("docs/extra.md", b"# Extra\n");
    let snap2 = SnapshotBuilder::new()
        .head_sha("b".repeat(40))
        .tracked(["docs/spec.md", "docs/extra.md"])
        .modified("docs/spec.md")
        .added("docs/extra.md")
        .build(wt.root());
    harness.push_snapshot(snap2);

    let (status, snap1_json) = harness.get_json("/review/files?snapshot_id=1").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(snap1_json["snapshot_id"], 1);
    assert_eq!(snap1_json["head_sha"], "a".repeat(40));
    assert_eq!(snap1_json["short_head"], "aaaaaaa");
    assert_eq!(snap1_json["specs_and_docs"].as_array().unwrap().len(), 1);

    let (missing_status, missing_json) = harness.get_json("/review/files?snapshot_id=99").await;
    assert_eq!(missing_status, StatusCode::CONFLICT);
    assert_eq!(missing_json["error"], "snapshot_mismatch");

    let (invalid_status, _) = harness.get_json("/review/files?snapshot_id=abc").await;
    assert_eq!(invalid_status, StatusCode::CONFLICT);
}

#[tokio::test]
async fn preloaded_view_for_older_snapshot_then_stamps_displayed_snapshot_shell_metadata() {
    let wt = TempWorktree::new("routes-preloaded-old");
    wt.write("docs/spec.md", b"# Spec\nVersion 1\n");
    let snap1 = SnapshotBuilder::new()
        .tracked(["docs/spec.md"])
        .modified("docs/spec.md")
        .build(wt.root());
    let harness = ReviewTestHarness::new(snap1);
    wt.write("docs/spec.md", b"# Spec\nVersion 2\n");
    let snap2 = SnapshotBuilder::new()
        .base("origin/release")
        .head_sha("b".repeat(40))
        .tracked(["docs/spec.md"])
        .modified("docs/spec.md")
        .build(wt.root());
    harness.push_snapshot(snap2);

    let res = harness.get("/review/view/docs/spec.md?snapshot_id=1").await;
    assert_eq!(res.status(), StatusCode::OK);
    let html = response_text(res).await;
    assert!(html.contains(r#"data-snapshot-id="1""#));
    assert!(html.contains(&format!(r#"data-head-sha="{}""#, "a".repeat(40))));
    assert!(html.contains(r#"data-base="origin/main""#));
    assert!(html.contains(r#"id="review-head">aaaaaaa</code>"#));
    assert!(html.contains("Version 1"));
}

fn dotfile_links_fixture(prefix: &str) -> (TempWorktree, ReviewTestHarness) {
    let wt = TempWorktree::new(prefix);
    wt.write(
        "docs/spec.md",
        b"# Spec\n\n[CI](../.github/workflows/ci.yml#L12)\n[Code](../src/lib.rs#L10-L20)\n[Doc](other.md#sec-1)\n[Gone](deleted.md)\n\n```plantuml\n@startuml\nA -> B\n@enduml\n```\n",
    );
    wt.write(".github/workflows/ci.yml", b"name: ci\n");
    wt.write("src/lib.rs", b"fn main() {}\n");
    wt.write("docs/other.md", b"# Other\n");
    let ws = SnapshotBuilder::new()
        .tracked([
            "docs/spec.md",
            ".github/workflows/ci.yml",
            "src/lib.rs",
            "docs/other.md",
        ])
        .deleted("docs/deleted.md")
        .build(wt.root());
    let harness = ReviewTestHarness::new(ws);
    (wt, harness)
}

#[tokio::test]
async fn markdown_html_view_then_rewrites_tracked_dotfile_links_and_injects_tokens() {
    let (_wt, harness) = dotfile_links_fixture("routes-dotfile-html");
    let html_res = harness.get("/review/view/docs/spec.md").await;
    assert_eq!(html_res.status(), StatusCode::OK);
    ReviewTestHarness::assert_security_headers(&html_res);
    let html = response_text(html_res).await;
    assert!(html.contains("<!doctype html>"));
    for expected in [
        format!(
            r#"href="/review/view/.github/workflows/ci.yml?snapshot_id=1&token={TEST_TOKEN}#L12""#
        ),
        format!(r#"href="/review/view/src/lib.rs?snapshot_id=1&token={TEST_TOKEN}#L10-L20""#),
        format!(r#"href="/review/view/docs/other.md?snapshot_id=1&token={TEST_TOKEN}#sec-1""#),
        format!(r#"href="/review/view/docs/deleted.md?snapshot_id=1&token={TEST_TOKEN}""#),
        format!(
            r#"src="/review/diagrams/1/{}?token={TEST_TOKEN}""#,
            diagram_key("docs/spec.md", 0)
        ),
    ] {
        assert!(html.contains(&expected), "missing {expected}");
    }
}

#[tokio::test]
async fn markdown_json_view_then_returns_sections_and_tokenized_links() {
    let (_wt, harness) = dotfile_links_fixture("routes-dotfile-json");
    let (status, json) = harness
        .get_json("/review/view/docs/spec.md?format=json")
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(json["kind"], "markdown");
    assert_eq!(json["path"], "docs/spec.md");
    assert_eq!(json["snapshot_id"], 1);
    assert_eq!(json["head_sha"], "a".repeat(40));
    assert_eq!(json["sections"][0]["title"], "Spec");
    assert_eq!(json["sections"][0]["status"], "unreviewed");
    assert!(json["html"]
        .as_str()
        .unwrap()
        .contains(&format!("&token={TEST_TOKEN}#sec-1")));
}

#[tokio::test]
async fn percent_encoded_special_paths_then_resolve_and_reject_invalid_encodings() {
    let wt = TempWorktree::new("routes-percent");
    wt.write("docs/space file.md", b"# Space\n");
    wt.write("docs/100%.txt", b"percent\n");
    wt.write("docs/c#.txt", b"hash\n");
    wt.write("docs/report:section", b"colon\n");
    let ws = SnapshotBuilder::new()
        .tracked([
            "docs/space file.md",
            "docs/100%.txt",
            "docs/c#.txt",
            "docs/report:section",
        ])
        .build(wt.root());
    let harness = ReviewTestHarness::new(ws);

    for (uri, expected_text) in [
        ("/review/view/docs/space%20file.md?format=json", "Space"),
        ("/review/view/docs/100%25.txt?format=json", "percent"),
        ("/review/view/docs/c%23.txt?format=json", "hash"),
        ("/review/view/docs/report%3Asection?format=json", "colon"),
        ("/review/view/docs/report:section?format=json", "colon"),
    ] {
        let res = harness.get(uri).await;
        assert_eq!(res.status(), StatusCode::OK, "uri {uri}");
        assert!(
            response_text(res).await.contains(expected_text),
            "uri {uri}"
        );
    }

    for bad in [
        "/review/view/docs/bad%ZZ.md",
        "/review/view/docs/bad%2",
        "/review/view//docs/space%20file.md",
        "/review/view/docs//100%25.txt",
        "/review/view/docs/%2E%2E/secret.md",
        "/review/view/.git/config",
        "/review/view/.GIT/config",
        "/review/view/",
    ] {
        let res = harness.get(bad).await;
        assert_eq!(res.status(), StatusCode::NOT_FOUND, "bad uri {bad}");
    }
}

#[tokio::test]
async fn deleted_oversized_and_binary_views_then_return_notice_json() {
    let wt = TempWorktree::new("routes-notices");
    wt.write("big.bin", &vec![b'x'; MAX_REVIEW_FILE_BYTES as usize + 1]);
    wt.write("small.bin", &[0u8, 1, 2]);
    wt.write(
        "docs/oversized.md",
        &vec![b'a'; MAX_REVIEW_FILE_BYTES as usize + 1],
    );
    wt.write("docs/binary.md", &[0u8, b'm', b'd']);
    let ws = SnapshotBuilder::new()
        .tracked([
            "big.bin",
            "small.bin",
            "docs/oversized.md",
            "docs/binary.md",
        ])
        .modified("docs/oversized.md")
        .modified("docs/binary.md")
        .deleted("docs/removed.md")
        .build(wt.root());
    let harness = ReviewTestHarness::new(ws);

    let (del_status, del_json) = harness
        .get_json("/review/view/docs/removed.md?format=json")
        .await;
    assert_eq!(del_status, StatusCode::OK);
    assert_eq!(del_json["kind"], "deleted");
    assert!(del_json.get("base_comparison").is_none());

    let (big_status, big_json) = harness.get_json("/review/view/big.bin?format=json").await;
    assert_eq!(big_status, StatusCode::OK);
    assert_eq!(big_json["kind"], "oversized");
    assert!(big_json["html"].as_str().unwrap().contains("2097153 B"));
    assert!(big_json.get("base_comparison").is_none());

    let (bin_status, bin_json) = harness.get_json("/review/view/small.bin?format=json").await;
    assert_eq!(bin_status, StatusCode::OK);
    assert_eq!(bin_json["kind"], "binary");
    assert!(bin_json.get("base_comparison").is_none());

    let (big_md_status, big_md_json) = harness
        .get_json("/review/view/docs/oversized.md?format=json")
        .await;
    assert_eq!(big_md_status, StatusCode::OK);
    assert_eq!(big_md_json["kind"], "oversized");
    assert!(big_md_json.get("base_comparison").is_none());

    let (bin_md_status, bin_md_json) = harness
        .get_json("/review/view/docs/binary.md?format=json")
        .await;
    assert_eq!(bin_md_status, StatusCode::OK);
    assert_eq!(bin_md_json["kind"], "binary");
    assert!(bin_md_json.get("base_comparison").is_none());
    assert!(harness.git().read_base_calls().is_empty());
}

#[tokio::test]
async fn containment_violations_then_return_404_without_leaking_content() {
    let wt = TempWorktree::new("routes-containment");
    wt.write_mode("unreadable.txt", b"secret", 0o000);
    wt.write(".hidden/secret.md", b"hidden");
    let real = wt.write("real.txt", b"real");
    symlink(&real, wt.root().as_path().join("link.txt")).unwrap();
    let fifo = wt.root().as_path().join("pipe");
    let fifo_c = CString::new(fifo.as_os_str().as_bytes()).unwrap();
    // SAFETY: fifo_c is a valid NUL-terminated path in the test temp directory.
    assert_eq!(unsafe { libc::mkfifo(fifo_c.as_ptr(), 0o600) }, 0);
    fs::create_dir_all(wt.root().as_path().join("dir")).unwrap();

    let ws = SnapshotBuilder::new()
        .tracked(["unreadable.txt", "missing.txt"])
        .untracked(["link.txt", "pipe", "dir", ".hidden/secret.md"])
        .build(wt.root());
    let harness = ReviewTestHarness::new(ws);

    for blocked in [
        "/review/view/unreadable.txt",
        "/review/view/missing.txt",
        "/review/view/.hidden/secret.md",
        "/review/view/link.txt",
        "/review/view/pipe",
        "/review/view/dir",
        "/review/view/../../etc/passwd",
        "/review/view/../../etc/passwd?snapshot_id=999",
        "/review/view/.git/config?snapshot_id=999",
    ] {
        let res = harness.get(blocked).await;
        assert_eq!(res.status(), StatusCode::NOT_FOUND, "blocked {blocked}");
    }
}

#[tokio::test]
async fn markdown_view_base_comparison_then_handles_modified_renamed_unchanged_script_escape_and_git_error(
) {
    let wt = TempWorktree::new("routes-base-comparison");
    wt.write("docs/spec.md", b"# One\nSame.\n# Two\nNew.\n");
    wt.write("docs/new.md", b"# Alpha\nKeep.\n# Beta\nEdited.\n");
    wt.write("docs/linked.md", b"# Linked\nUnchanged.\n");
    wt.write("docs/escape.md", b"# Script\nAfter.\n");
    let ws = SnapshotBuilder::new()
        .tracked([
            "docs/spec.md",
            "docs/new.md",
            "docs/linked.md",
            "docs/escape.md",
        ])
        .modified("docs/spec.md")
        .renamed("docs/new.md", "docs/old.md")
        .modified("docs/escape.md")
        .build(wt.root());
    let harness = ReviewTestHarness::new(ws);
    harness.git().set_base_object(
        "docs/spec.md",
        BaseObject::Utf8Text("# One\nSame.\n# Two\nOld.\n".to_owned()),
    );
    harness.git().set_base_object(
        "docs/old.md",
        BaseObject::Utf8Text("# Alpha\nKeep.\n# Beta\nOriginal.\n".to_owned()),
    );
    harness.git().set_base_object(
        "docs/escape.md",
        BaseObject::Utf8Text("# Script\nBefore.\n# Gone\n<!-- <script></script>\n".to_owned()),
    );

    let (linked_status, linked_json) = harness
        .get_json("/review/view/docs/linked.md?format=json")
        .await;
    assert_eq!(linked_status, StatusCode::OK);
    assert_eq!(linked_json["base_comparison"]["kind"], "markdown");
    assert_eq!(linked_json["base_comparison"]["has_changes"], false);
    assert!(harness.git().read_base_calls().is_empty());

    let (mod_status, mod_json) = harness
        .get_json("/review/view/docs/spec.md?format=json")
        .await;
    assert_eq!(mod_status, StatusCode::OK);
    assert_eq!(mod_json["base_comparison"]["kind"], "markdown");
    assert_eq!(mod_json["base_comparison"]["has_changes"], true);
    assert_eq!(
        mod_json["base_comparison"]["sections"]["[[\"One\"],0]"]["base_status"],
        "unchanged"
    );
    assert_eq!(
        mod_json["base_comparison"]["sections"]["[[\"Two\"],0]"]["base_status"],
        "modified"
    );

    let (ren_status, ren_json) = harness
        .get_json("/review/view/docs/new.md?format=json")
        .await;
    assert_eq!(ren_status, StatusCode::OK);
    assert_eq!(
        ren_json["base_comparison"]["sections"]["[[\"Alpha\"],0]"]["base_status"],
        "unchanged"
    );
    assert_eq!(
        ren_json["base_comparison"]["sections"]["[[\"Beta\"],0]"]["base_status"],
        "modified"
    );
    assert!(harness
        .git()
        .read_base_calls()
        .iter()
        .any(|(_, path)| path == "docs/old.md"));

    let html_res = harness.get("/review/view/docs/escape.md").await;
    assert_eq!(html_res.status(), StatusCode::OK);
    let html = response_text(html_res).await;
    assert!(html.contains(r#"<script type="application/json" id="review-base-comparison">"#));
    assert!(html.contains(r"\u003c!-- \u003cscript\u003e\u003c/script\u003e"));
    assert!(!html.contains("<!-- <script></script>"));

    let (mismatch_status, mismatch_json) = harness
        .get_json("/review/view/docs/spec.md?format=json&snapshot_id=999")
        .await;
    assert_eq!(mismatch_status, StatusCode::CONFLICT);
    assert_eq!(mismatch_json["error"], "snapshot_mismatch");

    wt.write("docs/fail.md", b"# Fail\nBody.\n");
    let ws2 = SnapshotBuilder::new()
        .tracked(["docs/fail.md"])
        .modified("docs/fail.md")
        .build(wt.root());
    let err_harness = ReviewTestHarness::new(ws2);
    err_harness
        .git()
        .set_base_error("docs/fail.md", "git cat-file failed");
    let (err_status, err_json) = err_harness
        .get_json("/review/view/docs/fail.md?format=json")
        .await;
    assert_eq!(err_status, StatusCode::OK);
    assert_eq!(err_json["base_comparison"]["kind"], "unavailable");
    assert_eq!(err_json["base_comparison"]["reason"], "git_error");

    err_harness.git().set_base_object(
        "docs/fail.md",
        BaseObject::Utf8Text("# Fail\nBody.\n".to_owned()),
    );
    let (retry_status, retry_json) = err_harness
        .get_json("/review/view/docs/fail.md?format=json")
        .await;
    assert_eq!(retry_status, StatusCode::OK);
    assert_eq!(retry_json["base_comparison"]["kind"], "markdown");
    assert_eq!(retry_json["base_comparison"]["has_changes"], false);
}

#[tokio::test]
async fn source_and_puml_views_then_return_source_base_comparisons_and_respect_status_precedence() {
    let wt = TempWorktree::new("routes-source-comparison");
    wt.write("src/service.rs", b"fn a() {}\nfn b_new() {}\nfn c() {}\n");
    wt.write("src/renamed.rs", b"let x = 1;\nlet y = 2;\n");
    wt.write("src/renamed_same.rs", b"let same = true;\n");
    wt.write("src/added.rs", b"pub fn one() {}\npub fn two() {}\n");
    wt.write(
        "diagrams/flow.puml",
        b"@startuml\nAlice -> Bob\nBob -> Carol\n@enduml\n",
    );
    wt.write("docs/schema.json", b"{\n  \"version\": 2\n}\n");
    wt.write("src/linked.rs", b"pub const OK: bool = true;\n");
    let ws = SnapshotBuilder::new()
        .tracked([
            "src/service.rs",
            "src/renamed.rs",
            "src/renamed_same.rs",
            "src/added.rs",
            "diagrams/flow.puml",
            "docs/schema.json",
            "src/linked.rs",
        ])
        .modified("src/service.rs")
        .renamed("src/renamed.rs", "src/old_name.rs")
        .renamed("src/renamed_same.rs", "src/old_same.rs")
        .added("src/added.rs")
        .modified("diagrams/flow.puml")
        .modified("docs/schema.json")
        .build(wt.root());
    let harness = ReviewTestHarness::new(ws);
    harness.git().set_base_object(
        "src/service.rs",
        BaseObject::Utf8Text("fn a() {}\nfn b() {}\nfn c() {}\n".to_owned()),
    );
    harness.git().set_base_object(
        "src/old_name.rs",
        BaseObject::Utf8Text("let x = 1;\nlet y = 1;\n".to_owned()),
    );
    harness.git().set_base_object(
        "src/old_same.rs",
        BaseObject::Utf8Text("let same = true;\n".to_owned()),
    );
    harness
        .git()
        .set_base_object("src/added.rs", BaseObject::Absent);
    harness.git().set_base_object(
        "diagrams/flow.puml",
        BaseObject::Utf8Text("@startuml\nAlice -> Bob\n@enduml\n".to_owned()),
    );
    harness.git().set_base_object(
        "docs/schema.json",
        BaseObject::Utf8Text("{\n  \"version\": 1\n}\n".to_owned()),
    );

    let (linked_status, linked_json) = harness
        .get_json("/review/view/src/linked.rs?format=json")
        .await;
    assert_eq!(linked_status, StatusCode::OK);
    assert_eq!(linked_json["base_comparison"]["kind"], "source");
    assert_eq!(linked_json["base_comparison"]["has_changes"], false);
    assert!(harness.git().read_base_calls().is_empty());

    let (mod_status, mod_json) = harness
        .get_json("/review/view/src/service.rs?format=json")
        .await;
    assert_eq!(mod_status, StatusCode::OK);
    assert_eq!(mod_json["base_comparison"]["kind"], "source");
    assert_eq!(mod_json["base_comparison"]["has_changes"], true);
    assert_eq!(
        mod_json["base_comparison"]["changed_new_lines"],
        serde_json::json!([2])
    );

    let mod_html = response_text(harness.get("/review/view/src/service.rs").await).await;
    assert!(mod_html.contains(r#"data-active-status="modified""#));

    let (ren_status, ren_json) = harness
        .get_json("/review/view/src/renamed.rs?format=json")
        .await;
    assert_eq!(ren_status, StatusCode::OK);
    assert_eq!(ren_json["base_comparison"]["kind"], "source");
    assert_eq!(ren_json["base_comparison"]["has_changes"], true);
    assert!(harness
        .git()
        .read_base_calls()
        .iter()
        .any(|(_, path)| path == "src/old_name.rs"));

    let (ren_same_status, ren_same_json) = harness
        .get_json("/review/view/src/renamed_same.rs?format=json")
        .await;
    assert_eq!(ren_same_status, StatusCode::OK);
    assert_eq!(ren_same_json["base_comparison"]["kind"], "source");
    assert_eq!(ren_same_json["base_comparison"]["has_changes"], false);

    let (added_status, added_json) = harness
        .get_json("/review/view/src/added.rs?format=json")
        .await;
    assert_eq!(added_status, StatusCode::OK);
    assert_eq!(added_json["base_comparison"]["kind"], "source");
    assert_eq!(added_json["base_comparison"]["has_changes"], true);
    assert_eq!(
        added_json["base_comparison"]["changed_new_lines"],
        serde_json::json!([1, 2])
    );

    let (puml_status, puml_json) = harness
        .get_json("/review/view/diagrams/flow.puml?format=json")
        .await;
    assert_eq!(puml_status, StatusCode::OK);
    assert_eq!(puml_json["kind"], "plantuml");
    assert_eq!(puml_json["base_comparison"]["kind"], "source");
    assert_eq!(puml_json["base_comparison"]["has_changes"], true);
    assert_eq!(
        puml_json["base_comparison"]["changed_new_lines"],
        serde_json::json!([3])
    );

    let (schema_status, schema_json) = harness
        .get_json("/review/view/docs/schema.json?format=json")
        .await;
    assert_eq!(schema_status, StatusCode::OK);
    assert_eq!(schema_json["kind"], "source");
    assert_eq!(schema_json["base_comparison"]["kind"], "source");
    assert_eq!(schema_json["base_comparison"]["has_changes"], true);

    let unauth_res = harness
        .get("/review/view/../../outside.rs?format=json&snapshot_id=999")
        .await;
    assert_eq!(unauth_res.status(), StatusCode::NOT_FOUND);

    let (conflict_status, conflict_json) = harness
        .get_json("/review/view/src/service.rs?format=json&snapshot_id=999")
        .await;
    assert_eq!(conflict_status, StatusCode::CONFLICT);
    assert_eq!(conflict_json["error"], "snapshot_mismatch");
}

#[tokio::test]
async fn source_view_unavailable_base_then_reports_reason_and_retries_after_git_error() {
    let wt = TempWorktree::new("routes-source-unavailable");
    wt.write("src/bin.rs", b"pub fn ok() {}\n");
    wt.write("src/big.rs", b"pub fn ok() {}\n");
    wt.write("src/sym.rs", b"pub fn ok() {}\n");
    wt.write("src/err.rs", b"pub fn ok() {}\n");
    let ws = SnapshotBuilder::new()
        .tracked(["src/bin.rs", "src/big.rs", "src/sym.rs", "src/err.rs"])
        .modified("src/bin.rs")
        .modified("src/big.rs")
        .modified("src/sym.rs")
        .modified("src/err.rs")
        .build(wt.root());
    let harness = ReviewTestHarness::new(ws);
    harness.git().set_base_object(
        "src/bin.rs",
        BaseObject::Unavailable(BaseUnavailableReason::Binary),
    );
    harness.git().set_base_object(
        "src/big.rs",
        BaseObject::Unavailable(BaseUnavailableReason::Oversized),
    );
    harness.git().set_base_object(
        "src/sym.rs",
        BaseObject::Unavailable(BaseUnavailableReason::NonRegular),
    );
    harness
        .git()
        .set_base_error("src/err.rs", "git cat-file failed");

    for (path, expected_reason) in [
        ("src/bin.rs", "binary"),
        ("src/big.rs", "oversized"),
        ("src/sym.rs", "non_regular"),
        ("src/err.rs", "git_error"),
    ] {
        let (status, json) = harness
            .get_json(&format!("/review/view/{path}?format=json"))
            .await;
        assert_eq!(status, StatusCode::OK, "path {path}");
        assert_eq!(json["base_comparison"]["kind"], "unavailable");
        assert_eq!(json["base_comparison"]["reason"], expected_reason);
    }

    harness.git().set_base_object(
        "src/err.rs",
        BaseObject::Utf8Text("pub fn ok() {}\n".to_owned()),
    );
    let (retry_status, retry_json) = harness
        .get_json("/review/view/src/err.rs?format=json")
        .await;
    assert_eq!(retry_status, StatusCode::OK);
    assert_eq!(retry_json["base_comparison"]["kind"], "source");
    assert_eq!(retry_json["base_comparison"]["has_changes"], false);
}
