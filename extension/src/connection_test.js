import {
  backoffDelayMs,
  BADGE_CONNECTED,
  BADGE_OFFLINE,
  BADGE_UNREGISTERED,
  detectBrowser,
  HostConnection,
  NATIVE_HOST_NAME,
} from "./connection.js";
import { buildBrowserState } from "./state.js";

const TEST_PROFILE_ID = "a286737e-3855-43cb-98ee-c366344372d0";

function assertEqual(actual, expected, label) {
  if (actual !== expected) {
    const exp = JSON.stringify(expected);
    const got = JSON.stringify(actual);
    throw new Error(`${label}: expected ${exp}, got ${got}`);
  }
}

function assertDeepEqual(actual, expected, label) {
  const actualJson = JSON.stringify(actual);
  const expectedJson = JSON.stringify(expected);
  if (actualJson !== expectedJson) {
    throw new Error(`${label}: expected ${expectedJson}, got ${actualJson}`);
  }
}

function createFakePort() {
  const messageListeners = [];
  const disconnectListeners = [];
  const posted = [];
  let disconnected = false;
  return {
    posted,
    error: null,
    get disconnected() {
      return disconnected;
    },
    postMessage(message) {
      if (disconnected) {
        throw new Error("port disconnected");
      }
      posted.push(message);
    },
    disconnect() {
      disconnected = true;
    },
    emitMessage(message) {
      for (const listener of messageListeners) {
        listener(message);
      }
    },
    emitDisconnect() {
      disconnected = true;
      for (const listener of disconnectListeners) {
        listener();
      }
    },
    onMessage: {
      addListener(listener) {
        messageListeners.push(listener);
      },
    },
    onDisconnect: {
      addListener(listener) {
        disconnectListeners.push(listener);
      },
    },
  };
}

function createFakeTimers() {
  let nextTimerId = 1;
  const scheduled = [];
  return {
    scheduled,
    setTimer(callback, delayMs) {
      const id = nextTimerId;
      nextTimerId += 1;
      scheduled.push({ id, delayMs, callback, cleared: false });
      return id;
    },
    clearTimer(id) {
      const entry = scheduled.find((item) => item.id === id);
      if (entry) {
        entry.cleared = true;
      }
    },
  };
}

function createConnectionHarness() {
  const ports = [];
  const badges = [];
  const timers = createFakeTimers();
  const connection = new HostConnection({
    connectNative() {
      const port = createFakePort();
      ports.push(port);
      return port;
    },
    onBadgeChange: (text) => badges.push(text),
    onReconnectDue: () => connection.connect(TEST_PROFILE_ID, "chrome"),
    setTimer: timers.setTimer,
    clearTimer: timers.clearTimer,
  });
  return { connection, ports, badges, timers };
}

function respondToLastRequest(port, ok) {
  const request = port.posted.at(-1);
  port.emitMessage({
    t: "res",
    id: request.id,
    ok,
    ...(ok ? { body: {} } : { error: { kind: "busy" } }),
  });
}

function focusedState(title = "GitHub") {
  return buildBrowserState(
    { id: 7, focused: true, state: "normal" },
    { id: 91, url: "https://github.com", title, audible: false },
  );
}

Deno.test("backoffDelayMs follows 1, 2, 4, 8, 16, 32, 60, 60 second sequence", () => {
  const seconds = [0, 1, 2, 3, 4, 5, 6, 7, 8].map((attempt) =>
    backoffDelayMs(attempt) / 1_000
  );
  assertDeepEqual(
    seconds,
    [1, 2, 4, 8, 16, 32, 60, 60, 60],
    "backoff seconds",
  );
});

Deno.test("detectBrowser identifies chrome, edge and firefox", () => {
  assertEqual(
    detectBrowser(
      "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/120.0.0.0 Safari/537.36",
    ),
    "chrome",
    "chrome UA",
  );
  assertEqual(
    detectBrowser(
      "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/120.0.0.0 Safari/537.36 Edg/120.0.0.0",
    ),
    "edge",
    "edge UA",
  );
  assertEqual(
    detectBrowser(
      "Mozilla/5.0 (Windows NT 10.0; Win64; x64; rv:128.0) Gecko/20100101 Firefox/128.0",
    ),
    "firefox",
    "firefox UA",
  );
  assertEqual(detectBrowser("", true, false), "firefox", "gecko manifest flag");
});

