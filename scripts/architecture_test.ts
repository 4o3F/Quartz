import {
  type CargoDependency,
  type CargoMetadata,
  coreFacades,
  dependencyViolations,
  dependencyWhitelist,
  readRustSources,
  sourceViolations,
  uiFileLineCap,
} from "./architecture.ts";
import { repository } from "./common.ts";

function equal(actual: unknown, expected: unknown): void {
  if (JSON.stringify(actual) !== JSON.stringify(expected)) {
    throw new Error(`${JSON.stringify(actual)} != ${JSON.stringify(expected)}`);
  }
}

Deno.test("G11 accepts facade and item aliases in production and tests", () => {
  for (const crate of ["quartz", "quartz-dev"]) {
    for (const file of ["src/main.rs", "src/tests/mod.rs", "tests/facade.rs"]) {
      for (const facade of coreFacades) {
        equal(
          sourceViolations([{
            path: `crates/${crate}/${file}`,
            content: `use quartz_core::{${facade}::{self as api, Contract}};
use quartz_core::${facade}::Contract as Alias;
fn run() { quartz_core::${facade}::start(); api::start(); }`,
          }]),
          [],
        );
      }
    }
  }
});

Deno.test("G11 rejects internal trees, root items, unknown facades and globs", () => {
  for (const crate of ["quartz", "quartz-dev"]) {
    for (const file of ["src/main.rs", "src/tests/mod.rs", "tests/facade.rs"]) {
      for (
        const reference of [
          "use quartz_core::core::app::CoreRuntime;",
          "use quartz_core::{persistence::query_dispatch::QueryPort};",
          "use {quartz_core::{selfreg_external::crypto::SecretKey}};",
          "use ::quartz_core::unknown::Contract as Public;",
          "use quartz_core::ProcessId;",
          "use quartz_core::*;",
          "fn run() { quartz_core :: core :: app :: start(); }",
          "#[cfg(test)] mod tests { use quartz_core::core::app::Workers; }",
        ]
      ) {
        const path = `crates/${crate}/${file}`;
        equal(sourceViolations([{ path, content: reference }]), [
          `${path}:1: quartz_core paths must start with a public facade (G11; allowed: ${
            coreFacades.join(", ")
          })`,
        ]);
      }
    }
  }
});

Deno.test("G11 rejects root aliases in every workspace crate and test directory", () => {
  for (
    const crate of Object.keys(dependencyWhitelist).filter((name) =>
      name !== "quartz-core"
    )
  ) {
    for (const file of ["src/lib.rs", "src/tests.rs", "tests/facade.rs"]) {
      const path = `crates/${crate}/${file}`;
      for (
        const content of [
          "use quartz_core as engine;",
          "extern crate quartz_core as engine;",
          "use quartz_core::{self as engine};",
          "use {quartz_core::{self as engine, ports::Services}};",
          "use quartz_core as _;",
          "mod nested { use quartz_core as ports; }",
          "use quartz_core::{self as engine}; fn run() { engine::core::start(); }",
        ]
      ) {
        const violations = sourceViolations([{ path, content }]).filter((
          violation,
        ) => violation.includes("G11"));
        equal(violations, [
          `${path}:1: quartz_core crate aliases are forbidden (G11)`,
        ]);
      }
      const violations = sourceViolations([{
        path,
        content: "use quartz_core::core::app::CoreRuntime;",
      }])
        .filter((violation) => violation.includes("G11"));
      equal(violations.length, 1);
    }
  }
});

Deno.test("G11 does not resolve unrelated local bindings as crate aliases", () => {
  equal(
    sourceViolations([{
      path: "crates/quartz/src/main.rs",
      content: `use quartz_core::ports as api;
fn run() { use local::ports as quartz_core; api::start(); }
fn other() { use local::engine; engine::core::start(); }`,
    }]),
    [],
  );
});

Deno.test("G11 ignores comments and literals and leaves core implementation paths alone", () => {
  equal(
    sourceViolations([{
      path: "crates/quartz-dev/src/main.rs",
      content: `// use quartz_core::core::app::CoreRuntime;
/* quartz_core::persistence::start(); */
const PATH: &str = r#"quartz_core::selfreg_external::Registry"#;
const OTHER: &str = "quartz_core::core::app";`,
    }, {
      path: "crates/quartz-core/src/tests/mod.rs",
      content: "use crate::core::app::CoreRuntime;",
    }]),
    [],
  );
});

Deno.test("G3 accepts the cap and rejects oversized nested shell and model files", () => {
  for (
    const path of [
      "crates/quartz-ui/src/app/shell/pages/today/timeline.rs",
      "crates/quartz-ui/src/model/annotation_editor/local_time.rs",
    ]
  ) {
    for (const ending of ["", "\n", "\r\n"]) {
      equal(
        sourceViolations([{
          path,
          content: Array(uiFileLineCap).fill("// view").join("\n") + ending,
        }]),
        [],
      );
      equal(
        sourceViolations([{
          path,
          content: Array(uiFileLineCap + 1).fill("// view").join("\n") +
            ending,
        }]),
        [
          `${path}: ${
            uiFileLineCap + 1
          } lines exceed UI shell/model file cap ${uiFileLineCap} (G3; split by owned sub-state or sub-view)`,
        ],
      );
    }
  }
});

