import { join } from "@std/path";
import { unzipSync } from "fflate";
import { packageBinaries } from "./package.ts";

const encoder = new TextEncoder();
const decoder = new TextDecoder();
const files = {
  "quartz.exe": encoder.encode("core"),
  "quartz-host.exe": encoder.encode("browser host"),
  "quartz-mcp.exe": encoder.encode("MCP server"),
};

function equal(actual: unknown, expected: unknown): void {
  if (JSON.stringify(actual) !== JSON.stringify(expected)) {
    throw new Error(`${JSON.stringify(actual)} != ${JSON.stringify(expected)}`);
  }
}

async function checksum(bytes: Uint8Array<ArrayBuffer>): Promise<string> {
  const digest = await crypto.subtle.digest("SHA-256", bytes);
  return Array.from(
    new Uint8Array(digest),
    (byte) => byte.toString(16).padStart(2, "0"),
  ).join("");
}

async function fixture(
  action: (source: string, output: string) => Promise<void>,
): Promise<void> {
  const directory = await Deno.makeTempDir({ prefix: "quartz-package-" });
  try {
    const source = join(directory, "source");
    await Deno.mkdir(source);
    for (const [name, bytes] of Object.entries(files)) {
      await Deno.writeFile(join(source, name), bytes);
    }
    await action(source, join(directory, "output"));
  } finally {
    await Deno.remove(directory, { recursive: true });
  }
}

async function verifyEntries(
  entries: Record<string, Uint8Array>,
): Promise<void> {
  equal(
    Object.keys(entries).sort(),
    [...Object.keys(files), "SHA256SUMS"].sort(),
  );
  const sums: string[] = [];
  for (const [name, bytes] of Object.entries(files)) {
    equal(Array.from(entries[name]), Array.from(bytes));
    sums.push(`${await checksum(bytes)}  ${name}\n`);
  }
  equal(decoder.decode(entries.SHA256SUMS), sums.join(""));
}

Deno.test("collect includes all three executables and their SHA-256 checksums", async () => {
  await fixture(async (source, output) => {
    equal(await packageBinaries(source, output, "collect", "0.1.0"), undefined);
    const entries: Record<string, Uint8Array> = {};
    for await (const entry of Deno.readDir(output)) {
      entries[entry.name] = await Deno.readFile(join(output, entry.name));
    }
    await verifyEntries(entries);
  });
});

Deno.test("release archive includes all three executables and valid checksums", async () => {
  await fixture(async (source, output) => {
    const result = await packageBinaries(source, output, "release", "0.1.0");
    if (!result) throw new Error("release paths missing");
    const name = "quartz-0.1.0-x86_64-pc-windows-msvc.zip";
    equal(result.archive, join(output, name));
    equal(result.checksum, `${result.archive}.sha256`);
    const archive = await Deno.readFile(result.archive);
    await verifyEntries(unzipSync(archive));
    equal(
      await Deno.readTextFile(result.checksum),
      `${await checksum(archive)}  ${name}\n`,
    );
  });
});

Deno.test("missing MCP executable fails before writing any package output", async () => {
  await fixture(async (source, output) => {
    await Deno.remove(join(source, "quartz-mcp.exe"));
    for (const mode of ["collect", "release"] as const) {
      let rejected = false;
      try {
        await packageBinaries(source, output, mode, "0.1.0");
      } catch (error) {
        if (!(error instanceof Deno.errors.NotFound)) throw error;
        rejected = true;
      }
      equal(rejected, true);
      try {
        await Deno.stat(output);
      } catch (error) {
        if (error instanceof Deno.errors.NotFound) continue;
        throw error;
      }
      throw new Error("missing input left partial output");
    }
  });
});
