import type {
  BranchChangedEventPayload,
  ReviewSseConnectOptions,
  ReviewSseEventArgs,
  WorktreeUpdatedEventPayload,
} from './types';

const INITIAL_DELAY_MS = 500;
const MAX_DELAY_MS = 10000;

function parseJsonEvent<T>(event: MessageEvent<string>): T | null {
  try {
    return JSON.parse(event.data) as T;
  } catch {
    return null;
  }
}

function connect(options?: ReviewSseConnectOptions): void {
  if (typeof EventSource === 'undefined') {
    return;
  }
  const token = options && options.token ? options.token : '';
  const onEvent: (...args: ReviewSseEventArgs) => void =
    options && options.onEvent ? options.onEvent : () => {};
  const onReconnect = options && options.onReconnect ? options.onReconnect : () => {};

  let eventSource: EventSource | null = null;
  let reconnectDelayMs = INITIAL_DELAY_MS;
  let reconnectTimer: number | null = null;
  let hasConnectedOnce = false;
  let disconnected = false;

  function openStream(): void {
    if (eventSource) {
      eventSource.close();
      eventSource = null;
    }
    const source = new EventSource(`/review/events?token=${encodeURIComponent(token)}`);
    eventSource = source;

    source.addEventListener('open', () => {
      reconnectDelayMs = INITIAL_DELAY_MS;
      if (hasConnectedOnce && disconnected) {
        disconnected = false;
        onReconnect();
      }
      hasConnectedOnce = true;
    });

    source.addEventListener('worktree_updated', (event: MessageEvent<string>) => {
      const data = parseJsonEvent<WorktreeUpdatedEventPayload>(event);
      if (data) onEvent('worktree_updated', data);
    });

    source.addEventListener('branch_changed', (event: MessageEvent<string>) => {
      const data = parseJsonEvent<BranchChangedEventPayload>(event);
      if (data) onEvent('branch_changed', data);
    });

    source.addEventListener('state_synced', () => {
      onEvent('state_synced', null);
    });

    source.addEventListener('resync', () => {
      onEvent('resync', null);
    });

    source.addEventListener('error', () => {
      disconnected = true;
      source.close();
      if (eventSource === source) eventSource = null;
      if (reconnectTimer !== null) return;
      const delay = reconnectDelayMs;
      reconnectDelayMs = Math.min(reconnectDelayMs * 2, MAX_DELAY_MS);
      reconnectTimer = window.setTimeout(() => {
        reconnectTimer = null;
        openStream();
      }, delay);
    });
  }

  openStream();
}

window.LensReviewSse = {
  connect,
};

export {};
