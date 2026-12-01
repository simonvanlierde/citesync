# How `citesync init` works

`citesync init` writes a CITATION.cff for a repo that has none. It reads the files the repo already has: codemeta.json, .zenodo.json and the package manifests (pyproject.toml, Cargo.toml, package.json, typst.toml, _extension.yml), at the root or where the `manifests` setting lists them. It skips what [check](check.md) skips: a file the `files` setting leaves out, and a manifest no one installs, such as a private package.json, unless that leaves no file to read. So CITATION.cff never holds a value that check won't compare, such as a private package.json's `UNLICENSED`. It never reads `ro-crate-metadata.json` or `croissant.json` unless one is the source: sourceledger makes them from codemeta.json. `init` names each manifest it skipped, as `package.json: skipped, "private": true, so it is never published`; list it under `manifests` to read it anyway. `citesync init --diff` prints the new file as a diff and writes nothing, with its notes on stderr. It exits 0 whenever it can run, though `write --diff` exits 1 when it shows a change.

## Where each field comes from

Each field but the keywords comes from the first file that holds it, in this order: the file named by `--source` or the `source` setting, then codemeta.json, .zenodo.json, pyproject.toml, Cargo.toml, package.json, typst.toml and _extension.yml. So an author's ORCID and the split into given and family names come from a citation file when there is one.

For a manifest's one-string name, `init` reads `Family, Given` in that order. A suffix stays with the family name, including in `Carberry, Josiah, Jr.`. Without a comma, a single word becomes the family name. Otherwise the family name starts at the last word or its leading particles. A lowercase particle can also start a compound family name (`de Sousa Santos`) or belong to the given names (`Maria de Fátima`). In an all-caps name, an uppercase particle can start a compound family name too.

`init` prints each split for you to check. A name such as `Tu Youyou` or `华罗庚` gives no mark for family-first order. A compound family name such as `Scalize de Oliveira` can still split in the wrong place. About 2% of real names split wrong this way. The [scoring script](../just/score_openalex_names.py) compares normalized family names for 12,628 Latin-script names in [OpenAlex's gold standard](https://github.com/ourresearch/human-name-parser-gold-standard). It keeps names with a given-name label and skips names with commas or titles and synthetic credential cases. Family names agree in 92.0% of the sample, or 93.3% after dropping leading particles, which the labels keep inconsistently. A large language model made the labels, so both figures are approximate. Most misses involve compound family names or names written family first.

A Quarto extension's `title` is its title. The keywords come from every file, each once, so each manifest's keywords are in CITATION.cff as check requires.

The new file holds `cff-version: 1.2.0`, the standard `message`, `type: software`, and each of these the files give: title, abstract (from the description), version, release date, authors, DOI, SWHID (without qualifiers), repository URL, licence and keywords. It passes `citesync check` when those files already agree with each other. When they don't, such as a codemeta.json that lacks a manifest's keywords, `citesync write` fixes the rest.

A value CITATION.cff can't hold, such as a licence with `AND`, is left out, and `init` says why after `wrote CITATION.cff`. So is a licence list, such as Cargo's `MIT OR Apache-2.0`, when there is no .zenodo.json: Zenodo would refuse it ([`zenodo-license-list`](rules.md#zenodo-license-list)). With that rule under `ignore`, the list stays.

## When it refuses

`init` exits 3 and writes nothing when:

- CITATION.cff exists already. To make it agree with another file, use [`citesync write`](write.md) with `--source`.
- there is no codemeta.json, .zenodo.json or manifest, or one can't be read;
- no file gives a title or any author, which CITATION.cff requires.

It never asks a question and never reads the network, so GitHub topics don't become keywords.
