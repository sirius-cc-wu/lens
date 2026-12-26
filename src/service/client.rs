#![allow(unused_assignments)]

use std::{path::PathBuf, time::Duration};

use thiserror::Error;
use tokio::{
    io::{AsyncRead, AsyncWrite},
    time::{sleep, timeout, Instant},
};

use super::{
    endpoint::{self, ClientConnection, EndpointError},
    process::{self, ProcessError},
    protocol::{
        self, OpenErrorCode, OpenRequest, ProtocolError, ProtocolVersion, RequestId, ReviewRequest,
        ServiceRequest, ServiceResponse, StopRequest, WirePath,
    },
};
use crate::TargetScope;

const STARTUP_TIMEOUT: Duration = Duration::from_secs(3);
const ACKNOWLEDGMENT_TIMEOUT: Duration = Duration::from_secs(10);
const STOP_TIMEOUT: Duration = Duration::from_secs(3);
const CONNECT_RETRY_INTERVAL: Duration = Duration::from_millis(25);

#[derive(Debug)]
pub(crate) struct OpenInvocation {
    pub(crate) invocation_directory: PathBuf,
    pub(crate) target: Option<PathBuf>,
    pub(crate) scope: TargetScope,
    pub(crate) plantuml_server: Option<String>,
}

impl OpenInvocation {
    pub(crate) fn capture(
        target: Option<PathBuf>,
        scope: TargetScope,
    ) -> Result<Self, ClientError> {
        let invocation_directory =
            std::env::current_dir().map_err(ClientError::CurrentDirectory)?;
        Ok(Self {
            invocation_directory,
            target,
            scope,
            plantuml_server: std::env::var("LENS_PLANTUML_SERVER").ok(),
        })
    }
}

#[derive(Debug)]
pub(crate) struct ReviewInvocation {
    pub(crate) invocation_directory: PathBuf,
    pub(crate) path: Option<PathBuf>,
    pub(crate) base: Option<String>,
    pub(crate) plantuml_server: Option<String>,
    pub(crate) state_dir_override: Option<PathBuf>,
    pub(crate) xdg_state_home: Option<PathBuf>,
}

impl ReviewInvocation {
    pub(crate) fn capture(
        path: Option<PathBuf>,
        base: Option<String>,
    ) -> Result<Self, ClientError> {
        let invocation_directory =
            std::env::current_dir().map_err(ClientError::CurrentDirectory)?;
        Ok(Self {
            invocation_directory,
            path,
            base,
            plantuml_server: std::env::var("LENS_PLANTUML_SERVER").ok(),
            state_dir_override: std::env::var_os("LENS_STATE_DIR").map(PathBuf::from),
            xdg_state_home: std::env::var_os("XDG_STATE_HOME").map(PathBuf::from),
        })
    }
}

#[derive(Debug, Eq, PartialEq)]
pub(crate) enum ClientOutcome {
    Ready { view_url: String },
}

#[derive(Debug, Eq, PartialEq)]
pub(crate) enum StopOutcome {
    Stopped,
    NotRunning,
}