Deno.test("G3 covers tests and preview without exemptions and leaves other paths alone", () => {
  for (
    const path of [
      "crates/quartz-ui/src/app/shell/preview.rs",
      "crates/quartz-ui/src/app/shell/preview/tests.rs",
      "crates/quartz-ui/src/app/shell/pages/rules/mod.rs",
      "crates/quartz-ui/src/model/settings/tests.rs",
      "crates/quartz-ui/src/model/settings/preview.rs",
    ]
  ) {
    equal(
      sourceViolations([{
        path,
        content: "\n".repeat(uiFileLineCap + 1),
      }]),
      [
        `${path}: ${
          uiFileLineCap + 1
        } lines exceed UI shell/model file cap ${uiFileLineCap} (G3; split by owned sub-state or sub-view)`,
      ],
    );
  }
  equal(
    sourceViolations([{
      path: "crates/quartz-ui/src/models/today.rs",
      content: "\n".repeat(uiFileLineCap + 1),
    }, {
      path: "crates/quartz-ui/src/app/shellfish/view.rs",
      content: "\n".repeat(uiFileLineCap + 1),
    }, {
      path: "crates/quartz-ui/src/app/shell/pages/today/empty.rs",
      content: "",
    }]),
    [],
  );
});

function metadata(
  name: string,
  dependencies: CargoDependency[],
): CargoMetadata {
  return {
    workspace_members: [name],
    packages: [{ id: name, name, dependencies }],
  };
}

Deno.test("G2 rejects foreign module re-exports at crate roots", () => {
  for (const root of ["lib", "main"]) {
    for (
      const declaration of [
        "pub(crate) use quartz_data::{query, store};",
        "pub use quartz_data::store;",
        "pub use quartz_data::store as Storage;",
        "pub(super) use quartz_data::{store::{self as storage, Store}};",
        "pub use {quartz_data::{query, store::Store}};",
        "pub use ::quartz_data::store::*;",
        "#[cfg(test)]\npub(crate) use quartz_data::store;",
        "pub use quartz_data::*;",
      ]
    ) {
      const path = `crates/quartz-core/src/${root}.rs`;
      const line = declaration.startsWith("#[cfg") ? 2 : 1;
      equal(sourceViolations([{ path, content: declaration }]), [
        `${path}:${line}: crate roots must not re-export foreign modules (G2)`,
      ]);
    }
  }
});

Deno.test("G2 accepts contract items, local exports and ordinary imports", () => {
  equal(
    sourceViolations([{
      path: "crates/quartz-core/src/lib.rs",
      content: `use quartz_data::{query, store};
pub use quartz_data::{Store, store::ReadOnlyStore};
pub use quartz_data::store::{Store as Database, ReadOnlyStore};
pub use quartz_data::store::Store as store;
pub use crate::persistence::Persistence;
pub use persistence::{self, Persistence};
mod nested { pub use quartz_data::store; }
// pub use quartz_data::store;
const TEXT: &str = "pub use quartz_data::query;";
const RAW: &str = r#"pub use quartz_data::store;"#;
/* pub use quartz_data::{query, store}; */
`,
    }, {
      path: "crates/quartz-core/src/persistence.rs",
      content: "pub(crate) use quartz_data::store;",
    }]),
    [],
  );
});

Deno.test("architecture rejects forbidden normal, build and dev dependencies", () => {
  for (const kind of [null, "build", "dev"] as const) {
    equal(
      dependencyViolations(metadata("quartz-data", [{
        name: "quartz-core",
        kind,
        features: ["test-support"],
      }])),
      [`quartz-data: forbidden ${kind ?? "normal"} dependency on quartz-core`],
    );
  }
});

Deno.test("architecture rejects every storage dependency kind in isolated crates", () => {
  for (
    const name of [
      "quartz",
      "quartz-core",
      "quartz-ui",
      "quartz-protocol",
      "quartz-schema",
      "quartz-domain",
      "quartz-types",
    ]
  ) {
    for (
      const dependency of [
        "diesel",
        "diesel_migrations",
        "rusqlite",
        "libsqlite3-sys",
      ]
    ) {
      for (const kind of [null, "build", "dev"] as const) {
        equal(
          dependencyViolations(metadata(name, [{
            name: dependency,
            kind,
            features: [],
          }])),
          [
            `${name}: forbidden ${
              kind ?? "normal"
            } dependency on ${dependency} (storage dependencies belong in quartz-data)`,
          ],
        );
      }
    }
  }
});

Deno.test("architecture rejects every platform dependency kind in quartz-core", () => {
  for (const name of ["windows", "windows-core", "windows-sys"]) {
    for (const kind of [null, "build", "dev"] as const) {
      equal(
        dependencyViolations(metadata("quartz-core", [{
          name,
          kind,
          features: [],
          rename: "native",
          target: "cfg(windows)",
        } as CargoDependency])),
        [`quartz-core: forbidden ${
          kind ?? "normal"
        } dependency on ${name} (platform calls belong in quartz)`],
      );
    }
  }
});

Deno.test("architecture allows quartz-data storage dependencies", () => {
  for (const kind of [null, "build", "dev"] as const) {
    equal(
      dependencyViolations(metadata(
        "quartz-data",
        ["diesel", "diesel_migrations", "rusqlite", "libsqlite3-sys"].map((
          name,
        ) => ({
          name,
          kind,
          features: [],
        })),
      )),
      [],
    );
  }
});