Deno.test("HostConnection increments request ids and suppresses unchanged state", () => {
  const ports = [];
  const hostNames = [];
  const badges = [];
  const timers = createFakeTimers();

  const connection = new HostConnection({
    connectNative(hostName) {
      hostNames.push(hostName);
      const port = createFakePort();
      ports.push(port);
      return port;
    },
    onBadgeChange(text) {
      badges.push(text);
    },
    onReconnectDue() {},
    setTimer: timers.setTimer,
    clearTimer: timers.clearTimer,
  });

  const state1 = buildBrowserState(
    { id: 7, focused: true, state: "normal" },
    {
      id: 91,
      url: "https://github.com/4o3F/quartz",
      title: "4o3F/quartz",
      audible: false,
    },
  );
  const state1Copy = buildBrowserState(
    { id: 7, focused: true, state: "normal" },
    {
      id: 91,
      url: "https://github.com/4o3F/quartz/pulls",
      title: "4o3F/quartz",
      audible: false,
    },
  );
  const state2 = buildBrowserState(null, null);

  assertEqual(
    connection.connect(TEST_PROFILE_ID, "chrome", state1),
    true,
    "connect succeeds",
  );
  assertDeepEqual(hostNames, [NATIVE_HOST_NAME], "native host name");
  assertEqual(ports.length, 1, "one port created");

  const port = ports[0];
  assertDeepEqual(
    port.posted,
    [
      {
        t: "req",
        id: 1,
        op: "browser.hello",
        body: {
          profile_instance_id: TEST_PROFILE_ID,
          browser: "chrome",
          proto: { min: 1, max: 1 },
        },
      },
    ],
    "only hello before handshake confirmation",
  );

  port.emitMessage({
    t: "res",
    id: 1,
    ok: true,
    body: { proto: 1, core_version: "0.1.0", instance_id: "inst" },
  });
  assertEqual(connection.badge, BADGE_CONNECTED, "connected badge");
  assertEqual(connection.isHandshakeConfirmed, true, "handshake confirmed");
  assertDeepEqual(
    port.posted[1],
    { t: "req", id: 2, op: "browser.state", body: state1 },
    "initial state after handshake confirmation",
  );

  assertEqual(connection.sendState(state1Copy), false, "in-flight state held");
  port.emitMessage({ t: "res", id: 2, ok: true, body: {} });

  assertEqual(connection.sendState(state1Copy), false, "unchanged suppressed");
  assertEqual(port.posted.length, 2, "no frame sent for unchanged state");

  assertEqual(connection.sendState(state2), true, "changed state sent");
  assertDeepEqual(
    port.posted[2],
    { t: "req", id: 3, op: "browser.state", body: state2 },
    "next state increments id to 3",
  );
  assertDeepEqual(badges, [BADGE_CONNECTED], "badge updated to empty");
});

Deno.test("HostConnection waits for hello ok and sends the latest desired state", () => {
  const { connection, ports } = createConnectionHarness();
  const initialState = focusedState();
  const latestState = buildBrowserState(null, null);
  connection.connect(TEST_PROFILE_ID, "chrome", initialState);
  const port = ports[0];

  assertEqual(connection.sendState(latestState), false, "state held for hello");
  port.emitMessage({ t: "res", id: 99, ok: true });
  port.emitMessage({ t: "res", id: null, ok: true });
  port.emitMessage({ t: "res", ok: true });
  port.emitMessage(null);
  assertEqual(port.posted.length, 1, "no state before matching hello ok");
  assertEqual(connection.isHandshakeConfirmed, false, "hello still pending");

  respondToLastRequest(port, true);
  assertDeepEqual(
    port.posted[1],
    { t: "req", id: 2, op: "browser.state", body: latestState },
    "latest state sent after hello ok",
  );
});

Deno.test("HostConnection drops a rejected hello without sending state", () => {
  const { connection, ports, timers } = createConnectionHarness();
  connection.connect(TEST_PROFILE_ID, "chrome", focusedState());
  const port = ports[0];
  respondToLastRequest(port, false);

  assertEqual(port.posted.length, 1, "only hello sent");
  assertEqual(port.disconnected, true, "rejected handshake closes port");
  assertEqual(connection.badge, BADGE_OFFLINE, "offline badge");
  assertEqual(timers.scheduled.length, 1, "one reconnect scheduled");
  assertEqual(timers.scheduled[0].delayMs, 1_000, "reconnect delay");
});

