import { join } from "@std/path";
import { repository, run } from "./common.ts";

// Keep these edges explicit: deriving them from metadata would accept new violations.
export const dependencyWhitelist: Readonly<Record<string, readonly string[]>> =
  {
    "quartz-types": [],
    "quartz-i18n": ["quartz-types"],
    // Includes the existing Windows-only dependencies.
    "quartz-ui": [
      "quartz-i18n",
      "quartz-pipe",
      "quartz-protocol",
      "quartz-types",
      "quartz-schema",
    ],
    "quartz-domain": ["quartz-types"],
    "quartz-schema": ["quartz-types"],
    "quartz-protocol": ["quartz-schema"],
    "quartz-pipe": ["quartz-protocol", "quartz-schema"],
    "quartz-host": ["quartz-pipe", "quartz-protocol", "quartz-schema"],
    "quartz-mcp": ["quartz-pipe", "quartz-protocol", "quartz-schema"],
    "quartz-dev": [
      "quartz-core",
      "quartz-data",
      "quartz-domain",
      "quartz-types",
      "quartz-schema",
    ],
    // G5 keeps the storage engine independent of transport and envelope errors.
    "quartz-data": ["quartz-domain", "quartz-schema", "quartz-types"],
    "quartz-core": [
      "quartz-data",
      "quartz-domain",
      "quartz-i18n",
      "quartz-pipe",
      "quartz-protocol",
      "quartz-schema",
      "quartz-types",
    ],
    quartz: [
      "quartz-core",
      "quartz-data",
      "quartz-domain",
      "quartz-i18n",
      "quartz-pipe",
      "quartz-protocol",
      "quartz-ui",
      "quartz-schema",
      "quartz-types",
    ],
  };

export interface CargoDependency {
  name: string;
  kind: null | "build" | "dev";
  features: string[];
}

export interface CargoMetadata {
  workspace_members: string[];
  packages: {
    id: string;
    name: string;
    dependencies: CargoDependency[];
  }[];
}

export interface RustSource {
  /** Repository-relative path with forward slashes. */
  path: string;
  content: string;
}

interface RustLiteral {
  offset: number;
  value: string;
}

/** G3 caps UI shell and model files by physical lines, including comments, tests and blanks. */
export const uiFileLineCap = 1200;

export const coreFacades = [
  "capture",
  "contracts",
  "ipc",
  "logging",
  "ports",
  "presentation",
  "runtime",
  "selfreg",
  "signals",
  "test_support",
] as const;

const storageDependencies = [
  "diesel",
  "diesel_migrations",
  "rusqlite",
  "libsqlite3-sys",
];
// G5 keeps schema bodies independent of transport and codec implementations.
const schemaTransportDependencies = [
  "quartz-protocol",
  "tokio",
  "tokio-util",
  "bytes",
  "futures",
  "futures-util",
];
const platformDependencies = ["windows", "windows-core", "windows-sys"];
// G1 covers dependency kinds and source references, including the process binary.
const storageIsolatedCrates = [
  "quartz-mcp",
  "quartz",
  "quartz-core",
  "quartz-ui",
  "quartz-protocol",
  "quartz-schema",
  "quartz-domain",
  "quartz-types",
];

