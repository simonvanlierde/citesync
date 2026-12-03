const cff = /^cff-version\s*:/m;
const python = /^\s*\[project(?:\.[^\]]+)?\]\s*(?:#.*)?$/m;
const cargo = /^\s*\[(?:package|workspace)(?:\.[^\]]+)?\]\s*(?:#.*)?$/m;
const npmKeys = [
  "author",
  "contributors",
  "version",
  "scripts",
  "dependencies",
  "devDependencies",
  "private",
  "repository",
  "license",
];

function mavenRoot(text: string): RegExpExecArray | null {
  let start = 0;
  while (start < text.length) {
    if (/[ \t\r\n]/.test(text[start])) {
      start++;
      continue;
    }
    const opener = text.startsWith("<?", start) ? "<?" : text.startsWith("<!--", start) ? "<!--" : "";
    if (!opener) break;
    const closer = opener === "<?" ? "?>" : "-->";
    const end = text.indexOf(closer, start + opener.length);
    if (end === -1) return null;
    start = end + closer.length;
  }
  return /^<(?:([\w.-]+):)?project(?=[\s/>])([^>]*)>/.exec(text.slice(start));
}

export function detectFormats(text: string): string[] {
  const value = text.replace(/^\uFEFF/, "");
  const project = mavenRoot(value);
  if (project) {
    const namespaces = project[2].matchAll(
      /\sxmlns(?::([\w.-]+))?\s*=\s*(["'])http:\/\/maven\.apache\.org\/POM\/4\.[01]\.0\2/g,
    );
    const modelVersion = /<(?:[\w.-]+:)?modelVersion\s*>\s*4\.[01]\.0\s*<\/(?:[\w.-]+:)?modelVersion\s*>/;
    if (Array.from(namespaces).some((match) => match[1] === project[1]) || modelVersion.test(value)) return ["pom.xml"];
  }
  const found: string[] = [];
  if (/^Metadata-Version:\s*\d+\.\d+\s*$/m.test(value) && /^Name:\s*\S/m.test(value)) found.push("METADATA");
  if (/^Package:\s*\S/m.test(value) && /^(?:Title|Version|Authors@R):/m.test(value)) found.push("DESCRIPTION");
  if (
    !python.test(value) &&
    !cargo.test(value) &&
    (/^\s*uuid\s*=\s*["'][0-9a-fA-F-]{36}["']/m.test(value) ||
      /^\s*\[(?:deps|compat|extras|targets|sources)\]\s*$/m.test(value))
  )
    found.push("Project.toml");
  if (cff.test(value)) found.push("CITATION.cff");
  if (python.test(value)) found.push("pyproject.toml");
  if (cargo.test(value)) found.push("Cargo.toml");
  try {
    const parsed: unknown = JSON.parse(value);
    if (!parsed || Array.isArray(parsed) || typeof parsed !== "object") return found;
    const data = parsed as Record<string, unknown>;
    const contexts = [data["@context"]].flat();
    const codemeta =
      contexts.some(
        (context) =>
          typeof context === "string" &&
          (context.includes("w3id.org/codemeta/") || context === "https://doi.org/10.5063/schema/codemeta-2.0"),
      ) || [data["@type"], data.type].flat().includes("SoftwareSourceCode");
    if (codemeta) found.push("codemeta.json");
    if ("upload_type" in data || "creators" in data) found.push(".zenodo.json");
    if (!codemeta && !("@context" in data) && typeof data.name === "string") {
      if (/^[a-z0-9_.-]+\/[a-z0-9_.-]+$/.test(data.name)) found.push("composer.json");
      else if (npmKeys.some((key) => key in data)) found.push("package.json");
    }
  } catch {
    // Incomplete JSON is left for the filename override rather than guessed.
  }
  return found;
}
