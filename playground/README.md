# Check metadata and generate citations in the browser

[Open the playground](https://simonvanlierde.com/citesync/) to check project metadata and make citation files without installing anything.
Opened files, pasted text and form details stay in the browser and aren't saved between visits. The converter loads from the same site and runs locally. **Fetch** sends a public address to the citesync API. **Cite a public identifier** sends the identifier.

## Paste a file or enter project details

In **Use a file**, paste, drop or open one metadata file, up to 1 MB.
If the playground detects the wrong format, select the input filename yourself.
The playground opens with Radium Atlas, a fictional project credited to Marie Skłodowska-Curie. Each example uses the package name `radiumatlas`. You can edit and export the example. It has no findings; to see what findings look like, choose **Load the example with problems** under the findings. The playground asks before replacing a draft. To start from a blank form, choose **More** then **Clear**. Select **Enter details**.

The Rust playground reads CFF, CodeMeta, Zenodo, PEP 621, Cargo, npm, and installed Python metadata (`METADATA` and `PKG-INFO`). It does not execute package code or follow repository links.

citesync 0.11 does not read Java, Julia, PHP, R, Typst, Quarto, RO-Crate or Croissant files. To convert them, install the [0.10.0 command-line release](../README.md#roll-back-to-0100).

## Review author names

If the playground splits an imported name incorrectly, open **Author names** below the preview to fix it.
Corrections update the preview. If you enter names in the form, give the name parts
as you want them to appear.

Keep the original file if you switch to editing imported details in the form. Not every field
can be carried over. Review the **Notes** under the citation before using the result.

## Copy or download the results

Choose a format in the picker above the citation, then select **Copy** or **Download**.
The [export guide](../docs/export.md) describes the citation formats, including
`CITATION.cff`, `codemeta.json`, BibTeX and CSL-JSON. Package manifest downloads are
templates, so add your build settings and dependencies before use.

**All files (ZIP)** preserves filenames. If your browser saves
`.zenodo.json` without the leading dot, rename it or use the ZIP.
If copying is unavailable, download the file instead.

## Check a metadata file

Findings and citation files update from the same source. The findings list sits
below the editor, and the status line above the two sheets sums it up: for example,
"2 warnings: Fix lines 16 and 17 and they clear." The playground checks your draft
after a short pause. Press Ctrl/⌘ + Enter to check it now. Select a line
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

The tool row above the editor holds the other tools. Open **Validate a batch** for multiple files. Choose JSON, JSON Lines or SARIF and select
**Validate local files**. The batch also runs in your browser.

## Check or update a repository

Open **Check a repository** and add files, including your citesync config if you use one.
You can add files from multiple folders. Edit each path relative to the repository root.
Check consistency, create a `CITATION.cff` preview, or export a citation. For inherited Cargo metadata, add the workspace manifest and enter its path. Preview updates only for files listed in `[managed]`. Download the replacements or the JSON report. Effective-config views, release-tag checks, and advanced dataset comparisons are not available in the browser.

Nothing writes back to the checkout. Use the [CLI or pre-commit hook](../docs/getting-started.md) to check the whole checkout or apply changes in place.

## Cite an identifier

Open **Cite an identifier** to look up a DOI, arXiv ID, OpenAlex work ID or public GitHub URL. The citesync API contacts the providers.
Select **Include source responses** to download a capture. The Rust Playground has no offline replay form. To replay a saved capture without a network connection, use [the CLI](../docs/cite.md#replay-a-citation-offline).

## Browse rules and fields

Open **Rules** to list all rules, or enter an ID to see what the rule checks and how to fix the finding.

Open **Find a field** to search for a CodeMeta term or field path across six formats.
The table lists paths by filename. If several terms match, select one to see its paths.
The lookup uses the pinned mapping
and works even when the converter hasn't loaded.
See [supported files](../docs/formats.md) for what citesync can write.

## Use citesync in a repository

The main workbench reads one source file at a time. Copy the check command to compare
metadata files in your repository. The section also links to [pre-commit](../docs/pre-commit.md)
and [GitHub Actions](../docs/getting-started.md#run-in-github-actions) setup.

## Use the HTTP API

To lint metadata or look up a public citation from a script, use the HTTP API. The [HTTP API guide](../docs/api.md) has curl examples and limits. The [OpenAPI description](https://simonvanlierde.com/citesync/api/v1/openapi.json) defines the requests and responses.
