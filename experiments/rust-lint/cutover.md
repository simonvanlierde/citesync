# Switch CiteSync engines one surface at a time

The draft does not change the installed command, hooks, playground, Worker,
or release. Run the checks on the same candidate commit. Record the commit,
the tested inputs, and any request that still uses Python.

| Surface | Evidence before switching | Rollback |
| --- | --- | --- |
| Installed CLI | Compare all shipped commands, supported inputs, reports, and exit codes. Build and install the intended distribution on Linux, macOS, and Windows without a compiler. Keep `uv tool install citesync`. | Publish a corrective release with the previous Python entry point. Keep the last Python release available for version-pinned installs. |
| Hooks | Run both hook IDs from empty caches using the actual consumer configuration and install source. Check the stage, file filters, exit status, and write bytes. The draft tests the real remote Python hooks and the native binary in a local wheel projection, but not a remote install that selects the native binary. | Revert the hook definitions and recommend pinning the last Python hook revision until the corrected revision is available. |
| Playground | Run the offline suite in Chromium, Firefox, and WebKit. Verify exact files and reports, including fallback after a failed Wasm load. Compare first result and bytes against the same Pyodide build. | Rebuild with the existing Python-only playground build. Verify the same URLs and downloads. |
| Worker v1 | Compare status, headers, body bytes, and ETags against the real local Python Worker. Prove successful Wasm execution, declines, and no compute egress. Before deployment, measure Worker CPU on an approved preview. | Disable the Wasm compute route and use the unchanged Python router and engine. Compare the same HTTP cases after rollback. |

Keep the Python writer until [decision 0004](../../docs/decisions/0004-python-and-ruamel.md)
has a reviewed replacement. Test comment ownership, quoting, layout, untouched
bytes, BOM, newlines, idempotence, and unchanged bytes on refusal. A mismatch
in these checks can damage metadata even when the parsed record is unchanged.

The Worker canary keeps transport validation and serialization in Python.
It sends unsupported batches to Python as a whole so ordering and diagnostics
come from one engine. SARIF, remote GET, and `archive:true` stay on Python.
Matching ZIP entries do not imply matching compressed bytes or ETags.

The 0.10.0 release metadata pilot uses the Python command and stays separate.
Do not overwrite a published wheel, retag a release, or change a public URL
as part of a rollback.