/** Check every dependency kind, including dependencies for other target platforms. */
export function dependencyViolations(metadata: CargoMetadata): string[] {
  const violations: string[] = [];
  for (const pkg of metadata.packages) {
    if (!metadata.workspace_members.includes(pkg.id)) continue;
    const allowed = dependencyWhitelist[pkg.name];
    if (!allowed) {
      violations.push(
        `${pkg.name}: workspace crate has no dependency whitelist`,
      );
      continue;
    }
    for (const dependency of pkg.dependencies) {
      if (
        storageDependencies.includes(dependency.name) &&
        storageIsolatedCrates.includes(pkg.name)
      ) {
        violations.push(
          `${pkg.name}: forbidden ${
            dependency.kind ?? "normal"
          } dependency on ${dependency.name} (storage dependencies belong in quartz-data)`,
        );
      }
      if (
        pkg.name === "quartz-core" &&
        platformDependencies.includes(dependency.name)
      ) {
        violations.push(
          `quartz-core: forbidden ${
            dependency.kind ?? "normal"
          } dependency on ${dependency.name} (platform calls belong in quartz)`,
        );
      }
      if (
        pkg.name === "quartz-schema" &&
        schemaTransportDependencies.includes(dependency.name)
      ) {
        violations.push(
          `quartz-schema: forbidden ${
            dependency.kind ?? "normal"
          } dependency on ${dependency.name} (G5: schema must remain transport-free)`,
        );
        continue;
      }
      // G4 keeps async query scheduling out of the synchronous storage engine.
      if (
        pkg.name === "quartz-data" && dependency.name === "tokio" &&
        dependency.kind === null
      ) {
        violations.push(
          "quartz-data: forbidden normal dependency on tokio (query scheduling belongs in quartz-core)",
        );
      }
      if (!dependency.name.startsWith("quartz")) continue;
      if (
        dependency.name === "quartz-data" &&
        dependency.features.includes("simulation") &&
        pkg.name !== "quartz-dev" && dependency.kind !== "dev"
      ) {
        violations.push(
          `${pkg.name}: simulation feature is only allowed for quartz-dev or dev dependencies`,
        );
      }
      if (dependency.name === "quartz-dev") {
        violations.push(
          `${pkg.name}: forbidden ${
            dependency.kind ?? "normal"
          } dependency on quartz-dev`,
        );
        continue;
      }
      if (dependency.kind === "dev" && dependency.name === pkg.name) {
        if (
          pkg.name === "quartz-ui" && dependency.features.includes("preview")
        ) {
          violations.push(
            "quartz-ui: self dev-dependency must not enable preview (tests must also build without preview)",
          );
        }
        continue;
      }
      if (!allowed.includes(dependency.name)) {
        violations.push(
          `${pkg.name}: forbidden ${
            dependency.kind ?? "normal"
          } dependency on ${dependency.name}`,
        );
      }
    }
  }
  return violations;
}

function blank(text: string): string {
  return text.replace(/[^\r\n]/g, " ");
}

/** Mask comments and literals while preserving offsets and source line numbers. */
function rustCode(source: string, literals: RustLiteral[] = []): string {
  const parts: string[] = [];
  let start = 0;
  for (let i = 0; i < source.length;) {
    let end = i;
    if (source.startsWith("//", i)) {
      end = source.indexOf("\n", i);
      if (end === -1) end = source.length;
    } else if (source.startsWith("/*", i)) {
      let depth = 1;
      end = i + 2;
      while (end < source.length && depth > 0) {
        if (source.startsWith("/*", end)) {
          depth++;
          end += 2;
        } else if (source.startsWith("*/", end)) {
          depth--;
          end += 2;
        } else end++;
      }
    } else {
      const raw = /^(?:br|cr|r)(#*)"/.exec(source.slice(i));
      if (raw) {
        const closing = `"${raw[1]}`;
        const at = source.indexOf(closing, i + raw[0].length);
        end = at === -1 ? source.length : at + closing.length;
        literals.push({
          offset: i,
          value: source.slice(i + raw[0].length, at === -1 ? end : at),
        });
      } else if (source[i] === '"') {
        end = i + 1;
        while (end < source.length) {
          if (source[end] === "\\") end += 2;
          else if (source[end++] === '"') break;
        }
        literals.push({ offset: i, value: source.slice(i + 1, end - 1) });
      } else if (source[i] === "'") {
        const character = /^'(?:\\(?:u\{[^}]+\}|x..|.)|[^'\\\r\n])'/
          .exec(source.slice(i));
        if (character) end = i + character[0].length;
      }
    }
    if (end > i) {
      parts.push(source.slice(start, i), blank(source.slice(i, end)));
      i = end;
      start = end;
    } else i++;
  }
  parts.push(source.slice(start));
  return parts.join("");
}

/** Remove cfg(test) items for source checks and record external test modules for P3. */
function productionCode(code: string): {
  code: string;
  modules: string[];
  excluded: { start: number; end: number }[];
} {
  const modules: string[] = [];
  const excluded: { start: number; end: number }[] = [];
  const attributes = /#\s*\[\s*cfg\s*\(\s*test\s*\)\s*\]/g;
  let match: RegExpExecArray | null;
  while ((match = attributes.exec(code)) !== null) {
    const start = match.index;
    let end = attributes.lastIndex;
    let brackets = 0;
    let parentheses = 0;
    for (; end < code.length; end++) {
      const char = code[end];
      if (char === "[") brackets++;
      if (char === "]") brackets--;
      if (char === "(") parentheses++;
      if (char === ")") parentheses--;
      if (brackets || parentheses) continue;
      if (char === ";") {
        const module = /\bmod\s+(\w+)\s*;$/.exec(
          code.slice(attributes.lastIndex, end + 1),
        );
        if (module) modules.push(module[1]);
        end++;
        break;
      }
      if (char === "{") {
        let depth = 1;
        while (++end < code.length && depth > 0) {
          if (code[end] === "{") depth++;
          if (code[end] === "}") depth--;
        }
        break;
      }
    }
    code = code.slice(0, start) + blank(code.slice(start, end)) +
      code.slice(end);
    excluded.push({ start, end });
    attributes.lastIndex = end;
  }
  return { code, modules, excluded };
}

