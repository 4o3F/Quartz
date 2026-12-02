// Signs the Firefox extension as an unlisted (self-distributed) add-on through the AMO v5 API
// and writes the signed `.xpi` to `target/extension/`.
//
// Needs AMO API credentials from https://addons.mozilla.org/developers/addon/api/key/ in
// `AMO_JWT_ISSUER` and `AMO_JWT_SECRET`. Each signed version number can be submitted once, so
// bump `version` in `extension/manifest.firefox.json` before signing a changed extension.

import { join, relative } from "@std/path";
import { zipSync } from "fflate";
import { repository, run } from "./common.ts";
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

async function xpi(dir: string): Promise<Uint8Array<ArrayBuffer>> {
  const entries: Record<string, Uint8Array> = {};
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
  return new Uint8Array(zipSync(entries, { level: 9 }));
}

async function main(): Promise<void> {
  const auth = credentials();
  const { firefox } = await packageExtensions();
  const manifest = JSON.parse(
    await Deno.readTextFile(join(firefox, "manifest.json")),
  );
  const guid: string = manifest.browser_specific_settings.gecko.id;
  const version: string = manifest.version;

  const form = new FormData();
  form.append(
    "upload",
    new Blob([await xpi(firefox)]),
    `quartz-firefox-${version}.xpi`,
  );
  form.append("channel", "unlisted");
  const { data: created } = await api<Upload>(
    auth,
    "POST",
    "/addons/upload/",
    form,
  );
  console.log(`Uploaded ${guid} ${version} (upload ${created.uuid})`);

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

  const addonPath = `/addons/addon/${encodeURIComponent(guid)}`;
  const existing = await api<Version>(auth, "POST", `${addonPath}/versions/`, {
    upload: upload.uuid,
  });
  let versionId: number;
  if (existing.status === 404) {
    const { data } = await api<{ latest_unlisted_version: Version }>(
      auth,
      "POST",
      "/addons/addon/",
      { version: { upload: upload.uuid } },
    );
    versionId = data.latest_unlisted_version.id;
    console.log(`Created unlisted add-on ${guid}`);
  } else {
    versionId = existing.data.id;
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
  const output = join(
    repository,
    "target/extension",
    `quartz-firefox-${version}.xpi`,
  );
  await Deno.writeFile(output, new Uint8Array(await response.arrayBuffer()));
  console.log(`Signed extension written to ${output}`);
}

if (import.meta.main) await run(main);
