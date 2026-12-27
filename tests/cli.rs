use std::{
    env,
    io::{BufRead, BufReader, Read},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        atomic::{AtomicUsize, Ordering},
        mpsc, Mutex, MutexGuard,
    },
    time::Duration,
};

static SERVICE_TESTS: Mutex<()> = Mutex::new(());
static CLI_SERVICE_SEQUENCE: AtomicUsize = AtomicUsize::new(0);

fn lens_command() -> Command {
    Command::new(env!("CARGO_BIN_EXE_lens"))
}

fn accepts_server_configured_serve<F, Fut>(_serve: F)
where
    F: FnOnce(lens::MarkdownTarget) -> Fut,
{
}

#[test]
fn public_serve_entry_point_then_accepts_only_target() {
    // Arrange
    let serve = lens::serve;

    // Act
    accepts_server_configured_serve(serve);

    // Assert
    // The function bound is the compile-time public API assertion.
}

#[test]
fn help_flag_then_describes_optional_target_without_renderer_selection() {
    // Arrange
    let mut command = lens_command();
    command.arg("--help");

    // Act
    let output = command.output().expect("Lens help command should run");

    // Assert
    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).expect("help output should be UTF-8");
    let executable_name = Path::new(env!("CARGO_BIN_EXE_lens"))
        .file_name()
        .expect("Lens executable path should have a file name")
        .to_string_lossy();
    assert!(stdout.contains(&format!("Usage: {executable_name} [OPTIONS] [TARGET]")));
    assert!(stdout.contains("--scope <SCOPE>"));
    assert!(stdout.contains("[possible values: repository, target]"));
    assert!(!stdout.contains("--renderer"));
    assert!(!stdout.contains("lens-background-service"));
    assert!(stdout.contains("lens --scope target .hidden/docs"));
}

#[test]
fn renderer_argument_then_reports_unknown_argument() {
    // Arrange
    let missing_target = unique_path("renderer-argument-target.md");
    let mut command = lens_command();
    command.args(["--renderer", "public"]);
    command.arg(missing_target);

    // Act
    let output = command.output().expect("Lens command should run");

    // Assert
    assert!(!output.status.success());
    let stderr = String::from_utf8(output.stderr).expect("error output should be UTF-8");
    assert!(stderr.contains("unexpected argument '--renderer' found"));
    assert!(!stderr.contains("does not exist"));
}

#[test]
fn missing_target_then_reports_actionable_error() {
    // Arrange
    let service = BackgroundService::start("missing-target-service");
    let missing_target = unique_path("missing-target.md");
    let mut command = service.command();
    command.arg(&missing_target);

    // Act
    let output = command.output().expect("Lens command should run");

    // Assert
    assert!(!output.status.success());
    let stderr = String::from_utf8(output.stderr).expect("error output should be UTF-8");
    assert!(stderr.contains("does not exist"));
}

#[test]
fn ready_view_then_prints_only_loopback_url() {
    // Arrange
    let service = BackgroundService::start("ready-view-service");
    let document_root = unique_path("ready-view-root");
    std::fs::create_dir(&document_root).expect("test document root should be creatable");
    let document = document_root.join("README.md");
    std::fs::write(&document, "# Ready view").expect("test document should be writable");
    let mut command = service.command();
    command.args(["--scope", "target"]);
    command.arg(&document);

    // Act
    let output = command.output().expect("Lens command should run");

    // Assert
    let stderr = String::from_utf8(output.stderr).expect("command error output should be UTF-8");
    assert!(output.status.success(), "Lens command failed: {stderr}");
    assert!(stderr.is_empty());
    let stdout = String::from_utf8(output.stdout).expect("command output should be UTF-8");
    assert!(stdout.starts_with("http://127.0.0.1:"));
    assert_eq!(stdout.lines().count(), 1);
    std::fs::remove_dir_all(document_root).expect("test document root should be removable");
}

