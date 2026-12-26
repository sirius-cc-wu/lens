use std::sync::Arc;

use axum::{
    extract::{Path, State},
    http::{header, HeaderValue, Request, StatusCode},
    middleware::{self, Next},
    response::{Html, IntoResponse, Response},
    routing::get,
    Router,
};

use super::{
    page::{
        app_script, app_stylesheet, content_security_policy, document_content_stylesheet,
        document_unavailable_page, format_oversized_notice_message, katex_script, katex_stylesheet,
        mermaid_script, page, source_notice_page, source_page, viewer_media_script, SourceNotice,
    },
    rendering::request_diagram,
    state::ViewerState,
};
use crate::source_link::SourceResolution;

pub(super) fn router(state: Arc<ViewerState>) -> Router {
    Router::new()
        .route("/", get(initial_document_view))
        .route("/documents/*document_id", get(document_view))
        .route("/revisions/*document_id", get(document_revision))
        .route("/source/*source_path", get(source_view))
        .route("/source-revisions/*source_path", get(source_revision))
        .route(
            "/document-content.css",
            get(document_content_stylesheet_route),
        )
        .route("/app.css", get(stylesheet))
        .route("/viewer-media.js", get(viewer_media_script_route))
        .route("/app.js", get(script))
        .route("/katex.css", get(katex_stylesheet_route))
        .route("/katex.js", get(katex_script_route))
        .route("/mermaid.js", get(mermaid_script_route))
        .route("/diagrams/:document_id/:diagram_id", get(diagram))
        .fallback(not_found)
        .layer(middleware::from_fn_with_state(
            state.clone(),
            session_auth_middleware,
        ))
        .with_state(state)
}

async fn session_auth_middleware<B>(
    State(state): State<Arc<ViewerState>>,
    request: Request<B>,
    next: Next<B>,
) -> Response {
    let query_token = request.uri().query().and_then(|query| {
        query.split('&').find_map(|param| {
            let mut parts = param.splitn(2, '=');
            match (parts.next(), parts.next()) {
                (Some("token"), Some(val)) => Some(val),
                _ => None,
            }
        })
    });

    if let Some(token) = query_token {
        if token == state.session_token {
            let mut response = next.run(request).await;
            response.headers_mut().insert(
                header::REFERRER_POLICY,
                HeaderValue::from_static("no-referrer"),
            );
            return response;
        }
    }

    StatusCode::UNAUTHORIZED.into_response()
}

async fn initial_document_view(State(state): State<Arc<ViewerState>>) -> Response {
    rendered_document_response(&state, state.initial_document).await
}

async fn document_view(
    State(state): State<Arc<ViewerState>>,
    Path(document_id): Path<String>,
) -> Response {
    let state_clone = state.clone();
    let resolved =
        tokio::task::spawn_blocking(move || state_clone.resolve_or_admit_document(&document_id))
            .await
            .ok()
            .flatten();
    match resolved {
        Some(known_document) => rendered_document_response(&state, known_document).await,
        None => not_found(State(state)).await.into_response(),
    }
}

async fn document_revision(
    State(state): State<Arc<ViewerState>>,
    Path(document_id): Path<String>,
) -> Response {
    match state.known_document_index(&document_id) {
        Some(document_id) => (
            [(header::CACHE_CONTROL, "no-store")],
            state
                .document_revision(document_id)
                .expect("known document index should remain valid")
                .to_string(),
        )
            .into_response(),
        None => not_found(State(state)).await.into_response(),
    }
}

async fn source_view(
    State(state): State<Arc<ViewerState>>,
    Path(source_path): Path<String>,
) -> Response {
    let state_clone = state.clone();
    let rendered_page = tokio::task::spawn_blocking(move || {
        match state_clone.resolve_source_content(&source_path) {
            SourceResolution::Authorized(file) => {
                Some(source_page(&file, &state_clone.session_token))
            }
            SourceResolution::TooLarge {
                relative_identifier,
                byte_size,
                max_allowed,
                revision,
            } => {
                let message = format_oversized_notice_message(byte_size, max_allowed);
                Some(source_notice_page(
                    SourceNotice {
                        relative_path: &relative_identifier,
                        heading: "File too large to display",
                        message: &message,
                        revision: &revision,
                    },
                    &state_clone.session_token,
                ))
            }
            SourceResolution::Binary {
                relative_identifier,
                revision,
            } => Some(source_notice_page(
                SourceNotice {
                    relative_path: &relative_identifier,
                    heading: "Binary file",
                    message: "Binary file cannot be displayed as text.",
                    revision: &revision,
                },
                &state_clone.session_token,
            )),
            SourceResolution::NotFoundOrUnauthorized => None,
        }
    })
    .await
    .ok()
    .flatten();
    match rendered_page {
        Some(body) => html_csp_response(body),
        None => not_found(State(state)).await.into_response(),
    }
}

