import { mkdir, readFile, writeFile } from "node:fs/promises";
import { stripTypeScriptTypes } from "node:module";
import { join } from "node:path";

const [output] = process.argv.slice(2);
if (!output) throw new Error("Usage: node playground/build-frontend.mjs OUTPUT_DIRECTORY");
await mkdir(output, { recursive: true });

for (const name of ["detect", "picker", "workflows"]) {
  const source = await readFile(new URL(`${name}.mts`, import.meta.url), "utf8");
  await writeFile(join(output, `${name}.mjs`), stripTypeScriptTypes(source));
}
