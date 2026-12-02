# Generate citation files in the browser

[Open the playground](https://simonvanlierde.com/citesync/) to generate citation files without installing Python.
Opened files, pasted text and form details stay in the browser and aren't saved between visits. **Fetch** in
**Validate** sends the address you enter to the citesync service. You need a network connection to load the converter.

## Paste a file or enter project details

In **Use a file**, paste, drop or open one metadata file, up to 1 MB.
If the playground detects the wrong format, select the input filename yourself.
Choose **Try an example** to see a generated citation, or **Enter details** to start without a file.

The playground reads [citation files](../docs/formats.md) and package metadata from Python,
Rust, JavaScript, R, Julia, PHP and Java. It doesn't execute package code, fetch repository links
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

## Check a metadata file

In **Validate metadata**, paste, open or drop any supported citation or package metadata file (auto-detected or chosen in the format picker) and choose **Validate** (or press Ctrl/⌘ + Enter) to see the
[`citesync lint`](../docs/check.md#lint-many-files) findings, grouped by severity. Each finding links to its rule.
**Try an example** loads a CodeMeta record with one error and two warnings. Lint checks property names, value types
and Role references on CodeMeta, and parse/import findings on other supported formats. It doesn't check required fields or validate full JSON-LD.

To check a published record, enter its address and choose **Fetch**. This sends the address to the citesync
service, which downloads the record and lints it. If that fails, open the address, copy the JSON and paste it.
Don't fetch an address that holds a token or password: the service receives it, and after a check it
also appears in the page's link.
A link ending in `#validate=url:` and the encoded address opens the tab with the address filled in; it
doesn't fetch until you choose **Fetch**.

**Copy findings** copies a plain-text summary, and **Download findings (.jsonl)** saves the run as one line of `citesync lint --format jsonl` output.
In a local build there is no service, so **Fetch** always fails; the browser tests stub it.

## Look up a field

Open **Field lookup** to search for a CodeMeta term or field path across six formats.
The lookup uses the pinned field mapping and works even when the converter hasn't loaded.
See [supported files](../docs/formats.md) for what citesync can write.

## Use citesync in a repository

The playground reads one file at a time. Use the [CLI or pre-commit hook](../docs/getting-started.md)
to check files against each other or update them as the repository changes.

## Run locally

From a development checkout, run `just playground` and open <http://127.0.0.1:8468>.
The build downloads locked Python wheels. It serves the browser tool and documentation from `site/`.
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
