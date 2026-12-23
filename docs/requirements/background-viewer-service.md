---
type: "Use Case Model"
title: "FEAT-04: Open Documents Through a Background Lens Service"
description: "Defines how repeated Lens commands open isolated browser views without retaining control of the invoking terminal."
id: "FEAT-04"
status: "implemented"
scope: "Lens"
tags: [requirements, use-case, process-lifecycle]
---

# FEAT-04: Open Documents Through a Background Lens Service

Lens currently keeps each `lens <target>` process in the foreground because
that process owns the target's local HTTP server. A developer must therefore
leave one terminal occupied and use another terminal to open more documents.
This feature makes the ordinary command a short-lived request while one local
background Lens process keeps the resulting browser views available.

The important boundary is process reuse without authorization reuse. One
background process may host views for several repositories, but every viewing
session retains its own fixed document root, discovered document set, target
scope, and PlantUML server selection.

## System Boundary

Lens is the system under discussion. It includes the command invoked by the
developer and the background Lens process that keeps browser-facing sessions
available. The operating system supplies process and browser-launch facilities,
and the browser displays Lens responses outside the system boundary.

## Actors

| Actor | Goal |
|---|---|
| Developer or technical writer | Open several documentation targets from one shell without leaving a Lens command in the foreground, and stop the background service when finished. |
| Operating system browser | Display each requested Lens view while its owning viewing session remains available. |

## Use-Case List

| ID | Use case | Priority |
|---|---|---|
| `UC-11` | Open a target without occupying the terminal | High |
| `UC-12` | Stop the background Lens service | High |

`UC-11` changes command and process lifetime around the target resolution and
viewing behavior already specified by `FEAT-01`. `UC-12` provides an explicit
command to stop the running background service and release all retained
resources when documentation viewing is complete.

## UC-11: Open a Target Without Occupying the Terminal

Primary actor: Developer or technical writer

Goal: Open a supported target in a browser alongside existing Lens documents,
then continue using the same terminal.

Trigger: The developer runs `lens`, `lens <target>`, or the corresponding
`--scope` form.

Main success scenario:

1. The developer asks Lens to open a target.
2. Lens captures the optional target, invocation directory, target scope, and
   session configuration from the invoking command.
3. Lens makes a background Lens process available without requiring a separate
   server-start command.
4. Lens validates and resolves the target under the existing target and scope
   rules.
5. Lens establishes a new isolated viewing session for the request.
6. Lens acknowledges the request after the target's browser-facing URL is
   ready to serve.
7. Lens asks the operating system browser to open that view alongside existing
   Lens documents.
8. Lens returns control to the invoking terminal without waiting for the
   browser view to close.
9. The developer continues using the terminal while the requested view remains
   available.

Extensions:

- 4a. If the target is missing, unreadable, hidden, symbolic, unsupported, or
  has no discoverable documents, Lens reports the existing actionable target
  error and opens no browser view.
- 3a. If Lens cannot start or reach the background process within a bounded
  wait, the command reports the startup or communication failure and does not
  claim that the request succeeded.
- 3b. If a previous background process stopped or left stale discovery state,
  Lens recovers that state or replaces the process before accepting the
  request; the developer does not run a cleanup or start command.
- 5a. If the target belongs to another repository, scope, or session
  configuration, the same background process creates another isolated viewing
  session rather than merging authorized document sets.
- 5b. Even when an existing viewing session has the same root and
  configuration, Lens creates a fresh session so this command receives the
  current fixed discovery snapshot and its own browser view.
- 7a. If the operating system cannot open the browser automatically, Lens
  reports the local URL for manual opening while leaving the accepted viewing
  session available.
- 9a. If a diagram request or another browser-time operation fails after the
  command succeeds, the browser view reports that failure under the existing
  viewing-session rules.

## UC-12: Stop the Background Lens Service

Primary actor: Developer or technical writer

Goal: Stop the background Lens service for the current user and release all
retained viewing sessions, loopback HTTP listeners, file watchers, and
communication endpoints.

Trigger: The developer runs `lens stop`.

Main success scenario:

1. The developer asks Lens to stop the background service by running `lens stop`.
2. Lens discovers the active background service endpoint for the current
   operating-system user.
3. Lens connects to the background service and issues a stop request.
4. The background service acknowledges the stop request.
5. The background service terminates all active viewing sessions, closes all
   loopback HTTP listeners, halts all document file watchers, and removes its
   IPC endpoint.
