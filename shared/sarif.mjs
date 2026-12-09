/** @param {string} path */
export function encodeSarifPath(path) {
  return path.split("/").map(encodeURIComponent).join("/");
}