function location(path: string, code: string, offset: number): string {
  return `${path}:${code.slice(0, offset).split("\n").length}`;
}

/** Expand a use tree into source paths, keeping the source name of aliases. */
function usePaths(
  tree: string,
  bindings?: Map<string, string[]>,
  aliases?: string[][],
): string[][] {
  const tokens = tree.match(/\w+|::|[{},*]/g) ?? [];
  let cursor = 0;
  function branch(parent: string[]): string[][] {
    const path = [...parent];
    let alias: string | undefined;
    while (cursor < tokens.length) {
      const token = tokens[cursor++];
      if (token === "{") {
        const paths: string[][] = [];
        while (cursor < tokens.length && tokens[cursor] !== "}") {
          paths.push(...branch(path));
          if (tokens[cursor] === ",") cursor++;
        }
        cursor++;
        return paths;
      }
      if (token === "," || token === "}") {
        cursor--;
        break;
      }
      if (token === "as") {
        alias = tokens[cursor++];
        aliases?.push([...path]);
        break;
      }
      if (token !== "::" && (token !== "self" || path.length === 0)) {
        path.push(token);
      }
    }
    const binding = alias ?? path.at(-1);
    if (binding && binding !== "*" && binding !== "_") {
      bindings?.set(binding, path);
    }
    return [path];
  }
  return branch([]);
}

/** G2: crate roots export contract types rather than foreign modules or globs. */
function moduleRemappingViolations(path: string, code: string): string[] {
  if (!/^crates\/[^/]+\/src\/(?:lib|main)\.rs$/.test(path)) return [];
  const violations: string[] = [];
  const declarations = /\bpub(?:\s*\([^)]*\))?\s+use\s+([^;]+);/g;
  let depth = 0;
  let offset = 0;
  for (const match of code.matchAll(declarations)) {
    for (; offset < match.index; offset++) {
      if (code[offset] === "{") depth++;
      if (code[offset] === "}") depth--;
    }
    if (depth !== 0) continue;
    if (
      usePaths(match[1]).some((parts) =>
        /^quartz_\w+$/.test(parts[0] ?? "") &&
        /^(?:[a-z_]\w*|\*)$/.test(parts.at(-1) ?? "")
      )
    ) {
      violations.push(
        `${
          location(path, code, match.index)
        }: crate roots must not re-export foreign modules (G2)`,
      );
    }
  }
  return violations;
}

function coreFacadeViolations(path: string, code: string): string[] {
  const crate = /^crates\/([^/]+)\//.exec(path)?.[1];
  if (!crate || crate === "quartz-core") return [];
  const offsets = new Set<number>();
  const aliasOffsets = new Set<number>();
  const imports = [...code.matchAll(/\buse\s+([^;]+);/g)].map((match) => {
    const aliases: string[][] = [];
    const paths = usePaths(match[1], undefined, aliases);
    if (
      aliases.some((parts) => parts.length === 1 && parts[0] === "quartz_core")
    ) {
      aliasOffsets.add(match.index);
    }
    if (paths.some(forbidden)) offsets.add(match.index);
    return { offset: match.index, end: match.index + match[0].length };
  });
  for (
    const match of code.matchAll(/\bextern\s+crate\s+quartz_core\s+as\s+\w+/g)
  ) {
    aliasOffsets.add(match.index);
  }
  function forbidden(parts: string[]): boolean {
    return parts[0] === "quartz_core" && parts.length > 1 &&
      !coreFacades.some((facade) => facade === parts[1]);
  }
  for (const match of code.matchAll(/\bquartz_core(?:\s*::\s*\w+)+/g)) {
    if (
      imports.some((entry) =>
        entry.offset <= match.index && match.index < entry.end
      )
    ) continue;
    if (forbidden(match[0].split(/\s*::\s*/))) offsets.add(match.index);
  }
  return [...new Set([...offsets, ...aliasOffsets])].sort((a, b) => a - b).map((
    offset,
  ) =>
    aliasOffsets.has(offset)
      ? `${
        location(path, code, offset)
      }: quartz_core crate aliases are forbidden (G11)`
      : `${
        location(path, code, offset)
      }: quartz_core paths must start with a public facade (G11; allowed: ${
        coreFacades.join(", ")
      })`
  );
}