#[derive(Debug, Error)]
pub(crate) enum ClientError {
    #[error("Could not identify the current directory: {0}")]
    CurrentDirectory(std::io::Error),
    #[error("Could not create a request identifier: {0}")]
    RequestIdentifier(String),
    #[error(transparent)]
    Endpoint(#[from] EndpointError),
    #[error(transparent)]
    Process(#[from] ProcessError),
    #[error(transparent)]
    Protocol(#[from] ProtocolError),
    #[error("Lens background service did not start within three seconds")]
    StartupTimeout,
    #[error("Lens background service did not acknowledge the request within ten seconds")]
    AcknowledgmentTimeout,
    #[error("Lens background service did not acknowledge stop within three seconds")]
    StopAcknowledgmentTimeout,
    #[error("Lens background service returned a response for a different request")]
    MismatchedResponse,
    #[error("Lens background service uses an incompatible command protocol")]
    IncompatibleService,
    #[error("Lens background service could not handle the review request (an older service may be running). Run `lens stop` and retry.")]
    OutdatedServiceForReview,
    #[error("Lens background service returned an invalid loopback URL: {0}")]
    InvalidLoopbackUrl(String),
    #[error("{message}")]
    Rejected {
        code: OpenErrorCode,
        message: String,
    },
}

pub(crate) async fn stop_background_service() -> Result<StopOutcome, ClientError> {
    stop_background_service_with(endpoint::connect, STOP_TIMEOUT).await
}

pub(crate) async fn stop_background_service_with<C, Fut>(
    mut connect: C,
    timeout: Duration,
) -> Result<StopOutcome, ClientError>
where
    C: FnMut() -> Fut,
    Fut: std::future::Future<Output = Result<ClientConnection, EndpointError>>,
{
    let deadline = Instant::now() + timeout;
    let mut connection = loop {
        match connect().await {
            Ok(connection) => break connection,
            Err(error)
                if (error.is_busy() || error.is_disconnect()) && Instant::now() < deadline =>
            {
                sleep(CONNECT_RETRY_INTERVAL).await;
            }
            Err(error) if error.is_busy() || error.is_disconnect() => {
                return Err(ClientError::StopAcknowledgmentTimeout)
            }
            Err(error) if error.is_absent() => {
                endpoint::clean_stale_endpoint()?;
                return Ok(StopOutcome::NotRunning);
            }
            Err(error) => return Err(ClientError::Endpoint(error)),
        }
    };

    let request_id = new_request_id()?;
    let request = ServiceRequest::Stop(StopRequest {
        protocol_version: ProtocolVersion::CURRENT,
        request_id,
    });
    let remaining = deadline.saturating_duration_since(Instant::now());
    let response = match exchange_with_timeout(&mut connection, &request, remaining).await {
        Ok(response) => response,
        Err(ExchangeError::AcknowledgmentTimeout) => {
            return Err(ClientError::StopAcknowledgmentTimeout)
        }
        Err(ExchangeError::Protocol(ProtocolError::Io(io_error))) => {
            let verify_deadline =
                Instant::now() + std::cmp::max(remaining, Duration::from_millis(500));
            loop {
                match connect().await {
                    Err(error) if error.is_absent() => {
                        endpoint::clean_stale_endpoint()?;
                        return Ok(StopOutcome::Stopped);
                    }
                    Err(error)
                        if (error.is_busy() || error.is_disconnect())
                            && Instant::now() < verify_deadline =>
                    {
                        sleep(CONNECT_RETRY_INTERVAL).await;
                    }
                    Ok(mut retry_connection) if Instant::now() < verify_deadline => {
                        let verify_remaining =
                            verify_deadline.saturating_duration_since(Instant::now());
                        if let Ok(ServiceResponse::Stopped { .. }) =
                            exchange_with_timeout(&mut retry_connection, &request, verify_remaining)
                                .await
                        {
                            return Ok(StopOutcome::Stopped);
                        }
                        sleep(CONNECT_RETRY_INTERVAL).await;
                    }
                    _ if Instant::now() < verify_deadline => {
                        sleep(CONNECT_RETRY_INTERVAL).await;
                    }
                    _ => return Err(ClientError::Protocol(ProtocolError::Io(io_error))),
                }
            }
        }
        Err(ExchangeError::Protocol(error)) => return Err(ClientError::Protocol(error)),
    };
    match response {
        ServiceResponse::Stopped {
            request_id: resp_id,
        } => {
            verify_request_id(request_id, resp_id)?;
            Ok(StopOutcome::Stopped)
        }
        ServiceResponse::Incompatible { .. } => Err(ClientError::IncompatibleService),
        _ => Err(ClientError::MismatchedResponse),
    }
}

pub(crate) async fn request_target_view(
    invocation: OpenInvocation,
) -> Result<ClientOutcome, ClientError> {
    request_target_view_with(invocation, || {
        process::spawn_detached_service().map_err(ClientError::from)
    })
    .await
}

pub(crate) async fn request_target_view_with<S>(
    invocation: OpenInvocation,
    mut spawn_service: S,
) -> Result<ClientOutcome, ClientError>
where
    S: FnMut() -> Result<(), ClientError>,
{
    let request_id = new_request_id()?;
    let request = ServiceRequest::Open(OpenRequest {
        protocol_version: ProtocolVersion::CURRENT,
        request_id,
        invocation_directory: WirePath::from_path(&invocation.invocation_directory),
        target: invocation.target.as_deref().map(WirePath::from_path),
        scope: invocation.scope,
        plantuml_server: invocation.plantuml_server,
    });
    let mut connection = connect_or_start(&mut spawn_service).await?;
    let response = match exchange(&mut connection, &request).await {
        Err(ExchangeError::Protocol(ProtocolError::Io(_))) => {
            let mut connection = connect_or_start(&mut spawn_service).await?;
            exchange(&mut connection, &request).await?
        }
        result => result?,
    };

    interpret_open_response(request_id, response)
}

pub(crate) async fn request_review_workbench(
    invocation: ReviewInvocation,
) -> Result<ClientOutcome, ClientError> {
    request_review_workbench_with(invocation, || {
        process::spawn_detached_service().map_err(ClientError::from)
    })
    .await
}

pub(crate) async fn request_review_workbench_with<S>(
    invocation: ReviewInvocation,
    mut spawn_service: S,
) -> Result<ClientOutcome, ClientError>
where
    S: FnMut() -> Result<(), ClientError>,
{
    let request_id = new_request_id()?;
    let request = ServiceRequest::Review(ReviewRequest {
        protocol_version: ProtocolVersion::CURRENT,
        request_id,
        invocation_directory: WirePath::from_path(&invocation.invocation_directory),
        path: invocation.path.as_deref().map(WirePath::from_path),
        base: invocation.base,
        plantuml_server: invocation.plantuml_server,
        state_dir_override: invocation
            .state_dir_override
            .as_deref()
            .map(WirePath::from_path),
        xdg_state_home: invocation
            .xdg_state_home
            .as_deref()
            .map(WirePath::from_path),
    });
    let mut connection = connect_or_start(&mut spawn_service).await?;
    let response =
        match exchange_with_timeout(&mut connection, &request, ACKNOWLEDGMENT_TIMEOUT).await {
            Err(ExchangeError::Protocol(ProtocolError::Io(_))) => {
                let mut connection = connect_or_start(&mut spawn_service).await?;
                return exchange_review_connection(&mut connection, request_id, &request).await;
            }
            Err(ExchangeError::Protocol(ProtocolError::MalformedJson(_))) => {
                return Err(ClientError::OutdatedServiceForReview);
            }
            result => result?,
        };
    interpret_open_response(request_id, response)
}

async fn exchange_review_connection<C>(
    connection: &mut C,
    request_id: RequestId,
    request: &ServiceRequest,
) -> Result<ClientOutcome, ClientError>
where
    C: AsyncRead + AsyncWrite + Unpin,
{
    let response = match exchange_with_timeout(connection, request, ACKNOWLEDGMENT_TIMEOUT).await {
        Ok(response) => response,
        Err(ExchangeError::Protocol(ProtocolError::MalformedJson(_))) => {
            return Err(ClientError::OutdatedServiceForReview);
        }
        Err(ExchangeError::Protocol(ProtocolError::Io(ref error)))
            if error.kind() == std::io::ErrorKind::UnexpectedEof =>
        {
            return Err(ClientError::OutdatedServiceForReview);
        }
        Err(error) => return Err(error.into()),
    };
    interpret_open_response(request_id, response)
}

fn interpret_open_response(
    request_id: RequestId,
    response: ServiceResponse,
) -> Result<ClientOutcome, ClientError> {
    match response {
        ServiceResponse::Ready {
            request_id: response_id,
            view_url,
        } => {
            verify_request_id(request_id, response_id)?;
            validate_loopback_url(&view_url)?;
            Ok(ClientOutcome::Ready { view_url })
        }
        ServiceResponse::Rejected {
            request_id: response_id,
            error,
        } => {
            verify_request_id(request_id, response_id)?;
            Err(ClientError::Rejected {
                code: error.code,
                message: error.message,
            })
        }
        ServiceResponse::Incompatible { .. } => Err(ClientError::IncompatibleService),
        ServiceResponse::Stopped { .. } => Err(ClientError::MismatchedResponse),
    }
}

fn new_request_id() -> Result<RequestId, ClientError> {
    let mut bytes = [0; 16];
    getrandom::getrandom(&mut bytes)
        .map_err(|error| ClientError::RequestIdentifier(error.to_string()))?;
    Ok(RequestId::from_bytes(bytes))
}

async fn connect_or_start<S>(spawn_service: &mut S) -> Result<ClientConnection, ClientError>
where
    S: FnMut() -> Result<(), ClientError>,
{
    match endpoint::connect().await {
        Ok(connection) => return Ok(connection),
        Err(error) if error.is_unavailable() => {}
        Err(error) => return Err(error.into()),
    }
    spawn_service()?;

    let deadline = Instant::now() + STARTUP_TIMEOUT;
    loop {
        match endpoint::connect().await {
            Ok(connection) => return Ok(connection),
            Err(error) if error.is_unavailable() && Instant::now() < deadline => {
                sleep(CONNECT_RETRY_INTERVAL).await;
            }
            Err(error) if error.is_unavailable() => return Err(ClientError::StartupTimeout),
            Err(error) => return Err(error.into()),
        }
    }
}

#[derive(Debug, Error)]
enum ExchangeError {
    #[error(transparent)]
    Protocol(#[from] ProtocolError),
    #[error("Lens background service did not acknowledge the request within ten seconds")]
    AcknowledgmentTimeout,
}

impl From<ExchangeError> for ClientError {
    fn from(error: ExchangeError) -> Self {
        match error {
            ExchangeError::Protocol(error) => Self::Protocol(error),
            ExchangeError::AcknowledgmentTimeout => Self::AcknowledgmentTimeout,
        }
    }
}

async fn exchange(
    connection: &mut ClientConnection,
    request: &ServiceRequest,
) -> Result<ServiceResponse, ExchangeError> {
    exchange_with_timeout(connection, request, ACKNOWLEDGMENT_TIMEOUT).await
}

async fn exchange_with_timeout<C>(
    connection: &mut C,
    request: &ServiceRequest,
    acknowledgment_timeout: Duration,
) -> Result<ServiceResponse, ExchangeError>
where
    C: AsyncRead + AsyncWrite + Unpin,
{
    timeout(acknowledgment_timeout, async {
        protocol::write_frame(connection, request).await?;
        protocol::read_frame(connection).await
    })
    .await
    .map_err(|_| ExchangeError::AcknowledgmentTimeout)?
    .map_err(ExchangeError::Protocol)
}

fn verify_request_id(expected: RequestId, received: RequestId) -> Result<(), ClientError> {
    if expected == received {
        Ok(())
    } else {
        Err(ClientError::MismatchedResponse)
    }
}

fn validate_loopback_url(view_url: &str) -> Result<(), ClientError> {
    if view_url.chars().any(|c| {
        matches!(
            c,
            '&' | '|'
                | ';'
                | '<'
                | '>'
                | '^'
                | '"'
                | '\''
                | '\\'
                | '`'
                | '$'
                | ' '
                | '\t'
                | '\r'
                | '\n'
                | '\0'
                | '#'
        )
    }) {
        return Err(ClientError::InvalidLoopbackUrl(view_url.to_owned()));
    }

    let rest = view_url
        .strip_prefix("http://")
        .ok_or_else(|| ClientError::InvalidLoopbackUrl(view_url.to_owned()))?;

    if rest.contains('@') {
        return Err(ClientError::InvalidLoopbackUrl(view_url.to_owned()));
    }

    let (authority_and_path, query) = match rest.split_once('?') {
        Some((prefix, q)) => (prefix, Some(q)),
        None => (rest, None),
    };

    let (authority, path) = match authority_and_path.split_once('/') {
        Some((auth, p)) => (auth, p),
        None => (authority_and_path, ""),
    };

    if !path.is_empty() {
        return Err(ClientError::InvalidLoopbackUrl(view_url.to_owned()));
    }

    let (host, port_str) = authority
        .split_once(':')
        .ok_or_else(|| ClientError::InvalidLoopbackUrl(view_url.to_owned()))?;

    if host != "127.0.0.1" {
        return Err(ClientError::InvalidLoopbackUrl(view_url.to_owned()));
    }

    let port: u16 = port_str
        .parse()
        .map_err(|_| ClientError::InvalidLoopbackUrl(view_url.to_owned()))?;

    if port == 0 {
        return Err(ClientError::InvalidLoopbackUrl(view_url.to_owned()));
    }

    if let Some(query) = query {
        if !query.is_empty() {
            let token = query
                .strip_prefix("token=")
                .ok_or_else(|| ClientError::InvalidLoopbackUrl(view_url.to_owned()))?;
            if token.is_empty() || !token.chars().all(|c| c.is_ascii_alphanumeric()) {
                return Err(ClientError::InvalidLoopbackUrl(view_url.to_owned()));
            }
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use std::{
        ffi::OsString,
        fs, io,
        path::{Path, PathBuf},
        sync::{
            atomic::{AtomicUsize, Ordering},
            Arc, Mutex, MutexGuard,
        },
    };

    use tokio::task::JoinHandle;
    use tokio::{
        io::duplex,
        time::{Duration, Instant},
    };

    use super::{
        request_target_view_with, stop_background_service, stop_background_service_with,
        ClientError, ClientOutcome, OpenErrorCode, OpenInvocation, StopOutcome,
    };
    use crate::{
        service::{
            endpoint::{self, EndpointError},
            protocol::{
                read_frame, OpenRequest, ProtocolVersion, RequestId, ServiceRequest, WirePath,
            },
        },
        TargetScope,
    };

    static TEST_ENVIRONMENT: Mutex<()> = Mutex::new(());
    static FIXTURE_SEQUENCE: AtomicUsize = AtomicUsize::new(0);
    type ServiceTask = JoinHandle<Result<(), EndpointError>>;

    #[tokio::test]
    async fn idle_connection_held_during_stop_then_service_terminates_within_grace_period() {
        // Arrange
        let mut fixture = TestRuntime::new("idle-connection-stop");
        let service_task = tokio::spawn(crate::service::server::run_background_service());

        let deadline = Instant::now() + Duration::from_secs(3);
        let _idle_stream = loop {
            match endpoint::connect().await {
                Ok(connection) => break connection,
                Err(error) if error.is_unavailable() && Instant::now() < deadline => {
                    tokio::time::sleep(Duration::from_millis(25)).await;
                }
                Err(error) => panic!("idle stream should connect: {error}"),
            }
        };

        // Act
        let start_time = Instant::now();
        let outcome = stop_background_service().await;

        // Assert
        assert_eq!(outcome.expect("stop should succeed"), StopOutcome::Stopped);
        let terminated = tokio::time::timeout(Duration::from_millis(2500), service_task).await;
        assert!(
            terminated.is_ok(),
            "service task should terminate within grace period despite idle connection"
        );
        let elapsed = start_time.elapsed();
        assert!(
            elapsed < Duration::from_millis(3000),
            "shutdown should be prompt, took {elapsed:?}"
        );
        fixture.shutdown().await;
    }

    #[tokio::test]
    async fn stop_with_busy_endpoint_retries_and_succeeds_when_endpoint_becomes_available() {
        // Arrange
        let mut fixture = TestRuntime::new("busy-retry-succeeds");
        let document_root = fixture.document_root("busy-service", "# Busy service");
        let _ = request_target_view_with(invocation(&document_root), fixture.service_spawner())
            .await
            .expect("service should start");

        let attempts = Arc::new(AtomicUsize::new(0));
        let observed_attempts = attempts.clone();
        let connect_mock = move || {
            let attempt = observed_attempts.fetch_add(1, Ordering::SeqCst);
            async move {
                if attempt < 2 {
                    Err(EndpointError::io(
                        "connect",
                        io::Error::new(io::ErrorKind::WouldBlock, "busy"),
                    ))
                } else {
                    endpoint::connect().await
                }
            }
        };

        // Act
        let outcome = stop_background_service_with(connect_mock, Duration::from_secs(3)).await;

        // Assert
        assert_eq!(outcome.expect("stop should succeed"), StopOutcome::Stopped);
        assert!(attempts.load(Ordering::SeqCst) >= 3);
        fixture.shutdown().await;
    }

    #[tokio::test]
    async fn stop_with_persistently_busy_endpoint_times_out_without_reporting_not_running() {
        // Arrange
        let _fixture = TestRuntime::new("busy-timeout");
        let attempts = Arc::new(AtomicUsize::new(0));
        let observed_attempts = attempts.clone();
        let connect_mock = move || {
            observed_attempts.fetch_add(1, Ordering::SeqCst);
            async move {
                Err(EndpointError::io(
                    "connect",
                    io::Error::new(io::ErrorKind::WouldBlock, "busy"),
                ))
            }
        };

        // Act
        let outcome = stop_background_service_with(connect_mock, Duration::from_millis(60)).await;

        // Assert
        assert!(matches!(
            outcome,
            Err(ClientError::StopAcknowledgmentTimeout)
        ));
        assert!(attempts.load(Ordering::SeqCst) > 1);
    }

    #[tokio::test]
    async fn stop_with_absent_endpoint_reports_not_running_without_retry() {
        // Arrange
        let _fixture = TestRuntime::new("absent-no-retry");
        let attempts = Arc::new(AtomicUsize::new(0));
        let observed_attempts = attempts.clone();
        let connect_mock = move || {
            observed_attempts.fetch_add(1, Ordering::SeqCst);
            async move {
                Err(EndpointError::io(
                    "connect",
                    io::Error::new(io::ErrorKind::NotFound, "not found"),
                ))
            }
        };

        // Act
        let outcome = stop_background_service_with(connect_mock, Duration::from_secs(3)).await;

        // Assert
        assert_eq!(
            outcome.expect("stop should succeed"),
            StopOutcome::NotRunning
        );
        assert_eq!(attempts.load(Ordering::SeqCst), 1);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn stop_when_transport_disconnects_during_shutdown_and_service_stops_then_reports_stopped(
    ) {
        // Arrange
        let _fixture = TestRuntime::new("disconnect-recovery");
        let attempts = Arc::new(AtomicUsize::new(0));
        let observed_attempts = attempts.clone();
        let connect_mock = move || {
            let attempt = observed_attempts.fetch_add(1, Ordering::SeqCst);
            async move {
                if attempt == 0 {
                    let (client, server) = tokio::net::UnixStream::pair()
                        .expect("unix stream pair should be creatable");
                    drop(server);
                    Ok(client)
                } else {
                    Err(EndpointError::io(
                        "connect",
                        io::Error::new(io::ErrorKind::NotFound, "service stopped"),
                    ))
                }
            }
        };

        // Act
        let outcome = stop_background_service_with(connect_mock, Duration::from_secs(3)).await;

        // Assert
        assert_eq!(
            outcome.expect("stop should succeed idempotently on disconnect"),
            StopOutcome::Stopped
        );
        assert!(attempts.load(Ordering::SeqCst) >= 2);
    }

    #[tokio::test]
    async fn stop_when_connect_resets_during_shutdown_then_retries_and_reports_not_running() {
        let _fixture = TestRuntime::new("connect-reset-stop");
        let attempts = Arc::new(AtomicUsize::new(0));
        let observed_attempts = attempts.clone();
        let connect_mock = move || {
            let attempt = observed_attempts.fetch_add(1, Ordering::SeqCst);
            async move {
                if attempt == 0 {
                    Err(EndpointError::io(
                        "connect",
                        io::Error::new(io::ErrorKind::ConnectionReset, "connection reset by peer"),
                    ))
                } else {
                    Err(EndpointError::io(
                        "connect",
                        io::Error::new(io::ErrorKind::NotFound, "not found"),
                    ))
                }
            }
        };

        let outcome = stop_background_service_with(connect_mock, Duration::from_secs(3)).await;

        assert_eq!(
            outcome.expect("stop should succeed after retrying reset"),
            StopOutcome::NotRunning
        );
        assert_eq!(attempts.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn stop_when_connect_persistently_resets_then_times_out_without_reporting_not_running() {
        let _fixture = TestRuntime::new("reset-timeout");
        let attempts = Arc::new(AtomicUsize::new(0));
        let observed_attempts = attempts.clone();
        let connect_mock = move || {
            observed_attempts.fetch_add(1, Ordering::SeqCst);
            async move {
                Err(EndpointError::io(
                    "connect",
                    io::Error::new(io::ErrorKind::ConnectionReset, "connection reset by peer"),
                ))
            }
        };

        let outcome = stop_background_service_with(connect_mock, Duration::from_millis(60)).await;

        assert!(matches!(
            outcome,
            Err(ClientError::StopAcknowledgmentTimeout)
        ));
        assert!(attempts.load(Ordering::SeqCst) > 1);
    }

    #[tokio::test]
    async fn concurrent_stops_when_service_running_then_all_clients_succeed_and_service_stops() {
        // Arrange
        let mut fixture = TestRuntime::new("concurrent-stops");
        let document_root =
            fixture.document_root("concurrent-stop-root", "# Concurrent stop service");
        let _ = request_target_view_with(invocation(&document_root), fixture.service_spawner())
            .await
            .expect("service should start");

        // Act
        let handles: Vec<_> = (0..5)
            .map(|_| tokio::spawn(stop_background_service()))
            .collect();
        let mut results = Vec::new();
        for handle in handles {
            results.push(handle.await.expect("task should complete"));
        }

        // Assert
        let mut stopped_count = 0;
        for result in results {
            let outcome = result.expect("concurrent stop must succeed");
            assert!(
                matches!(outcome, StopOutcome::Stopped | StopOutcome::NotRunning),
                "expected Stopped or NotRunning, got {outcome:?}"
            );
            if outcome == StopOutcome::Stopped {
                stopped_count += 1;
            }
        }
        assert!(
            stopped_count >= 1,
            "at least one client should observe Stopped outcome"
        );
        fixture.shutdown().await;
    }

    #[tokio::test]
    async fn stop_when_service_not_running_then_returns_not_running() {
        // Arrange
        let mut fixture = TestRuntime::new("stop-not-running");

        // Act
        let outcome = stop_background_service().await;

        // Assert
        assert_eq!(
            outcome.expect("stop should succeed"),
            StopOutcome::NotRunning
        );
        fixture.shutdown().await;
    }

    #[tokio::test]
    async fn stop_when_service_running_then_stops_service_and_returns_stopped() {
        // Arrange
        let mut fixture = TestRuntime::new("stop-running");
        let document_root = fixture.document_root("running-service", "# Running service");
        let initial_outcome =
            request_target_view_with(invocation(&document_root), fixture.service_spawner())
                .await
                .expect("service should start and serve document");
        let view_url = outcome_url(&initial_outcome);
        let active_page = response_text(&view_url).await;
        assert!(active_page.contains("Running service"));

        // Act
        let outcome = stop_background_service().await;

        // Assert
        assert_eq!(outcome.expect("stop should succeed"), StopOutcome::Stopped);
        fixture.wait_for_services().await;
        let second_stop = stop_background_service().await;
        assert_eq!(
            second_stop.expect("subsequent stop should succeed"),
            StopOutcome::NotRunning
        );
        fixture.shutdown().await;
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn stop_when_stale_endpoint_exists_then_removes_socket_and_returns_not_running() {
        // Arrange
        let mut fixture = TestRuntime::new("stop-stale");
        let lens_dir = fixture.directory.join("lens");
        create_private_directory(&lens_dir);
        let endpoint = lens_dir.join("service-v1.sock");
        let stale = std::os::unix::net::UnixListener::bind(&endpoint)
            .expect("stale endpoint should be creatable");
        drop(stale);
        assert!(
            endpoint.exists(),
            "stale socket file must exist before test"
        );

        // Act
        let outcome = stop_background_service().await;

        // Assert
        assert_eq!(
            outcome.expect("stop should succeed"),
            StopOutcome::NotRunning
        );
        assert!(!endpoint.exists(), "stale socket file must be unlinked");
        fixture.shutdown().await;
    }

    #[tokio::test]
    async fn missing_service_then_command_starts_service_and_returns_after_view_ready() {
        // Arrange
        let mut fixture = TestRuntime::new("missing-service");
        let document_root = fixture.document_root("started", "# Background session");
        // Act
        let outcome =
            request_target_view_with(invocation(&document_root), fixture.service_spawner())
                .await
                .expect("a missing service should be started automatically");
        let view_url = outcome_url(&outcome);
        let page = reqwest::get(&view_url)
            .await
            .expect("acknowledged view should respond")
            .text()
            .await
            .expect("acknowledged view should be readable");

        // Assert
        assert!(matches!(outcome, ClientOutcome::Ready { .. }));
        assert!(page.contains("Background session"));
        fixture.shutdown().await;
    }

    #[tokio::test]
    async fn concurrent_first_commands_then_one_service_accepts_both_requests() {
        // Arrange
        let mut fixture = TestRuntime::new("concurrent-first");
        let first_root = fixture.document_root("first", "# First command");
        let second_root = fixture.document_root("second", "# Second command");
        // Act
        let (first, second) = tokio::join!(
            request_target_view_with(invocation(&first_root), fixture.service_spawner()),
            request_target_view_with(invocation(&second_root), fixture.service_spawner())
        );
        let first_url = outcome_url(&first.expect("first command should be accepted"));
        let second_url = outcome_url(&second.expect("second command should be accepted"));
        let (first_page, second_page) =
            tokio::join!(response_text(&first_url), response_text(&second_url));

        // Assert
        assert_ne!(first_url, second_url);
        assert!(first_page.contains("First command"));
        assert!(second_page.contains("Second command"));
        fixture.shutdown().await;
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn stale_endpoint_then_next_command_recovers_without_manual_cleanup() {
        // Arrange
        let mut fixture = TestRuntime::new("stale-endpoint");
        let document_root = fixture.document_root("recovered", "# Recovered command");
        let lens_dir = fixture.directory.join("lens");
        create_private_directory(&lens_dir);
        let endpoint = lens_dir.join("service-v1.sock");
        let stale = std::os::unix::net::UnixListener::bind(&endpoint)
            .expect("stale endpoint should be creatable");
        drop(stale);

        // Act
        let outcome =
            request_target_view_with(invocation(&document_root), fixture.service_spawner()).await;

        // Assert
        assert!(matches!(outcome, Ok(ClientOutcome::Ready { .. })));
        fixture.shutdown().await;
    }

    #[tokio::test]
    async fn rejected_target_then_command_returns_error() {
        // Arrange
        let mut fixture = TestRuntime::new("target-rejection");
        let invocation = OpenInvocation {
            invocation_directory: fixture.directory.clone(),
            target: Some(PathBuf::from("missing.md")),
            scope: TargetScope::Repository,
            plantuml_server: None,
        };

        // Act
        let outcome = request_target_view_with(invocation, fixture.service_spawner()).await;

        // Assert
        assert!(matches!(
            outcome,
            Err(ClientError::Rejected {
                code: OpenErrorCode::Target,
                ..
            })
        ));
        fixture.shutdown().await;
    }

    #[tokio::test]
    async fn service_accepts_frame_without_acknowledgment_then_client_times_out() {
        // Arrange
        let (mut client, mut service) = duplex(4096);
        let request = ServiceRequest::Open(OpenRequest {
            protocol_version: ProtocolVersion::CURRENT,
            request_id: RequestId::from_bytes([9; 16]),
            invocation_directory: WirePath::from_path(Path::new(".")),
            target: None,
            scope: TargetScope::Target,
            plantuml_server: None,
        });
        let service_task = tokio::spawn(async move {
            let _: ServiceRequest = read_frame(&mut service)
                .await
                .expect("service should receive the complete request");
            tokio::time::sleep(Duration::from_secs(1)).await;
        });

        // Act
        let result =
            super::exchange_with_timeout(&mut client, &request, Duration::from_millis(5)).await;

        // Assert
        assert!(matches!(
            result,
            Err(super::ExchangeError::AcknowledgmentTimeout)
        ));
        service_task.abort();
    }

    fn review_request(marker: u8) -> (RequestId, ServiceRequest) {
        let request_id = RequestId::from_bytes([marker; 16]);
        let request = ServiceRequest::Review(crate::service::protocol::ReviewRequest {
            protocol_version: ProtocolVersion::CURRENT,
            request_id,
            invocation_directory: WirePath::from_path(Path::new(".")),
            path: None,
            base: None,
            plantuml_server: None,
            state_dir_override: None,
            xdg_state_home: None,
        });
        (request_id, request)
    }

    #[tokio::test]
    async fn review_exchange_when_older_service_drops_connection_then_suggests_lens_stop() {
        let (mut client, mut server) = duplex(4096);
        let (request_id, request) = review_request(15);
        let server_task = tokio::spawn(async move {
            let _: ServiceRequest = read_frame(&mut server).await.unwrap();
            drop(server);
        });
        let error = super::exchange_review_connection(&mut client, request_id, &request)
            .await
            .expect_err("eof should return outdated service error");
        assert!(matches!(error, ClientError::OutdatedServiceForReview));
        assert!(error.to_string().contains("lens stop"));
        server_task.await.unwrap();
    }

    #[tokio::test]
    async fn review_exchange_when_older_service_returns_malformed_json_then_suggests_lens_stop() {
        use tokio::io::AsyncWriteExt;

        let (mut client, mut server) = duplex(4096);
        let (request_id, request) = review_request(16);
        let server_task = tokio::spawn(async move {
            let _: ServiceRequest = read_frame(&mut server).await.unwrap();
            let payload = b"{not-json";
            server
                .write_all(&(payload.len() as u32).to_be_bytes())
                .await
                .unwrap();
            server.write_all(payload).await.unwrap();
        });
        let error = super::exchange_review_connection(&mut client, request_id, &request)
            .await
            .expect_err("malformed json should return outdated service error");
        assert!(matches!(error, ClientError::OutdatedServiceForReview));
        assert!(error.to_string().contains("lens stop"));
        server_task.await.unwrap();
    }

    #[tokio::test]
    async fn review_request_round_trip_then_starts_service_and_serves_workbench() {
        let mut fixture = TestRuntime::new("review-round-trip");
        let repo = fixture.document_root("review-repo", "# Review Repo\n");
        let state_dir = fixture.directory.join("review-state");
        for args in [
            vec!["init", "-b", "main"],
            vec!["config", "user.name", "Lens Test"],
            vec!["config", "user.email", "lens-test@example.com"],
            vec!["config", "commit.gpgsign", "false"],
            vec!["add", "-A"],
            vec!["commit", "-m", "initial"],
        ] {
            let status = std::process::Command::new("git")
                .arg("-C")
                .arg(&repo)
                .args(args)
                .status()
                .expect("git command should execute");
            assert!(status.success());
        }

        let outcome = super::request_review_workbench_with(
            super::ReviewInvocation {
                invocation_directory: repo,
                path: None,
                base: Some("main".to_owned()),
                plantuml_server: None,
                state_dir_override: Some(state_dir),
                xdg_state_home: None,
            },
            fixture.service_spawner(),
        )
        .await
        .expect("review request should succeed");
        let view_url = outcome_url(&outcome);
        let shell_html = response_text(&view_url).await;
        assert!(shell_html.contains("<!doctype html>"));
        assert!(shell_html.contains("/review.js?token="));

        let (origin, query) = view_url
            .split_once("/?")
            .expect("review URL should contain query token");
        let files_body = response_text(&format!("{origin}/review/files?{query}")).await;
        let json: serde_json::Value =
            serde_json::from_str(&files_body).expect("files body should be JSON");
        assert_eq!(json["branch"], "refs/heads/main");
        assert_eq!(json["base"], "main");
        assert_eq!(json["specs_and_docs"].as_array().unwrap().len(), 0);
        assert_eq!(json["code_and_tests"].as_array().unwrap().len(), 0);
        fixture.shutdown().await;
    }

    #[tokio::test]
    async fn service_candidate_does_not_claim_endpoint_then_client_times_out() {
        // Arrange
        let fixture = TestRuntime::new("startup-timeout");
        let document_root = fixture.document_root("unclaimed", "# Unclaimed endpoint");
        let spawn_attempts = Arc::new(AtomicUsize::new(0));
        let observed_attempts = spawn_attempts.clone();
        let started_at = Instant::now();

        // Act
        let outcome = request_target_view_with(invocation(&document_root), move || {
            observed_attempts.fetch_add(1, Ordering::SeqCst);
            Ok(())
        })
        .await;

        // Assert
        assert!(matches!(outcome, Err(ClientError::StartupTimeout)));
        assert_eq!(spawn_attempts.load(Ordering::SeqCst), 1);
        assert!(started_at.elapsed() >= super::STARTUP_TIMEOUT);
    }

    struct TestRuntime {
        directory: PathBuf,
        previous_runtime_directory: Option<OsString>,
        tasks: Arc<Mutex<Vec<ServiceTask>>>,
        _environment_guard: MutexGuard<'static, ()>,
    }

    impl TestRuntime {
        fn new(name: &str) -> Self {
            let _ = name;
            let environment_guard = match TEST_ENVIRONMENT.lock() {
                Ok(guard) => guard,
                Err(poisoned) => poisoned.into_inner(),
            };
            let sequence = FIXTURE_SEQUENCE.fetch_add(1, Ordering::SeqCst);
            let directory =
                std::env::temp_dir().join(format!("lc-{}-{sequence}", std::process::id()));
            if directory.exists() {
                fs::remove_dir_all(&directory).expect("stale fixture should be removable");
            }
            create_private_directory(&directory);
            #[cfg(unix)]
            {
                let socket_path = directory.join("lens").join("service-v1.sock");
                assert!(
                    socket_path.as_os_str().len() < 104,
                    "fixture socket path exceeds Unix sockaddr_un.sun_path capacity: {}",
                    socket_path.display()
                );
            }
            let previous_runtime_directory = std::env::var_os("XDG_RUNTIME_DIR");
            std::env::set_var("XDG_RUNTIME_DIR", &directory);
            Self {
                directory,
                previous_runtime_directory,
                tasks: Arc::new(Mutex::new(Vec::new())),
                _environment_guard: environment_guard,
            }
        }

        fn document_root(&self, name: &str, source: &str) -> PathBuf {
            let root = self.directory.join(name);
            fs::create_dir(&root).expect("document root should be creatable");
            fs::write(root.join("README.md"), source).expect("test document should be writable");
            root
        }

        fn service_spawner(&self) -> impl FnMut() -> Result<(), ClientError> {
            let tasks = self.tasks.clone();
            move || {
                let task = tokio::spawn(crate::service::server::run_background_service());
                tasks
                    .lock()
                    .expect("service task list should be available")
                    .push(task);
                Ok(())
            }
        }

        async fn wait_for_services(&mut self) {
            let tasks = self
                .tasks
                .lock()
                .expect("service task list should be available")
                .drain(..)
                .collect::<Vec<_>>();
            for task in tasks {
                let _ = tokio::time::timeout(Duration::from_secs(3), task).await;
            }
        }

        async fn shutdown(&mut self) {
            let tasks = self
                .tasks
                .lock()
                .expect("service task list should be available")
                .drain(..)
                .collect::<Vec<_>>();
            for task in &tasks {
                task.abort();
            }
            for task in tasks {
                let _ = task.await;
            }
        }
    }

    impl Drop for TestRuntime {
        fn drop(&mut self) {
            if let Some(previous) = &self.previous_runtime_directory {
                std::env::set_var("XDG_RUNTIME_DIR", previous);
            } else {
                std::env::remove_var("XDG_RUNTIME_DIR");
            }
            if self.directory.exists() {
                fs::remove_dir_all(&self.directory).expect("test fixture should be removable");
            }
        }
    }

    fn invocation(document_root: &Path) -> OpenInvocation {
        OpenInvocation {
            invocation_directory: document_root.to_path_buf(),
            target: None,
            scope: TargetScope::Target,
            plantuml_server: None,
        }
    }

    fn outcome_url(outcome: &ClientOutcome) -> String {
        match outcome {
            ClientOutcome::Ready { view_url } => view_url.clone(),
        }
    }

    async fn response_text(url: &str) -> String {
        reqwest::get(url)
            .await
            .expect("acknowledged view should respond")
            .text()
            .await
            .expect("acknowledged view should be readable")
    }

    #[test]
    fn non_loopback_destination_then_rejected_as_invalid_loopback_url() {
        // Arrange
        let destinations = [
            "http://192.168.1.1:8080/",
            "http://localhost:8080/",
            "http://example.com:8080/",
            "http://10.0.0.1:8080/",
        ];

        for destination in destinations {
            // Act
            let result = super::validate_loopback_url(destination);

            // Assert
            assert!(
                matches!(result, Err(ClientError::InvalidLoopbackUrl(ref url)) if url == destination),
                "expected rejection for {destination}"
            );
        }
    }

    #[test]
    fn non_http_destination_then_rejected_as_invalid_loopback_url() {
        // Arrange
        let destinations = [
            "https://127.0.0.1:8080/",
            "ftp://127.0.0.1:8080/",
            "file:///etc/passwd",
            "javascript:alert(1)",
        ];

        for destination in destinations {
            // Act
            let result = super::validate_loopback_url(destination);

            // Assert
            assert!(
                matches!(result, Err(ClientError::InvalidLoopbackUrl(ref url)) if url == destination),
                "expected rejection for {destination}"
            );
        }
    }

    #[test]
    fn user_info_destination_then_rejected_as_invalid_loopback_url() {
        // Arrange
        let destinations = [
            "http://user@127.0.0.1:8080/",
            "http://user:password@127.0.0.1:8080/",
        ];

        for destination in destinations {
            // Act
            let result = super::validate_loopback_url(destination);

            // Assert
            assert!(
                matches!(result, Err(ClientError::InvalidLoopbackUrl(ref url)) if url == destination),
                "expected rejection for {destination}"
            );
        }
    }

    #[test]
    fn path_bearing_destination_then_rejected_as_invalid_loopback_url() {
        // Arrange
        let destinations = [
            "http://127.0.0.1:8080/documents/readme.md",
            "http://127.0.0.1:8080/evil",
            "http://127.0.0.1:8080/index.html",
        ];

        for destination in destinations {
            // Act
            let result = super::validate_loopback_url(destination);

            // Assert
            assert!(
                matches!(result, Err(ClientError::InvalidLoopbackUrl(ref url)) if url == destination),
                "expected rejection for {destination}"
            );
        }
    }

    #[test]
    fn malformed_port_destination_then_rejected_as_invalid_loopback_url() {
        // Arrange
        let destinations = [
            "http://127.0.0.1:abc/",
            "http://127.0.0.1:70000/",
            "http://127.0.0.1:0/",
            "http://127.0.0.1:/",
            "http://127.0.0.1",
        ];

        for destination in destinations {
            // Act
            let result = super::validate_loopback_url(destination);

            // Assert
            assert!(
                matches!(result, Err(ClientError::InvalidLoopbackUrl(ref url)) if url == destination),
                "expected rejection for {destination}"
            );
        }
    }

    #[test]
    fn shell_metacharacter_destination_then_rejected_as_invalid_loopback_url() {
        // Arrange
        let destinations = [
            "http://127.0.0.1:8080/ & calc.exe",
            "http://127.0.0.1:8080/ | dir",
            "http://127.0.0.1:8080/;whoami",
            "http://127.0.0.1:8080/<script>",
            "http://127.0.0.1:8080/>out",
            "http://127.0.0.1:8080/^",
            "http://127.0.0.1:8080/\"token",
            "http://127.0.0.1:8080/'token",
            "http://127.0.0.1:8080/\\token",
            "http://127.0.0.1:8080/`token`",
            "http://127.0.0.1:8080/$HOME",
            "http://127.0.0.1:8080/?token=abc#fragment",
            "http://127.0.0.1:8080/?token=abc&other=1",
        ];

        for destination in destinations {
            // Act
            let result = super::validate_loopback_url(destination);

            // Assert
            assert!(
                matches!(result, Err(ClientError::InvalidLoopbackUrl(ref url)) if url == destination),
                "expected rejection for {destination}"
            );
        }
    }

    #[test]
    fn accepted_ipv4_loopback_url_then_validation_succeeds() {
        // Arrange
        let destinations = [
            "http://127.0.0.1:8080",
            "http://127.0.0.1:8080/",
            "http://127.0.0.1:8080/?token=0123456789abcdef",
            "http://127.0.0.1:65535/?token=testtoken123",
        ];

        for destination in destinations {
            // Act
            let result = super::validate_loopback_url(destination);

            // Assert
            assert!(result.is_ok(), "expected ok for {destination}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn fixture_socket_path_then_fits_within_unix_sun_path_limit() {
        // Arrange
        let deep_temp = PathBuf::from("/var/folders/zz/zyxvpxvq6csfxvn_n0000000000000/T");
        let sequence = 999;
        let pid = 99999;

        // Act
        let directory = deep_temp.join(format!("lc-{pid}-{sequence}"));
        let socket_path = directory.join("lens").join("service-v1.sock");

        // Assert
        assert!(
            socket_path.as_os_str().len() < 104,
            "simulated macOS socket path must fit within 104 bytes capacity"
        );
    }

    fn create_private_directory(path: &Path) {
        use std::os::unix::fs::DirBuilderExt;

        fs::DirBuilder::new()
            .mode(0o700)
            .create(path)
            .expect("private runtime directory should be creatable");
    }
}
