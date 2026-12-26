(function () {
  'use strict';

  const INITIAL_DELAY_MS = 500;
  const MAX_DELAY_MS = 10000;

  function parseJsonEvent(event) {
    try {
      return JSON.parse(event.data);
    } catch (_err) {
      return null;
    }
  }

  function connect(options) {
    if (typeof EventSource === 'undefined') {
      return;
    }
    const token = options && options.token ? options.token : '';
    const onEvent = options && options.onEvent ? options.onEvent : () => {};
    const onReconnect = options && options.onReconnect ? options.onReconnect : () => {};

    let eventSource = null;
    let reconnectDelayMs = INITIAL_DELAY_MS;
    let reconnectTimer = null;
    let hasConnectedOnce = false;
    let disconnected = false;

    function openStream() {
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

      source.addEventListener('worktree_updated', (event) => {
        const data = parseJsonEvent(event);
        if (data) onEvent('worktree_updated', data);
      });

      source.addEventListener('branch_changed', (event) => {
        const data = parseJsonEvent(event);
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
        if (reconnectTimer) return;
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
})();
