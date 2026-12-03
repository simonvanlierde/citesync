# Check metadata and generate citations in the browser

[Open the playground](https://simonvanlierde.com/citesync/) to check project metadata and make citation files without installing Python.
Opened files, pasted text and form details stay in the browser and aren't saved between visits. **Fetch** sends a public address and online citation lookup sends a public identifier to the citesync service. The converter downloads from `cdn.jsdelivr.net`, so you need a network connection to load it.

## Paste a file or enter project details

In **Use a file**, paste, drop or open one metadata file, up to 1 MB.
If the playground detects the wrong format, select the input filename yourself.
The playground opens with Radium Atlas, a fictional project credited to Marie Skłodowska-Curie. Each example uses the package name `radiumatlas`. You can edit and export the example. The playground asks before replacing a draft. To start from a blank form, choose **More** then **Clear**. Select **Enter details**.

The playground reads [citation files](../docs/formats.md) and package metadata from Python,
Rust, JavaScript, R, Julia, PHP, Java, Typst and Quarto, as well as RO-Crate and Croissant records. It doesn't execute package code, follow repository links
or use settings embedded in your input file.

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
saves one line of `citesync lint --format jsonl` output. Source jumps are shown in
the playground only when a location is known and do not change the report.

A local build has no Fetch service. Browser tests simulate it.

Under **More metadata tools**, open **Validate a batch** for multiple files. Choose JSON, JSON Lines or SARIF and select
**Validate local files**. The batch also runs in your browser.

## Check or update a repository

Open **Check or update a repository** and add files, including your citesync config if you use one.
You can add files from multiple folders. Edit each path relative to the repository root.
Check consistency, preview updates, create a `CITATION.cff`, export a citation, or inspect the effective config.
Add tag names for release-version checks. Download replacement files or a patch after previewing updates.
Nothing writes back to the checkout. Use the [CLI or pre-commit hook](../docs/getting-started.md) to check the whole checkout or apply changes in place.

## Cite an identifier

Open **Cite a public identifier** to look up a DOI, arXiv ID, OpenAlex work ID or public GitHub URL. The citesync API contacts the providers.
Select **Include source responses** to download a capture. To repeat a lookup without contacting a provider, choose the saved capture or a report from `citesync cite --json --capture` and enter the same identifier.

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

From a development checkout, run `just playground` and open <http://127.0.0.1:8468>.
The build downloads locked Python wheels. It generates the playground samples from one record and uses the same writers as the converter where available. It serves the browser tool and documentation from `site/`.
The local static server has no API, so run URL validation and online citation on the deployed playground.
To build only the documentation, run `just docs`. Edit the original Markdown, not the staged copy in `_docs-source/`.

## Check

`just playground-check` builds the site, then runs the browser tests. In a checkout with the
[development dependencies](../README.md#development) and Playwright's browsers installed, run:

```sh
just playground-check
```

Playwright tests Chromium, Firefox and WebKit. Conversion tests need access to jsDelivr. Set `CHROME_PATH` to use a different
Chromium executable. Screenshots and retained traces are in `test-results/`.
Extra arguments reach Playwright: `just playground-check --project=chromium` runs one engine.

## Publish

The [Pages workflow](../.github/workflows/pages.yml) builds and tests the combined
site. It deploys the build from `main`. See the `playground-browser-results`
artifact for browser screenshots from pull requests.

## Social card

Both builds use the [1200 × 630 social card](og.png), rendered from
[docs/og-card.html](../docs/og-card.html). The card shows an excerpt of the
`CITATION.cff` generated from its example. After editing the HTML, run
`just og-card` to regenerate the image and update its cache key. It uses Playwright’s Chromium.