Deno.test("architecture rejects renamed target-specific storage dependencies", () => {
  const dependency = {
    name: "diesel",
    rename: "storage",
    target: "cfg(windows)",
    kind: "dev" as const,
    features: [],
  };
  for (const name of ["quartz", "quartz-core"]) {
    equal(
      dependencyViolations(metadata(name, [dependency])),
      [
        `${name}: forbidden dev dependency on diesel (storage dependencies belong in quartz-data)`,
      ],
    );
  }
});

Deno.test("architecture ignores dependencies of external packages", () => {
  const actual = metadata("quartz-core", [{
    name: "quartz-data",
    kind: null,
    features: [],
  }]);
  actual.packages.push({
    id: "external-package",
    name: "external-package",
    dependencies: [{ name: "libsqlite3-sys", kind: null, features: [] }],
  });
  equal(dependencyViolations(actual), []);
});

Deno.test("architecture allows existing edges, test features and self dev-dependencies", () => {
  equal(
    dependencyViolations(metadata("quartz-core", [{
      name: "quartz-data",
      kind: null,
      features: [],
    }, {
      name: "quartz-domain",
      kind: "build",
      features: [],
    }, {
      name: "quartz-data",
      kind: "dev",
      features: ["test-support"],
    }, {
      name: "serde",
      kind: null,
      features: [],
    }])),
    [],
  );
  equal(
    dependencyViolations(metadata("quartz-ui", [{
      name: "quartz-ui",
      kind: "dev",
      features: [],
    }])),
    [],
  );
  equal(
    dependencyViolations(metadata("quartz-ui", [{
      name: "quartz-ui",
      kind: null,
      features: [],
    }])),
    ["quartz-ui: forbidden normal dependency on quartz-ui"],
  );
});

Deno.test("architecture keeps preview out of the UI self dev-dependency", () => {
  equal(
    dependencyViolations(metadata("quartz-ui", [{
      name: "quartz-ui",
      kind: "dev",
      features: ["preview"],
    }])),
    ["quartz-ui: self dev-dependency must not enable preview (tests must also build without preview)"],
  );
});

Deno.test("architecture keeps protocol independent of domain for every dependency kind", () => {
  for (const kind of [null, "build", "dev"] as const) {
    equal(
      dependencyViolations(metadata("quartz-protocol", [{
        name: "quartz-domain",
        kind,
        features: [],
      }])),
      [`quartz-protocol: forbidden ${
        kind ?? "normal"
      } dependency on quartz-domain`],
    );
  }
  equal(
    sourceViolations([{
      path: "crates/quartz-protocol/src/selfreg/focus.rs",
      content: "use quartz_domain::selfreg;",
    }]),
    ["crates/quartz-protocol/src/selfreg/focus.rs:1: quartz-protocol references forbidden crate quartz-domain"],
  );
});

Deno.test("architecture allows developer tool dependencies", () => {
  equal(
    dependencyViolations(metadata(
      "quartz-dev",
      [
        "quartz-core",
        "quartz-data",
        "quartz-domain",
        "quartz-schema",
        "quartz-types",
      ].map((name) => ({
        name,
        kind: null,
        features: name === "quartz-data" ? ["simulation"] : [],
      })),
    )),
    [],
  );
  equal(
    sourceViolations([{
      path: "crates/quartz-dev/src/main.rs",
      content: "use quartz_core::logging; use quartz_data::store;",
    }]),
    [],
  );
});

Deno.test("architecture rejects every dependency kind on developer tools", () => {
  for (const name of Object.keys(dependencyWhitelist)) {
    for (const kind of [null, "build", "dev"] as const) {
      equal(
        dependencyViolations(metadata(name, [{
          name: "quartz-dev",
          kind,
          features: [],
        }])),
        [`${name}: forbidden ${kind ?? "normal"} dependency on quartz-dev`],
      );
    }
    equal(
      sourceViolations([{
        path: `crates/${name}/src/main.rs`,
        content: "use quartz_dev::tool;",
      }]),
      [`crates/${name}/src/main.rs:1: ${name} references forbidden crate quartz-dev`],
    );
  }
});

Deno.test("architecture keeps simulation out of production dependencies", () => {
  for (const kind of [null, "build"] as const) {
    equal(
      dependencyViolations(metadata("quartz", [{
        name: "quartz-data",
        kind,
        features: ["simulation"],
      }])),
      ["quartz: simulation feature is only allowed for quartz-dev or dev dependencies"],
    );
  }
  equal(
    dependencyViolations(metadata("quartz-core", [{
      name: "quartz-data",
      kind: "dev",
      features: ["simulation"],
    }])),
    [],
  );
});

Deno.test("architecture requires a whitelist for new workspace crates", () => {
  equal(dependencyViolations(metadata("quartz-new", [])), [
    "quartz-new: workspace crate has no dependency whitelist",
  ]);
});

Deno.test("architecture detects a forbidden use and qualified reference with source locations", () => {
  equal(
    sourceViolations([{
      path: "crates/quartz-data/src/lib.rs",
      content:
        "use quartz_core::runtime::CoreRuntime;\nfn value() { quartz_core::ipc::start_registry(); }",
    }]),
    [
      "crates/quartz-data/src/lib.rs:1: quartz-data references forbidden crate quartz-core",
      "crates/quartz-data/src/lib.rs:2: quartz-data references forbidden crate quartz-core",
    ],
  );
});

