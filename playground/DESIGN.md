---
name: citesync
description: Proof Sheet design for the citation playground, with shared documentation guidance.
colors:
  primary: '#204b45'
  ground: '#f3eddf'
  paper: '#fbf8ef'
  ink: '#232a27'
  muted: '#54564b'
  line: '#c6c1af'
  control: '#817c6c'
  wash: '#e4e9df'
  nav-active: '#e2e4d7'
  note: '#7c4a03'
  note-wash: '#fcf0d5'
  danger: '#873b32'
  danger-wash: '#f7e5df'
  dark-primary: '#a9d8c6'
  dark-ground: '#1c2320'
  dark-paper: '#252d28'
  dark-ink: '#f1ebdc'
  dark-muted: '#bbbbae'
  dark-line: '#535d53'
  dark-control: '#8c9487'
  dark-wash: '#313c34'
  dark-nav-active: '#344339'
  dark-note: '#f7d288'
  dark-note-wash: '#3d2e14'
  dark-danger: '#ffb1a6'
  dark-danger-wash: '#3a1d1f'
typography:
  display:
    fontFamily: '"Newsreader", Georgia, serif'
    fontSize: 28px
    fontWeight: 400
    lineHeight: 1.25
    letterSpacing: -0.015em
  headline:
    fontFamily: '"Newsreader", Georgia, serif'
    fontSize: 30px
    fontWeight: 400
    lineHeight: 1.25
    letterSpacing: -0.015em
  section-title:
    fontFamily: '"Newsreader", Georgia, serif'
    fontSize: 24px
    fontWeight: 400
    lineHeight: 1.25
    letterSpacing: -0.015em
  body:
    fontFamily: '"IBM Plex Sans", Arial, sans-serif'
    fontSize: 16px
    fontWeight: 400
    lineHeight: 1.55
  reading:
    fontFamily: '"IBM Plex Sans", Arial, sans-serif'
    fontSize: 17px
    fontWeight: 400
    lineHeight: 1.7
  label:
    fontFamily: '"IBM Plex Sans", Arial, sans-serif'
    fontSize: 14px
    fontWeight: 500
    lineHeight: 1.55
  code:
    fontFamily: '"IBM Plex Mono", ui-monospace, "Cascadia Code", monospace'
    fontSize: 14px
    fontWeight: 400
    lineHeight: 1.7
  line-reference:
    fontFamily: '"IBM Plex Mono", ui-monospace, "Cascadia Code", monospace'
    fontSize: 13px
    fontWeight: 500
rounded:
  square: 0px
  control: 2px
spacing:
  space-1: 4px
  space-2: 8px
  space-3: 12px
  space-4: 16px
  space-6: 24px
  space-8: 32px
components:
  button-primary:
    backgroundColor: '{colors.primary}'
    textColor: '{colors.paper}'
    rounded: '{rounded.control}'
    padding: 8px 14px
  button-secondary:
    backgroundColor: '{colors.paper}'
    textColor: '{colors.ink}'
    rounded: '{rounded.control}'
    padding: 8px 14px
  button-link:
    backgroundColor: transparent
    textColor: '{colors.primary}'
    rounded: '{rounded.control}'
    padding: 8px 14px
  input:
    backgroundColor: '{colors.paper}'
    textColor: '{colors.ink}'
    rounded: '{rounded.control}'
    padding: 9px 12px
  site-navigation:
    backgroundColor: '{colors.ground}'
    textColor: '{colors.muted}'
    rounded: '{rounded.control}'
    padding: 8px 10px
  entry-tab-selected:
    backgroundColor: '{colors.wash}'
    textColor: '{colors.primary}'
    rounded: '{rounded.control}'
    padding: 8px 14px
  file-sheet:
    backgroundColor: '{colors.paper}'
    textColor: '{colors.ink}'
    typography: '{typography.code}'
    rounded: '{rounded.square}'
    padding: 16px
  file-sheet-label:
    backgroundColor: '{colors.wash}'
    textColor: '{colors.ink}'
    padding: 8px 14px
  source-jump:
    backgroundColor: transparent
    textColor: '{colors.primary}'
    typography: '{typography.line-reference}'
    rounded: '{rounded.control}'
    padding: 0px 6px
  code-block:
    backgroundColor: '{colors.wash}'
    textColor: '{colors.ink}'
    typography: '{typography.code}'
    rounded: '{rounded.control}'
    padding: 16px 64px 16px 16px
---

# Design System: citesync

## Overview

**Creative North Star: "Proof Sheet"**
The playground pairs an editable metadata file with its citation preview. Findings
sit under the source, with line numbers and severity marks linking them to the
editor. The files move beneath the findings on narrow screens.

The playground and documentation share a wordmark, type families and colophon. The
playground uses Proof Sheet colors. The documentation keeps its own reading palette.

**Key Characteristics:**

- A wide source editor beside a narrower citation preview.
- Warm paper, green-black type and teal actions in light mode.
- Rules and square file sheets rather than shadows or raised cards.

## Colors

### Primary

Teal (`primary`) marks links, the active site link, primary buttons, selection and
keyboard focus. Dark mode uses the lighter `dark-primary` for the same roles.

### Neutral

