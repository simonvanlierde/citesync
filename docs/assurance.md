# Security and download verification

See [Architecture](architecture.md) for how the CLI, hook and browser playground share the same metadata readers and writers.

## Security boundaries

These boundaries cover the Rust CLI, Wasm Playground and Rust Worker.

| What can go wrong | How citesync handles it | Where to check |
| --- | --- | --- |
| A metadata file or symlink names a path outside the repository. | The reader checks that the resolved metadata path stays inside the repository. The writer checks each destination before changing it. | [Path tests](../crates/cli/tests/project.rs) |
| A package manifest contains code or malformed data. | Readers parse supported formats as data. They check names, versions and input structure where the format requires it. Invalid input produces a finding or an error. | [Supported formats](formats.md), [reader tests](../crates/core/tests/formats.rs) |
| A playground input leaks to a server or runs in the page. | Single-file generation and validation accept supported filenames and up to 1 MB of text. The page renders output as text. Drafts stay in memory. Generation, lint, batch validation and repository previews run locally in Wasm. Capture replay runs in the CLI. Browser tests check network requests and storage for draft data. Only **Fetch** and online citation lookup send inputs to the citesync service. They send the public address or identifier, not local files. The service does not log the inputs. The page shows a returned rule link only when it is `https:`, and the playground warns against fetching addresses that hold secrets. | [Playground guide](../playground/README.md), [input tests](../playground/rust-offline.spec.mjs), [browser tests](../playground/ui.spec.mjs), [workbench tests](../playground/validate.spec.mjs), [workflow tests](../playground/workflows.spec.mjs) |
| A build publishes untested files or a download changes after signing. | The release workflow checks the signed tag against the default branch, then builds and smoke-tests the wheel and archive for every target. It publishes the wheels through PyPI Trusted Publishing from a job that runs no project code. It verifies the signed provenance of every release file before publishing the GitHub release. | [Release workflow](../.github/workflows/python-release.yml), [verify a download](#verify-a-release-download) |

Before running `citesync write` on a repository you received from someone else, use `citesync write --dry-run` and review the changes. Review generated citations before publishing or importing them. A passing check confirms consistency. It doesn't verify the underlying claims.

The project audits docs tooling dependencies and checks pull requests for new dependency advisories. To report a security problem, use the [private reporting process](../.github/SECURITY.md).

## Verify a release download

For native packages, see the [distribution guide](../packaging/native/README.md).
To verify an older Python wheel, use [GitHub CLI](https://cli.github.com/) to download a wheel and its provenance bundle from the same release. These commands check version 0.9.0. Change the tag and filenames together for another release.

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
