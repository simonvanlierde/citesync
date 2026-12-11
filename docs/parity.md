# What runs where

The [current HTTP API guide](../api/README.md) lists the routes that the hosted Worker serves. The [OpenAPI description](https://simonvanlierde.com/citesync/api/v1/openapi.json) defines the current request and response fields.

The Python HTTP API column below is historical. Routes retired at the switch to Rust return 404 on the hosted Worker.

The [Rust integration preview](rust-preview.md) changes the local repository contract. The [Playground guide](../playground/README.md) lists its supported inputs. Fetch and online citation still use the hosted API. The Rust Playground can download a citation capture but cannot replay one in the browser.

## Python release

Compare inputs at the same CiteSync version, with the same filenames, configuration and tags.

| Capability | Before | Python CLI | Python Playground | Python HTTP API (historical) |
| --- | --- | --- | --- | --- |
| Generate citations and package templates, edit imported details or an incomplete draft, review name splits, bundle citation files | Playground | `citesync generate request.json` (or `-` for stdin) | Use a file or Enter details | `POST /generate` |
| Lint supported metadata independently, one file or a batch, with lines and columns when available | CLI (batch). Playground and API (one file). | `citesync lint FILE ...` or a directory or path list | Live findings or Validate a batch | `POST /validate` with a file map, or `POST /lint` for one raw file |
| Fetch and lint an HTTPS record | Playground and API | `citesync lint-url URL` | More → Fetch from a URL | `GET /lint?url=…` |
| Compare repository files, including required fields, configured exports, dataset metadata and version tags | CLI | `citesync check` | Check or update a repository → Check consistency | `POST /check` |
| Synchronize metadata, preview or apply edits, report fixed, remaining and skipped fields | CLI | `citesync write --diff` or `citesync write` | Check or update a repository → Preview updates | `POST /write`, then apply locally |
| Initialize `CITATION.cff`, review name splits and omissions | CLI | `citesync init --diff`, `--json` or `citesync init` | Check or update a repository → Create CITATION.cff | `POST /init` |
| Export a citation from the project source | CLI. Playground generated a bundle from one input. | `citesync export --format FORMAT` | Check or update a repository → Export a citation | `POST /export` |
| Inspect effective configuration and its origin | CLI | `citesync config --json` | Check or update a repository → Show effective config | `POST /config` |
| Resolve a DOI, arXiv ID, public GitHub URL or OpenAlex work ID. Select a preferred citation, attach evidence, capture or replay responses. | CLI | `citesync cite` | Cite a public identifier or open a saved capture | `POST /cite` |
| List and explain rules | CLI list and explain. API list only. | `citesync rules` and `citesync explain RULE` | Browse rules | `GET /rules` and `POST /explain` |
| Find a term or path in the pinned mapping | Playground | `citesync lookup QUERY` | Find a field in another format | `POST /lookup` |

## Bring the same inputs

- Generation takes a supported filename and UTF-8 text, or structured project details. `edit` returns details for the form, `draft` saves an incomplete form as CodeMeta, `names` supplies corrections in review order, and `archive` adds a ZIP of the citation files.
- Repository commands take a checkout in the CLI. In the Playground and API, supply the relevant files with their paths relative to its root. Include `citesync.toml` or the project `pyproject.toml` if the checkout uses it. Include tag names for release-version checks. Include files referred to by the config, even if they don't have standard names. No files are discovered outside the supplied set. Explicit-input repository operations accept up to 64 supplied files, 50 path entries per configuration collection and a 1 MB result.
- Use the normal authenticated checkout or download workflow for a private repository. Select the needed files from that checkout in the Playground, where they stay in the browser, or pass them deliberately to an API instance you trust. Do not send Git credentials, signed URLs or `.git` data. A hosted preview returns a patch for your checkout. It never writes to the remote repository. Check the patch with `git apply --check citesync.patch` before applying it.
- Cite accepts public provider identifiers. Replay uses captured response bodies rather than the network. The browser's online Cite and URL validation actions send the identifier or URL to the API. The CLI's `lint-url` does the same. The CLI's `cite` contacts providers directly.

## What the tests compare

- [Generation and batch validation](../tests/test_surface_parity.py) compare the same inputs across the CLI, browser's Python entry point and HTTP handlers. Generation compares files, name review, notes, findings and the archive. Validation includes import-only formats and compares JSON, JSON Lines and SARIF.
- [Repository operations](../tests/test_repository_parity.py) compare findings, effective config, exports, replacement files and unified diffs with the CLI using the same project files and tags.
- [Citation capture and replay](../tests/test_cite_request.py) compare citations and provenance from the same captured bytes. Live providers can change their answers and retrieval times.
- [API tests](../tests/test_api.py) keep the raw CodeMeta POST, URL lint, rules, OpenAPI and conditional request behavior covered. [OpenAPI tests](../tests/test_openapi_operations.py) validate requests and results against the published schemas.
- [Browser tests](../playground/workflows.spec.mjs) now exercise local validation and repository previews in the Rust preview and check which inputs reach the API. The Rust CLI tests exercise offline replay of API, Playground and CLI captures.

The Python CLI has directory search, symlinks, in-place writes, pre-commit hooks, GitHub annotations and terminal output. The browser offers file selection, editing and downloads. The HTTP API has body limits, rate limits and OpenAPI. These are interface features around the same checks, file contents and patches. Structured reports are available on all three interfaces.
