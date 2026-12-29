import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { mkdir, mkdtemp, readdir, readFile, rename, rm, writeFile } from "node:fs/promises";
import { stripTypeScriptTypes } from "node:module";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { constants, gzipSync } from "node:zlib";

const here = dirname(fileURLToPath(import.meta.url));
const root = dirname(here);
const output = resolve(process.env.PLAYGROUND_DIR ?? join(root, "site"));
const target = resolve(root, process.env.CARGO_TARGET_DIR ?? "target");
const binary =
  process.env.CITESYNC_BINARY ?? join(target, "release", process.platform === "win32" ? "citesync.exe" : "citesync");
const wasm = process.env.CITESYNC_WASM ?? join(target, "wasm32-unknown-unknown/release/citesync_wasm.wasm");
const read = (name) => readFile(join(here, name));
const readText = (name) => readFile(join(here, name), "utf8");
const escapeHtml = (text) => text.replaceAll("&", "&amp;").replaceAll("<", "&lt;").replaceAll(">", "&gt;");
const hash = (bytes) => createHash("sha256").update(bytes).digest("hex");
// Every file the Playground can fetch, gzip -9 per file, og.png left out. An upper bound: browsers
// fetch the non-Latin font subsets only for text that needs them. 1,473,657 on 2026-12-11 plus
// 10%; raise it only on purpose.
const siteGzipBudget = 1_620_000;
const textDecoder = new TextDecoder("utf-8", { fatal: true, ignoreBOM: true });

function run(command, args) {
  return execFileSync(command, args, { cwd: root, encoding: "utf8", stdio: ["ignore", "pipe", "inherit"] }).trim();
}

function previewFindings(report) {
  return report.findings.map(({ path, file, ...finding }) => ({
    ...finding,
    file: (file ?? path ?? "codemeta.json").split(/[/\\]/).at(-1),
    severity: finding.severity ?? "error",
    help: finding.help ?? "",
    url: finding.url ?? "",
  }));
}

async function exampleFiles(scratch) {
  const name = "radiumatlas";
  const record = {
    "@context": "https://w3id.org/codemeta/3.0",
    "@type": "SoftwareSourceCode",
    name,
    description: "Turn lab radiation readings into maps and charts.",
    version: "1.4.0",
    programmingLanguage: "Python",
    license: "https://spdx.org/licenses/Apache-2.0",
    author: [{ "@type": "Person", givenName: "Marie", familyName: "Skłodowska-Curie" }],
  };
  // The first visit shows a clean example; the one with problems is a deliberate second step.
  const problems = JSON.stringify({ ...record, publisher: "Example Lab", "ex:detectorModel": "GM-12" }, null, 2);
  const text = JSON.stringify(record, null, 2);
  const source = join(scratch, "codemeta.json");
  await writeFile(source, text);
  const generation = JSON.parse(run(binary, ["generate", "--json", "--archive", source]));
  let lint;
  try {
    lint = JSON.parse(run(binary, ["lint", "--json", source]));
  } catch (error) {
    if (error.status !== 1 || !error.stdout) throw error;
    lint = JSON.parse(error.stdout);
  }
  const template = (value) => (typeof value === "string" ? value : textDecoder.decode(Uint8Array.from(value)));
  const examples = Object.fromEntries(
    Object.entries({ ...generation.files, ...generation.templates }).map(([name, value]) => [name, template(value)]),
  );
  const metadata = [
    "Metadata-Version: 2.6",
    `Name: ${name}`,
    `Version: ${record.version}`,
    `Summary: ${record.description}`,
    "Author: Marie Skłodowska-Curie",
    "License-Expression: Apache-2.0",
    "",
  ].join("\n");
  const person = "Marie Skłodowska-Curie";
  const composer = JSON.stringify(
    { name: `example/${name}`, description: record.description, version: record.version, authors: [{ name: person }] },
    null,
    2,
  );
  const pom = [
    '<project xmlns="http://maven.apache.org/POM/4.0.0">',
    "  <modelVersion>4.0.0</modelVersion>",
    `  <artifactId>${name}</artifactId>`,
    `  <version>${record.version}</version>`,
    `  <developers><developer><name>${person}</name></developer></developers>`,
    "</project>",
    "",
  ].join("\n");
  return {
    examples: {
      ...examples,
      "composer.json": composer,
      "pom.xml": pom,
      "JuliaProject.toml": examples["Project.toml"],
      "_extension.yaml": examples["_extension.yml"],
      auto: text,
      problems,
      "codemeta.json": text,
      METADATA: metadata,
      "PKG-INFO": metadata,
    },
    preview: {
      text,
      generate: generation,
      lint: { file: "codemeta.json", findings: previewFindings(lint) },
    },
  };
}

