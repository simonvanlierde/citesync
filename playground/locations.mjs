// Only link a term to the editor when its exact JSON property name is unambiguous.
export function propertyLines(source, terms) {
  const wanted = new Set(terms);
  const found = new Map();
  if (!wanted.size) return found;
  let line = 1;
  let newline = source.indexOf("\n");
  for (const match of source.matchAll(/("(?:\\.|[^"\\])*")(\s*:)?/g)) {
    if (!match[2]) continue;
    let key;
    try {
      key = JSON.parse(match[1]);
    } catch {
      continue;
    }
    if (!wanted.has(key)) continue;
    while (newline !== -1 && newline < match.index) {
      line++;
      newline = source.indexOf("\n", newline + 1);
    }
    found.set(key, found.has(key) ? undefined : line);
  }
  return found;
}
