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

Check a downloaded wheel or archive against its checksum and signed provenance
before you install it. Each release has a `SHA256SUMS-<target>` file for the wheel, archive and
dependency inventory of each target. Every file has a signed provenance
bundle (`.intoto.jsonl`) beside it. These commands check the Linux x86-64
archive of 0.11.0. Change the version and target together for another
download, and use the matching `.whl` name to check a wheel.

```sh
target=x86_64-unknown-linux-gnu
gh release download v0.11.0 --repo simonvanlierde/citesync \
  --pattern "citesync-0.11.0-$target.tar.gz" --pattern "SHA256SUMS-$target"
sha256sum --ignore-missing --check "SHA256SUMS-$target"
gh attestation verify "citesync-0.11.0-$target.tar.gz" \
  --repo simonvanlierde/citesync \
  --signer-workflow simonvanlierde/citesync/.github/workflows/python-release.yml \
  --source-ref refs/tags/v0.11.0
```

On macOS, use `shasum -a 256 --ignore-missing --check` instead of `sha256sum`.
[GitHub CLI](https://cli.github.com/) checks the signature against the
[Sigstore trust roots](https://docs.sigstore.dev/cosign/signing/overview/) and
shows the repository, release workflow and tag. Don't install a file that
fails either check. To verify offline, pass the downloaded
`<file>.intoto.jsonl` with `--bundle`.

From a clean clone on `main`, you can also check the signed Git tag against the repository's [authorized signing keys](../.github/allowed_signers).

```sh
git fetch origin tag v0.11.0 &&
  git -c gpg.ssh.allowedSignersFile=.github/allowed_signers verify-tag v0.11.0
```