async function assets(scratch) {
  const mappingDir = join(root, "src/citesync");
  const rows = JSON.parse(await readFile(join(mappingDir, "mapping-local.json"), "utf8")).rows;
  const source = await readFile(join(mappingDir, "MAPPING_SOURCE"), "utf8");
  const pin = Object.fromEntries([...source.matchAll(/^(tag|commit) (\S+)$/gm)].map(([, key, value]) => [key, value]));
  if (!pin.tag || !/^[0-9a-f]{40}$/.test(pin.commit ?? "")) throw new Error("Missing mapping provenance.");
  const [{ examples, preview }, fonts, lock] = await Promise.all([
    exampleFiles(scratch),
    readdir(join(here, "fonts")),
    readFile(join(root, "Cargo.lock"), "utf8"),
  ]);
  const expected = /^name = "wasm-bindgen"\nversion = "([^"]+)"/m.exec(lock)?.[1];
  if (!expected || run("wasm-bindgen", ["--version"]) !== `wasm-bindgen ${expected}`) {
    throw new Error(`Install wasm-bindgen-cli ${expected ?? "from Cargo.lock"} to match the Rust crate.`);
  }
  run("wasm-bindgen", ["--target", "web", "--out-dir", scratch, wasm]);
  const files = new Map([["lookup.json", JSON.stringify({ rows, ...pin })]]);
  for (const name of [
    "theme.mjs",
    "main.mjs",
    "detect.mjs",
    "picker.mjs",
    "lookup.mjs",
    "locations.mjs",
    "workflows.mjs",
    "style.css",
  ]) {
    files.set(name, await read(name));
  }
  const worker = await readText("worker.mts");
  await writeFile(join(scratch, "worker.mts"), worker);
  await writeFile(join(scratch, "tsconfig.json"), await read("tsconfig.worker.json"));
  await writeFile(join(scratch, "package.json"), '{"type":"module"}');
  run(process.execPath, [join(root, "node_modules/typescript/bin/tsc"), "--project", join(scratch, "tsconfig.json")]);
  files.set("worker.mjs", stripTypeScriptTypes(worker));
  for (const name of ["citesync_wasm.js", "citesync_wasm_bg.wasm"]) {
    files.set(name, await readFile(join(scratch, name)));
  }
  for (const name of fonts) files.set(`fonts/${name}`, await read(`fonts/${name}`));
  return { files, examples, preview };
}

async function build() {
  const scratch = await mkdtemp(join(tmpdir(), "citesync-site-"));
  try {
    const { files, examples, preview } = await assets(scratch);
    const digest = createHash("sha256");
    for (const [name, bytes] of [...files].sort(([a], [b]) => (a < b ? -1 : 1))) {
      digest.update(`${name}\0${hash(bytes)}\n`);
    }
    const folder = `assets/${digest.digest("hex").slice(0, 16)}`;
    for (const [name, bytes] of files) {
      const file = join(output, folder, name);
      await mkdir(dirname(file), { recursive: true });
      await writeFile(file, bytes);
    }
    const version = run(binary, ["--version"]).replace(/^citesync /, "");
    let footer = (await readText("footer.html"))
      .replaceAll("https://simonvanlierde.com/citesync/", "./")
      .replace("{version}", escapeHtml(version));
    // The theme button ships in the masthead, where its space is kept before the script shows it.
    const toggle = /<button class="theme-toggle[\s\S]*?<\/button>/.exec(footer)[0];
    footer = footer.replace(toggle, "");
    let html = (await readText("index.html"))
      .replace("<!-- examples -->", escapeHtml(JSON.stringify(examples)))
      .replace("<!-- example-preview -->", escapeHtml(JSON.stringify(preview)))
      // The example and its citation are in the HTML, so the first paint matches the loaded page.
      .replace("<!-- example-source -->", escapeHtml(preview.text))
      .replace(
        "<!-- example-gutter -->",
        preview.text
          .split("\n")
          .map((_, index) => `<span data-line="${index + 1}">${index + 1}</span>`)
          .join(""),
      )
      .replace("<!-- example-output -->", escapeHtml(preview.generate.files["CITATION.cff"]))
      .replace(
        "<!-- example-notes -->",
        preview.generate.notes
          .map((note) => {
            const parts = note
              .split("`")
              .map((part, index) => (index % 2 ? `<code>${escapeHtml(part)}</code>` : escapeHtml(part)));
            return `<li>${parts.join("")}</li>`;
          })
          .join(""),
      )
      .replace("<!-- footer -->", footer)
      .replace("<!-- theme-toggle -->", toggle)
      .replaceAll('href="https://simonvanlierde.com/citesync/docs/', 'href="docs/')
      .replaceAll('/og.png"', `/og.png?v=${hash(await read("og.png")).slice(0, 8)}"`);
    for (const name of ["theme.mjs", "fonts/plex-sans-latin.woff2", "fonts/plex.css", "style.css", "main.mjs"]) {
      html = html.replace(`"${name}"`, `"${folder}/${name}"`);
    }
    const icons = await Promise.all(["favicon.svg", "logo.svg"].map(read));
    const weight = [...files.values(), html, ...icons]
      .map((bytes) => gzipSync(bytes, { level: constants.Z_BEST_COMPRESSION }).length)
      .reduce((sum, size) => sum + size, 0);
    console.log(`Playground weight: ${weight} of ${siteGzipBudget} bytes (gzip -9)`);
    if (weight > siteGzipBudget) {
      throw new Error(`The Playground weighs ${weight} bytes gzipped, over its ${siteGzipBudget}-byte budget.`);
    }
    for (const name of ["favicon.svg", "logo.svg", "og.png"]) await writeFile(join(output, name), await read(name));
    // Publish the entry point last. Existing pages can still load their original hashed assets.
    const entry = join(output, ".index-next.html");
    await writeFile(entry, html);
    await rename(entry, join(output, "index.html"));
  } finally {
    await rm(scratch, { recursive: true, force: true });
  }
}

await build();
