import { parseArgs } from "@std/cli/parse-args";
import { join, resolve } from "@std/path";
import { zipSync } from "fflate";
import { githubOutput, repository, run, workspaceVersion } from "./common.ts";

const binaries = ["quartz.exe", "quartz-host.exe", "quartz-mcp.exe"];
const skillsSource = join(repository, "docs/mcp/skills");

/** Reads every Agent Skill file below `root`, keyed by its archive path under `skills/`. */
async function skillFiles(
  root: string,
): Promise<Array<[string, Uint8Array<ArrayBuffer>]>> {
  const files: Array<[string, Uint8Array<ArrayBuffer>]> = [];
  const visit = async (directory: string, prefix: string): Promise<void> => {
    for await (const entry of Deno.readDir(directory)) {
      const path = join(directory, entry.name);
      const name = `${prefix}/${entry.name}`;
      if (entry.isDirectory) await visit(path, name);
      else if (entry.isFile) files.push([name, await Deno.readFile(path)]);
    }
  };
  await visit(root, "skills");
  if (files.length === 0) throw new Error(`No skill files found in ${root}`);
  return files.sort(([left], [right]) =>
    left < right ? -1 : left > right ? 1 : 0
  );
}

async function hash(bytes: Uint8Array<ArrayBuffer>): Promise<string> {
  const digest = new Uint8Array(await crypto.subtle.digest("SHA-256", bytes));
  return Array.from(digest, (byte) => byte.toString(16).padStart(2, "0")).join(
    "",
  );
}

async function main(): Promise<void> {
  const options = parseArgs(Deno.args, {
    string: ["source", "output", "version"],
    default: { source: join(repository, "target/release") },
    unknown: (argument) => {
      if (!argument.startsWith("-")) return true;
      throw new Error(`Unknown argument: ${argument}`);
    },
  });
  const [mode] = options._;
  if (
    (mode !== "collect" && mode !== "release") || options._.length !== 1 ||
    !options.output
  ) {
    throw new Error(
      "Usage: deno task package <collect|release> --output <directory> [--source <directory>] [--version <version>]",
    );
  }
  const source = resolve(options.source);
  const output = resolve(options.output);
  if (source === output) {
    throw new Error("Source and output directories must differ");
  }
  const version = options.version ?? await workspaceVersion();
  if (!/^\d+\.\d+\.\d+(?:-[\w.-]+)?(?:\+[\w.-]+)?$/.test(version)) {
    throw new Error(`Invalid package version: ${version}`);
  }
  const result = await packageBinaries(source, output, mode, version);
  if (result) await githubOutput(result);
}

export async function packageBinaries(
  source: string,
  output: string,
  mode: "collect" | "release",
  version: string,
  skills: string = skillsSource,
): Promise<{ archive: string; checksum: string } | undefined> {
  const entries: Record<string, Uint8Array<ArrayBuffer>> = {};
  const sums: string[] = [];
  const inputs: Array<[string, Uint8Array<ArrayBuffer>]> = [];
  for (const binary of binaries) {
    inputs.push([binary, await Deno.readFile(join(source, binary))]);
  }
  inputs.push(...await skillFiles(skills));
  for (const [name, bytes] of inputs) {
    entries[name] = bytes;
    sums.push(`${await hash(bytes)}  ${name}\n`);
  }
  entries.SHA256SUMS = new TextEncoder().encode(sums.join(""));
  await Deno.mkdir(output, { recursive: true });
  for (const [name, bytes] of Object.entries(entries)) {
    const path = join(output, ...name.split("/"));
    await Deno.mkdir(join(path, ".."), { recursive: true });
    await Deno.writeFile(path, bytes);
  }
  if (mode === "collect") {
    console.log(
      `Collected release binaries, skills and SHA256SUMS in ${output}`,
    );
    return;
  }
  const name = `quartz-${version}-x86_64-pc-windows-msvc.zip`;
  const archive = join(output, name);
  const checksum = `${archive}.sha256`;
  const zip = zipSync(entries, { level: 9 });
  await Deno.writeFile(archive, zip);
  await Deno.writeTextFile(checksum, `${await hash(zip)}  ${name}\n`);
  console.log(`Packaged ${archive}`);
  return { archive, checksum };
}

if (import.meta.main) await run(main);