6. The background service process exits cleanly.
7. The invoking `lens stop` command reports to the developer that the
   background service has stopped and exits with success.

Extensions:

- 2a. If no background service is running (no endpoint exists or service was
  already stopped), Lens reports that no background service is running and
  exits with success (idempotent behavior).
- 2b. If an endpoint exists but the owning background process is no longer
  active (stale or orphaned endpoint), Lens removes the dead endpoint,
  reports that no active service was running, and exits with success.
- 3a. If communication fails or the background service does not acknowledge the
  stop request within a bounded timeout, Lens informs the developer of the
  failure and exits with an actionable error.
- 4a. If in-flight HTTP requests are active when the stop request is accepted,
  the background service allows a bounded grace period to drain active
  responses before closing listeners and exiting.
- 1a. If concurrent `lens stop` commands are executed simultaneously, one
  initiates service shutdown and all concurrent callers complete cleanly with
  success.

## Special Requirements

- One ordinary `lens` command must not remain in the foreground merely to keep
  its browser view available.
- The command may wait for a bounded acknowledgment that the request was
  accepted and its browser view is available. It must not wait for that view to
  close.
- Concurrent commands must either reach the one background Lens process for
  the current operating-system user or receive an actionable failure; they must
  not silently create competing owners or lose an accepted request.
- A viewing session remains the authorization and configuration boundary. Its
  canonical document root, fixed document set, target scope, source-link rules,
  and normalized PlantUML server selection must not leak into another session.
- The background process and its command channel remain local to the current
  user. Merely reaching a loopback port does not authorize a different
  operating-system user. This feature does not add remote serving, shared
  hosting, or a non-loopback browser listener.
- The first command may take longer because it starts the background process.
  Later command acknowledgment should add no perceptible delay. On the
  optimized Linux reference fixture, 95% of cold-start and reuse samples should
  remain within 250 ms; this is an investigation threshold rather than a
  cross-platform timing guarantee.
- The background process may remain idle or stop after its last viewing session
  is no longer needed. No specific idle shutdown policy is required for this
  feature.
- `lens stop` must be strictly idempotent: running it when the service is not
  running must succeed with an informative message and exit code 0.
- Stopping the service must release all operating-system resources held by the
  background process, including all TCP loopback ports, filesystem watchers,
  open file descriptors, and IPC socket/pipe filesystem entries.
- `lens stop` affects only the background service belonging to the current
  operating-system user and must not interfere with background services owned
  by other users.
- The stop command must be prompt and bounded in time, never hanging the
  terminal indefinitely even if the service is degraded or unresponsive.

## Trace

- Existing target and viewing behavior: [`FEAT-01`](markdown-viewing.md)
- Cross-cutting constraints: [supplementary specification](quality-constraints.md)
- Selected risks: `R-06`, `R-11`, and `R-12` in the risk list (archived in git history)
- Inception boundary: S1 background service scope (archived in git history)
- System interaction: [`SSD-07`](background-viewer-service/ssd-07-request-target-view.md)
- Operation contract: [`OC-07`](background-viewer-service/oc-07-request-target-view.md)
- Architecture decision: [ADR-022](../decisions/adr-022-per-user-background-service.md)
- Responsibility and Rust design: [`RZ-04` and `DCD-04`](../architecture/background-viewer-service.md)
- Stop command requirements: [`server-stop-requirements.md`](background-viewer-service/server-stop.md) (`UC-12`)

## Implementation and Transition Outcomes

- ADR-022 selects per-user Unix-domain sockets or Windows named pipes with
  atomic endpoint ownership and platform-native peer authorization.
- The short-lived client owns service discovery, automatic startup, browser
  launch, and terminal errors. The background process owns request outcomes and
  isolated viewing-session handles.
- C10 through C15 implement the browser boundary, independently retained
  sessions, bounded protocol, per-user endpoint, state-owning controller,
  automatic startup, and client-side browser handoff.
- Startup is bounded at three seconds, acknowledgment at ten seconds, and
  command frames at 64 KiB. C16 recorded optimized Linux timing and retained
  session resource baselines in the
  [release-readiness checklist](../release-readiness.md#background-service-checks).
- Native Linux, macOS, and Windows Rust checks are pull-request gates. The
  compiled-browser suite waits for the ordinary client to exit before it
  verifies continued viewing and automatic refresh.
