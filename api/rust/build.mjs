import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("../../", import.meta.url));
const cwd = { cwd: root };
const output = join(root, "api", "rust", "generated");
const cargo = JSON.parse(
  execFileSync("cargo", ["metadata", "--locked", "--no-deps", "--format-version", "1"], { ...cwd, encoding: "utf8" }),
);
const version = cargo.packages.find(({ name }) => name === "citesync").version;
const lock = readFileSync(join(root, "Cargo.lock"), "utf8");
const binding = /^name = "wasm-bindgen"\nversion = "([^"]+)"$/m.exec(lock)?.[1];
if (!binding) throw new Error("Cargo.lock must pin wasm-bindgen");
if (execFileSync("wasm-bindgen", ["--version"], { ...cwd, encoding: "utf8" }).trim() !== `wasm-bindgen ${binding}`) {
  throw new Error(`Install wasm-bindgen-cli ${binding} to match Cargo.lock`);
}
const pin = readFileSync(join(root, "src", "citesync", "MAPPING_SOURCE"), "utf8");
const fields = Object.fromEntries([...pin.matchAll(/^(tag|commit) (\S+)$/gm)].map(([, key, value]) => [key, value]));
const pinned = /^sha256 ([0-9a-f]{64}) mapping-local\.json /m.exec(pin)?.[1];
const sha256 = createHash("sha256")
  .update(readFileSync(join(root, "src", "citesync", "mapping-local.json")))
  .digest("hex");
if (sha256 !== pinned || !fields.tag || !fields.commit)
  throw new Error("The vendored read mapping does not match MAPPING_SOURCE");
mkdirSync(output, { recursive: true });
execFileSync("cargo", ["build", "--locked", "--release", "--target", "wasm32-unknown-unknown", "-p", "citesync-wasm"], {
  ...cwd,
  stdio: "inherit",
});
execFileSync(
  "wasm-bindgen",
  [
    "--target",
    "web",
    "--out-dir",
    output,
    join(cargo.target_directory, "wasm32-unknown-unknown", "release", "citesync_wasm.wasm"),
  ],
  { ...cwd, stdio: "inherit" },
);
writeFileSync(join(output, "build-info.json"), `${JSON.stringify({ version, mapping: { ...fields, sha256 } })}\n`);