Deno.test("architecture accepts allowed source and ignores comments, literals and longer identifiers", () => {
  equal(
    sourceViolations([{
      path: "crates/quartz-data/src/lib.rs",
      content: `use quartz_domain::Rule;
use quartz_schema as wire;
// use quartz_core::App;
/* nested /* quartz_core */ quartz_core */
const TEXT: &str = "quartz_core::App";
const RAW: &str = r##"quartz_core " /* quartz_core */"##;
const CHAR: char = '"';
fn example<'a>(value: &'a str) {
    let my_quartz_core = value;
    let quartz_session = value;
    let quartz_core_extra = value;
}
`,
    }]),
    [],
  );
});

Deno.test("architecture also rejects forbidden crate references in tests", () => {
  equal(
    sourceViolations([{
      path: "crates/quartz-data/src/tests.rs",
      content:
        "#[cfg(test)] mod tests { use quartz_core::runtime::CoreRuntime; }",
    }]),
    [
      "crates/quartz-data/src/tests.rs:1: quartz-data references forbidden crate quartz-core",
    ],
  );
});

Deno.test("architecture keeps nested UI models GPUI-free in every feature and tests", () => {
  for (const dependency of ["gpui", "gpui_kit"]) {
    equal(
      sourceViolations([{
        path: "crates/quartz-ui/src/model/selfreg/tests.rs",
        content: `#[cfg(feature = "preview")] use ${dependency}::Entity;
#[cfg(test)] mod tests { use ${dependency} as ui; }`,
      }]),
      [1, 2].map((line) =>
        `crates/quartz-ui/src/model/selfreg/tests.rs:${line}: UI models must remain GPUI-free`
      ),
    );
  }
});

Deno.test("architecture permits GPUI in views and ignores model comments and literals", () => {
  equal(
    sourceViolations([{
      path: "crates/quartz-ui/src/app/shell/today_screen.rs",
      content: "use gpui_kit::Entity;",
    }, {
      path: "crates/quartz-ui/src/model/selfreg.rs",
      content: `// gpui::Entity
/* gpui_kit::Context */
const TEXT: &str = "gpui";
const RAW: &str = r#"gpui_kit"#;
use quartz_protocol as wire;`,
    }]),
    [],
  );
});

Deno.test("G10 rejects model link paths and grouped imports in production, tests and preview", () => {
  for (
    const path of [
      "crates/quartz-ui/src/model.rs",
      "crates/quartz-ui/src/model/rules.rs",
      "crates/quartz-ui/src/model/settings/tests.rs",
      "crates/quartz-ui/src/model/day/live/preview.rs",
    ]
  ) {
    for (
      const reference of [
        "use crate::link::LoadDataError;",
        "use crate :: link as transport;",
        "use crate::{link as transport};",
        "use crate::{link::*};",
        "use crate::{format::Msg, link::{LoadDataError, UtcRange}};",
        "pub(crate) use {crate::{link::QueryProgress}};",
        "use super::link::UtcRange;",
        "use super::super::link::UtcRange;",
        "use super :: super :: super :: link as transport;",
        "use super::{super::{link::{self, DetailTarget}}};",
        "type Error = crate::link::LoadDataError;",
        "fn failure() { let _ = super::super::link::RequestCoreError::Busy; }",
        "#[cfg(test)] mod tests { use crate::link::RequestCoreError; }",
        '#[cfg(feature = "preview")] use crate::link::*;',
      ]
    ) {
      equal(sourceViolations([{ path, content: `\n${reference}` }]), [
        `${path}:2: UI models must not reference link (G10; use shared request values)`,
      ]);
    }
  }
});

Deno.test("G10 rejects root aliases in model roots, children, tests and previews", () => {
  for (
    const path of [
      "crates/quartz-ui/src/model.rs",
      "crates/quartz-ui/src/model/day.rs",
      "crates/quartz-ui/src/model/day/tests.rs",
      "crates/quartz-ui/src/model/day/preview.rs",
    ]
  ) {
    for (
      const content of [
        "use crate as root;",
        "use super as root;",
        "use self as root;",
        "use crate::{self as root};",
        "use super::{self as root};",
        "use self::{self as root};",
        "use super::super as root;",
        "use {crate as root}; fn call() { root::link::start(); }",
      ]
    ) {
      equal(sourceViolations([{ path, content }]), [
        `${path}:1: UI models must not alias crate, super or self roots (G10)`,
      ]);
    }
  }
});

Deno.test("G10 allows shared request values, message keys and transport consumers outside model", () => {
  equal(
    sourceViolations([{
      path: "crates/quartz-ui/src/model/settings.rs",
      content: `use crate::{format::Msg, request::{LoadDataError, UtcRange}};
use crate::request::QueryProgress;
use super::progress::LoadProgress;
use crate::link_values::Value;
use super::linking::Value;
// use crate::link::LoadDataError;
/* use super::super::link::UtcRange; */
const TEXT: &str = "crate::link::RequestCoreError";
const RAW: &str = r#"super::super::link::QueryProgress"#;`,
    }, {
      path: "crates/quartz-ui/src/app/shell/today_screen.rs",
      content: "use crate::link::{Link, LoadDataError};",
    }, {
      path: "crates/quartz-ui/src/link/day.rs",
      content: "use crate::link::RequestCoreError;",
    }, {
      path: "crates/quartz-ui/src/models/settings.rs",
      content: "use crate::link::LoadDataError;",
    }]),
    [],
  );
});

