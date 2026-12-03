# Check metadata and generate citations in the browser

[Open the playground](https://simonvanlierde.com/citesync/) to check project metadata and make citation files without installing Python.
Opened files, pasted text and form details stay in the browser and aren't saved between visits. The converter loads from the same site and runs locally. **Fetch** sends a public address to the CiteSync API. **Cite a public identifier** sends the identifier.

## Paste a file or enter project details

In **Use a file**, paste, drop or open one metadata file, up to 1 MB.
If the playground detects the wrong format, select the input filename yourself.
The playground opens with Radium Atlas, a fictional project credited to Marie Skłodowska-Curie. Each example uses the package name `radiumatlas`. You can edit and export the example. The playground asks before replacing a draft. To start from a blank form, choose **More** then **Clear**. Select **Enter details**.

The Rust playground reads CFF, CodeMeta, Zenodo, PEP 621, Cargo, npm, and installed Python metadata (`METADATA` and `PKG-INFO`). It does not execute package code or follow repository links.

Use the earlier Python release for Java, Julia, PHP, R, Typst, Quarto, RO-Crate, and Croissant inputs. They are not available in this playground.

## Review author names

If the playground splits an imported name incorrectly, open **Author names** below the preview to fix it.
Corrections update the preview. If you enter names in the form, give the name parts
as you want them to appear.

Keep the original file if you switch to editing imported details in the form. Not every field
can be carried over. Review **What changed or could not be converted** before using the result.

## Copy or download the results

Choose a format under **Output file**, then select **Copy file** or **Download file**.
The [export guide](../docs/export.md) describes the citation formats, including
`CITATION.cff`, `codemeta.json`, BibTeX and CSL-JSON. Package manifest downloads are
templates, so add your build settings and dependencies before use.

**Citation ZIP** preserves filenames. If your browser saves
`.zenodo.json` without the leading dot, rename it or use the ZIP.
If copying is unavailable, download the file instead.

## Check a metadata file

Findings and citation files update from the same source. Expand the findings row
below the editor to see each finding and download the report. The playground checks
your draft after a short pause. Press Ctrl/⌘ + Enter to check it now. Select a line
number in **Findings** to jump to that line in the file.

[`citesync lint`](../docs/check.md#lint-many-files) checks CodeMeta property names,
value types and Role references. For other formats, it reports parse and import
problems. It doesn't check required fields or validate the full schema.

To check a published record, choose **More** then **Fetch from a URL**. Enter
its address and choose **Fetch**. The citesync service retrieves up to 100 kB of metadata and places
it in the editor. If that fails, open the address in your browser and paste the metadata.
Don't fetch an address that holds a token or password. The service receives the
address, and the playground adds it to the page link when the fetch succeeds.
A link ending in `#validate=url:` and the encoded address fills in the field
without starting a fetch.

**Copy findings** copies a plain-text summary. **Download findings (.jsonl)**
saves one JSON Lines record with the filename and findings. The browser only offers a source jump when it can identify a line. Source jumps do not change the report.

A local build has no Fetch service. Browser tests simulate it.

Under **More metadata tools**, open **Validate a batch** for multiple files. Choose JSON, JSON Lines or SARIF and select
**Validate local files**. The batch also runs in your browser.

## Check or update a repository

Open **Check or update a repository** and add files, including your citesync config if you use one.
You can add files from multiple folders. Edit each path relative to the repository root.
Check consistency, create a `CITATION.cff` preview, or export a citation. For inherited Cargo metadata, add the workspace manifest and enter its path. Preview updates only for files listed in `[managed]`. Download the replacements or the JSON report. Effective-config views, release-tag checks, and advanced dataset comparisons are not available in the browser.

Nothing writes back to the checkout. Use the [CLI or pre-commit hook](../docs/getting-started.md) to check the whole checkout or apply changes in place.

## Cite an identifier

Open **Cite a public identifier** to look up a DOI, arXiv ID, OpenAlex work ID or public GitHub URL. The citesync API contacts the providers.
Select **Include source responses** to download a capture. The Rust playground does not replay saved captures offline.

## Browse rules and fields

Open **Browse rules** to list all rules, or enter an ID to see what the rule checks and how to fix the finding.

Open **Find a field in another format** to search for a CodeMeta term or field path across six formats.
The table lists paths by filename. If several terms match, select one to see its paths.
The lookup uses the pinned mapping
and works even when the converter hasn't loaded.
See [supported files](../docs/formats.md) for what citesync can write.

## Use citesync in a repository

The main workbench reads one source file at a time. Copy the check command to compare
metadata files in your repository. The section also links to [pre-commit](../README.md#pre-commit-hook)
and [GitHub Actions](../docs/getting-started.md#run-in-github-actions) setup.

## Use the HTTP API

To check metadata or generate citations from a script, use the HTTP API. The [API guide](../api/README.md) has curl examples and limits. The [OpenAPI description](https://simonvanlierde.com/citesync/api/v1/openapi.json) defines the requests and responses.

## Run locally

From a development checkout, install the locked Node dependencies and the `wasm-bindgen` CLI version in `Cargo.lock`. Run `just playground` and open <http://127.0.0.1:8468>.

Run `just playground-build` for the Python-free app build. The native CLI generates the samples from one record. Node stages the app and Wasm in `site/`. The separate `just docs` recipe adds documentation with Zensical.
The local static server has no API. Fetch and online citation use the hosted API on the deployed playground.
To build only the documentation, run `just docs`. Edit the original Markdown, not the staged copy in `_docs-source/`.

## Check

`just playground-check` builds the site, then runs the browser tests. In a checkout with the
[development dependencies](../README.md#development) and Playwright's browsers installed, run:

```sh
just playground-check
```

Playwright tests Chromium, Firefox and WebKit. The Rust proof blocks uploads and remote processing. Set `CHROME_PATH` to use a different Chromium executable in the full browser suite. Screenshots and retained traces are in `test-results/`.
`just playground-check --project=chromium` runs one engine.

To test the shipped Fetch and Cite forms against the current API, run this after building the app:

```sh
CITESYNC_LIVE_API=1 pnpm run test:browser:rust -- rust-hosted.spec.mjs --workers=1
```

The test forwards only a pinned public CFF URL and a public DOI to the hosted API. It checks the forms and exact citation and capture downloads without changing the app's same-origin policy. The regular browser suite does not contact the hosted API.

## Publish

The [Rust proof workflow](../.github/workflows/rust-playground.yml) builds the app and docs and uploads `rust-pages-preview`. The artifact is a static GitHub Pages preview and does not deploy a site or a Worker. To serve the artifact locally, set `PLAYGROUND_DIR` to the extracted directory and run `node playground/serve-proof.mjs`. A different public origin also needs the same-origin API paths before Fetch and Cite will work there. Do not weaken the content security policy to add them.

The [Pages workflow](../.github/workflows/pages.yml) still publishes the existing site. Prepare the release in a Rust checkout with an empty `site/` directory. Keep the previous archive and rollback directory outside `site/`.

1. Save the last successful production `github-pages` artifact outside Actions retention. Record its commit and archive SHA-256. Extract it as the rollback site. Check that its entry page and content-hashed assets match production.
2. Copy the previous `assets/` directory into `site/`. Run `just playground-build` and `just docs`. The app adds its new hash without deleting the old directory. Only the old page references the previous runtime files.
3. Check that the old hashed files still match the rollback copy byte for byte. Test the candidate's docs URLs, anchors, offline processing and live form contracts. Keep `/citesync/` and its same-origin API paths unchanged.
4. Copy the candidate's `assets/` into the rollback directory. Test that it serves the old entry page and the new Wasm at its original URL. Keep both staged sites.
5. After approval, use the GitHub Pages artifact upload and deploy jobs to publish the tested candidate from the release commit. If Pages needs to roll back, publish the staged rollback directory through the same jobs. Neither step changes or redeploys the Worker.

## Social card

Both builds use the [1200 × 630 social card](og.png), rendered from
[docs/og-card.html](../docs/og-card.html). The card shows an excerpt of the
`CITATION.cff` generated from its example. After editing the HTML, run
`just og-card` to regenerate the image and update its cache key. It uses Playwright’s Chromium.
