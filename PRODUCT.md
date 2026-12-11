# Product

citesync is for people who maintain or publish software and datasets. They use the CLI
or a Git hook to check a repository, or the [browser playground](https://simonvanlierde.com/citesync/)
to generate citation files without installing anything.

## What it does

- Compare metadata across supported files against one source. Preview changes before
  writing. Preserve unmapped fields and report values the target cannot represent.
- Read package metadata as data. Use built distribution metadata when a project computes
  it at build time. Field locations come from the pinned codemeta-drift mapping. Keep
  CRediT roles intact and never infer Zenodo contributor types from them.
- Use the same Rust engine in the CLI, the browser and the API. The browser keeps drafts in
  memory, without uploads or tracking. **Fetch** sends a public address and online citation lookup sends
  public identifiers to the citesync service. Neither sends a local draft or file.
  The browser needs a network connection to load the converter.

## Playground

- Use one source to drive live findings and citation exports. Open on an editable example.
  Offer source links for findings when their locations are known.
- Keep file and form drafts editable. Ask before discarding edits. Preserve unchanged source text. Transfer through the
  engine and retain extra CodeMeta fields when editing a form.
- Disable stale exports and reject results from superseded requests. Keep name correction
  optional. Put incomplete package templates in their own group, outside the citation ZIP.
- Use labelled inputs, visible focus, keyboard navigation and meaningful status announcements.
  Check light and dark themes, forced colors and narrow screens.

## Name and site

Write `citesync` in lowercase. Keep the playground and [documentation](https://simonvanlierde.com/citesync/docs/)
on one site with a shared colophon. See the [design system](playground/DESIGN.md).
