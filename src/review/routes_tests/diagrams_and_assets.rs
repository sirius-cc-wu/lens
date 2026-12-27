use std::net::TcpListener;

use axum::{
    http::{header, StatusCode},
    routing::get,
    Router,
};

use crate::review::{
    page::diagram_key,
    test_support::{response_text, ReviewTestHarness, SnapshotBuilder, TempWorktree, TEST_TOKEN},
};

async fn mock_server(server: Router) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::Server::from_tcp(listener)
            .unwrap()
            .serve(server.into_make_service())
            .await
            .unwrap();
    });
    format!("http://{addr}")
}

#[tokio::test]
async fn standalone_puml_view_then_renders_visual_diagram_and_escaped_line_numbered_source() {
    let wt = TempWorktree::new("routes-puml");
    wt.write("diagrams/arch.puml", b"@startuml\nA -> B: <tag>\n@enduml\n");
    let ws = SnapshotBuilder::new()
        .tracked(["diagrams/arch.puml"])
        .build(wt.root());
    let harness = ReviewTestHarness::new(ws);

    let (status, json) = harness
        .get_json("/review/view/diagrams/arch.puml?format=json")
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(json["kind"], "plantuml");
    let html = json["html"].as_str().unwrap();
    let expected_key = diagram_key("diagrams/arch.puml", 0);
    assert!(html.contains(&format!(
        r#"src="/review/diagrams/1/{expected_key}?token={TEST_TOKEN}""#
    )));
    assert!(html.contains(r#"data-puml-tab="visual""#));
    assert!(html.contains(r#"data-puml-tab="source""#));
    assert!(html.contains(r##"<tr id="L2" class="source-line"><td class="line-num"><a href="#L2">2</a></td><td class="line-code">A -&gt; B: &lt;tag&gt;</td></tr>"##));
}

#[tokio::test]
async fn diagram_proxy_then_returns_svg_404_for_unknown_and_409_for_wrong_snapshot() {
    let wt = TempWorktree::new("routes-diagram-proxy");
    wt.write(
        "docs/d.md",
        b"```plantuml\n@startuml\nA -> B\n@enduml\n```\n",
    );
    let ok_server = mock_server(Router::new().route(
        "/svg/*encoded",
        get(|| async { ([(header::CONTENT_TYPE, "image/svg+xml")], "<svg>ok</svg>") }),
    ))
    .await;
    let ws = SnapshotBuilder::new()
        .tracked(["docs/d.md"])
        .build(wt.root());
    let harness = ReviewTestHarness::with_plantuml_server(ws, &format!("{ok_server}/"));

    let _ = harness.get("/review/view/docs/d.md").await;
    let key = diagram_key("docs/d.md", 0);

    let svg = harness.get(&format!("/review/diagrams/1/{key}")).await;
    assert_eq!(svg.status(), StatusCode::OK);
    assert_eq!(response_text(svg).await, "<svg>ok</svg>");

    let missing = harness.get("/review/diagrams/1/0000000000000000").await;
    assert_eq!(missing.status(), StatusCode::NOT_FOUND);

    let wrong_snap = harness.get(&format!("/review/diagrams/2/{key}")).await;
    assert_eq!(wrong_snap.status(), StatusCode::CONFLICT);
}

#[tokio::test]
async fn view_snapshot_mismatch_then_returns_409_notice_for_html_and_json() {
    let wt = TempWorktree::new("routes-diagram-mismatch");
    wt.write("docs/d.md", b"# Diagram\n");
    let ws = SnapshotBuilder::new()
        .tracked(["docs/d.md"])
        .build(wt.root());
    let harness = ReviewTestHarness::new(ws);

    let html_res = harness.get("/review/view/docs/d.md?snapshot_id=2").await;
    assert_eq!(html_res.status(), StatusCode::CONFLICT);
    assert_eq!(
        html_res
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok()),
        Some("text/html; charset=utf-8")
    );
    let html = response_text(html_res).await;
    assert!(html.contains("<!doctype html>"));
    assert!(html.contains(r#"data-notice-kind="snapshot_mismatch""#));
    assert!(html.contains("snapshot_id &#x27;2&#x27; is unavailable"));

    let json_res = harness
        .get("/review/view/docs/d.md?format=json&snapshot_id=999")
        .await;
    assert_eq!(json_res.status(), StatusCode::CONFLICT);
    assert_eq!(
        json_res
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok()),
        Some("application/json")
    );
    let json: serde_json::Value = serde_json::from_str(&response_text(json_res).await).unwrap();
    assert_eq!(json["error"], "snapshot_mismatch");
}

#[tokio::test]
async fn diagram_proxy_upstream_failure_then_returns_502() {
    let wt = TempWorktree::new("routes-diagram-502");
    wt.write(
        "docs/d.md",
        b"```plantuml\n@startuml\nA -> B\n@enduml\n```\n",
    );
    let fail_server = mock_server(Router::new().route(
        "/svg/*encoded",
        get(|| async { (StatusCode::SERVICE_UNAVAILABLE, "down") }),
    ))
    .await;
    let ws = SnapshotBuilder::new()
        .tracked(["docs/d.md"])
        .build(wt.root());
    let harness = ReviewTestHarness::with_plantuml_server(ws, &fail_server);

    let _ = harness.get("/review/view/docs/d.md").await;
    let key = diagram_key("docs/d.md", 0);
    let bad_gw = harness.get(&format!("/review/diagrams/1/{key}")).await;
    assert_eq!(bad_gw.status(), StatusCode::BAD_GATEWAY);
}

#[tokio::test]
async fn workbench_shell_and_view_then_escape_untrusted_strings_and_avoid_cdns() {
    let wt = TempWorktree::new("routes-escaping");
    wt.write("docs/<xss>.md", b"# Safe\n<script>alert(1)</script>\n");
    let ws = SnapshotBuilder::new()
        .branch("refs/heads/<branch>")
        .base("<base>")
        .head_sha("b".repeat(40))
        .tracked(["docs/<xss>.md"])
        .renamed("docs/<xss>.md", "<old>.md")
        .build(wt.root());
    let harness = ReviewTestHarness::new(ws);

    let shell = harness.get("/").await;
    assert_eq!(shell.status(), StatusCode::OK);
    let shell_html = response_text(shell).await;
    assert!(shell_html.contains(r#"<link rel="icon" href="data:,">"#));
    assert!(shell_html.contains("&lt;base&gt;"));
    assert!(shell_html.contains("&lt;branch&gt;"));
    assert!(!shell_html.contains("<base>"));
    assert!(!shell_html.contains("<branch>"));
    assert!(!shell_html.contains("cdn."));
    for asset in [
        "/katex.css",
        "/document-content.css",
        "/review.css",
        "/katex.js",
        "/mermaid.js",
        "/viewer-media.js",
        "/review-preservation.js",
        "/review-sse.js",
        "/review-export-modal.js",
        "/review-comments.js",
        "/review-ui.js",
        "/review-diff.js",
        "/review-lightbox.js",
        "/review.js",
    ] {
        assert!(shell_html.contains(&format!(r#"{asset}?token={TEST_TOKEN}"#)));
    }
    for ordered in [
        &["/document-content.css", "/review.css"][..],
        &[
            "/katex.js",
            "/mermaid.js",
            "/viewer-media.js",
            "/review-preservation.js",
            "/review-sse.js",
            "/review-export-modal.js",
            "/review-comments.js",
            "/review-ui.js",
            "/review-diff.js",
            "/review-lightbox.js",
            "/review.js",
        ][..],
    ] {
        for pair in ordered.windows(2) {
            let first = shell_html
                .find(&format!(r#"{}?token={TEST_TOKEN}"#, pair[0]))
                .unwrap_or_else(|| panic!("missing asset {}", pair[0]));
            let second = shell_html
                .find(&format!(r#"{}?token={TEST_TOKEN}"#, pair[1]))
                .unwrap_or_else(|| panic!("missing asset {}", pair[1]));
            assert!(
                first < second,
                "expected {} before {} in shell HTML",
                pair[0],
                pair[1]
            );
        }
    }

    let view = harness.get("/review/view/docs/%3Cxss%3E.md").await;
    assert_eq!(view.status(), StatusCode::OK);
    let view_html = response_text(view).await;
    assert!(view_html.contains("&lt;xss&gt;.md"));
    assert!(view_html.contains("&lt;old&gt;.md"));
    assert!(view_html.contains("&lt;script&gt;alert(1)&lt;/script&gt;"));
    assert!(!view_html.contains("<script>alert(1)</script>"));
}

#[tokio::test]
async fn static_workbench_assets_then_return_expected_content_types_and_headers() {
    let wt = TempWorktree::new("routes-assets");
    let harness = ReviewTestHarness::new(SnapshotBuilder::new().build(wt.root()));

    for (asset, content_type) in [
        ("/review-ui.js", "text/javascript; charset=utf-8"),
        ("/review-diff.js", "text/javascript; charset=utf-8"),
        ("/review-lightbox.js", "text/javascript; charset=utf-8"),
        ("/review.js", "text/javascript; charset=utf-8"),
        ("/review-preservation.js", "text/javascript; charset=utf-8"),
        ("/review-sse.js", "text/javascript; charset=utf-8"),
        ("/review-export-modal.js", "text/javascript; charset=utf-8"),
        ("/review-comments.js", "text/javascript; charset=utf-8"),
        ("/review.css", "text/css; charset=utf-8"),
        ("/viewer-media.js", "text/javascript; charset=utf-8"),
        ("/document-content.css", "text/css; charset=utf-8"),
        ("/katex.css", "text/css; charset=utf-8"),
        ("/katex.js", "text/javascript; charset=utf-8"),
        ("/mermaid.js", "text/javascript; charset=utf-8"),
    ] {
        let res = harness.get(asset).await;
        assert_eq!(res.status(), StatusCode::OK, "asset {asset}");
        assert_eq!(
            res.headers()
                .get(header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok()),
            Some(content_type)
        );
        ReviewTestHarness::assert_security_headers(&res);
    }
}
