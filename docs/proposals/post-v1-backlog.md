---
type: "Improvement Proposals"
title: Lens Improvement Proposals
description: "Tracks stable post-V1 improvement proposals, their rationale, and manual end-to-end verification."
status: "proposed"
tags: [planning, proposals]
---

# Lens Improvement Proposals

Status: proposed

These are candidate improvements after the V1 release. They are not release
commitments; a future iteration should select one based on user value, risk, and
implementation evidence. Implemented proposals are removed from this list; the
remaining numbers are stable and are not reused.

## Manual End-to-End Test Convention

Each **Manual end-to-end test** exercises Lens as a user would: start the built
command, interact with the browser or release service, and inspect the visible
result. For a proposed improvement, it defines the acceptance walkthrough that
must pass after implementation.

Build the current command with `cargo build --locked` before a local
walkthrough. Use a disposable document directory unless a proposal says
otherwise, and stop each Lens process before starting the next case. These
manual checks supplement, rather than replace, the automated checks in
[`docs/release-readiness.md`](../release-readiness.md).

## 14. Measured Large-Repository Scalability

Define performance budgets, meaning maximum acceptable time and resource use,
for repositories containing 1,000 and 10,000 discovered documents. Measure
startup discovery time, initial-response time, idle refresh work, and memory
use before selecting an optimization.

Current discovery reads every supported document eagerly, automatic refresh
rereads every known document every 500 milliseconds, and session creation keeps
both rendered documents and fixed authorization identifiers in memory.
Candidate changes include checking file metadata before reading content,
rendering the initial document before the rest of the set when authorization
allows it, and using filesystem events. Any event-based design must filter
changes through the immutable set of canonical document paths authorized when
the session starts. Add repeatable performance fixtures and record the accepted
budgets as release evidence.

### Manual end-to-end test

This proposal is not implemented.

- **Setup:** Use the proposal's repeatable generator to create fixed 1,000- and
  10,000-document repositories. Record the fixture seed, Lens build, operating
  system, processor, memory, and storage. Close other Lens sessions.
- **Actions:** Start Lens at least 20 times on each repository and record time
  until the first page responds and peak memory use. For one run, record idle
  CPU and file activity for 60 seconds. Open several known document routes and
  save the displayed document repeatedly. Add and change files outside the
  document paths authorized at startup.
- **Expected result:** Report the median and the threshold met by 95 percent of
  samples (95th percentile) for startup and known-document response time, plus
  peak resident memory (RSS) and idle work. Every result stays within the
  recorded budgets, the browser remains responsive, and out-of-session changes
  never appear.

## 17. Headless and Automated Serving Controls

Support headless environments, meaning sessions without a desktop browser, and
scripted use without weakening the loopback-only default. Add `--no-open` to
suppress browser launching and `--port <PORT>` to select a predictable loopback
port, with port zero retaining the current operating-system-assigned behavior.
Provide a stable machine-readable way to obtain the serving URL.

Define actionable behavior for an unavailable requested port and keep printing
the manual URL for ordinary browser-launch failures. Add CLI tests for argument
parsing and browser suppression, plus an integration scenario that starts Lens
on a selected loopback port. External network binding should require a separate
security and product decision rather than being introduced by this proposal.

### Manual end-to-end test

This proposal is not implemented.

- **Setup:** Use a headless shell with no desktop browser. Choose one available
  loopback port and keep a second terminal ready.
- **Actions:** Start Lens with `--no-open --port <available-port>`, capture the
  machine-readable URL, and request it with `curl`. Start a second Lens process
  on the occupied port. Then start Lens with `--no-open --port 0` and request
  its reported URL.
- **Expected result:** No browser-launch attempt occurs. The first URL uses
  `127.0.0.1` and the selected port and serves the document. The second process
  exits with corrective port-in-use guidance. Port zero reports a usable
  operating-system-assigned port. No option exposes a non-loopback listener.

## 18. Reading-Context-Preserving Refresh

Preserve the reader's location and local page state when automatic refresh
detects a saved document change. Before reloading, retain the current fragment,
scroll position, focused element when practical, and the open state of document
disclosures. Restore that context after the refreshed page becomes readable.

