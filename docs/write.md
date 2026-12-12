# How `citesync write` works

`citesync write` creates or replaces the files listed under `[managed]` in
[`citesync.toml`](config.md#managed-outputs). It makes each one from the source.
It never edits the source, a package manifest or any other file.

Preview the changes first:

```sh
citesync write --dry-run
```

The preview prints each finding and a unified diff of every file it would create
or replace. It writes nothing and exits 1 when a file would change. Review the
diff, then apply it:

```sh
citesync write
```

Write prints `wrote "PATH"` for each file it replaced. It takes the same options as
[`check`](check.md#options), plus `--dry-run`.

## What it can't fix

Write regenerates managed outputs only. A field mismatch in a file you
maintain by hand stays, and write exits 1 when any finding remains. Fix the value
in the file that is wrong, then run `citesync check`.

A managed file is made again whole. Comments, key order and values the renderer
can't derive from the source are lost. Keep those files out of `[managed]`.

## Before the first write

Write refuses to run without a `[managed]` table:

```text
error: write requires an explicit [managed] table in citesync.toml
```

A config with the 0.10.0 settings `files`, `exports` or `write-manifests` stops
with exit 3. Replace them with `source` and `[managed]`. The
[changelog](../CHANGELOG.md#0110---2026-12-09) lists the other 0.11.0 changes.

## Safety

- citesync reads every input before it writes. If a file changes between the
  plan and the write, write stops with `changed after planning`.
- Each file is replaced on its own. If one replacement fails, the files already
  written stay. Write names the files it didn't write and exits 3.
- citesync refuses symlinks and paths outside the project root. The root
  itself may sit behind a symlink, such as `/tmp` on macOS: `--root` follows
  it, as `cd` does.
- Use a filesystem that supports hard links, and close editors that write in
  place. During a replacement, the old file moves aside before the new file
  appears.

If write is interrupted or can't restore the old file, look for a
`.citesync-write-*` directory beside the output. Its `destination` file names
the original path. Recover the file named `previous` from it, without
overwriting a newer file at that path.

Before running write on a repository you received from someone else, review
`citesync write --dry-run`.