Deno.test("HostConnection retries rejected state with bounded backoff until acknowledged", () => {
  const { connection, ports, badges, timers } = createConnectionHarness();
  const state = focusedState();
  connection.connect(TEST_PROFILE_ID, "chrome", state);
  const port = ports[0];
  respondToLastRequest(port, true);
  const expectedDelays = [
    1_000,
    2_000,
    4_000,
    8_000,
    16_000,
    32_000,
    60_000,
    60_000,
  ];

  for (const [index, delayMs] of expectedDelays.entries()) {
    const request = port.posted.at(-1);
    respondToLastRequest(port, false);
    port.emitMessage({ t: "res", id: request.id, ok: false });
    assertEqual(port.posted.length, index + 2, "no immediate retry");
    assertEqual(timers.scheduled.length, index + 1, "one retry per rejection");
    const retry = timers.scheduled[index];
    assertEqual(retry.delayMs, delayMs, `retry delay ${index}`);
    assertEqual(
      connection.sendState({ ...state }),
      false,
      "same desired state held",
    );
    assertEqual(timers.scheduled.length, index + 1, "updates preserve backoff");

    retry.callback();
    assertDeepEqual(
      port.posted.at(-1),
      { t: "req", id: request.id + 1, op: "browser.state", body: state },
      "retry uses fresh request id and original state",
    );
    assertEqual(connection.backoffAttempt, 0, "reconnect backoff unaffected");
  }

  respondToLastRequest(port, true);
  assertEqual(
    connection.sendState({ ...state }),
    false,
    "acknowledged state deduplicated",
  );
  assertEqual(
    timers.scheduled.length,
    expectedDelays.length,
    "no retry after ok",
  );
  assertDeepEqual(badges, [BADGE_CONNECTED], "state errors preserve badge");

  assertEqual(
    connection.sendState(buildBrowserState(null, null)),
    true,
    "new state sent",
  );
  respondToLastRequest(port, false);
  assertEqual(
    timers.scheduled.at(-1).delayMs,
    1_000,
    "ok resets state backoff",
  );
});

Deno.test("HostConnection uses the newest desired state when a retry is due", () => {
  const { connection, ports, timers } = createConnectionHarness();
  const initialState = focusedState("Initial");
  const latestState = focusedState("Latest");
  connection.connect(TEST_PROFILE_ID, "chrome", initialState);
  const port = ports[0];
  respondToLastRequest(port, true);
  respondToLastRequest(port, false);

  assertEqual(
    connection.sendState(focusedState("Intermediate")),
    false,
    "update waits for retry",
  );
  assertEqual(
    connection.sendState(latestState),
    false,
    "newest update waits for retry",
  );
  assertEqual(port.posted.length, 2, "updates do not bypass backoff");
  assertEqual(timers.scheduled.length, 1, "retry deadline preserved");
  timers.scheduled[0].callback();
  assertDeepEqual(port.posted[2].body, latestState, "retry sends latest state");

  port.emitMessage({ t: "res", id: 2, ok: true });
  port.emitMessage({ t: "res", id: 999, ok: false });
  assertEqual(
    connection.sendState(initialState),
    true,
    "stale response did not acknowledge the rejected state",
  );
  assertEqual(
    port.posted.length,
    4,
    "new state sent while the previous request is pending",
  );
  respondToLastRequest(port, true);
  assertDeepEqual(
    port.posted[3].body,
    initialState,
    "new desired state sent",
  );
  port.emitMessage({ t: "res", id: 3, ok: false });
  assertEqual(
    timers.scheduled.length,
    1,
    "superseded request does not schedule a retry",
  );
});

Deno.test("HostConnection preserves changed-state sends and ignores older acknowledgements", () => {
  const { connection, ports, timers } = createConnectionHarness();
  const initialState = focusedState("Initial");
  const latestState = focusedState("Latest");
  connection.connect(TEST_PROFILE_ID, "chrome", initialState);
  const port = ports[0];
  respondToLastRequest(port, true);

  connection.sendState(focusedState("Intermediate"));
  connection.sendState(latestState);
  assertEqual(port.posted.length, 4, "each changed state sent immediately");
  assertDeepEqual(port.posted[3].body, latestState, "latest state sent");
  respondToLastRequest(port, true);
  port.emitMessage({ t: "res", id: 2, ok: true });
  port.emitMessage({ t: "res", id: 3, ok: true });
  assertEqual(
    connection.sendState({ ...latestState }),
    false,
    "older acknowledgements cannot replace the latest acknowledgement",
  );
  assertEqual(port.posted.length, 4, "no redundant state sent");
  assertEqual(timers.scheduled.length, 0, "no retry needed");
});

