let engine;

export async function planProject(operation, { files, source }) {
  engine ??= import("./rust-project/citesync_wasm.js")
    .then(async (wasm) => {
      await wasm.default();
      return wasm;
    })
    .catch((error) => {
      engine = undefined;
      throw new Error("The project planner could not load. Reload the page and try again.", { cause: error });
    });
  const wasm = await engine;
  const snapshot = new wasm.Repository();
  try {
    for (const [path, bytes] of Object.entries(files)) snapshot.add(path, bytes);
    const plan = JSON.parse(snapshot.plan(operation === "write", source, false));
    const decoder = new TextDecoder("utf-8", { fatal: true, ignoreBOM: true });
    const output =
      operation === "write" ? plan.edits.map(({ path, bytes }) => [path, decoder.decode(Uint8Array.from(bytes))]) : [];
    return { ...plan, files: Object.fromEntries(output) };
  } finally {
    snapshot.free();
  }
}
