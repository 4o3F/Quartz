// Signs the Firefox extension as an unlisted (self-distributed) add-on through the AMO v5 API
// and writes the signed `.xpi` to `target/extension/`.
//
// Needs AMO API credentials from https://addons.mozilla.org/developers/addon/api/key/ in
// `AMO_JWT_ISSUER` and `AMO_JWT_SECRET`. Each signed version number can be submitted once, so
// bump `version` in `extension/manifest.firefox.json` before signing a changed extension.

import { join, relative } from "@std/path";
import { unzipSync, zipSync } from "fflate";
import { githubOutput, repository, run } from "./common.ts";
import { packageExtensions } from "./package-extension.ts";

const API = "https://addons.mozilla.org/api/v5";
const POLL_INTERVAL_MS = 5_000;
/** Validation usually finishes in under a minute. */
const VALIDATION_TIMEOUT_MS = 10 * 60_000;
/** Unlisted versions are signed automatically, normally within a few minutes. */
const SIGNING_TIMEOUT_MS = 30 * 60_000;

interface Credentials {
  issuer: string;
  secret: string;
}

interface Upload {
  uuid: string;
  processed: boolean;
  valid: boolean;
  validation: {
    errors: number;
    warnings: number;
    messages?: { type: string; message: string; file?: string }[];
  } | null;
}

interface Version {
  id: number;
  version: string;
  file: { status: string; url: string } | null;
}

function credentials(): Credentials {
  const issuer = Deno.env.get("AMO_JWT_ISSUER");
  const secret = Deno.env.get("AMO_JWT_SECRET");
  if (!issuer || !secret) {
    throw new Error(
      "Set AMO_JWT_ISSUER and AMO_JWT_SECRET to an AMO API key (https://addons.mozilla.org/developers/addon/api/key/)",
    );
  }
  return { issuer, secret };
}

function base64url(bytes: Uint8Array): string {
  return btoa(String.fromCharCode(...bytes)).replace(/\+/g, "-").replace(
    /\//g,
    "_",
  ).replace(/=+$/, "");
}

/** AMO wants a fresh HS256 token per request, valid for at most five minutes. */
async function authorization({ issuer, secret }: Credentials): Promise<string> {
  const encoder = new TextEncoder();
  const now = Math.floor(Date.now() / 1000);
  const header = base64url(
    encoder.encode(JSON.stringify({ alg: "HS256", typ: "JWT" })),
  );
  const payload = base64url(encoder.encode(JSON.stringify({
    iss: issuer,
    jti: crypto.randomUUID(),
    iat: now,
    exp: now + 60,
  })));
  const key = await crypto.subtle.importKey(
    "raw",
    encoder.encode(secret),
    { name: "HMAC", hash: "SHA-256" },
    false,
    ["sign"],
  );
  const signature = await crypto.subtle.sign(
    "HMAC",
    key,
    encoder.encode(`${header}.${payload}`),
  );
  return `JWT ${header}.${payload}.${base64url(new Uint8Array(signature))}`;
}

async function api<T>(
  auth: Credentials,
  method: string,
  path: string,
  body?: FormData | Record<string, unknown>,
): Promise<{ status: number; data: T }> {
  const headers: Record<string, string> = {
    Authorization: await authorization(auth),
  };
  let payload: BodyInit | undefined;
  if (body instanceof FormData) {
    payload = body;
  } else if (body) {
    headers["Content-Type"] = "application/json";
    payload = JSON.stringify(body);
  }
  const response = await fetch(`${API}${path}`, {
    method,
    headers,
    body: payload,
  });
  const text = await response.text();
  const data = text ? JSON.parse(text) : null;
  if (!response.ok && response.status !== 404) {
    throw new Error(
      `${method} ${path} failed with ${response.status}: ${text}`,
    );
  }
  return { status: response.status, data: data as T };
}

async function poll<T>(
  timeoutMs: number,
  what: string,
  check: () => Promise<T | undefined>,
): Promise<T> {
  const deadline = Date.now() + timeoutMs;
  for (;;) {
    const result = await check();
    if (result !== undefined) return result;
    if (Date.now() > deadline) {
      throw new Error(`Timed out waiting for ${what}`);
    }
    await new Promise((resolve) => setTimeout(resolve, POLL_INTERVAL_MS));
  }
}

export async function readTree(
  dir: string,
): Promise<Record<string, Uint8Array<ArrayBuffer>>> {
  const entries: Record<string, Uint8Array<ArrayBuffer>> = {};
  async function walk(current: string): Promise<void> {
    for await (const entry of Deno.readDir(current)) {
      const path = join(current, entry.name);
      if (entry.isDirectory) {
        await walk(path);
      } else if (entry.isFile) {
        entries[relative(dir, path).replaceAll("\\", "/")] = await Deno
          .readFile(path);
      }
    }
  }
  await walk(dir);
  return entries;
}

