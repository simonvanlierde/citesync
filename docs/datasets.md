# Keep software and dataset metadata separate

This page describes the v0.10.0 Python CLI. For the Rust CLI, see
[Getting started](getting-started.md) and [what runs where](parity.md).

Use a separate CodeMeta file when your data has a different licence from your software. citesync can copy shared release fields and keep the two licences separate.

## Configure dataset CodeMeta

Start with a `CITATION.cff` that describes the software. Add these settings to `citesync.toml` or your existing [configuration](config.md):

```toml
dataset-codemeta = "dataset.codemeta.json"
dataset-license = "CC-BY-4.0"
```

Replace `CC-BY-4.0` with the dataset's actual licence. Use an SPDX identifier, expression or licence URL.

Preview the changes:

```sh
citesync write --diff
```

The preview exits 1 when it would change files. Review its output, then write and check the files:

```sh
citesync write && citesync check
```

The resulting file declares `https://schema.org/Dataset`. Its path must differ from every software input and export.

The default dataset path is `dataset.codemeta.json` when you set only `dataset-license`. An existing file with that name is discovered automatically. Without `dataset-license`, the dataset uses the source licence.

This file derives shared release details from the source. If the dataset has its own title, authors, version or release date, maintain its metadata independently instead of overwriting it from the software record.

## Require release details

Add requirements for values that your release needs:

```toml
required-fields = { "dataset.codemeta.json" = ["name", "author", "license", "version"] }
```

Use the configured dataset path if it differs from this example. Run `citesync check` again. A missing or empty normalized value reports `required-field-missing` and exits 1, even when the software source also lacks it.

See [required fields](config.md#require-values-in-selected-files) for supported terms.

## Use the file with sourceledger

For an existing [sourceledger](https://github.com/simonvanlierde/sourceledger) project configured to produce RO-Crate or Croissant metadata, pass the dataset file explicitly:

```sh
sourceledger release release/ --codemeta dataset.codemeta.json
```

Choose a new output directory for each release. To check generated files, list them under `manifests`:

```toml
manifests = ["release/ro-crate-metadata.json", "release/croissant.json"]
```

That list replaces the default manifest discovery. Include any package manifests you also want checked, and list only release files that sourceledger generated. Then run:

```sh
citesync check
```

citesync compares these files with the source and the configured dataset licence. It never rewrites RO-Crate or Croissant files. When they are stale, update the source, run `citesync write`, then generate a new sourceledger release. See [dataset file support](formats.md#dataset-files) for parsing limits.