Keep the revision endpoint small and retain the current fallback when revision
polling fails. Add a browser scenario that scrolls within a long document,
opens a disclosure, saves a change, and verifies that the refreshed content and
reading context are both preserved. Avoid a partial page-update design unless
measurement shows that a full reload with state restoration is insufficient.

### Manual end-to-end test

This proposal is not implemented.

- **Setup:** Create a long Markdown document with a fragment target and a
  PlantUML block. Make its renderer unavailable so the retry control appears.
  Use that control as the focusable element and the PlantUML source disclosure
  as the closed disclosure. Open browser developer tools so revision requests
  can be blocked temporarily.
- **Actions:** Navigate to the fragment, scroll farther, focus the retry control
  without activating it, open the source disclosure, and save visible body
  changes. Repeat after removing the PlantUML block so the focused control no
  longer exists. Finally, block revision requests, make another save, and later
  unblock them.
- **Expected result:** Each successful refresh shows new content while
  preserving the fragment and approximately the same scroll position. Focus and
  disclosure state are restored when their elements still exist; removing the
  focused element causes no error. Failed polling leaves the current page
  readable, and recovery performs at most one required refresh rather than a
  reload loop.

## 20. Measured and Bounded Background-Service Lifecycle

Define measured resource budgets and a user-visible lifecycle policy for the
per-user background service. The current service retains every successful
viewing session and every completed request outcome until the process exits, so
memory, document-refresh work, loopback listeners, and request-ledger entries
can continue to grow after browser views close. C16 (archived in git history)
measured about 117 KiB per additional one-document session after first-use
initialization and about 1.4% of one CPU for 50 idle refresh tasks on one Linux
reference host. Those results provide a comparison baseline, not a lifetime
bound or a cross-platform guarantee.

Measure session and request-ledger growth separately across increasing command
counts, service lifetimes, and document-set sizes on supported platforms.
Record resident memory, idle CPU, open listeners, retained sessions, and
completed request records before selecting limits or cleanup timing. Reuse the
large-repository fixtures from
[improvement 14](#14-measured-large-repository-scalability) to expose
interactions between the number of sessions and the size of each session. Do
not assume that closing one browser tab means a session is unused because the
same URL may remain open in another tab or browser.

Use that evidence to choose separate policies for retiring viewing sessions,
removing completed request records after the transport-retry window, and
stopping an empty background service. Candidate controls include browser
leases or close signals, inactivity-based retirement, bounded request-record
retention, and an explicit stop command. The selected policies must preserve
active viewing URLs and automatic refresh, prevent one transport retry from
creating a duplicate session, keep session authorization isolated, and let a
later `lens` command automatically start a service after shutdown. Transparent
transfer of existing viewing URLs to another process and remote service
administration remain out of scope.

Add automated lifecycle checks with controllable time for retirement,
request-record removal, retry idempotency, and restart behavior. Record the
accepted budgets and user-visible policy in release and operational guidance;
do not implement one of the candidate controls before the measurements and
policy decision are reviewed.

### Manual end-to-end test

This proposal is not implemented.

- **Setup:** Use the proposal's repeatable lifecycle measurement harness with a
  repository containing one document and the 1,000- and 10,000-document
  fixtures from improvement 14. Record the Lens build, operating system,
  processor, memory, selected lifecycle limits, and service process identifier.
- **Actions:** Open enough distinct views to exercise the selected session and
  request-record limits. Keep one view active and saving successfully, close
  the other browser views, and wait through the documented retirement period.
  Use the harness to record memory, idle CPU, open listeners, retained sessions,
  and request records before the commands, at peak use, and after cleanup. If
  the selected policy stops an empty service, retire the final view and then
  invoke `lens` again.
- **Expected result:** The active view remains reachable and refreshes saved
  content. Eligible inactive sessions and old request records are removed
  within the documented policy, and measured resources return within the
  accepted budgets. A later command either reuses the live service or starts a
  replacement automatically, while session isolation and retry idempotency
  remain verified by the automated lifecycle checks.
