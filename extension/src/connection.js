import { statesEqual } from "./state.js";
import { PROTO_VERSION } from "./protocol.js";

export const NATIVE_HOST_NAME = "dev.4o3f.quartz";
export const INITIAL_BACKOFF_MS = 1_000;
export const MAX_BACKOFF_MS = 60_000;

export const BADGE_CONNECTED = "";
export const BADGE_OFFLINE = "!";
export const BADGE_UNREGISTERED = "?";

export function backoffDelayMs(attempt) {
  const safeAttempt = Math.max(0, Math.floor(attempt));
  if (safeAttempt >= 6) {
    return MAX_BACKOFF_MS;
  }
  return Math.min(INITIAL_BACKOFF_MS * (2 ** safeAttempt), MAX_BACKOFF_MS);
}

export function detectBrowser(
  userAgent = "",
  isFirefox = false,
  isEdgeBrand = false,
) {
  if (isFirefox || /Firefox\//i.test(userAgent)) {
    return "firefox";
  }
  if (isEdgeBrand || /Edg\//i.test(userAgent)) {
    return "edge";
  }
  return "chrome";
}

export function buildHelloRequest(id, profileInstanceId, browser) {
  return {
    t: "req",
    id,
    op: "browser.hello",
    body: {
      profile_instance_id: profileInstanceId,
      browser,
      proto: { min: PROTO_VERSION, max: PROTO_VERSION },
    },
  };
}

export function buildStateRequest(id, state) {
  return {
    t: "req",
    id,
    op: "browser.state",
    body: state,
  };
}

export function isCoreOfflineEvent(message) {
  return (
    message !== null &&
    typeof message === "object" &&
    message.t === "evt" &&
    message.topic === "control" &&
    message.body !== null &&
    typeof message.body === "object" &&
    message.body.op === "core_offline"
  );
}

export function isHostNotRegisteredError(message) {
  if (typeof message !== "string") {
    return false;
  }
  const lower = message.toLowerCase();
  return (
    lower.includes("native messaging host not found") ||
    lower.includes("no such native application") ||
    lower.includes("native messaging host is forbidden")
  );
}

export class HostConnection {
  #connectNative;
  #onBadgeChange;
  #onReconnectDue;
  #getLastError;
  #setTimer;
  #clearTimer;

  #port = null;
  #nextId = 1;
  #helloRequestId = null;
  #handshakeConfirmed = false;
  #desiredState = null;
  #stateRequests = new Map();
  #lastAcknowledgedRequest = null;
  #stateBackoffAttempt = 0;
  #stateRetryTimer = null;
  #backoffAttempt = 0;
  #reconnectTimer = null;
  #badge = null;

  constructor({
    connectNative,
    onBadgeChange,
    onReconnectDue,
    getLastError = () => null,
    setTimer = (callback, delayMs) => globalThis.setTimeout(callback, delayMs),
    clearTimer = (timerId) => globalThis.clearTimeout(timerId),
  }) {
    this.#connectNative = connectNative;
    this.#onBadgeChange = onBadgeChange;
    this.#onReconnectDue = onReconnectDue;
    this.#getLastError = getLastError;
    this.#setTimer = setTimer;
    this.#clearTimer = clearTimer;
  }

  get isConnected() {
    return this.#port !== null;
  }

  get isHandshakeConfirmed() {
    return this.#port !== null && this.#handshakeConfirmed;
  }

  get badge() {
    return this.#badge ?? BADGE_CONNECTED;
  }

  get backoffAttempt() {
    return this.#backoffAttempt;
  }

  connect(profileInstanceId, browser, initialState) {
    if (this.#port !== null) {
      return true;
    }
    this.#clearReconnectTimer();
    this.#desiredState = initialState ?? this.#desiredState;

    let port;
    try {
      port = this.#connectNative(NATIVE_HOST_NAME);
    } catch {
      this.#setBadge(BADGE_UNREGISTERED);
      this.#scheduleReconnect();
      return false;
    }

    this.#port = port;
    this.#handshakeConfirmed = false;
    this.#lastAcknowledgedRequest = null;

    port.onMessage.addListener((message) => this.#handleMessage(port, message));
    port.onDisconnect.addListener(() => this.#handleDisconnect(port));

    const helloId = this.#allocateId();
    this.#helloRequestId = helloId;
    const helloFrame = buildHelloRequest(helloId, profileInstanceId, browser);
    return this.#post(port, helloFrame);
  }

  sendState(state) {
    this.#desiredState = state;
    return this.#sendDesiredState();
  }

  #sendDesiredState() {
    if (!this.isHandshakeConfirmed || this.#desiredState === null) {
      return false;
    }
    const latestRequest = this.#latestStateRequest();
    if (
      latestRequest !== null &&
      statesEqual(latestRequest.state, this.#desiredState)
    ) {
      if (latestRequest === this.#lastAcknowledgedRequest) {
        this.#clearStateRetryTimer();
        this.#stateBackoffAttempt = 0;
      }
      return false;
    }
    if (this.#stateRetryTimer !== null) {
      return false;
    }
    const id = this.#allocateId();
    const state = this.#desiredState;
    this.#stateRequests.set(id, { id, state });
    return this.#post(this.#port, buildStateRequest(id, state));
  }

  #latestStateRequest() {
    let latestRequest = this.#lastAcknowledgedRequest;
    // A newer pending request may still replace the acknowledged state at the host.
    for (const request of this.#stateRequests.values()) {
      if (latestRequest === null || request.id > latestRequest.id) {
        latestRequest = request;
      }
    }
    return latestRequest;
  }

  #allocateId() {
    const id = this.#nextId;
    this.#nextId += 1;
    return id;
  }