/** Modules that permit preview-only switches, including their child files. */
const uiPreviewModules = [
  "app/preview",
  "app/shell/preview",
  "app/system_theme/preview",
  "app/widgets/preview",
  "format/preview",
  "app/shell/pages/categories/preview",
  "app/shell/pages/rules/preview",
  "app/shell/pages/selfreg/preview",
  "app/shell/pages/settings/preview",
  "app/shell/pages/settings/view/selfreg/preview",
  "app/shell/pages/today/preview",
  "app/shell/pages/week/preview",
  "model/preview",
  "model/day/preview",
  "model/day/live/preview",
  "model/rule_editor/preview",
  "model/settings/preview",
  "model/week/preview",
];

function isUiPreviewModule(path: string): boolean {
  const prefix = "crates/quartz-ui/src/";
  if (!path.startsWith(prefix)) return false;
  const relative = path.slice(prefix.length);
  return uiPreviewModules.some((module) =>
    relative === `${module}.rs` || relative.startsWith(`${module}/`)
  );
}

function persistenceLayerViolations(path: string, code: string): string[] {
  if (!path.startsWith("crates/quartz-core/src/persistence/")) return [];
  const references = /\bcrate\s*::\s*core\s*::\s*app\b/g;
  const offsets = [...code.matchAll(references)].map((match) => match.index);
  for (const match of code.matchAll(/\buse\s+([^;]+);/g)) {
    if (match[0].match(references)) continue;
    if (
      usePaths(match[1]).some((parts) =>
        parts[0] === "crate" && parts[1] === "core" && parts[2] === "app"
      )
    ) offsets.push(match.index);
  }
  return offsets.map((offset) =>
    `${
      location(path, code, offset)
    }: persistence production code must not reference crate::core::app (G6; application coordination belongs in core::app::database)`
  );
}

function modelLinkViolations(path: string, code: string): string[] {
  if (!/^crates\/quartz-ui\/src\/model(?:\.rs$|\/)/.test(path)) return [];
  const references = /\b(?:crate\s*::\s*|(?:super\s*::\s*)+)link\b/g;
  const offsets = new Set(
    [...code.matchAll(references)].map((match) => match.index),
  );
  const aliasOffsets = new Set<number>();
  for (const match of code.matchAll(/\buse\s+([^;]+);/g)) {
    const aliases: string[][] = [];
    const paths = usePaths(match[1], undefined, aliases);
    if (
      aliases.some((parts) =>
        (parts.length === 1 && ["crate", "self"].includes(parts[0])) ||
        (parts.length > 0 && parts.every((part) => part === "super"))
      )
    ) aliasOffsets.add(match.index);
    if (match[0].match(references)) continue;
    if (
      paths.some((parts) => {
        let index = parts[0] === "crate" ? 1 : 0;
        while (parts[index] === "super") index++;
        return index > 0 && parts[index] === "link";
      })
    ) offsets.add(match.index);
  }
  return [...new Set([...offsets, ...aliasOffsets])].sort((a, b) => a - b).map((
    offset,
  ) =>
    aliasOffsets.has(offset)
      ? `${
        location(path, code, offset)
      }: UI models must not alias crate, super or self roots (G10)`
      : `${
        location(path, code, offset)
      }: UI models must not reference link (G10; use shared request values)`
  );
}

