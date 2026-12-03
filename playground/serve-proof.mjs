import { readFile } from "node:fs/promises";
import { createServer } from "node:http";
import { extname, resolve, sep } from "node:path";

const root = resolve(process.env.PLAYGROUND_DIR ?? "playground");
const types = {
  ".html": "text/html",
  ".mjs": "text/javascript",
  ".js": "text/javascript",
  ".wasm": "application/wasm",
};
createServer(async (req, res) => {
  try {
    const path = resolve(root, `.${new URL(req.url, "http://localhost").pathname.replace(/\/$/, "/index.html")}`);
    if (!path.startsWith(root + sep)) throw new Error("outside root");
    const bytes = await readFile(path);
    const content = extname(path) === ".html" ? bytes.toString("utf8").replace("<!-- examples -->", "{}") : bytes;
    res.writeHead(200, { "content-type": types[extname(path)] ?? "application/octet-stream" });
    res.end(content);
  } catch {
    res.writeHead(404);
    res.end();
  }
}).listen(8476, "127.0.0.1");