Deno.test("HostConnection cancels retry when desired state returns to the last acknowledged state", () => {
  const { connection, ports, timers } = createConnectionHarness();
  const acknowledgedState = focusedState();
  connection.connect(TEST_PROFILE_ID, "chrome", acknowledgedState);
  const port = ports[0];
  respondToLastRequest(port, true);
  respondToLastRequest(port, true);

  connection.sendState(buildBrowserState(null, null));
  respondToLastRequest(port, false);
  assertEqual(
    timers.scheduled.length,
    1,
    "retry scheduled for rejected change",
  );
  assertEqual(
    connection.sendState({ ...acknowledgedState }),
    false,
    "acknowledged state deduplicated",
  );
  assertEqual(timers.scheduled[0].cleared, true, "obsolete retry cancelled");
  assertEqual(port.posted.length, 3, "no redundant state request");
});

Deno.test("HostConnection restores an acknowledged state while a different state is in flight", () => {
  const { connection, ports } = createConnectionHarness();
  const originalState = focusedState();
  connection.connect(TEST_PROFILE_ID, "chrome", originalState);
  const port = ports[0];
  respondToLastRequest(port, true);
  respondToLastRequest(port, true);

  connection.sendState(buildBrowserState(null, null));
  assertEqual(
    connection.sendState(originalState),
    true,
    "restore sent despite prior acknowledgement",
  );
  assertDeepEqual(
    port.posted[3].body,
    originalState,
    "restore latest desired state",
  );
  port.emitMessage({ t: "res", id: 3, ok: true });
  respondToLastRequest(port, true);
  assertEqual(
    connection.sendState({ ...originalState }),
    false,
    "restored state deduplicated",
  );
});

Deno.test("HostConnection keeps retrying an acknowledged state when an older change is still pending", () => {
  const { connection, ports, timers } = createConnectionHarness();
  const originalState = focusedState();
  connection.connect(TEST_PROFILE_ID, "chrome", originalState);
  const port = ports[0];
  respondToLastRequest(port, true);
  respondToLastRequest(port, true);

  connection.sendState(focusedState("Pending"));
  connection.sendState(focusedState("Rejected"));
  respondToLastRequest(port, false);
  connection.sendState(originalState);
  assertEqual(
    timers.scheduled[0].cleared,
    false,
    "pending change prevents retry cancellation",
  );
  timers.scheduled[0].callback();
  assertDeepEqual(
    port.posted[4].body,
    originalState,
    "retry restores the desired state",
  );
  respondToLastRequest(port, true);
  port.emitMessage({ t: "res", id: 3, ok: true });
  assertEqual(
    connection.sendState(originalState),
    false,
    "older acknowledgement ignored",
  );
  assertEqual(port.posted.length, 5, "restored state deduplicated");
});

Deno.test("HostConnection retries the desired state if an older matching request also fails", () => {
  const { connection, ports, timers } = createConnectionHarness();
  const desiredState = focusedState();
  connection.connect(TEST_PROFILE_ID, "chrome", desiredState);
  const port = ports[0];
  respondToLastRequest(port, true);
  connection.sendState(focusedState("Rejected"));
  respondToLastRequest(port, false);
  connection.sendState(desiredState);
  timers.scheduled[0].callback();
  assertEqual(port.posted.length, 3, "matching request still pending");

  port.emitMessage({ t: "res", id: 2, ok: false });
  assertEqual(
    timers.scheduled.length,
    2,
    "older failure schedules a new retry",
  );
  assertEqual(timers.scheduled[1].delayMs, 2_000, "backoff continues");
  timers.scheduled[1].callback();
  assertDeepEqual(
    port.posted[3].body,
    desiredState,
    "desired state retried after both failures",
  );
});

Deno.test("HostConnection cancels state retries on core_offline and resends acknowledged state on reconnect", () => {
  const { connection, ports, badges, timers } = createConnectionHarness();
  const state = focusedState();
  connection.connect(TEST_PROFILE_ID, "chrome", state);
  const port = ports[0];
  respondToLastRequest(port, true);
  respondToLastRequest(port, true);
  connection.sendState(buildBrowserState(null, null));
  respondToLastRequest(port, false);
  const retry = timers.scheduled[0];

  port.emitMessage({
    t: "evt",
    topic: "control",
    body: { op: "core_offline" },
  });
  port.emitDisconnect();
  assertEqual(retry.cleared, true, "state retry cancelled on disconnect");
  assertEqual(timers.scheduled.length, 2, "only one reconnect timer added");
  connection.sendState(state);
  timers.scheduled[1].callback();
  const reconnectedPort = ports[1];
  assertEqual(reconnectedPort.posted.length, 1, "reconnect waits for hello ok");
  port.emitMessage({ t: "res", id: 3, ok: true });
  respondToLastRequest(reconnectedPort, true);
  assertDeepEqual(
    reconnectedPort.posted[1].body,
    state,
    "full resend despite prior acknowledgement",
  );
  assertEqual(reconnectedPort.posted[1].id, 5, "fresh id after reconnect");
  assertDeepEqual(
    badges,
    [BADGE_CONNECTED, BADGE_OFFLINE, BADGE_CONNECTED],
    "badge sequence",
  );
});

