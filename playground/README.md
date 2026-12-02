# Work with citation metadata in the browser

[Open the playground](https://simonvanlierde.com/citesync/) to generate, validate and sync citation metadata without installing Python.
Local files stay in the browser and aren't saved between visits. You need a network connection to load the converter.

## Paste a file or enter project details

In **Use a file**, paste, drop or open one metadata file, up to 1 MB.
If the playground detects the wrong format, select the input filename yourself.
Choose **Try an example** to see a generated citation, or **Enter details** to start without a file.

The playground reads [citation files](../docs/formats.md) and package metadata from Python,
Rust, JavaScript, R, Julia, PHP, Java, Typst and Quarto. It doesn't execute package code, follow repository links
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

**All citation files (.zip)** preserves filenames. If your browser saves
`.zenodo.json` without the leading dot, rename it or use the ZIP.
If copying is unavailable, download the file instead.

## Validate one file or a batch

Open **Validate metadata** and select files or paste a document. Give the pasted document its correct filename so CiteSync can select its format.
Choose JSON, JSON Lines or SARIF and select **Validate local files**.
To check a document already online, enter a public HTTPS URL and select **Fetch and validate**. This sends the URL to the CiteSync API.

## Check or update a repository

Open **Check or update a repository** and add files, including your CiteSync config if you use one.
You can add files from multiple folders. Edit each path relative to the repository root.
Check consistency, preview updates, create a `CITATION.cff`, export a citation, or inspect the effective config.
Add tag names for release-version checks. Download replacement files or a patch after previewing updates.
Nothing writes back to the checkout. Use the [CLI or pre-commit hook](../docs/getting-started.md) to check the whole checkout or apply changes in place.

## Cite an identifier

Open **Cite a public identifier** to look up a DOI, arXiv ID, OpenAlex work ID or public GitHub URL. The CiteSync API contacts the providers.
Select **Include source responses** to download a capture. To repeat a lookup without contacting a provider, choose the saved capture or a report from `citesync cite --json --capture` and enter the same identifier.

## Browse rules and fields

Open **Browse rules** to list all rules, or enter an ID to see what the rule checks and how to fix the finding.

Open **Field lookup** to search for a CodeMeta term or field path across six formats.
The lookup uses the pinned field mapping and works even when the converter hasn't loaded.
See [supported files](../docs/formats.md) for what citesync can write.

## Run locally

From a development checkout, run `just playground` and open <http://127.0.0.1:8468>.
The build downloads locked Python wheels. It serves the browser tool and documentation from `site/`.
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