function platformStorageViolations(path: string, code: string): string[] {
  if (!path.startsWith("crates/quartz/src/platform/")) return [];
  if (/(?:^|\/)test_support(?:\/|\.rs$)/.test(path)) return [];
  const references = /\bquartz_data\s*::\s*store\b/g;
  const offsets = [...code.matchAll(references)].map((match) => match.index);
  const bindings = new Map<string, string[]>();
  const imports = [...code.matchAll(/\buse\s+([^;]+);/g)].map((match) => ({
    offset: match.index,
    end: match.index + match[0].length,
    paths: usePaths(match[1], bindings),
  }));
  function isStorage(parts: string[]): boolean {
    const visited = new Set<string>();
    while (parts[0] !== "quartz_data" && bindings.has(parts[0])) {
      if (visited.has(parts[0])) return false;
      visited.add(parts[0]);
      parts = [...bindings.get(parts[0])!, ...parts.slice(1)];
    }
    return parts[0] === "quartz_data" && parts[1] === "store";
  }
  for (const entry of imports) {
    if (code.slice(entry.offset, entry.end).match(references)) continue;
    if (entry.paths.some(isStorage)) offsets.push(entry.offset);
  }
  const paths = new RegExp(
    `\\b(?:${
      ["quartz_data", ...bindings.keys()].join("|")
    })(?:\\s*::\\s*\\w+)+`,
    "g",
  );
  for (const match of code.matchAll(paths)) {
    if (match[0].match(references)) continue;
    if (
      imports.some((entry) =>
        entry.offset <= match.index && match.index < entry.end
      )
    ) continue;
    if (isStorage(match[0].split(/\s*::\s*/))) offsets.push(match.index);
  }
  return [...new Set(offsets)].sort((a, b) => a - b).map((offset) =>
    `${
      location(path, code, offset)
    }: platform production code must not reference quartz_data::store (G8; use contract types)`
  );
}