Deno.test("architecture rejects direct storage source references in isolated crates", () => {
  for (
    const name of [
      "quartz",
      "quartz-core",
      "quartz-ui",
      "quartz-protocol",
      "quartz-schema",
      "quartz-domain",
      "quartz-types",
    ]
  ) {
    for (
      const dependency of [
        "diesel",
        "diesel_migrations",
        "rusqlite",
        "libsqlite3_sys",
      ]
    ) {
      equal(
        sourceViolations([{
          path: `crates/${name}/src/lib.rs`,
          content: `use ${dependency} as storage;`,
        }]),
        [`crates/${name}/src/lib.rs:1: storage dependencies belong in quartz-data`],
      );
    }
  }
});

Deno.test("architecture keeps platform source references out of core", () => {
  for (const dependency of ["windows", "windows_core", "windows_sys"]) {
    equal(
      sourceViolations([{
        path: "crates/quartz-core/src/core/app.rs",
        content: `use ${dependency}::Error;`,
      }]),
      ["crates/quartz-core/src/core/app.rs:1: platform calls belong in quartz"],
    );
  }
  equal(
    sourceViolations([{
      path: "crates/quartz-core/src/core/app.rs",
      content: `#[cfg(windows)] fn example() { let windows = rows.windows(2); }
// use windows::Win32;
const TEXT: &str = "windows_core::Error";`,
    }, {
      path: "crates/quartz-data/src/store.rs",
      content: "use diesel::SqliteConnection;",
    }]),
    [],
  );
});

Deno.test("P3 rejects production IPC references, including code after an inline test module", () => {
  equal(
    sourceViolations([{
      path: "crates/quartz-core/src/core/app.rs",
      content: `#[cfg(test)] mod tests { fn example() { crate::ipc::run(); } }
fn production() { crate::ipc::run(); }
`,
    }]),
    [
      "crates/quartz-core/src/core/app.rs:2: core production code references crate::ipc (P3)",
    ],
  );
});

Deno.test("P3 accepts inline tests, test files and external modules gated by cfg(test)", () => {
  equal(
    sourceViolations([{
      path: "crates/quartz-core/src/core/app/selfreg/acceptance.rs",
      content: "fn example() { crate::ipc::run(); }",
    }, {
      path: "crates/quartz-core/src/core/app/selfreg.rs",
      content: `#[cfg(test)] mod acceptance;
#[cfg(test)] fn example() { crate::ipc::run(); }
#[cfg(test)] mod inline { fn example() { crate::ipc::run(); } }
`,
    }, {
      path: "crates/quartz-core/src/core/app/mod.rs",
      content: "#[cfg(test)] pub(super) mod fixture;",
    }, {
      path: "crates/quartz-core/src/core/app/fixture/mod.rs",
      content: "fn example() { crate::ipc::run(); }",
    }, {
      path: "crates/quartz-core/src/core/app/fixture/child.rs",
      content: "fn example() { crate::ipc::run(); }",
    }, {
      path: "crates/quartz-core/src/core/app/tests/nested.rs",
      content: "fn example() { crate::ipc::run(); }",
    }, {
      path: "crates/quartz-core/src/ipc/mod.rs",
      content: "fn example() { crate::ipc::run(); }",
    }]),
    [],
  );
});

Deno.test("real workspace satisfies the dependency, source and P3 architecture checks", async () => {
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
  const actual: CargoMetadata = JSON.parse(
    new TextDecoder().decode(output.stdout),
  );
  equal([
    ...dependencyViolations(actual),
    ...sourceViolations(await readRustSources(repository)),
  ], []);
});

Deno.test("architecture rejects normal tokio dependencies in quartz-data", () => {
  for (const target of [null, "cfg(windows)"]) {
    equal(
      dependencyViolations(metadata("quartz-data", [{
        name: "tokio",
        rename: "runtime",
        target,
        kind: null,
        features: [],
      } as CargoDependency])),
      [
        "quartz-data: forbidden normal dependency on tokio (query scheduling belongs in quartz-core)",
      ],
    );
  }
});

Deno.test("architecture allows non-production tokio and core scheduling", () => {
  for (const kind of ["dev", "build"] as const) {
    equal(
      dependencyViolations(metadata("quartz-data", [{
        name: "tokio",
        kind,
        features: [],
      }])),
      [],
    );
  }
  equal(
    dependencyViolations(metadata("quartz-core", [{
      name: "tokio",
      kind: null,
      features: [],
    }])),
    [],
  );
});

Deno.test("UI rejects is_preview outside preview modules, including feature-gated code", () => {
  for (
    const file of [
      "app/shell/pages/today/state.rs",
      "model/day.rs",
      "app/preview_helpers.rs",
      "app/shell/pages/rules/rule_editor/preview.rs",
    ]
  ) {
    const path = `crates/quartz-ui/src/${file}`;
    equal(
      sourceViolations([{
        path,
        content: `#[cfg(feature = "preview")]
fn render(is_preview: bool) {}`,
      }]),
      [
        `${path}:2: is_preview belongs in preview modules; inject model fixtures instead`,
      ],
    );
  }
});

