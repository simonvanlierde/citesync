# HTTP API

The citesync API lints metadata and looks up citations for scripts and integrations. It runs at `https://simonvanlierde.com/citesync/api/v1/` on the same Rust engine as the CLI and Playground. See [what runs where](parity.md) for the CLI and Playground equivalents.

## Endpoints

Paths are relative to `/citesync/api/v1/`. The [OpenAPI description](https://simonvanlierde.com/citesync/api/v1/openapi.json) defines the request and response fields.

| Request | Input and result |
| --- | --- |
| `POST /validate` | A `files` map of names to UTF-8 text. Returns a JSON lint report, or choose `format: "jsonl"` for a `jsonl` string or `format: "sarif"` for a SARIF object. |
| `GET /lint?url=…` | Fetches and lints a public HTTPS record. URL-encode the URL. Uses the filename in the URL, such as `CITATION.cff` or `citation.cff`, or defaults to CodeMeta. An optional `filename` overrides that choice. Findings name the URL. `citesync lint-url` calls this. |
| `POST /lint` | Lints a UTF-8 metadata body, defaulting to CodeMeta. Pass `?filename=` to select another format and name it in findings. |
| `GET /source?url=…` | Returns the public record as UTF-8 text with a supported filename hint, or null if none is known. The Playground's Fetch checks the returned file locally. |
| `POST /cite` | An `identifier` and optional `format`, `preferred`, `openalex`, `capture` or `replay`. Returns the citation and provenance. `citesync cite` and the Playground's Cite call this. |
| `GET /rules` | List the lint rules. |
| `GET /`, `GET /openapi.json` | Read the OpenAPI 3.1 description. |

Generate and export run locally in the CLI and Playground, with no API call.

The source route uses the same URL, file-size and rate limits as lint. Its response is not cached.

Both `/lint` methods accept JSON, JSON-LD, YAML, TOML, XML and plain text.
GET also accepts media types ending in `+json` or `+xml`, except XHTML.
`application/octet-stream` is accepted when the filename is supplied or inferred from the URL.

A lint report holds about 200 kB of findings about CodeMeta keys and types. Past that it leaves the rest out, but still counts them, so `summary` gives the true number of errors, warnings and info findings. It also says how many it left out in `omitted`, which is absent from a complete report:

- JSON: `summary.omitted`.
- JSON Lines: `omitted` on the line of the file.
- SARIF: `runs[0].properties.omitted`.

[`citesync lint`](check.md#lint-many-files) and the Playground have no such limit.

Except for raw `/lint`, send JSON POST bodies with `Content-Type: application/json`. Validation accepts at most 64 files.

## Examples

```sh
curl -sG https://simonvanlierde.com/citesync/api/v1/lint \
  --data-urlencode 'url=https://hssi.hsdcloud.org/api/view/software/geospacelab/?view=jsonld'
curl -s -H 'content-type: application/yaml' --data-binary @CITATION.cff \
  'https://simonvanlierde.com/citesync/api/v1/lint?filename=CITATION.cff'
curl -s -H 'content-type: application/json' --data '{"identifier":"10.7717/peerj-cs.86"}' \
  https://simonvanlierde.com/citesync/api/v1/cite
```

## Status codes

A successful operation returns 200 even if its findings include errors. HTTP request or operation failures use `application/problem+json`.

| Status | When |
| ---: | --- |
| 400 | A request is malformed or an operation cannot use its inputs. For cite, that includes a repository CITATION.cff or codemeta.json that citesync cannot read, an identifier with no record, and any unreadable response in a replay. URL lint requires one HTTPS URL on a public DNS host with the default port and no credentials. |
| 404 | The path is not one of the endpoints above. |
| 405 | The method is unsupported. `Allow` lists supported methods. |
| 413 | A body exceeds 100 kB, or 6 MB for cite. A CITATION.cff sent to lint may be at most 20 kB, and the CITATION.cff files in one validate request at most 20 kB together, because linting them takes more CPU time than the hosting plan allows. The same applies to a repository CITATION.cff in a cite replay, and to replayed responses that hold more values than the hosted limit allows. Use [`citesync lint`](check.md#lint-many-files) or the [Playground](https://simonvanlierde.com/citesync/) for larger files; neither has this limit. |
| 415 | The body has an unsupported media type or charset. Use UTF-8. |
| 429 | Over 20 operations a minute from one IPv4 address or IPv6 /64. `Retry-After` says when to retry. |
| 500 | The operation failed unexpectedly. |
| 502 | Lint could not use the fetched record, for example one over 100 kB or a CITATION.cff over 20 kB, or a citation provider failed, rate-limited the service, or sent a response citesync cannot read: not JSON or Atom, an OpenAlex record without the objects and lists it should hold, a GitHub answer without a commit, more than 4 MB or more values than the hosted limit allows, or a repository CITATION.cff over 20 kB. A provider record that parses but holds a field citesync cannot use, such as text where it expects a list of authors, gives 400. |
| 504 | The lint fetch or citation lookup exceeded its 10-second network deadline. |

## Citations

Online citation fetches use the existing public providers only, with no redirects. The Worker reads up to 4 MB of provider responses in a request, with at most 150,000 JSON or XML marks (`,`, `:`, `[`, `{` and `<`), because small values take far more memory than their size. DataCite's name parts for an arXiv citation are optional: the Worker waits up to 3 seconds for them, then cites without them. GitHub limits unauthenticated calls per address, and Cloudflare shares its outgoing addresses, so a GitHub citation can fail with 502 and work on a retry. To replay a citation, submit the returned `capture` object as `replay` with the original identifier. Replay checks the mapping and response hashes. Cite returns the same versioned report as `citesync cite --json`. The [citation guide](cite.md) describes the equivalent CLI commands.

## Caching and privacy

Operations use `Cache-Control: no-store`. The rules and OpenAPI can be cached for one hour. Send `If-None-Match` with a GET to receive 304 if the `ETag` is unchanged; the 304 carries the same `Cache-Control` as the 200. For URL lint, the Worker still fetches the source before comparing the tag. Any origin can call the API without credentials and read `ETag` and `Retry-After`. Invocation logs and traces are off.
