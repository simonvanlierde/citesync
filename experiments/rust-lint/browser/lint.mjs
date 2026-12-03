import init, { lint_json } from "./pkg/citesync_rust.js";

const filename = document.querySelector("#filename");
const input = document.querySelector("#input");
const button = document.querySelector("#lint");
const status = document.querySelector("#status");
const output = document.querySelector("#report");

try {
  await init();
  status.textContent = "Ready";
  button.disabled = false;
  button.addEventListener("click", () => {
    try {
      const result = JSON.parse(lint_json(filename.value, input.value));
      output.textContent = JSON.stringify(result.report, null, 2);
      status.textContent = result.exit ? "Lint found errors" : "Lint finished without errors";
      performance.mark("lint-complete");
    } catch (error) {
      output.textContent = "";
      status.textContent = `Lint could not finish: ${error.message}`;
    }
  });
} catch {
  status.textContent = "The checker could not load. Check that the Wasm build is served with this page.";
}