async fn source_revision(
    State(state): State<Arc<ViewerState>>,
    Path(source_path): Path<String>,
) -> Response {
    let state_clone = state.clone();
    let revision = tokio::task::spawn_blocking(move || state_clone.source_revision(&source_path))
        .await
        .ok()
        .flatten();
    match revision {
        Some(revision) => ([(header::CACHE_CONTROL, "no-store")], revision).into_response(),
        None => not_found(State(state)).await.into_response(),
    }
}

async fn rendered_document_response(state: &Arc<ViewerState>, document_id: usize) -> Response {
    let Some((identifier, rendered_html, revision)) = state.rendered_document_snapshot(document_id)
    else {
        return not_found(State(state.clone())).await.into_response();
    };
    html_csp_response(page(
        &identifier,
        rendered_html,
        Some((&identifier, revision)),
        &state.session_token,
    ))
}

fn html_csp_response(body: String) -> Response {
    (
        [(header::CONTENT_SECURITY_POLICY, content_security_policy())],
        Html(body),
    )
        .into_response()
}

async fn document_content_stylesheet_route() -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, "text/css; charset=utf-8")],
        document_content_stylesheet(),
    )
}

async fn stylesheet() -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, "text/css; charset=utf-8")],
        app_stylesheet(),
    )
}

async fn viewer_media_script_route() -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, "text/javascript; charset=utf-8")],
        viewer_media_script(),
    )
}

async fn script() -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, "text/javascript; charset=utf-8")],
        app_script(),
    )
}

async fn mermaid_script_route() -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, "text/javascript; charset=utf-8")],
        mermaid_script(),
    )
}

async fn katex_stylesheet_route() -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, "text/css; charset=utf-8")],
        katex_stylesheet(),
    )
}

async fn katex_script_route() -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, "text/javascript; charset=utf-8")],
        katex_script(),
    )
}

async fn not_found(State(state): State<Arc<ViewerState>>) -> impl IntoResponse {
    (
        StatusCode::NOT_FOUND,
        [(header::CONTENT_SECURITY_POLICY, content_security_policy())],
        Html(document_unavailable_page(&state.session_token)),
    )
}