#[test]
fn empty_current_directory_then_reports_no_documents_error() {
    // Arrange
    let service = BackgroundService::start("empty-directory-service");
    let directory = unique_path("empty-document-root");
    std::fs::create_dir(&directory).expect("test directory should be creatable");
    let mut command = service.command();
    command.current_dir(&directory);

    // Act
    let output = command.output().expect("Lens command should run");

    // Assert
    assert!(!output.status.success());
    let stderr = String::from_utf8(output.stderr).expect("error output should be UTF-8");
    assert!(stderr.contains("contains no discoverable Markdown or PlantUML documents"));
    std::fs::remove_dir(directory).expect("test directory should be removable");
}

#[test]
fn stop_command_when_service_running_then_stops_service_and_exits_zero() {
    // Arrange
    let mut service = BackgroundService::start("stop-active-service");
    let mut command = service.command();
    command.arg("stop");

    // Act
    let output = command.output().expect("lens stop command should run");

    // Assert
    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).expect("output should be UTF-8");
    assert!(stdout.contains("Lens background service stopped."));

    let wait_result = wait_for_child_exit(&mut service.child, Duration::from_secs(3));
    assert!(
        wait_result,
        "background service process should exit after stop"
    );

    // Act
    let second_output = service
        .command()
        .arg("stop")
        .output()
        .expect("subsequent lens stop command should run");

    // Assert
    assert!(second_output.status.success());
    let second_stdout = String::from_utf8(second_output.stdout).expect("output should be UTF-8");
    assert!(second_stdout.contains("No Lens background service is running."));
}

#[test]
fn concurrent_stop_commands_when_service_running_then_all_succeed_and_exit_zero() {
    // Arrange
    let mut service = BackgroundService::start("concurrent-cli-stops");

    // Act
    let handles: Vec<_> = (0..4)
        .map(|_| {
            let mut command = service.command();
            command.arg("stop");
            std::thread::spawn(move || command.output().expect("lens stop command should run"))
        })
        .collect();

    let mut outputs = Vec::new();
    for handle in handles {
        outputs.push(handle.join().expect("thread should join"));
    }

    // Assert
    for output in outputs {
        let stdout_lossy = String::from_utf8_lossy(&output.stdout);
        let stderr_lossy = String::from_utf8_lossy(&output.stderr);
        assert!(
            output.status.success(),
            "lens stop failed with status {}; stdout: {stdout_lossy:?}; stderr: {stderr_lossy:?}",
            output.status
        );
        let stdout = String::from_utf8(output.stdout).expect("output should be UTF-8");
        assert!(
            stdout.contains("Lens background service stopped.")
                || stdout.contains("No Lens background service is running.")
        );
    }

    let wait_result = wait_for_child_exit(&mut service.child, Duration::from_secs(3));
    assert!(
        wait_result,
        "background service process should exit after stop"
    );
}

#[test]
fn stop_command_when_service_not_running_then_reports_inactive_and_exits_zero() {
    // Arrange
    let _guard = SERVICE_TESTS
        .lock()
        .expect("service test lock should be available");
    let runtime_directory = unique_runtime_directory();
    create_private_directory(&runtime_directory);
    let mut command = lens_command();
    command.env("XDG_RUNTIME_DIR", &runtime_directory);
    command.arg("stop");

    // Act
    let output = command.output().expect("lens stop command should run");

    // Assert
    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).expect("output should be UTF-8");
    assert!(stdout.contains("No Lens background service is running."));

    if runtime_directory.exists() {
        let _ = std::fs::remove_dir_all(&runtime_directory);
    }
}

#[test]
fn stop_command_help_flag_then_describes_stop_command() {
    // Arrange
    let mut command = lens_command();
    command.args(["stop", "--help"]);

    // Act
    let output = command.output().expect("lens stop help should run");

    // Assert
    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).expect("help output should be UTF-8");
    assert!(stdout.contains("Stop the background Lens service for the current user"));
}

