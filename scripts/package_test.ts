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
const skills = {
  "skills/demo/SKILL.md": encoder.encode("---\nname: demo\n---\n"),
  "skills/demo/references/method.md": encoder.encode("method"),
};
const packaged = { ...files, ...skills };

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
  action: (source: string, output: string, skills: string) => Promise<void>,
): Promise<void> {
  const directory = await Deno.makeTempDir({ prefix: "quartz-package-" });
  try {
    const source = join(directory, "source");
    await Deno.mkdir(source);
    for (const [name, bytes] of Object.entries(files)) {
      await Deno.writeFile(join(source, name), bytes);
    }
    for (const [name, bytes] of Object.entries(skills)) {
      const path = join(directory, ...name.split("/"));
      await Deno.mkdir(join(path, ".."), { recursive: true });
      await Deno.writeFile(path, bytes);
    }
    await action(source, join(directory, "output"), join(directory, "skills"));
  } finally {
    await Deno.remove(directory, { recursive: true });
  }
}

async function verifyEntries(
  entries: Record<string, Uint8Array>,
): Promise<void> {
  equal(
    Object.keys(entries).sort(),
    [...Object.keys(packaged), "SHA256SUMS"].sort(),
  );
  const sums: string[] = [];
  for (const [name, bytes] of Object.entries(packaged)) {
    equal(Array.from(entries[name]), Array.from(bytes));
    sums.push(`${await checksum(bytes)}  ${name}\n`);
  }
  equal(decoder.decode(entries.SHA256SUMS), sums.join(""));
}

async function readTree(
  directory: string,
  prefix = "",
): Promise<Record<string, Uint8Array>> {
  const entries: Record<string, Uint8Array> = {};
  for await (const entry of Deno.readDir(directory)) {
    const path = join(directory, entry.name);
    const name = prefix + entry.name;
    if (entry.isDirectory) {
      Object.assign(entries, await readTree(path, `${name}/`));
    } else {
      entries[name] = await Deno.readFile(path);
    }
  }
  return entries;
}

Deno.test("collect includes executables, skills and their SHA-256 checksums", async () => {
  await fixture(async (source, output, skillRoot) => {
    equal(
      await packageBinaries(source, output, "collect", "0.1.0", skillRoot),
      undefined,
    );
    await verifyEntries(await readTree(output));
  });
});

Deno.test("release archive includes executables, skills and valid checksums", async () => {
  await fixture(async (source, output, skillRoot) => {
    const result = await packageBinaries(
      source,
      output,
      "release",
      "0.1.0",
      skillRoot,
    );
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

async function rejectsWithoutOutput(
  source: string,
  output: string,
  skillRoot: string,
): Promise<void> {
  for (const mode of ["collect", "release"] as const) {
    let rejected = false;
    try {
      await packageBinaries(source, output, mode, "0.1.0", skillRoot);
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
}

Deno.test("missing skill directory fails before writing any package output", async () => {
  await fixture(async (source, output, skillRoot) => {
    await Deno.remove(skillRoot, { recursive: true });
    await rejectsWithoutOutput(source, output, skillRoot);
  });
});

Deno.test("missing MCP executable fails before writing any package output", async () => {
  await fixture(async (source, output, skillRoot) => {
    await Deno.remove(join(source, "quartz-mcp.exe"));
    await rejectsWithoutOutput(source, output, skillRoot);
  });
});