Deno.test("UI accepts explicit preview modules and ignores comments, literals and inline tests", () => {
  const paths = [
    "app/preview.rs",
    "app/preview/tests.rs",
    "app/shell/preview.rs",
    "app/shell/preview/fixtures.rs",
    "app/system_theme/preview.rs",
    "app/widgets/preview/gallery.rs",
    "format/preview.rs",
    "model/preview/sample.rs",
    "app/shell/pages/today/preview.rs",
    "model/day/live/preview.rs",
  ];
  equal(
    sourceViolations(paths.map((path) => ({
      path: `crates/quartz-ui/src/${path}`,
      content: "fn render(is_preview: bool) {}",
    }))),
    [],
  );
  equal(
    sourceViolations([{
      path: "crates/quartz-ui/src/app/shell/pages/today/state.rs",
      content: `// is_preview
const TEXT: &str = r#"is_preview"#;
#[cfg(test)] mod tests { fn render(is_preview: bool) {} }
fn render(is_previewing: bool) {}`,
    }, {
      path: "crates/quartz-core/src/core/app.rs",
      content: "fn render(is_preview: bool) {}",
    }]),
    [],
  );
});

Deno.test("UI guard still checks production code after an inline test module", () => {
  const path = "crates/quartz-ui/src/app/shell/pages/today/state.rs";
  equal(
    sourceViolations([{
      path,
      content:
        "#[cfg(test)] mod tests { fn render(is_preview: bool) {} }\nfn render(is_preview: bool) {}",
    }]),
    [`${path}:2: is_preview belongs in preview modules; inject model fixtures instead`],
  );
});

Deno.test("UI guard rejects removed gallery switches under their former names", () => {
  for (
    const name of [
      "is_focus_preview",
      "is_policy_preview",
      "preview_conflict",
      "preview_item_failed",
    ]
  ) {
    const path = "crates/quartz-ui/src/app/shell/pages/example/view.rs";
    equal(
      sourceViolations([{
        path,
        content: `fn render() { if self.${name} {} }`,
      }]),
      [
        `${path}:1: ${name} belongs in preview modules; inject model fixtures instead`,
      ],
    );
  }
});

Deno.test("G5 rejects schema transport dependencies for every kind and target", () => {
  for (
    const name of [
      "quartz-protocol",
      "tokio",
      "tokio-util",
      "bytes",
      "futures",
      "futures-util",
    ]
  ) {
    for (const kind of [null, "build", "dev"] as const) {
      for (const target of [null, "cfg(windows)"]) {
        equal(
          dependencyViolations(metadata("quartz-schema", [{
            name,
            kind,
            features: [],
            rename: "transport",
            target,
          } as CargoDependency])),
          [
            `quartz-schema: forbidden ${
              kind ?? "normal"
            } dependency on ${name} (G5: schema must remain transport-free)`,
          ],
        );
      }
    }
  }
});

Deno.test("G5 rejects transport source references inside schema, including tests", () => {
  for (
    const name of ["tokio", "tokio_util", "bytes", "futures", "futures_util"]
  ) {
    const path = "crates/quartz-schema/src/tests.rs";
    equal(
      sourceViolations([{
        path,
        content: `#[cfg(test)] use ${name}::Transport;`,
      }]),
      [
        `${path}:1: schema must remain transport-free (G5)`,
      ],
    );
  }
  const path = "crates/quartz-schema/src/lib.rs";
  equal(sourceViolations([{ path, content: "use quartz_protocol::Op;" }]), [
    `${path}:1: quartz-schema references forbidden crate quartz-protocol`,
  ]);
});

Deno.test("G5 permits schema serialization and shared value dependencies", () => {
  equal(
    dependencyViolations(
      metadata(
        "quartz-schema",
        ["quartz-types", "serde", "serde_json", "jiff", "snafu", "strum"].map(
          (name) => ({ name, kind: null, features: [] }),
        ),
      ),
    ),
    [],
  );
});

Deno.test("G5 rejects data transport dependencies and source references", () => {
  for (const kind of [null, "build", "dev"] as const) {
    equal(
      dependencyViolations(
        metadata("quartz-data", [{
          name: "quartz-protocol",
          kind,
          features: [],
        }]),
      ),
      [
        `quartz-data: forbidden ${
          kind ?? "normal"
        } dependency on quartz-protocol`,
      ],
    );
  }
  for (
    const path of [
      "crates/quartz-data/src/lib.rs",
      "crates/quartz-data/src/query/tests.rs",
    ]
  ) {
    equal(
      sourceViolations([{
        path,
        content: "use quartz_protocol::ProtocolError;",
      }]),
      [
        `${path}:1: quartz-data references forbidden crate quartz-protocol`,
      ],
    );
  }
  equal(
    dependencyViolations(
      metadata("quartz-data", [{
        name: "quartz-schema",
        kind: null,
        features: [],
      }]),
    ),
    [],
  );
});

Deno.test("G8 rejects platform storage paths and grouped imports with source locations", () => {
  const path = "crates/quartz/src/platform/windows/ports.rs";
  for (
    const reference of [
      "use quartz_data::store::capture::WindowsSessionId;",
      "use ::quartz_data :: store as storage;",
      "use quartz_data::{DataDirectory, store::Store};",
      "use quartz_data::{store::{self as storage, capture::RunMetadata}};",
      "use {quartz_data::{store::Store}};",
      "fn open() { quartz_data::store::Store::open(); }",
      "fn open() { ::quartz_data::store::Store::open(); }",
      "fn open() { self::quartz_data::store::Store::open(); }",
    ]
  ) {
    equal(
      sourceViolations([{
        path,
        content:
          `#[cfg(test)] mod tests { use quartz_data::store::Store; }\n${reference}`,
      }]),
      [
        `${path}:2: platform production code must not reference quartz_data::store (G8; use contract types)`,
      ],
    );
  }
});