Use `ground` for the page, `paper` for the masthead, file sheets and controls, and
`wash` for sheet labels, the line gutter and selected tabs. Use `ink` for text and
major section rules, `muted` for hints, and `line` for minor separators. Use
`control` for input boundaries with at least 3:1 contrast against the input
background. Use each role's dark counterpart in dark mode.

### Status colors

Use rust (`danger`) for errors and destructive actions, and amber (`note`) for
warnings and actionable notices. Their paired washes distinguish finding terms,
marked lines and notices.

**The Severity in Words Rule.** State the severity in text. Use color on the heading,
rule, term or line marker to help readers find it.

## Typography

- **Display.** Newsreader for the wordmark and for the source and citation headings.
  Set both headings at 30px on desktop and 24px on narrow screens.
- **Body.** IBM Plex Sans for prose, labels, actions and finding descriptions.
- **Code.** IBM Plex Mono for source, output, filenames, field names, line references
  and rule identifiers. Source text and gutter numbers share the same size and line
  height, including the larger mobile editor text (16px).

## Layout

Use a centered workbench (1280px max) with one toolbar for source actions.
Above 850px, put the source and citation files in columns at about 62:38.
Use a vertical rule, not separate cards. At 850px and below, stack the source,
findings and citation files. Put a link to the files at the top on narrow screens.
Place the compact findings disclosure directly under the source at every width.

### Documentation

Keep navigation usable without JavaScript. Preserve heading links and label
horizontally scrollable tables. Limit prose to 75ch and wrap commands. The
documentation palette is defined in [its stylesheet](../docs/assets/docs-tokens.css).

## Elevation & Depth

Keep the playground flat. Paper and wash distinguish the file sheets, labels and
gutter from the page. Major rules divide sections. A picker opens over its source
control on the same paper surface, with a border rather than a shadow.

## Shapes

Keep file sheets square. Use the small control radius (2px) on buttons, fields,
selected tabs and term labels. Keep separators straight and use the heavier ink
rule (2px) at the major section breaks.

## Components

### Controls and navigation

Give playground controls at least 44px of height and a visible focus outline.
Preserve system colors in forced-colors mode. Use a teal fill for the primary
action, bordered paper for secondary actions and unfilled teal text for link
buttons. Keep field labels and hints visible. Put version and licence help in
disclosures. File pickers support name and group filtering and keyboard selection.

Underline the current site link. Use a washed fill for the selected entry tab.
Activate entry tabs with Enter or Space. Preserve focus and the cursor during refresh.
Announce loading, errors and completed actions without announcing each keystroke.

### File sheets and exports

Use a tinted filename strip over the paper sheet. Put the input format picker in
that strip. The source sheet pairs a native
editor with a numbered gutter. The output sheet uses the same code face without
a gutter. Its format picker identifies the file. Keep whitespace-sensitive files horizontally scrollable.

Place **Copy file** and **Download file** before the preview. Offer the citation ZIP
separately. Label package templates as incomplete and keep copy icons labelled.
Follow the [draft and export rules](../PRODUCT.md#playground). Keep optional name
correction separate from export eligibility.

### Findings and source jump

Show the count and first finding in a collapsed disclosure. Inside, group findings
under named severity headings with counts. Separate rows with a
fine rule, set field terms in monospace and keep rule links distinct from line
controls. Rule links open in a new tab and carry an inline external-link icon.

**Line N** is an underlined monospace button when a finding has a known line in
the editable file. It moves focus to the native editor, selects that line and
scrolls it into view. The gutter marks errors and warnings on their source lines.
When no location is known, omit the line control. When an edit makes findings
stale, show an explicit notice and disable the old line controls and findings
exports until a new check completes. Findings refresh automatically after a short
pause in editing.

### First visit

Name the two outcomes above the workbench. Use the editable example to show how
the citation changes when the source changes. Keep paste and drop instructions
visible. Put format explanations in disclosures at the point of use, not in a
walkthrough.

### Field lookup and repository setup

Use one supporting row below the workbench. On desktop, align lookup under the
editor and repository setup under citation files. On phones, stack lookup then
setup. Use rules to separate the supporting content from the workbench.

Name lookup by its purpose and show a real field-name example in the closed
summary. Show one table of filenames and paths. Open a single
match directly and offer a term selector when there are several matches. Wrap long
paths and credit the pinned mapping below the table. Lookup runs without the converter.

Show the one-off repository check with a text-labelled copy button and links to
pre-commit and GitHub Actions.

### Masthead and colophon

Keep the active page visible in the masthead and put the theme button beside site
navigation. The theme button names the destination theme and remembers an
explicit choice. Without JavaScript, the theme follows the system.

Use the shared colophon. Set the wordmark and version above the credits, and keep
project links in their own group. Stack the two groups on narrow screens.

## Do's and Don'ts

### Do

- **Do** keep source, findings and specimen in that order on narrow screens.
- **Do** use the same code rhythm in the editor and its gutter.
- **Do** keep the shared visual family across citesync, codemeta-drift and
  sourceledger without sharing a logo or stylesheet.

### Don't

- **Don't** give the two desktop columns equal weight or let the findings push exports down.
- **Don't** make a severity or stale result depend on color alone.
