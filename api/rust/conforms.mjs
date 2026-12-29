import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const spec = JSON.parse(readFileSync(new URL("./openapi-v1.json", import.meta.url), "utf8"));
const resolve = (ref) =>
  ref
    .slice(2)
    .split("/")
    .reduce((node, key) => node[key], spec);
const isObject = (value) => typeof value === "object" && value !== null && !Array.isArray(value);
const typed = {
  array: Array.isArray,
  boolean: (value) => typeof value === "boolean",
  integer: Number.isInteger,
  null: (value) => value === null,
  object: isObject,
  string: (value) => typeof value === "string",
};
const passes = (schema, value) => {
  try {
    check(schema, value, "");
    return true;
  } catch (error) {
    if (error instanceof assert.AssertionError) return false;
    throw error;
  }
};

// The JSON Schema keywords the description uses for responses. A new one must be added here, not ignored.
const keywords = {
  $defs() {},
  contentEncoding() {},
  description() {},
  format() {},
  title() {},
  $ref: (ref, value, at) => check(resolve(ref), value, at),
  additionalProperties(schema, value, at, { properties = {} }) {
    for (const key of Object.keys(isObject(value) ? value : {}))
      if (!Object.hasOwn(properties, key)) check(schema, value[key], `${at}/${key}`);
  },
  allOf(schemas, value, at) {
    for (const schema of schemas) check(schema, value, at);
  },
  const: (expected, value, at) => assert.deepEqual(value, expected, at),
  enum: (values, value, at) => assert.ok(values.includes(value), `${at}: ${value} is not in the enum`),
  items(schema, value, at) {
    if (Array.isArray(value)) for (const [index, item] of value.entries()) check(schema, item, `${at}/${index}`);
  },
  maxItems: (most, value, at) => assert.ok(!Array.isArray(value) || value.length <= most, at),
  maxProperties: (most, value, at) => assert.ok(!isObject(value) || Object.keys(value).length <= most, at),
  minimum: (least, value, at) => assert.ok(typeof value !== "number" || value >= least, at),
  oneOf: (schemas, value, at) =>
    assert.equal(schemas.filter((schema) => passes(schema, value)).length, 1, `${at}: oneOf`),
  pattern: (pattern, value, at) => assert.ok(typeof value !== "string" || new RegExp(pattern, "u").test(value), at),
  properties(schemas, value, at) {
    for (const [key, schema] of Object.entries(schemas))
      if (isObject(value) && Object.hasOwn(value, key)) check(schema, value[key], `${at}/${key}`);
  },
  propertyNames(schema, value, at) {
    for (const key of Object.keys(isObject(value) ? value : {})) check(schema, key, `${at}/${key}`);
  },
  required(keys, value, at) {
    for (const key of isObject(value) ? keys : []) assert.ok(Object.hasOwn(value, key), `${at} has no ${key}`);
  },
  type: (types, value, at) =>
    assert.ok(
      [types].flat().some((type) => typed[type](value)),
      `${at} is not ${types}`,
    ),
};

function check(schema, value, at) {
  for (const [keyword, setting] of Object.entries(schema)) {
    if (!Object.hasOwn(keywords, keyword)) throw new Error(`conforms.mjs does not know the keyword ${keyword}`);
    keywords[keyword](setting, value, at, schema);
  }
}

/** Assert that the description covers a response: its status, headers, media type and body. */
export async function assertConforms(path, method, response) {
  const { status, headers } = response;
  const { get, post } = spec.paths[path] ?? {};
  const operation = { GET: get, HEAD: get, POST: post }[method];
  let documented = operation?.responses[status];
  if (!spec.paths[path]) documented = spec.components.responses.NotFound;
  else if (!operation) documented = spec.components.responses.MethodNotAllowed;
  const at = `${method} ${path} ${status}`;
  assert.ok(documented, `${at} is not described`);
  if (!operation) assert.equal(status, spec.paths[path] ? 405 : 404, at);

  const success = status < 400;
  for (const name of ["ETag", "Retry-After", "Allow", ...(success ? ["Cache-Control"] : [])])
    assert.equal(headers.has(name), Object.hasOwn(documented.headers ?? {}, name), `${at}: ${name}`);
  for (const [name, header] of Object.entries(documented.headers ?? {})) {
    const { schema } = header.$ref ? resolve(header.$ref) : header;
    const value = headers.get(name);
    check(schema, schema.type === "integer" ? Number(value) : value, `${at}: ${name}`);
  }

  const text = await response.text();
  if (method === "HEAD" || !documented.content) {
    assert.equal(text, "", at);
    return;
  }
  const { schema } = documented.content[headers.get("content-type")] ?? {};
  assert.ok(schema, `${at}: ${headers.get("content-type")} is not described`);
  const body = JSON.parse(text);
  check(schema, body, at);
  if (!success) assert.equal(body.status, status, at);
  for (const line of body.jsonl?.trimEnd().split("\n") ?? [])
    check({ $ref: "#/components/schemas/Output/$defs/jsonl_record" }, JSON.parse(line), `${at} jsonl`);
}