Deno.test("G8 permits platform contracts, comments, literals and other storage consumers", () => {
  equal(
    sourceViolations([{
      path: "crates/quartz/src/platform/windows/ports.rs",
      content: `use quartz_data::{DataDirectory, ResolveDataDirectoryError};
use quartz_data::rules::read;
use quartz_types::WindowsSessionId;
use quartz_domain::selfreg::notice::Observation;
// use quartz_data::store::Store;
/* use quartz_data::{store}; */
const PATH: &str = r#"quartz_data::store::Store"#;
use quartz_data::storefront::Value;
use other_quartz_data::store::Store;`,
    }, {
      path: "crates/quartz/src/dump.rs",
      content: "use quartz_data::store::ReadOnlyStore;",
    }, {
      path: "crates/quartz-core/src/persistence/ports.rs",
      content: "use quartz_data::store::Store;",
    }]),
    [],
  );
});

Deno.test("G8 resolves crate and store aliases, including grouped imports", () => {
  const path = "crates/quartz/src/platform/windows/ports.rs";
  for (
    const [content, lines] of [
      ["use quartz_data as data;\nfn open() { data::store::Store::open(); }", [
        2,
      ]],
      [
        "use quartz_data::{self as data, DataDirectory};\nuse data::{store, query};",
        [2],
      ],
      [
        "use quartz_data::{store, DataDirectory};\nfn open() { store::Store::open(); }",
        [1, 2],
      ],
      ["use quartz_data::store as s;\nfn open() { s::Store::open(); }", [1, 2]],
      [
        "use quartz_data as data;\nuse data as storage;\nuse storage::store::Store;",
        [3],
      ],
      ["use data::store::Store;\nuse quartz_data as data;", [1]],
      [
        "use quartz_data as data;\nfn open() { self::data::store::Store::open(); }",
        [2],
      ],
      [
        "use quartz_data::{store::{self as s, Store as Database}};\nfn open() { s::Store::open(); }",
        [1, 2],
      ],
    ] as const
  ) {
    equal(
      sourceViolations([{ path, content }]),
      lines.map((line) =>
        `${path}:${line}: platform production code must not reference quartz_data::store (G8; use contract types)`
      ),
    );
  }
  equal(
    sourceViolations([{
      path,
      content: `use quartz_data as data;
use data::{DataDirectory, storefront as s};
fn read(value: s::Value) {}
#[cfg(test)] mod tests { use data::store::Store; }`,
    }]),
    [],
  );
});

Deno.test("G8 ignores inline tests, test files, test support and cfg(test) child modules", () => {
  const prefix = "crates/quartz/src/platform/windows/";
  equal(
    sourceViolations([
      {
        path: `${prefix}mod.rs`,
        content: `#[cfg(test)] mod fixtures;
#[cfg(test)] fn fixture() { quartz_data::store::Store::open(); }
#[cfg(test)] mod inline { use quartz_data::store::Store; }`,
      },
      ...[
        "tests.rs",
        "tests/nested.rs",
        "toast/xml_test.rs",
        "toast/xml_tests.rs",
        "test_support.rs",
        "test_support/child.rs",
        "fixtures/mod.rs",
        "fixtures/child.rs",
      ].map((name) => ({
        path: `${prefix}${name}`,
        content: "use quartz_data::store::Store;",
      })),
    ]),
    [],
  );
});

Deno.test("G9 rejects schema write DTOs in the migrated store modules", () => {
  for (
    const [module, content] of [
      [
        "annotations.rs",
        "use quartz_schema::annotations::ANNOTATION_MAX_LABEL_SCALARS;",
      ],
      [
        "annotations.rs",
        "struct Error { source: quartz_schema::ParseUuidError }",
      ],

      [
        "annotations.rs",
        "use quartz_schema::annotations::AnnotationValues as Values; fn write(value: Values) {}",
      ],
      [
        "settings.rs",
        "use quartz_schema::settings::TitleRetention; fn write(value: TitleRetention) {}",
      ],
      [
        "settings.rs",
        "use quartz_schema::settings as dto; fn write(value: dto::ResidentUpdate) {}",
      ],
      [
        "settings.rs",
        "use quartz_schema::settings::{ResidentUpdate as Update, PrewarmUpdate};",
      ],
      [
        "settings/persisted.rs",
        "use quartz_schema::settings as wire; fn convert(value: wire::HotkeyBindingsUpdate) {}",
      ],
      [
        "annotations.rs",
        "use quartz_schema::{annotations::{AnnotationsCreateRequest as Create}};",
      ],
      [
        "annotations.rs",
        "use quartz_schema::annotations as wire; fn write(values: wire::AnnotationValues) {}",
      ],
      [
        "annotations/commands.rs",
        "use quartz_schema::annotations::AnnotationValues;",
      ],
      [
        "data/delete_range/mod.rs",
        "use quartz_schema::data::DataDeleteSubject;",
      ],
      [
        "data/delete_range/annotations.rs",
        "use quartz_schema::annotations::AnnotationId;",
      ],
    ]
  ) {
    const violations = sourceViolations([{
      path: `crates/quartz-data/src/store/${module}`,
      content,
    }]);
    if (!violations.some((value) => value.includes("(G9)"))) {
      throw new Error(`missed ${module}: ${content}`);
    }
  }
});