Deno.test("HostConnection handles core_offline with ! badge, backoff and full resend on reconnect", () => {
  const ports = [];
  const badges = [];
  const timers = createFakeTimers();

  const state = buildBrowserState(
    { id: 7, focused: true, state: "normal" },
    { id: 91, url: "https://github.com", title: "GitHub", audible: false },
  );

  const connection = new HostConnection({
    connectNative() {
      const port = createFakePort();
      ports.push(port);
      return port;
    },
    onBadgeChange(text) {
      badges.push(text);
    },
    onReconnectDue() {
      connection.connect(TEST_PROFILE_ID, "edge", state);
    },
    setTimer: timers.setTimer,
    clearTimer: timers.clearTimer,
  });

  const expectedDelays = [
    1_000,
    2_000,
    4_000,
    8_000,
    16_000,
    32_000,
    60_000,
    60_000,
  ];
  connection.connect(TEST_PROFILE_ID, "edge", state);

  for (let i = 0; i < expectedDelays.length; i += 1) {
    const port = ports[i];
    port.emitMessage({
      t: "evt",
      topic: "control",
      seq: 1,
      body: { op: "core_offline" },
    });
    // Browser also fires onDisconnect after host exits; must not double-schedule.
    port.emitDisconnect();
    assertEqual(connection.isConnected, false, `disconnected attempt ${i}`);
    assertEqual(connection.badge, BADGE_OFFLINE, `offline badge attempt ${i}`);
    assertEqual(timers.scheduled.length, i + 1, `single timer attempt ${i}`);
    assertEqual(
      timers.scheduled[i].delayMs,
      expectedDelays[i],
      `delay attempt ${i}`,
    );
    timers.scheduled[i].callback();
  }

  // Reconnect waits for hello confirmation before sending the full state.
  const latestPort = ports[ports.length - 1];
  assertEqual(latestPort.posted.length, 1, "only hello before confirmation");
  assertEqual(latestPort.posted[0].op, "browser.hello", "hello op");

  // Confirming handshake clears badge and resets backoff back to 1s.
  latestPort.emitMessage({
    t: "res",
    id: latestPort.posted[0].id,
    ok: true,
    body: { proto: 1 },
  });
  assertEqual(latestPort.posted.length, 2, "hello and full state resent");
  assertEqual(latestPort.posted[1].op, "browser.state", "state op");
  assertEqual(
    latestPort.posted[1].id,
    latestPort.posted[0].id + 1,
    "state id follows hello id",
  );
  assertEqual(connection.badge, BADGE_CONNECTED, "badge cleared on connect");
  assertEqual(connection.backoffAttempt, 0, "backoff reset after handshake");
  assertDeepEqual(badges, [BADGE_OFFLINE, BADGE_CONNECTED], "badge sequence");
});

Deno.test("HostConnection sets ? badge when native host is not registered", () => {
  const timers = createFakeTimers();
  const badges = [];
  let lastError = null;

  const syncThrowConn = new HostConnection({
    connectNative() {
      throw new Error("No such native application dev.4o3f.quartz");
    },
    onBadgeChange(text) {
      badges.push(text);
    },
    onReconnectDue() {},
    setTimer: timers.setTimer,
    clearTimer: timers.clearTimer,
  });
  assertEqual(
    syncThrowConn.connect(TEST_PROFILE_ID, "firefox", null),
    false,
    "sync throw returns false",
  );
  assertEqual(syncThrowConn.badge, BADGE_UNREGISTERED, "sync throw badge ?");

  let port;
  const asyncDisconnectConn = new HostConnection({
    connectNative() {
      port = createFakePort();
      return port;
    },
    onBadgeChange(text) {
      badges.push(text);
    },
    onReconnectDue() {},
    getLastError: () => lastError,
    setTimer: timers.setTimer,
    clearTimer: timers.clearTimer,
  });
  asyncDisconnectConn.connect(TEST_PROFILE_ID, "chrome", null);
  lastError = "Specified native messaging host not found.";
  port.emitDisconnect();
  assertEqual(
    asyncDisconnectConn.badge,
    BADGE_UNREGISTERED,
    "chrome missing host badge ?",
  );
});