async fn diagram(
    State(state): State<Arc<ViewerState>>,
    Path((document_id, diagram_id)): Path<(usize, usize)>,
) -> Response {
    let Some(diagram) = state.diagram_source(document_id, diagram_id) else {
        return (StatusCode::NOT_FOUND, "Diagram not found").into_response();
    };

    match request_diagram(&state.client, &state.plantuml_server, &diagram).await {
        Ok(svg) => (
            [(
                header::CONTENT_TYPE,
                HeaderValue::from_static("image/svg+xml"),
            )],
            svg,
        )
            .into_response(),
        Err(error) => {
            eprintln!("PlantUML rendering failed: {error}");
            (
                StatusCode::BAD_GATEWAY,
                "PlantUML rendering failed. See the source shown in the document.",
            )
                .into_response()
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use axum::{
        body::Body,
        http::{header, Request},
    };
    use tower::ServiceExt;

    use super::router;
    use crate::{
        plantuml::PUBLIC_SERVER,
        target::{DocumentKind, MarkdownDocument},
        viewer::{rendering::renderer_client, state::viewer_state},
    };

    const TEST_TOKEN: &str = "test-session-token";

    fn test_server() -> String {
        PUBLIC_SERVER.to_owned()
    }

    fn test_router() -> axum::Router {
        test_router_with_documents(vec![test_document("README.md", "# Lens")], 0)
    }

    fn test_router_with_documents(
        documents: Vec<MarkdownDocument>,
        initial_document: usize,
    ) -> axum::Router {
        router(viewer_state(
            std::env::current_dir().expect("test root should be available"),
            documents,
            initial_document,
            renderer_client().expect("test client should initialize"),
            test_server(),
            TEST_TOKEN.to_owned(),
        ))
    }

    fn authed_request(uri: &str) -> Request<Body> {
        let authed_uri = if uri.contains('?') {
            format!("{uri}&token={TEST_TOKEN}")
        } else {
            format!("{uri}?token={TEST_TOKEN}")
        };
        Request::builder()
            .uri(authed_uri)
            .body(Body::empty())
            .expect("test request should build")
    }

    async fn response_body_string(response: axum::response::Response) -> String {
        use axum::body::HttpBody;

        let mut body = response.into_body();
        let mut bytes = Vec::new();
        while let Some(chunk) = body.data().await {
            let chunk = chunk.expect("reading response body chunk should succeed");
            bytes.extend_from_slice(&chunk);
        }
        String::from_utf8(bytes).expect("response body should be valid utf-8")
    }

    fn test_document(identifier: &str, source: &str) -> MarkdownDocument {
        MarkdownDocument {
            identifier: identifier.to_owned(),
            canonical_path: PathBuf::from(identifier),
            source: source.to_owned(),
            kind: DocumentKind::Markdown,
        }
    }

    #[tokio::test]
    async fn unauthenticated_request_without_token_then_returns_unauthorized() {
        // Arrange
        let app = test_router();

        // Act & Assert
        for path in [
            "/",
            "/documents/README.md",
            "/revisions/README.md",
            "/document-content.css",
            "/app.css",
            "/viewer-media.js",
            "/app.js",
            "/mermaid.js",
            "/diagrams/0/0",
        ] {
            let request = Request::builder()
                .uri(path)
                .body(Body::empty())
                .expect("test request should build");
            let response = app
                .clone()
                .oneshot(request)
                .await
                .expect("router should respond");
            assert_eq!(
                response.status(),
                axum::http::StatusCode::UNAUTHORIZED,
                "unauthenticated request to {path} should be rejected"
            );
        }
    }

    #[tokio::test]
    async fn request_with_token_query_then_returns_ok_with_no_referrer_and_no_cookie() {
        // Arrange
        let app = test_router();
        let request = Request::builder()
            .uri(format!("/?token={TEST_TOKEN}"))
            .body(Body::empty())
            .expect("test request should build");

        // Act
        let response = app.oneshot(request).await.expect("router should respond");

        // Assert
        assert_eq!(response.status(), axum::http::StatusCode::OK);
        assert!(response.headers().get(header::SET_COOKIE).is_none());
        assert_eq!(
            response
                .headers()
                .get(header::REFERRER_POLICY)
                .expect("referrer policy should be set"),
            "no-referrer"
        );
    }

    #[tokio::test]
    async fn request_with_mismatched_token_then_returns_unauthorized() {
        // Arrange
        let app = test_router();
        let request = Request::builder()
            .uri("/?token=wrong-token")
            .body(Body::empty())
            .expect("test request should build");

        // Act
        let response = app.oneshot(request).await.expect("router should respond");

        // Assert
        assert_eq!(response.status(), axum::http::StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn request_with_cookie_only_then_returns_unauthorized() {
        // Arrange
        let app = test_router();
        let request = Request::builder()
            .uri("/")
            .header(header::COOKIE, format!("lens-session={TEST_TOKEN}"))
            .body(Body::empty())
            .expect("test request should build");

        // Act
        let response = app.oneshot(request).await.expect("router should respond");

        // Assert
        assert_eq!(response.status(), axum::http::StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn unknown_document_path_then_returns_not_found() {
        // Arrange
        let app = test_router();
        let request = authed_request("/documents/../../etc/passwd");

        // Act
        let response = app.oneshot(request).await.expect("router should respond");

        // Assert
        assert_eq!(response.status(), axum::http::StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn unknown_document_revision_path_then_returns_not_found() {
        // Arrange
        let app = test_router();
        let request = authed_request("/revisions/.private.md");

        // Act
        let response = app.oneshot(request).await.expect("router should respond");

        // Assert
        assert_eq!(response.status(), axum::http::StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn discovered_document_path_then_returns_document() {
        // Arrange
        let app = test_router_with_documents(
            vec![
                test_document("README.md", "# Read me"),
                test_document("guides/intro.md", "# Introduction"),
            ],
            0,
        );
        let request = authed_request("/documents/guides/intro.md");

        // Act
        let response = app.oneshot(request).await.expect("router should respond");

        // Assert
        assert_eq!(response.status(), axum::http::StatusCode::OK);
    }

    #[tokio::test]
    async fn unknown_diagram_then_returns_not_found() {
        // Arrange
        let app = test_router();
        let request = authed_request("/diagrams/99/0");

        // Act
        let response = app.oneshot(request).await.expect("router should respond");

        // Assert
        assert_eq!(response.status(), axum::http::StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn renderer_disable_request_then_returns_not_found() {
        // Arrange
        let app = test_router();
        let request = Request::builder()
            .method("POST")
            .uri(format!("/renderer/disable?token={TEST_TOKEN}"))
            .body(Body::empty())
            .expect("disable request should build");

        // Act
        let response = app.oneshot(request).await.expect("router should respond");

        // Assert
        assert_eq!(response.status(), axum::http::StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn document_request_then_sets_restrictive_content_security_policy() {
        // Arrange
        let app = test_router();
        let request = authed_request("/");

        // Act
        let response = app.oneshot(request).await.expect("router should respond");

        // Assert
        assert_eq!(response.status(), axum::http::StatusCode::OK);
        assert_eq!(
            response
                .headers()
                .get("content-security-policy")
                .expect("CSP should be set"),
            "default-src 'self'; base-uri 'none'; font-src 'self' data:; img-src 'self' data:; object-src 'none'; script-src 'self'; style-src 'self' 'unsafe-inline'"
        );
    }

    #[tokio::test]
    async fn authed_mermaid_script_request_then_returns_javascript_content() {
        // Arrange
        let app = test_router();
        let request = authed_request("/mermaid.js");

        // Act
        let response = app.oneshot(request).await.expect("router should respond");

        // Assert
        assert_eq!(response.status(), axum::http::StatusCode::OK);
        assert_eq!(
            response
                .headers()
                .get(header::CONTENT_TYPE)
                .expect("content type should be set"),
            "text/javascript; charset=utf-8"
        );
    }

    #[tokio::test]
    async fn authenticated_katex_script_request_then_returns_javascript_content() {
        // Arrange
        let app = test_router();
        let request = authed_request("/katex.js");

        // Act
        let response = app.oneshot(request).await.expect("router should respond");

        // Assert
        assert_eq!(response.status(), axum::http::StatusCode::OK);
        assert_eq!(
            response
                .headers()
                .get(header::CONTENT_TYPE)
                .expect("content type should be set"),
            "text/javascript; charset=utf-8"
        );
        let body = response_body_string(response).await;
        assert!(body.contains("0.16.22"));
    }

    #[tokio::test]
    async fn authenticated_katex_stylesheet_request_then_returns_css_content() {
        // Arrange
        let app = test_router();
        let request = authed_request("/katex.css");

        // Act
        let response = app.oneshot(request).await.expect("router should respond");

        // Assert
        assert_eq!(response.status(), axum::http::StatusCode::OK);
        assert_eq!(
            response
                .headers()
                .get(header::CONTENT_TYPE)
                .expect("content type should be set"),
            "text/css; charset=utf-8"
        );
        let body = response_body_string(response).await;
        assert!(body.contains("@font-face"));
    }

    #[tokio::test]
    async fn authenticated_viewer_media_script_request_then_returns_javascript_content() {
        let app = test_router();
        let request = authed_request("/viewer-media.js");

        let response = app.oneshot(request).await.expect("router should respond");

        assert_eq!(response.status(), axum::http::StatusCode::OK);
        assert_eq!(
            response
                .headers()
                .get(header::CONTENT_TYPE)
                .expect("content type should be set"),
            "text/javascript; charset=utf-8"
        );
    }

    #[tokio::test]
    async fn authenticated_document_content_stylesheet_request_then_returns_css_content() {
        let app = test_router();
        let request = authed_request("/document-content.css");

        let response = app.oneshot(request).await.expect("router should respond");

        assert_eq!(response.status(), axum::http::StatusCode::OK);
        assert_eq!(
            response
                .headers()
                .get(header::CONTENT_TYPE)
                .expect("content type should be set"),
            "text/css; charset=utf-8"
        );
    }

    #[tokio::test]
    async fn unauthenticated_katex_asset_request_then_returns_unauthorized() {
        // Arrange
        let app = test_router();
        let script_request = Request::builder()
            .uri("/katex.js")
            .body(Body::empty())
            .expect("test request should build");
        let stylesheet_request = Request::builder()
            .uri("/katex.css")
            .body(Body::empty())
            .expect("test request should build");

        // Act
        let script_response = app
            .clone()
            .oneshot(script_request)
            .await
            .expect("router should respond");
        let stylesheet_response = app
            .oneshot(stylesheet_request)
            .await
            .expect("router should respond");

        // Assert
        assert_eq!(
            script_response.status(),
            axum::http::StatusCode::UNAUTHORIZED,
            "unauthenticated request to /katex.js should be rejected"
        );
        assert_eq!(
            stylesheet_response.status(),
            axum::http::StatusCode::UNAUTHORIZED,
            "unauthenticated request to /katex.css should be rejected"
        );
    }

    struct SourceRouteFixture {
        root: std::path::PathBuf,
        app: axum::Router,
    }

    impl SourceRouteFixture {
        fn new(name: &str) -> Self {
            let root = std::env::temp_dir()
                .join(format!("lens-routes-source-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&root);
            std::fs::create_dir_all(root.join("src")).expect("src dir should be creatable");
            std::fs::create_dir_all(root.join("source")).expect("source dir should be creatable");
            std::fs::create_dir_all(root.join("docs")).expect("docs dir should be creatable");
            let readme = root.join("README.md");
            let guide_in_source = root.join("source/guide.md");
            std::fs::write(&readme, "# Root\n\n[Code](src/lib.rs#L1)\n")
                .expect("readme should be writable");
            std::fs::write(&guide_in_source, "# Guide under source dir\n")
                .expect("source/guide.md should be writable");
            let canonical_root = std::fs::canonicalize(&root).expect("root should canonicalize");
            let documents = vec![
                MarkdownDocument {
                    identifier: "README.md".to_owned(),
                    canonical_path: std::fs::canonicalize(readme)
                        .expect("readme should canonicalize"),
                    source: "# Root\n\n[Code](src/lib.rs#L1)\n".to_owned(),
                    kind: DocumentKind::Markdown,
                },
                MarkdownDocument {
                    identifier: "source/guide.md".to_owned(),
                    canonical_path: std::fs::canonicalize(guide_in_source)
                        .expect("source/guide.md should canonicalize"),
                    source: "# Guide under source dir\n".to_owned(),
                    kind: DocumentKind::Markdown,
                },
            ];
            let app = router(viewer_state(
                canonical_root,
                documents,
                0,
                renderer_client().expect("test client should initialize"),
                test_server(),
                TEST_TOKEN.to_owned(),
            ));
            Self { root, app }
        }
    }

    impl Drop for SourceRouteFixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    #[tokio::test]
    async fn authenticated_request_to_valid_source_then_returns_html_with_lines_and_token() {
        // Arrange
        let fixture = SourceRouteFixture::new("valid-source");
        std::fs::write(
            fixture.root.join("src/lib.rs"),
            "pub fn ok() -> bool {\n    true\n}\n",
        )
        .expect("source should be writable");
        let request = authed_request("/source/src/lib.rs");

        // Act
        let response = fixture
            .app
            .clone()
            .oneshot(request)
            .await
            .expect("router should respond");

        // Assert
        assert_eq!(response.status(), axum::http::StatusCode::OK);
        assert!(response
            .headers()
            .get(header::CONTENT_SECURITY_POLICY)
            .is_some());
        let body = response_body_string(response).await;
        assert!(body.contains("data-source-path=\"src/lib.rs\""));
        assert!(body.contains("data-source-revision="));
        assert!(body.contains(&format!("data-session-token=\"{TEST_TOKEN}\"")));
        assert!(body.contains(&format!(
            "href=\"/?token={TEST_TOKEN}\">← Documentation</a>"
        )));
        assert!(body.contains("<tr id=\"L1\" class=\"source-line\">"));
        assert!(body.contains("pub fn ok() -&gt; bool {"));
    }

    #[tokio::test]
    async fn unauthenticated_request_to_source_then_returns_unauthorized() {
        // Arrange
        let fixture = SourceRouteFixture::new("unauth-source");
        std::fs::write(fixture.root.join("src/lib.rs"), "fn main() {}")
            .expect("source should be writable");

        // Act & Assert
        for path in ["/source/src/lib.rs", "/source-revisions/src/lib.rs"] {
            let request = Request::builder()
                .uri(path)
                .body(Body::empty())
                .expect("request should build");
            let response = fixture
                .app
                .clone()
                .oneshot(request)
                .await
                .expect("router should respond");
            assert_eq!(response.status(), axum::http::StatusCode::UNAUTHORIZED);
        }
    }

    #[tokio::test]
    async fn request_to_unauthorized_source_or_markdown_document_then_returns_document_unavailable_page(
    ) {
        // Arrange
        let fixture = SourceRouteFixture::new("unauth-targets");
        std::fs::write(fixture.root.join(".env"), "SECRET=1").expect("hidden should be writable");
        std::fs::write(fixture.root.join("src/lib.rs"), "fn main() {}")
            .expect("source should be writable");

        // Act & Assert
        for path in [
            "/source/../../etc/passwd",
            "/source/.env",
            "/source/src",
            "/source/src/missing.rs",
            "/source//src/lib.rs",
            "/source/README.md",
            "/source/source/guide.md",
            "/source-revisions/README.md",
            "/source-revisions/.env",
        ] {
            let response = fixture
                .app
                .clone()
                .oneshot(authed_request(path))
                .await
                .expect("router should respond");
            assert_eq!(
                response.status(),
                axum::http::StatusCode::NOT_FOUND,
                "expected 404 for {path}"
            );
        }
    }

    #[tokio::test]
    async fn request_to_binary_file_then_returns_binary_notice_with_refresh_attributes() {
        // Arrange
        let fixture = SourceRouteFixture::new("binary-notice");
        std::fs::write(fixture.root.join("src/blob.bin"), b"\x00\xff\x00")
            .expect("binary should be writable");

        // Act
        let response = fixture
            .app
            .clone()
            .oneshot(authed_request("/source/src/blob.bin"))
            .await
            .expect("router should respond");

        // Assert
        assert_eq!(response.status(), axum::http::StatusCode::OK);
        let body = response_body_string(response).await;
        assert!(body.contains("Binary file cannot be displayed as text."));
        assert!(body.contains("data-source-path=\"src/blob.bin\""));
        assert!(body.contains("data-source-revision="));
        assert!(body.contains(&format!(
            "href=\"/?token={TEST_TOKEN}\">← Documentation</a>"
        )));
    }

    #[tokio::test]
    async fn request_to_oversized_file_then_returns_size_limit_notice_with_refresh_attributes() {
        // Arrange
        let fixture = SourceRouteFixture::new("oversized-notice");
        std::fs::write(
            fixture.root.join("src/huge.bin"),
            vec![0u8; 10 * 1024 * 1024],
        )
        .expect("oversized file should be writable");

        // Act
        let response = fixture
            .app
            .clone()
            .oneshot(authed_request("/source/src/huge.bin"))
            .await
            .expect("router should respond");

        // Assert
        assert_eq!(response.status(), axum::http::StatusCode::OK);
        let body = response_body_string(response).await;
        assert!(body.contains("File size (10.0 MB) exceeds maximum supported view limit (2.0 MB)."));
        assert!(body.contains("data-source-path=\"src/huge.bin\""));
        assert!(body.contains("data-source-revision="));
        assert!(body.contains(&format!(
            "href=\"/?token={TEST_TOKEN}\">← Documentation</a>"
        )));
    }

    #[tokio::test]
    async fn request_to_near_threshold_oversized_file_then_distinguishes_size_from_limit() {
        // Arrange
        let fixture = SourceRouteFixture::new("near-threshold-oversized-notice");
        std::fs::write(
            fixture.root.join("src/near_limit.txt"),
            vec![b'a'; (crate::source_link::MAX_SOURCE_SIZE as usize) + 1],
        )
        .expect("near-threshold oversized file should be writable");

        // Act
        let response = fixture
            .app
            .clone()
            .oneshot(authed_request("/source/src/near_limit.txt"))
            .await
            .expect("router should respond");

        // Assert
        assert_eq!(response.status(), axum::http::StatusCode::OK);
        let body = response_body_string(response).await;
        assert!(!body.contains("File size (2.0 MB) exceeds maximum supported view limit (2.0 MB)."));
        assert!(body.contains("File size (2.0 MB, 2097153 B) exceeds maximum supported view limit (2.0 MB, 2097152 B)."));
    }

    #[tokio::test]
    async fn document_under_source_directory_then_uses_document_revision_without_collision() {
        // Arrange
        let fixture = SourceRouteFixture::new("source-dir-doc");

        // Act
        let doc_rev = fixture
            .app
            .clone()
            .oneshot(authed_request("/revisions/source/guide.md"))
            .await
            .expect("router should respond");
        let source_rev = fixture
            .app
            .clone()
            .oneshot(authed_request("/source-revisions/source/guide.md"))
            .await
            .expect("router should respond");

        // Assert
        assert_eq!(doc_rev.status(), axum::http::StatusCode::OK);
        assert_eq!(response_body_string(doc_rev).await, "0");
        assert_eq!(source_rev.status(), axum::http::StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn newly_created_markdown_document_then_admits_on_view_and_keeps_revision_readonly_until_admitted(
    ) {
        // Arrange
        let fixture = SourceRouteFixture::new("on-demand-admit");
        std::fs::write(
            fixture.root.join("docs/new.md"),
            "# Newly created doc\n\nHello world.\n",
        )
        .expect("new markdown should be writable");

        // Act
        let rev_before = fixture
            .app
            .clone()
            .oneshot(authed_request("/revisions/docs/new.md"))
            .await
            .expect("router should respond");
        let view = fixture
            .app
            .clone()
            .oneshot(authed_request("/documents/docs/new.md"))
            .await
            .expect("router should respond");
        let rev_after = fixture
            .app
            .clone()
            .oneshot(authed_request("/revisions/docs/new.md"))
            .await
            .expect("router should respond");

        // Assert
        assert_eq!(rev_before.status(), axum::http::StatusCode::NOT_FOUND);
        assert_eq!(view.status(), axum::http::StatusCode::OK);
        let body = response_body_string(view).await;
        assert!(body.contains("Newly created doc"));
        assert_eq!(rev_after.status(), axum::http::StatusCode::OK);
        assert_eq!(response_body_string(rev_after).await, "0");
    }

    #[tokio::test]
    async fn newly_created_hidden_or_oversized_markdown_document_then_returns_not_found() {
        // Arrange
        let fixture = SourceRouteFixture::new("on-demand-reject");
        std::fs::write(fixture.root.join(".private.md"), "# Secret")
            .expect("hidden markdown should be writable");
        std::fs::write(
            fixture.root.join("docs/huge.md"),
            vec![b'a'; 3 * 1024 * 1024],
        )
        .expect("huge markdown should be writable");

        // Act
        let hidden = fixture
            .app
            .clone()
            .oneshot(authed_request("/documents/.private.md"))
            .await
            .expect("router should respond");
        let huge = fixture
            .app
            .clone()
            .oneshot(authed_request("/documents/docs/huge.md"))
            .await
            .expect("router should respond");
        let double_slash = fixture
            .app
            .clone()
            .oneshot(authed_request("/documents//README.md"))
            .await
            .expect("router should respond");

        // Assert
        assert_eq!(hidden.status(), axum::http::StatusCode::NOT_FOUND);
        assert_eq!(huge.status(), axum::http::StatusCode::NOT_FOUND);
        assert_eq!(double_slash.status(), axum::http::StatusCode::NOT_FOUND);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn posix_colon_source_path_then_renders_for_raw_and_percent_encoded_requests() {
        // Arrange
        let fixture = SourceRouteFixture::new("posix-colon-route");
        std::fs::write(fixture.root.join("report:section"), "section-body\n")
            .expect("colon source file should be writable");

        // Act
        let raw_response = fixture
            .app
            .clone()
            .oneshot(authed_request("/source/report:section"))
            .await
            .expect("router should respond");
        let encoded_response = fixture
            .app
            .clone()
            .oneshot(authed_request("/source/report%3Asection"))
            .await
            .expect("router should respond");

        // Assert
        assert_eq!(raw_response.status(), axum::http::StatusCode::OK);
        assert_eq!(encoded_response.status(), axum::http::StatusCode::OK);
        assert!(response_body_string(raw_response)
            .await
            .contains("section-body"));
        assert!(response_body_string(encoded_response)
            .await
            .contains("section-body"));
    }
}
