import contract from "../../crates/quartz-protocol/tests/fixtures/browser_contract.json" with {
  type: "json",
};
import { strictEqual } from "node:assert";
import { buildHelloRequest, buildStateRequest } from "./connection.js";
import {
  INTERNAL_DOMAIN,
  LOCAL_FILE_DOMAIN,
  MAX_DOMAIN_LABEL_LEN,
  MAX_DOMAIN_LEN,
  MAX_TITLE_UTF16_UNITS,
  PROTO_VERSION,
} from "./protocol.js";

Deno.test("browser protocol constants match the shared Rust contract", () => {
  strictEqual(
    JSON.stringify({
      max_title_utf16_units: MAX_TITLE_UTF16_UNITS,
      internal_domain: INTERNAL_DOMAIN,
      local_file_domain: LOCAL_FILE_DOMAIN,
      max_domain_len: MAX_DOMAIN_LEN,
      max_domain_label_len: MAX_DOMAIN_LABEL_LEN,
      proto_version: PROTO_VERSION,
    }),
    JSON.stringify(contract.constants),
  );
});

for (const vector of contract.messages) {
  Deno.test(`browser request encoder matches shared bytes: ${vector.name}`, () => {
    const body = JSON.parse(vector.body_json);
    let message;
    switch (vector.op) {
      case "browser.hello":
        message = buildHelloRequest(
          vector.id,
          body.profile_instance_id,
          body.browser,
        );
        break;
      case "browser.state":
        message = buildStateRequest(vector.id, body);
        break;
      default:
        throw new Error(`Unknown contract operation: ${vector.op}`);
    }
    strictEqual(JSON.stringify(message.body), vector.body_json);
    strictEqual(JSON.stringify(message), vector.json);
  });
}
