// Exercise the system, focus, policy and ruling debug render paths without showing a window or taking screenshots.
const scenarios = [
  "settings-mcp",
  "settings-mcp-privacy-confirm",
  "settings-mcp-missing",
  "connecting",
  "core-starting",
  "core-not-running",
  "core-start-failed",
  "connect-failed",
  "migration-failed",
  "newer-database",
  "version-mismatch",
  "other-session",
  "identity-rejected",
  "handshake-rejected",
  "invalid-response",
  "interface-unavailable",
  "query-failed",

  "policy",
  "policy-strengthen",
  "policy-frozen",
  "policy-group",
  "policy-group-over",
  "policy-group-create",
  "policy-not-lit",
  "policy-settle",
  "policy-settle-early",
  "policy-extinguish",
  "policy-extinguish-expired",
  "policy-form",
  "policy-empty",

  "selfreg",
  "selfreg-start",
  "selfreg-chain-form",
  "selfreg-chain-form-error",
  "selfreg-leave",
  "selfreg-cards",
  "selfreg-loading",
  "selfreg-empty",
  "selfreg-load-failed",
  "selfreg-conflict",
  "selfreg-missing",
  "ruling-choose",
  "ruling-brief",
  "ruling-allow",
  "ruling-fail",
  "ruling-preview",
  "ruling-expired",
  "ruling-submitting",
  "ruling-failed",
  "ruling-ev-loading",
  "ruling-ev-partial",
  "ruling-ev-deleted",
  "ruling-handled",
  "ruling-load-failed",
];

const selected = Deno.args.length ? Deno.args : scenarios;
const decoder = new TextDecoder();
const failures: string[] = [];
for (const scenario of selected) {
  const child = new Deno.Command("target/windows/debug/examples/preview.exe", {
    env: {
      QUARTZ_PREVIEW_THEME: "light",
      QUARTZ_PREVIEW_LANG: "zh-CN",
      QUARTZ_PREVIEW_OFFSCREEN: "1",
      QUARTZ_PREVIEW_SIZE: "1280x800",
      QUARTZ_PREVIEW_STATE: scenario,
    },
    stdout: "piped",
    stderr: "piped",
  }).spawn();
  let survived = false;
  const timer = setTimeout(() => {
    try {
      child.kill();
      survived = true;
    } catch {
      // A preview that exited before the timeout must fail the smoke check.
    }
  }, 8000);
  const output = await child.output();
  clearTimeout(timer);
  const stderr = decoder.decode(output.stderr).trim();
  if (survived && stderr.length === 0) {
    console.log(`${scenario}: ok`);
  } else {
    failures.push(scenario);
    console.error(`${scenario}: failed (exit ${output.code})\n${stderr}`);
  }
}
if (failures.length) {
  console.error(
    `Failed ${failures.length}/${selected.length}: ${failures.join(", ")}`,
  );
  Deno.exit(1);
}
console.log(
  `Passed ${selected.length}/${selected.length} off-screen previews.`,
);