Deno.test("G9 permits response projections, commands, queries and test fixtures", () => {
  equal(
    sourceViolations([
      {
        path: "crates/quartz-data/src/store/settings.rs",
        content: `use quartz_schema::settings::{SettingsResponse, UiSettings};
#[cfg(test)] mod tests { use quartz_schema::settings::ResidentUpdate; }`,
      },
      {
        path: "crates/quartz-data/src/store/settings/persisted.rs",
        content: "impl From<TitleRetention> for wire::TitleRetention {}",
      },
      {
        path: "crates/quartz-data/src/store/annotations.rs",
        content:
          "use quartz_schema::annotations::{self as wire, Annotation, AnnotationsResponse}; fn write(values: quartz_types::AnnotationValues) {}",
      },
      {
        path: "crates/quartz-data/src/store/annotations/commands.rs",
        content:
          "use quartz_types::{AnnotationId, AnnotationValues}; pub struct CreateAnnotation { uuid: AnnotationId, values: AnnotationValues }",
      },
      {
        path: "crates/quartz-data/src/store/query/input.rs",
        content: "use quartz_schema::annotations::AnnotationValues;",
      },
      {
        path: "crates/quartz-data/src/store/data/tests.rs",
        content: "use quartz_schema::data::DataDeleteSubject;",
      },
    ]),
    [],
  );
});

Deno.test("G9 checks nested schema paths and balanced function parameters", () => {
  const path = "crates/quartz-data/src/store/annotations.rs";
  for (
    const content of [
      "struct Input { value: quartz_schema::future_module::nested::ResidentUpdate }",
      "fn write(value: quartz_schema::future_module::nested::Payload) {}",
      "impl From<&quartz_schema::future_module::nested::Payload> for Input {}",
      "use quartz_schema as wire; fn write(value: wire::future_module::nested::Payload) {}",
      "fn write(pair: (u8, u8), value: quartz_schema::annotations::AnnotationValues) {}",
      "fn write(callback: impl Fn((u8, u8)), value: quartz_schema::annotations::AnnotationValues) {}",
      "fn write(value: (u8, (quartz_schema::annotations::AnnotationValues, u8))) {}",
      "use quartz_schema::annotations::AnnotationValues; fn write(callback: impl Fn(), value: AnnotationValues) {}",
      "fn settings_response(value: quartz_schema::annotations::AnnotationValues) {}",
    ]
  ) {
    const violations = sourceViolations([{ path, content }]);
    if (!violations.some((value) => value.includes("(G9)"))) {
      throw new Error(`missed ${content}`);
    }
  }
  equal(
    sourceViolations([{
      path,
      content:
        `fn project(callback: impl Fn((u8, u8))) -> quartz_schema::annotations::Annotation {
    quartz_schema::annotations::Annotation::default()
}`,
    }]),
    [],
  );
});

Deno.test("G9 permits settings_response schema parameters only in settings.rs", () => {
  const content =
    "fn settings_response(value: quartz_schema::settings::UiSettings) {}";
  equal(
    sourceViolations([{
      path: "crates/quartz-data/src/store/settings.rs",
      content,
    }]),
    [],
  );
  for (const module of ["annotations.rs", "settings/persisted.rs"]) {
    const path = `crates/quartz-data/src/store/${module}`;
    equal(sourceViolations([{ path, content }]), [
      `${path}:1: store write inputs must use storage commands or shared values (G9)`,
    ]);
  }
});

Deno.test("MCP permits only pipe and schema contracts and isolates storage", () => {
  equal(dependencyWhitelist["quartz-mcp"], [
    "quartz-pipe",
    "quartz-protocol",
    "quartz-schema",
  ]);
  for (const name of ["quartz-pipe", "quartz-protocol", "quartz-schema"]) {
    equal(
      dependencyViolations(
        metadata("quartz-mcp", [{ name, kind: null, features: [] }]),
      ),
      [],
    );
  }
  for (const kind of [null, "build", "dev"] as const) {
    for (
      const name of [
        "diesel",
        "diesel_migrations",
        "rusqlite",
        "libsqlite3-sys",
      ]
    ) {
      equal(
        dependencyViolations(
          metadata("quartz-mcp", [{ name, kind, features: [] }]),
        ),
        [
          `quartz-mcp: forbidden ${
            kind ?? "normal"
          } dependency on ${name} (storage dependencies belong in quartz-data)`,
        ],
      );
    }
  }
  for (
    const name of ["quartz-data", "quartz-core", "quartz-domain", "quartz-ui"]
  ) {
    const violations = dependencyViolations(
      metadata("quartz-mcp", [{ name, kind: null, features: [] }]),
    );
    equal(violations.length, 1);
    const source = sourceViolations([{
      path: "crates/quartz-mcp/src/main.rs",
      content: `use ${name.replaceAll("-", "_")}::Value;`,
    }]);
    equal(
      source.some((item) => item.includes(`forbidden crate ${name}`)),
      true,
    );
  }
});

Deno.test("source guard accepts a binary referencing its own package library", () => {
  equal(
    sourceViolations([{
      path: "crates/quartz-mcp/src/main.rs",
      content: "fn main() { quartz_mcp::QuartzMcp::new(); }",
    }]),
    [],
  );
});