#[cfg(unix)]
#[test]
fn stop_command_when_stale_socket_exists_then_removes_socket_and_exits_zero() {
    // Arrange
    let _guard = SERVICE_TESTS
        .lock()
        .expect("service test lock should be available");
    let runtime_directory = unique_runtime_directory();
    create_private_directory(&runtime_directory);
    let lens_dir = runtime_directory.join("lens");
    create_private_directory(&lens_dir);
    let endpoint = lens_dir.join("service-v1.sock");
    let stale = std::os::unix::net::UnixListener::bind(&endpoint)
        .expect("stale endpoint should be creatable");
    drop(stale);
    assert!(
        endpoint.exists(),
        "stale socket file must exist before test"
    );

    let mut command = lens_command();
    command.env("XDG_RUNTIME_DIR", &runtime_directory);
    command.arg("stop");

    // Act
    let output = command.output().expect("lens stop command should run");

    // Assert
    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).expect("output should be UTF-8");
    assert!(stdout.contains("No Lens background service is running."));
    assert!(!endpoint.exists(), "stale socket file must be unlinked");

    if runtime_directory.exists() {
        let _ = std::fs::remove_dir_all(&runtime_directory);
    }
}

fn wait_for_child_exit(child: &mut Child, timeout: Duration) -> bool {
    let deadline = std::time::Instant::now() + timeout;
    loop {
        if let Ok(Some(_)) = child.try_wait() {
            return true;
        }
        if std::time::Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn unique_path(name: &str) -> PathBuf {
    env::temp_dir().join(format!("lens-cli-{}-{name}", std::process::id()))
}

fn unique_runtime_directory() -> PathBuf {
    let sequence = CLI_SERVICE_SEQUENCE.fetch_add(1, Ordering::SeqCst);
    env::temp_dir().join(format!("lcr-{}-{sequence}", std::process::id()))
}

struct BackgroundService {
    child: Child,
    runtime_directory: PathBuf,
    _guard: MutexGuard<'static, ()>,
}

impl BackgroundService {
    fn start(name: &str) -> Self {
        let _ = name;
        let guard = SERVICE_TESTS
            .lock()
            .expect("background service test lock should be available");
        let runtime_directory = unique_runtime_directory();
        if runtime_directory.exists() {
            std::fs::remove_dir_all(&runtime_directory)
                .expect("stale runtime directory should be removable");
        }
        create_private_directory(&runtime_directory);
        #[cfg(unix)]
        {
            let socket_path = runtime_directory.join("lens").join("service-v1.sock");
            assert!(
                socket_path.as_os_str().len() < 104,
                "CLI fixture socket path exceeds Unix sockaddr_un.sun_path capacity: {}",
                socket_path.display()
            );
        }
        let mut command = lens_command();
        command
            .arg("--lens-background-service")
            .env("XDG_RUNTIME_DIR", &runtime_directory)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = command
            .spawn()
            .expect("Lens background service should start");
        let stdout = child
            .stdout
            .take()
            .expect("service standard output should be captured");
        let stderr = child
            .stderr
            .take()
            .expect("service standard error should be captured");
        let (sender, receiver) = mpsc::channel();
        std::thread::spawn(move || {
            let mut line = String::new();
            let result = BufReader::new(stdout).read_line(&mut line).map(|_| line);
            let _ = sender.send(result);
        });
        let stderr_handle = std::thread::spawn(move || {
            let mut err_output = String::new();
            let _ = BufReader::new(stderr).read_to_string(&mut err_output);
            err_output
        });
        let readiness = match receiver.recv_timeout(Duration::from_secs(10)) {
            Ok(Ok(line)) => line,
            Ok(Err(err)) => {
                let _ = child.kill();
                let err_output = stderr_handle.join().unwrap_or_default();
                panic!("Lens background service readiness should be readable: {err}; child stderr: {err_output}");
            }
            Err(err) => {
                let _ = child.kill();
                let err_output = stderr_handle.join().unwrap_or_default();
                panic!("Lens background service should report readiness: {err}; child stderr: {err_output}");
            }
        };
        if readiness.trim() != "Lens background service is ready" {
            let _ = child.kill();
            let err_output = stderr_handle.join().unwrap_or_default();
            panic!(
                "Lens background service failed to report ready: observed readiness: {:?}; child stderr: {}",
                readiness.trim(),
                err_output
            );
        }
        Self {
            child,
            runtime_directory,
            _guard: guard,
        }
    }

    fn command(&self) -> Command {
        let mut command = lens_command();
        command.env("XDG_RUNTIME_DIR", &self.runtime_directory);
        command
    }
}

impl Drop for BackgroundService {
    fn drop(&mut self) {
        if self.child.try_wait().ok().flatten().is_none() {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
        if self.runtime_directory.exists() {
            std::fs::remove_dir_all(&self.runtime_directory)
                .expect("runtime directory should be removable");
        }
    }
}

fn create_private_directory(path: &Path) {
    use std::os::unix::fs::DirBuilderExt;

    std::fs::DirBuilder::new()
        .mode(0o700)
        .create(path)
        .expect("private runtime directory should be creatable");
}

#[cfg(unix)]
#[test]
fn cli_fixture_socket_path_then_fits_within_unix_sun_path_limit() {
    // Arrange
    let deep_temp = PathBuf::from("/var/folders/zz/zyxvpxvq6csfxvn_n0000000000000/T");
    let sequence = 999;
    let pid = 99999;

    // Act
    let directory = deep_temp.join(format!("lcr-{pid}-{sequence}"));
    let socket_path = directory.join("lens").join("service-v1.sock");

    // Assert
    assert!(
        socket_path.as_os_str().len() < 104,
        "simulated macOS CLI fixture socket path must fit within 104 bytes capacity: {}",
        socket_path.display()
    );
}

fn init_git_worktree(dir: &Path) {
    std::fs::create_dir_all(dir).expect("git worktree dir should be creatable");
    let run = |args: &[&str]| {
        let out = Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(args)
            .output()
            .expect("git command should run");
        assert!(
            out.status.success(),
            "git {args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    };
    run(&["init", "-b", "main"]);
    run(&["config", "user.name", "Lens Test"]);
    run(&["config", "user.email", "lens-test@example.com"]);
    run(&["config", "commit.gpgsign", "false"]);
    std::fs::write(dir.join("README.md"), "# Review Test\n").expect("readme should be writable");
    run(&["add", "-A"]);
    run(&["commit", "-m", "initial"]);
}

struct ReviewCliFixture {
    base: PathBuf,
    repo: PathBuf,
    state_dir: PathBuf,
}

impl ReviewCliFixture {
    fn new(name: &str) -> Self {
        let base = unique_path(name);
        let _ = std::fs::remove_dir_all(&base);
        let repo = base.join("repo");
        let state_dir = base.join("state");
        init_git_worktree(&repo);
        Self {
            base,
            repo,
            state_dir,
        }
    }
}

impl Drop for ReviewCliFixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.base);
    }
}

#[test]
fn review_export_empty_worktree_then_exits_zero_without_creating_state_or_repo_files() {
    let fixture = ReviewCliFixture::new("review-export-empty");

    let md_out = lens_command()
        .args(["review", "export"])
        .arg(&fixture.repo)
        .env("LENS_STATE_DIR", &fixture.state_dir)
        .output()
        .expect("review export should run");
    assert!(
        md_out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&md_out.stderr)
    );
    assert_eq!(
        String::from_utf8(md_out.stdout).unwrap(),
        "No published review comments.\n"
    );
    assert!(md_out.stderr.is_empty());

    let json_out = lens_command()
        .args(["review", "export", "--json"])
        .arg(&fixture.repo)
        .env("LENS_STATE_DIR", &fixture.state_dir)
        .output()
        .expect("review export --json should run");
    assert!(json_out.status.success());
    let parsed: serde_json::Value =
        serde_json::from_slice(&json_out.stdout).expect("export output should be JSON");
    assert_eq!(parsed["schema_version"], 1);
    assert_eq!(parsed["comments"].as_array().unwrap().len(), 0);
    assert!(!fixture.state_dir.exists());

    let md_flag_out = lens_command()
        .args(["review", "export", "--markdown"])
        .arg(&fixture.repo)
        .env("LENS_STATE_DIR", &fixture.state_dir)
        .output()
        .expect("review export --markdown should run");
    assert!(md_flag_out.status.success());
    assert_eq!(
        String::from_utf8(md_flag_out.stdout).unwrap(),
        "No published review comments.\n"
    );

    let status_out = Command::new("git")
        .arg("-C")
        .arg(&fixture.repo)
        .args(["status", "--porcelain"])
        .output()
        .expect("git status should run");
    assert!(status_out.stdout.is_empty());
}

#[test]
fn review_export_invalid_flags_and_paths_then_fail_on_stderr_with_empty_stdout() {
    let fixture = ReviewCliFixture::new("review-export-errors");
    let plain = fixture.base.join("plain");
    std::fs::create_dir_all(&plain).unwrap();

    for args in [
        vec!["review", "export", "--json", "--markdown"],
        vec!["review", "export", "--yaml"],
        vec!["review", "--base", "main", "export"],
        vec!["review", "somepath", "export"],
        vec!["--scope", "target", "review", "export"],
    ] {
        let out = lens_command()
            .args(&args)
            .env("LENS_STATE_DIR", &fixture.state_dir)
            .output()
            .expect("command should run");
        assert!(!out.status.success(), "expected failure for {args:?}");
        assert!(out.stdout.is_empty(), "expected empty stdout for {args:?}");
        assert!(!out.stderr.is_empty(), "expected stderr for {args:?}");
    }

    for path in [plain, fixture.base.join("missing")] {
        let out = lens_command()
            .args(["review", "export"])
            .arg(&path)
            .env("LENS_STATE_DIR", &fixture.state_dir)
            .output()
            .expect("command should run");
        assert!(
            !out.status.success(),
            "expected failure for {}",
            path.display()
        );
        assert!(out.stdout.is_empty());
        assert!(!out.stderr.is_empty());
    }
}

#[test]
fn review_export_with_corrupt_state_file_then_fails_on_stderr_with_empty_stdout() {
    use sha2::{Digest, Sha256};
    use std::os::unix::ffi::OsStrExt;

    let fixture = ReviewCliFixture::new("review-export-corrupt");
    std::fs::create_dir_all(&fixture.state_dir).unwrap();
    let canonical = std::fs::canonicalize(&fixture.repo).unwrap();
    let mut hasher = Sha256::new();
    hasher.update(canonical.as_os_str().as_bytes());
    hasher.update([0u8]);
    hasher.update(b"refs/heads/main");
    let key = format!("{:x}", hasher.finalize());
    std::fs::write(fixture.state_dir.join(format!("{key}.json")), "{bad json").unwrap();

    let out = lens_command()
        .args(["review", "export", "--json"])
        .arg(&fixture.repo)
        .env("LENS_STATE_DIR", &fixture.state_dir)
        .output()
        .expect("command should run");
    assert!(!out.status.success());
    assert!(out.stdout.is_empty());
    assert!(!out.stderr.is_empty());
}

#[test]
fn review_dot_slash_export_then_targets_literal_export_path_instead_of_export_subcommand() {
    let fixture = ReviewCliFixture::new("review-literal-export");

    let service = BackgroundService::start("review-literal-export");
    let out = service
        .command()
        .current_dir(&fixture.repo)
        .args(["review", "./export"])
        .env("LENS_STATE_DIR", &fixture.state_dir)
        .output()
        .expect("lens review ./export should run");
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("./export"),
        "expected literal path error naming ./export, got: {stderr}"
    );
}