function storeWriteInputViolations(path: string, code: string): string[] {
  const prefix = "crates/quartz-data/src/store/";
  if (!path.startsWith(prefix)) return [];
  const relative = path.slice(prefix.length);
  if (
    !/^(?:settings(?:\.rs|\/)|annotations(?:\.rs|\/)|data\/delete_range\/)/
      .test(relative)
  ) return [];
  const inputs = new Set([
    "SettingsSetRequest",
    "ResidentUpdate",
    "PrewarmUpdate",
    "SelfregUpdate",
    "HotkeyBindingsUpdate",
    "AnnotationsCreateRequest",
    "AnnotationsUpdateRequest",
    "AnnotationsDeleteRequest",
    "CreateAnnotation",
    "UpdateAnnotation",
    "DataDeleteSubject",
    "ANNOTATION_MAX_LABEL_SCALARS",
    "ANNOTATION_MAX_NOTE_SCALARS",
    "ParseUuidError",
  ]);
  const aliases = new Set(["quartz_schema"]);
  const offsets: number[] = [];
  const importedTypes = new Set<string>();
  for (const match of code.matchAll(/\buse\s+([^;]+);/g)) {
    const paths = usePaths(match[1]);
    if (!paths.some((parts) => parts[0] === "quartz_schema")) continue;
    for (const parts of paths) {
      if (parts[0] !== "quartz_schema") continue;
      const name = parts.at(-1) ?? "";
      if (/^[A-Z]/.test(name)) importedTypes.add(name);
      if (name === "*") offsets.push(match.index);
    }
    for (const alias of match[1].matchAll(/\bas\s+(\w+)/g)) {
      aliases.add(alias[1]);
      if (/^[A-Z]/.test(alias[1])) importedTypes.add(alias[1]);
    }
    if (
      paths.some((parts) =>
        parts[0] === "quartz_schema" && inputs.has(parts.at(-1) ?? "")
      )
    ) offsets.push(match.index);
  }
  const schemaPath = `(?:${
    [...aliases].join("|")
  })\\s*::\\s*(?:[a-z_][a-z0-9_]*\\s*::\\s*)*`;
  const references = new RegExp(
    `\\b${schemaPath}(?:${[...inputs].join("|")})\\b`,
    "g",
  );
  for (const match of code.matchAll(references)) offsets.push(match.index);
  if (
    relative.endsWith("/commands.rs") ||
    relative.startsWith("data/delete_range/")
  ) {
    for (const match of code.matchAll(/\bquartz_schema\b/g)) {
      offsets.push(match.index);
    }
  }
  const schemaParameter = new RegExp(`\\b${schemaPath}[A-Z]\\w*`);
  const importedParameter = importedTypes.size
    ? new RegExp(`(?<![\\w:])(?:${[...importedTypes].join("|")})\\b`)
    : null;
  for (const match of code.matchAll(/\bfn\s+(\w+)[^({]*\(/g)) {
    if (relative === "settings.rs" && match[1] === "settings_response") {
      continue;
    }
    const start = match.index + match[0].length;
    let end = start;
    let depth = 1;
    for (; end < code.length && depth > 0; end++) {
      if (code[end] === "(") depth++;
      if (code[end] === ")") depth--;
    }
    if (depth !== 0) continue;
    const parameters = code.slice(start, end - 1);
    if (
      schemaParameter.test(parameters) || importedParameter?.test(parameters)
    ) {
      offsets.push(match.index);
    }
  }
  const conversionInput = new RegExp(
    `\\bimpl\\s+From\\s*<\\s*&?\\s*${schemaPath}`,
    "g",
  );
  for (const match of code.matchAll(conversionInput)) offsets.push(match.index);
  return [...new Set(offsets)].sort((a, b) => a - b).map((offset) =>
    `${
      location(path, code, offset)
    }: store write inputs must use storage commands or shared values (G9)`
  );
}

function dataOperationLiteralViolations(
  path: string,
  code: string,
  literals: readonly RustLiteral[],
  operations: ReadonlySet<string>,
): string[] {
  if (!path.startsWith("crates/quartz-data/src/")) return [];
  return literals.filter((literal) => operations.has(literal.value)).map((
    literal,
  ) =>
    `${
      location(path, code, literal.offset)
    }: quartz-data production code contains IPC operation literal "${literal.value}" (G7; operation names belong in quartz-protocol)`
  );
}

/** Check source boundaries, GPUI-free models, preview isolation, P3, facades (G2) and shell/model size (G3). */
export function sourceViolations(sources: readonly RustSource[]): string[] {
  const violations: string[] = [];
  const corePrefix = "crates/quartz-core/src/core/";
  const production = new Map<
    string,
    { code: string; literals: RustLiteral[] }
  >();
  const testModules: string[] = [];
  const operationSource = sources.find((source) =>
    source.path === "crates/quartz-protocol/src/op.rs"
  );
  const operations = new Set(
    [...(operationSource?.content ?? "").matchAll(
      /^\s*\w+\s*=>\s*\(\s*"([^"]+)"/gm,
    )].map((match) => match[1]),
  );
  for (const source of sources) {
    const crate = /^crates\/([^/]+)\/(?:src|tests)\/.*\.rs$/.exec(source.path)
      ?.[1];
    if (!crate) continue;
    if (!source.path.includes("/src/")) {
      violations.push(
        ...coreFacadeViolations(source.path, rustCode(source.content)),
      );
      continue;
    }
    if (
      source.path.startsWith("crates/quartz-ui/src/app/shell/") ||
      source.path.startsWith("crates/quartz-ui/src/model/")
    ) {
      const lines = source.content.length === 0
        ? 0
        : source.content.split("\n").length -
          Number(source.content.endsWith("\n"));
      if (lines > uiFileLineCap) {
        violations.push(
          `${source.path}: ${lines} lines exceed UI shell/model file cap ${uiFileLineCap} (G3; split by owned sub-state or sub-view)`,
        );
      }
    }
    const literals: RustLiteral[] = [];
    const code = rustCode(source.content, literals);
    violations.push(...moduleRemappingViolations(source.path, code));
    violations.push(...coreFacadeViolations(source.path, code));
    violations.push(...modelLinkViolations(source.path, code));
    if (crate === "quartz-ui" && !isUiPreviewModule(source.path)) {
      const production = productionCode(code).code;
      for (
        const match of production.matchAll(
          /\b(?:is_preview|is_focus_preview|is_policy_preview|preview_conflict|preview_item_failed)\b/g,
        )
      ) {
        violations.push(
          `${location(source.path, production, match.index)}: ${
            match[0]
          } belongs in preview modules; inject model fixtures instead`,
        );
      }
    }
    const forbidden: { pattern: RegExp; reason: string }[] = [];
    if (source.path.startsWith("crates/quartz-ui/src/model/")) {
      forbidden.push({
        pattern: /\b(?:gpui|gpui_kit)\b/g,
        reason: "UI models must remain GPUI-free",
      });
    }
    if (storageIsolatedCrates.includes(crate)) {
      forbidden.push({
        pattern: /\b(?:diesel|diesel_migrations|rusqlite|libsqlite3_sys)\b/g,
        reason: "storage dependencies belong in quartz-data",
      });
    }
    if (crate === "quartz-schema") {
      forbidden.push({
        pattern: /\b(?:tokio|tokio_util|bytes|futures|futures_util)\s*::/g,
        reason: "schema must remain transport-free (G5)",
      });
    }
    if (crate === "quartz-core") {
      forbidden.push({
        pattern: /\b(?:windows|windows_core|windows_sys)\s*::/g,
        reason: "platform calls belong in quartz",
      });
    }
    for (const { pattern, reason } of forbidden) {
      for (const match of code.matchAll(pattern)) {
        violations.push(
          `${location(source.path, code, match.index)}: ${reason}`,
        );
      }
    }
    for (const match of code.matchAll(/\bquartz_[a-zA-Z0-9_]+\b/g)) {
      const dependency = match[0].replaceAll("_", "-");
      if (
        (crate === "quartz-mcp" && dependency === crate) ||
        !Object.hasOwn(dependencyWhitelist, dependency)
      ) continue;
      if (!dependencyWhitelist[crate]?.includes(dependency)) {
        violations.push(
          `${
            location(source.path, code, match.index)
          }: ${crate} references forbidden crate ${dependency}`,
        );
      }
    }
    const result = productionCode(code);
    production.set(source.path, {
      code: result.code,
      literals: literals.filter((literal) =>
        !result.excluded.some(({ start, end }) =>
          literal.offset >= start && literal.offset < end
        )
      ),
    });
    const directory = /\/(?:mod|lib|main)\.rs$/.test(source.path)
      ? source.path.slice(0, source.path.lastIndexOf("/"))
      : source.path.slice(0, -3);
    for (const module of result.modules) {
      testModules.push(`${directory}/${module}`);
    }
  }
  for (const [path, { code, literals }] of production) {
    if (/(?:^|\/)tests(?:\/|\.rs$)|_test\.rs$|_tests\.rs$/.test(path)) continue;
    if (
      testModules.some((module) =>
        path === `${module}.rs` || path.startsWith(`${module}/`)
      )
    ) continue;
    violations.push(
      ...persistenceLayerViolations(path, code),
      ...platformStorageViolations(path, code),
      ...storeWriteInputViolations(path, code),
      ...dataOperationLiteralViolations(path, code, literals, operations),
    );
    if (!path.startsWith(corePrefix)) continue;
    for (const match of code.matchAll(/\bcrate\s*::\s*ipc\b/g)) {
      violations.push(
        `${
          location(path, code, match.index)
        }: core production code references crate::ipc (P3)`,
      );
    }
  }
  return violations;
}

export async function readRustSources(root: string): Promise<RustSource[]> {
  const sources: RustSource[] = [];
  async function visit(path: string): Promise<void> {
    for await (const entry of Deno.readDir(join(root, path))) {
      const child = `${path}/${entry.name}`;
      if (entry.isDirectory) await visit(child);
      else if (entry.isFile && entry.name.endsWith(".rs")) {
        sources.push({
          path: child,
          content: await Deno.readTextFile(join(root, child)),
        });
      }
    }
  }
  for await (const entry of Deno.readDir(join(root, "crates"))) {
    if (entry.isDirectory) {
      await visit(`crates/${entry.name}/src`);
      try {
        await visit(`crates/${entry.name}/tests`);
      } catch (error) {
        if (!(error instanceof Deno.errors.NotFound)) throw error;
      }
    }
  }
  return sources.sort((a, b) => a.path.localeCompare(b.path));
}

async function main(): Promise<void> {
  const output = await new Deno.Command("cargo", {
    args: ["metadata", "--format-version", "1", "--no-deps", "--locked"],
    cwd: repository,
  }).output();
  if (!output.success) {
    throw new Error(
      `cargo metadata failed (exit ${output.code}):\n${
        new TextDecoder().decode(output.stderr)
      }`,
    );
  }
  const metadata: CargoMetadata = JSON.parse(
    new TextDecoder().decode(output.stdout),
  );
  const violations = [
    ...dependencyViolations(metadata),
    ...sourceViolations(await readRustSources(repository)),
  ];
  if (violations.length) {
    throw new Error(
      `Architecture violations (${violations.length}):\n${
        violations.map((violation) => `- ${violation}`).join("\n")
      }`,
    );
  }
  console.log(
    "Architecture checks passed (dependencies, source references, UI preview isolation, P3, G1–G11: persistence layering, data IPC operation literals, platform storage isolation, store write inputs and UI model transport isolation and G11 core facades).",
  );
}

if (import.meta.main) await run(main);