  #post(port, frame) {
    try {
      port.postMessage(frame);
      return true;
    } catch {
      this.#dropPort(port, BADGE_OFFLINE);
      return false;
    }
  }

  #handleMessage(port, message) {
    if (port !== this.#port) {
      return;
    }
    if (isCoreOfflineEvent(message)) {
      this.#dropPort(port, BADGE_OFFLINE);
      return;
    }
    if (
      message === null ||
      typeof message !== "object" ||
      message.t !== "res"
    ) {
      return;
    }
    if (
      this.#helloRequestId !== null && message.id === this.#helloRequestId
    ) {
      if (message.ok === true) {
        this.#helloRequestId = null;
        this.#handshakeConfirmed = true;
        this.#backoffAttempt = 0;
        this.#setBadge(BADGE_CONNECTED);
        this.#sendDesiredState();
      } else {
        this.#dropPort(port, BADGE_OFFLINE);
      }
      return;
    }
    if (this.#stateRequests.has(message.id)) {
      const request = this.#stateRequests.get(message.id);
      this.#stateRequests.delete(message.id);
      if (message.ok === true) {
        if (
          this.#lastAcknowledgedRequest === null ||
          request.id > this.#lastAcknowledgedRequest.id
        ) {
          this.#lastAcknowledgedRequest = request;
          this.#stateBackoffAttempt = 0;
        }
        this.#sendDesiredState();
      } else {
        this.#scheduleStateRetry();
      }
    }
  }

  #handleDisconnect(port) {
    if (port !== this.#port) {
      return;
    }
    const errorMessage = port.error?.message ?? this.#getLastError() ?? "";
    const isUnregistered = !this.#handshakeConfirmed &&
      isHostNotRegisteredError(errorMessage);
    const nextBadge = isUnregistered ? BADGE_UNREGISTERED : BADGE_OFFLINE;
    this.#dropPort(port, nextBadge);
  }

  #dropPort(port, badge) {
    if (this.#port !== port) {
      return;
    }
    this.#port = null;
    this.#helloRequestId = null;
    this.#handshakeConfirmed = false;
    this.#lastAcknowledgedRequest = null;
    this.#stateRequests.clear();
    this.#stateBackoffAttempt = 0;
    this.#clearStateRetryTimer();
    this.#setBadge(badge);
    try {
      port.disconnect?.();
    } catch {
      // Port is already closed.
    }
    this.#scheduleReconnect();
  }

  #scheduleReconnect() {
    if (this.#reconnectTimer !== null) {
      return;
    }
    const delayMs = backoffDelayMs(this.#backoffAttempt);
    this.#backoffAttempt += 1;
    this.#reconnectTimer = this.#setTimer(() => {
      this.#reconnectTimer = null;
      this.#onReconnectDue?.();
    }, delayMs);
  }

  #clearReconnectTimer() {
    if (this.#reconnectTimer !== null) {
      this.#clearTimer(this.#reconnectTimer);
      this.#reconnectTimer = null;
    }
  }

  #scheduleStateRetry() {
    const latestRequest = this.#latestStateRequest();
    if (
      this.#stateRetryTimer !== null ||
      (latestRequest !== null &&
        statesEqual(latestRequest.state, this.#desiredState))
    ) {
      return;
    }
    const delayMs = backoffDelayMs(this.#stateBackoffAttempt);
    this.#stateBackoffAttempt += 1;
    this.#stateRetryTimer = this.#setTimer(() => {
      this.#stateRetryTimer = null;
      this.#sendDesiredState();
    }, delayMs);
  }

  #clearStateRetryTimer() {
    if (this.#stateRetryTimer !== null) {
      this.#clearTimer(this.#stateRetryTimer);
      this.#stateRetryTimer = null;
    }
  }

  #setBadge(text) {
    if (this.#badge === text) {
      return;
    }
    this.#badge = text;
    this.#onBadgeChange?.(text);
  }
}
