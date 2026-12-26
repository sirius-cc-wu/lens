(function () {
  'use strict';

  function parseJsonEvent(event) {
    try {
      return JSON.parse(event.data);
    } catch (_err) {
      return null;
    }
  }

  function connect(options) {
    if (typeof EventSource === 'undefined') {
      return { close() {} };
    }
    const token = options && options.token ? options.token : '';
    const onEvent = options && options.onEvent ? options.onEvent : () => {};
    const onReconnect = options && options.onReconnect ? options.onReconnect : () => {};
    const initialDelayMs = options && options.initialDelayMs ? options.initialDelayMs : 500;
    const maxDelayMs = options && options.maxDelayMs ? options.maxDelayMs : 10000;

    let eventSource = null;
    let reconnectDelayMs = initialDelayMs;
    let reconnectTimer = null;
    let hasConnectedOnce = false;
    let disconnected = false;
    let closed = false;

    function openStream() {
      if (closed) return;
      if (eventSource) {
        eventSource.close();
        eventSource = null;
      }
      const source = new EventSource(`/review/events?token=${encodeURIComponent(token)}`);
      eventSource = source;

      source.addEventListener('open', () => {
        reconnectDelayMs = initialDelayMs;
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
        if (closed) return;
        disconnected = true;
        source.close();
        if (eventSource === source) eventSource = null;
        if (reconnectTimer) return;
        const delay = reconnectDelayMs;
        reconnectDelayMs = Math.min(reconnectDelayMs * 2, maxDelayMs);
        reconnectTimer = window.setTimeout(() => {
          reconnectTimer = null;
          openStream();
        }, delay);
      });
    }

    openStream();

    return {
      close() {
        closed = true;
        if (reconnectTimer) {
          window.clearTimeout(reconnectTimer);
          reconnectTimer = null;
        }
        if (eventSource) {
          eventSource.close();
          eventSource = null;
        }
      },
    };
  }

  window.LensReviewSse = {
    connect,
  };
})();