function zip(
  files: Record<string, Uint8Array<ArrayBuffer>>,
): Uint8Array<ArrayBuffer> {
  return new Uint8Array(zipSync(files, { level: 9 }));
}

/** Uploads the unpacked extension and submits it as a new unlisted version; returns its id. */
async function submit(
  auth: Credentials,
  addonPath: string,
  files: Record<string, Uint8Array<ArrayBuffer>>,
  name: string,
): Promise<number> {
  const form = new FormData();
  form.append("upload", new Blob([zip(files)]), name);
  form.append("channel", "unlisted");
  const { data: created } = await api<Upload>(
    auth,
    "POST",
    "/addons/upload/",
    form,
  );
  console.log(`Uploaded ${name} (upload ${created.uuid})`);

  const upload = await poll(VALIDATION_TIMEOUT_MS, "validation", async () => {
    const { data } = await api<Upload>(
      auth,
      "GET",
      `/addons/upload/${created.uuid}/`,
    );
    return data.processed ? data : undefined;
  });
  for (const message of upload.validation?.messages ?? []) {
    console.log(
      `  ${message.type}: ${message.message}${
        message.file ? ` (${message.file})` : ""
      }`,
    );
  }
  if (!upload.valid) {
    throw new Error(
      `Validation failed with ${upload.validation?.errors ?? "?"} error(s)`,
    );
  }

  const existing = await api<Version>(auth, "POST", `${addonPath}/versions/`, {
    upload: upload.uuid,
  });
  if (existing.status !== 404) return existing.data.id;
  const { data } = await api<{ latest_unlisted_version: Version }>(
    auth,
    "POST",
    "/addons/addon/",
    { version: { upload: upload.uuid } },
  );
  console.log("Created the unlisted add-on on AMO");
  return data.latest_unlisted_version.id;
}

/** AMO re-serializes manifest.json when signing, so manifests are compared by value. */
function canonicalJson(bytes: Uint8Array): string {
  return JSON.stringify(
    JSON.parse(new TextDecoder().decode(bytes)),
    (_key, value) =>
      value && typeof value === "object" && !Array.isArray(value)
        ? Object.fromEntries(
          Object.entries(value).sort(([a], [b]) => a < b ? -1 : a > b ? 1 : 0),
        )
        : value,
  );
}

/**
 * A version number is signed once. Reusing it is only safe when the signed package carries the
 * same files as the current source; otherwise the manifest version must be bumped.
 */
export function assertSameContent(
  signed: Uint8Array,
  files: Record<string, Uint8Array<ArrayBuffer>>,
  version: string,
): void {
  const entries = unzipSync(signed, {
    filter: (file) =>
      !file.name.startsWith("META-INF/") && !file.name.endsWith("/"),
  });
  const names = Object.keys(files).sort();
  const same = names.join("\n") === Object.keys(entries).sort().join("\n") &&
    names.every((name) =>
      name === "manifest.json"
        ? canonicalJson(entries[name]) === canonicalJson(files[name])
        : entries[name].length === files[name].length &&
          entries[name].every((byte, index) => byte === files[name][index])
    );
  if (!same) {
    throw new Error(
      `AMO already signed version ${version} with different content; bump "version" in extension/manifest.firefox.json`,
    );
  }
}

async function main(): Promise<void> {
  const auth = credentials();
  const { firefox } = await packageExtensions();
  const files = await readTree(firefox);
  const manifest = JSON.parse(new TextDecoder().decode(files["manifest.json"]));
  const guid: string = manifest.browser_specific_settings.gecko.id;
  const version: string = manifest.version;
  const name = `quartz-firefox-${version}.xpi`;
  const addonPath = `/addons/addon/${encodeURIComponent(guid)}`;

  const known = await api<Version>(
    auth,
    "GET",
    `${addonPath}/versions/${encodeURIComponent(version)}/`,
  );
  let versionId: number;
  if (known.status === 404) {
    versionId = await submit(auth, addonPath, files, name);
  } else {
    versionId = known.data.id;
    console.log(`AMO already has ${guid} ${version}; reusing its signed file`);
  }

  const fileUrl = await poll(SIGNING_TIMEOUT_MS, "signing", async () => {
    const { data } = await api<Version>(
      auth,
      "GET",
      `${addonPath}/versions/${versionId}/`,
    );
    const status = data.file?.status;
    if (status === "disabled") {
      throw new Error(`AMO disabled version ${version}`);
    }
    return status === "public" ? data.file!.url : undefined;
  });

  const response = await fetch(fileUrl, {
    headers: { Authorization: await authorization(auth) },
  });
  if (!response.ok) {
    throw new Error(`Downloading ${fileUrl} failed with ${response.status}`);
  }
  const signed = new Uint8Array(await response.arrayBuffer());
  assertSameContent(signed, files, version);
  const output = join(repository, "target/extension", name);
  await Deno.writeFile(output, signed);
  await githubOutput({ xpi: output });
  console.log(`Signed extension written to ${output}`);
}

if (import.meta.main) await run(main);
