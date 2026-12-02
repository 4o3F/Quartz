import { join } from "@std/path";
import { repository, run } from "./common.ts";

const targets = ["chromium", "firefox"] as const;

async function sourceFiles(sourceDir: string): Promise<string[]> {
  const files: string[] = [];
  for await (const entry of Deno.readDir(sourceDir)) {
    if (
      entry.isFile &&
      entry.name.endsWith(".js") &&
      !entry.name.endsWith("_test.js")
    ) {
      files.push(entry.name);
    }
  }
  files.sort();
  if (files.length === 0) {
    throw new Error(`No extension source files found in ${sourceDir}`);
  }
  return files;
}

/** Lists the toolbar and add-on manager icons that the manifests reference. */
async function iconFiles(iconDir: string): Promise<string[]> {
  const files: string[] = [];
  for await (const entry of Deno.readDir(iconDir)) {
    if (entry.isFile && entry.name.endsWith(".png")) {
      files.push(entry.name);
    }
  }
  files.sort();
  if (files.length === 0) {
    throw new Error(`No extension icons found in ${iconDir}`);
  }
  return files;
}

async function assembleTarget(
  extensionRoot: string,
  outputRoot: string,
  files: readonly string[],
  icons: readonly string[],
  target: (typeof targets)[number],
): Promise<string> {
  const targetDir = join(outputRoot, target);
  const targetSrcDir = join(targetDir, "src");
  try {
    await Deno.remove(targetDir, { recursive: true });
  } catch (error) {
    if (!(error instanceof Deno.errors.NotFound)) {
      throw error;
    }
  }
  await Deno.mkdir(targetSrcDir, { recursive: true });
  await Deno.copyFile(
    join(extensionRoot, `manifest.${target}.json`),
    join(targetDir, "manifest.json"),
  );
  for (const file of files) {
    await Deno.copyFile(
      join(extensionRoot, "src", file),
      join(targetSrcDir, file),
    );
  }
  const targetIconDir = join(targetDir, "icons");
  await Deno.mkdir(targetIconDir);
  for (const icon of icons) {
    await Deno.copyFile(
      join(extensionRoot, "icons", icon),
      join(targetIconDir, icon),
    );
  }
  return targetDir;
}

/** Assembles one unpacked extension directory per browser under `target/extension`. */
export async function packageExtensions(): Promise<
  Record<(typeof targets)[number], string>
> {
  const extensionRoot = join(repository, "extension");
  const outputRoot = join(repository, "target/extension");
  const files = await sourceFiles(join(extensionRoot, "src"));
  const icons = await iconFiles(join(extensionRoot, "icons"));
  const dirs = {} as Record<(typeof targets)[number], string>;
  for (const target of targets) {
    dirs[target] = await assembleTarget(
      extensionRoot,
      outputRoot,
      files,
      icons,
      target,
    );
  }
  return dirs;
}

async function main(): Promise<void> {
  for (const [target, dir] of Object.entries(await packageExtensions())) {
    console.log(`Packaged ${target} extension in ${dir}`);
  }
}

if (import.meta.main) await run(main);
