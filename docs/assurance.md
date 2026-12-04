# Security and download verification

See [Architecture](architecture.md) for how the CLI, hook and browser playground share the same metadata readers and writers.

## Security boundaries

These boundaries describe the released Python CLI, browser app, and Worker.
The [Rust integration preview](rust-preview.md) describes the new write boundary.

| What can go wrong | How citesync handles it | Where to check |
| --- | --- | --- |
| A metadata file or symlink names a path outside the repository. | The reader checks that the resolved metadata path stays inside the repository. The writer checks each destination before changing it. | [Path tests](../tests/test_write.py) |
| A package manifest contains code or malformed data. | Readers parse supported formats as data. They check names, versions and input structure where the format requires it. Invalid input produces a finding or an error. | [Supported formats](formats.md), [reader tests](../tests/test_read.py) |
| A playground input leaks to a server or runs in the page. | Single-file generation and validation accept supported filenames and up to 1 MB of text. The page renders output as text. Drafts stay in memory. In the Rust preview, generation, lint, batch validation and repository previews run locally in Wasm. Citation replay stays in the Python Playground. Browser tests check network requests and storage for draft data. Only **Fetch** and online citation lookup send inputs to the citesync service. They send the public address or identifier, not local files. The service does not log the inputs. The page shows a returned rule link only when it is `https:`, and the playground warns against fetching addresses that hold secrets. | [Playground guide](../playground/README.md), [input tests](../tests/test_playground.py), [browser tests](../playground/ui.spec.mjs), [workbench tests](../playground/validate.spec.mjs), [workflow tests](../playground/workflows.spec.mjs) |
| A stale or changed package reaches the playground runtime. | The worker checks each wheel against the SHA-256 digest in the site's runtime manifest before loading it. The playground trusts the published site and downloads Pyodide from jsDelivr. | [Worker](../playground/worker.mjs) |
| A build publishes untested files or a download changes after signing. | The release workflow checks the signed tag, tests the wheel, and publishes through PyPI Trusted Publishing. Its publish job runs no project code. The workflow verifies the signed provenance of the release files before publishing the GitHub release. | [Release workflow](../.github/workflows/python-release.yml), [verify a download](#verify-a-release-download) |

Before running `citesync write` on a repository you received from someone else, use `citesync write --diff` and review the changes. Review generated citations before publishing or importing them. A passing check confirms consistency. It doesn't verify the underlying claims.

The project checks Python dependencies with a scheduled audit and checks pull requests for new dependency advisories. To report a security problem, use the [private reporting process](../.github/SECURITY.md).

## Verify a release download

Use [GitHub CLI](https://cli.github.com/) to download a wheel and its provenance bundle from the same release. These commands check version 0.9.0. Change the tag and filenames together for another release.

```sh
gh release download v0.9.0 --repo simonvanlierde/citesync \
  --pattern 'citesync-0.9.0-py3-none-any.whl*' &&
gh attestation verify citesync-0.9.0-py3-none-any.whl \
  --bundle citesync-0.9.0-py3-none-any.whl.intoto.jsonl \
  --repo simonvanlierde/citesync \
  --signer-workflow simonvanlierde/citesync/.github/workflows/python-release.yml \
  --source-ref refs/tags/v0.9.0
```

GitHub CLI checks the artifact digest and signature using the [Sigstore trust roots](https://docs.sigstore.dev/cosign/signing/overview/). A successful check shows the repository, the release workflow and the tag. If verification fails, do not install the download. The source archive and the software bill of materials have their own `.intoto.jsonl` bundles on the [release page](https://github.com/simonvanlierde/citesync/releases).

From a clean clone on `main`, you can also check the signed Git tag against the repository's [authorized signing keys](../.github/allowed_signers).

```sh
git fetch origin tag v0.9.0 &&
  git -c gpg.ssh.allowedSignersFile=.github/allowed_signers verify-tag v0.9.0
```