#[test]
fn review_export_include_resolved_then_filters_resolved_and_always_excludes_drafts() {
    use sha2::{Digest, Sha256};
    use std::os::unix::ffi::OsStrExt;

    let fixture = ReviewCliFixture::new("review-export-resolved");
    std::fs::create_dir_all(&fixture.state_dir).unwrap();
    let canonical = std::fs::canonicalize(&fixture.repo).unwrap();
    let mut hasher = Sha256::new();
    hasher.update(canonical.as_os_str().as_bytes());
    hasher.update([0u8]);
    hasher.update(b"refs/heads/main");
    let key = format!("{:x}", hasher.finalize());
    let sha = "a".repeat(40);
    let record = serde_json::json!({
        "schema_version": 1,
        "worktree": canonical.to_string_lossy(),
        "branch": "refs/heads/main",
        "sections": {},
        "section_orders": {},
        "comments": [
            {
                "id": "d001",
                "created_at": "2026-12-26T00:00:01Z",
                "severity": "Blocker",
                "state": "draft",
                "resolved": false,
                "body": "draft hidden",
                "anchor": { "kind": "file", "path": "README.md" },
                "anchor_hash": null,
                "snippet": null,
                "snapshot_sha": null,
                "orphaned": false
            },
            {
                "id": "a001",
                "created_at": "2026-12-26T00:00:02Z",
                "severity": "Blocker",
                "state": "published",
                "resolved": false,
                "body": "open published",
                "anchor": { "kind": "file", "path": "README.md" },
                "anchor_hash": null,
                "snippet": null,
                "snapshot_sha": sha,
                "orphaned": false
            },
            {
                "id": "a002",
                "created_at": "2026-12-26T00:00:03Z",
                "severity": "Nit",
                "state": "published",
                "resolved": true,
                "body": "resolved published",
                "anchor": { "kind": "file", "path": "README.md" },
                "anchor_hash": null,
                "snippet": null,
                "snapshot_sha": sha,
                "orphaned": false
            }
        ]
    });
    std::fs::write(
        fixture.state_dir.join(format!("{key}.json")),
        serde_json::to_vec(&record).unwrap(),
    )
    .unwrap();

    let default_json = lens_command()
        .args(["review", "export", "--json"])
        .arg(&fixture.repo)
        .env("LENS_STATE_DIR", &fixture.state_dir)
        .output()
        .expect("default export should run");
    assert!(
        default_json.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&default_json.stderr)
    );
    let default_val: serde_json::Value = serde_json::from_slice(&default_json.stdout).unwrap();
    assert_eq!(default_val["schema_version"], 1);
    let default_comments = default_val["comments"].as_array().unwrap();
    assert_eq!(default_comments.len(), 1);
    assert_eq!(default_comments[0]["id"], "a001");
    assert_eq!(default_comments[0]["resolved"], false);

    let included_json = lens_command()
        .args(["review", "export", "--json", "--include-resolved"])
        .arg(&fixture.repo)
        .env("LENS_STATE_DIR", &fixture.state_dir)
        .output()
        .expect("include-resolved export should run");
    assert!(
        included_json.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&included_json.stderr)
    );
    let included_val: serde_json::Value = serde_json::from_slice(&included_json.stdout).unwrap();
    assert_eq!(included_val["schema_version"], 1);
    let included_comments = included_val["comments"].as_array().unwrap();
    assert_eq!(included_comments.len(), 2);
    assert_eq!(included_comments[0]["id"], "a001");
    assert_eq!(included_comments[0]["resolved"], false);
    assert_eq!(included_comments[1]["id"], "a002");
    assert_eq!(included_comments[1]["resolved"], true);

    let default_md = lens_command()
        .args(["review", "export", "--markdown"])
        .arg(&fixture.repo)
        .env("LENS_STATE_DIR", &fixture.state_dir)
        .output()
        .expect("default markdown export should run");
    assert!(default_md.status.success());
    let default_md_str = String::from_utf8(default_md.stdout).unwrap();
    assert!(default_md_str.contains("open published"));
    assert!(!default_md_str.contains("resolved published"));
    assert!(!default_md_str.contains("draft hidden"));

    let included_md = lens_command()
        .args(["review", "export", "--markdown", "--include-resolved"])
        .arg(&fixture.repo)
        .env("LENS_STATE_DIR", &fixture.state_dir)
        .output()
        .expect("include-resolved markdown export should run");
    assert!(included_md.status.success());
    let included_md_str = String::from_utf8(included_md.stdout).unwrap();
    assert!(included_md_str.contains("open published"));
    assert!(included_md_str.contains("resolved published"));
    assert!(!included_md_str.contains("draft hidden"));
}
