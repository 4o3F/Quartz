import { zipSync } from "fflate";
import { assertSameContent } from "./sign-firefox.ts";

const encoder = new TextEncoder();

function rejects(action: () => void): void {
  try {
    action();
  } catch (error) {
    if (error instanceof Error && error.message.includes("bump")) return;
    throw error;
  }
  throw new Error("expected a version bump error");
}
const files = {
  "manifest.json": encoder.encode('{"version":"1.0.0"}'),
  "src/background.js": encoder.encode("run();"),
};

function signed(
  entries: Record<string, Uint8Array>,
): Uint8Array {
  return zipSync({
    ...entries,
    "META-INF/": new Uint8Array(),
    "META-INF/mozilla.rsa": encoder.encode("signature"),
  });
}

Deno.test("signed package with the same files is reusable", () => {
  assertSameContent(signed(files), files, "1.0.0");
});

Deno.test("signed package with a reformatted manifest is reusable", () => {
  assertSameContent(
    signed({
      ...files,
      "manifest.json": encoder.encode('{\n  "version": "1.0.0"\n}'),
    }),
    files,
    "1.0.0",
  );
});

Deno.test("signed package with a different manifest demands a version bump", () => {
  rejects(() =>
    assertSameContent(
      signed({
        ...files,
        "manifest.json": encoder.encode('{"version":"0.9.0"}'),
      }),
      files,
      "1.0.0",
    )
  );
});

Deno.test("signed package with changed source demands a version bump", () => {
  rejects(() =>
    assertSameContent(
      signed({ ...files, "src/background.js": encoder.encode("old();") }),
      files,
      "1.0.0",
    )
  );
});

Deno.test("signed package missing a file demands a version bump", () => {
  rejects(() =>
    assertSameContent(
      signed({ "manifest.json": files["manifest.json"] }),
      files,
      "1.0.0",
    )
  );
});
