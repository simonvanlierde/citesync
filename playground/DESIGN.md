---
name: citesync
description: Field Atlas design for the citation playground, with shared documentation guidance.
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
    fontSize: 64px
    fontWeight: 400
    lineHeight: 0.98
    letterSpacing: -0.035em
  headline:
    fontFamily: '"Newsreader", Georgia, serif'
    fontSize: 48px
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

**Creative North Star: "Field Atlas"**
The playground puts an editable metadata file beside an index of findings. The
citation specimen sits below both. File labels, line numbers and severity marks help
readers refer to the same piece of metadata as they move between those sections.

The playground and documentation share a wordmark, type families and colophon. The
playground uses Field Atlas colors. The documentation keeps its own reading palette.

**Key Characteristics:**

- A wide source editor with a narrower findings index.
- Warm paper, green-black type and teal actions in light mode.
- Rules and square file sheets rather than shadows or raised cards.

## Colors

### Primary

Teal (`primary`) marks links, the active site link, primary buttons, selection and
keyboard focus. Dark mode uses the lighter `dark-primary` for the same roles.

### Neutral

Use `ground` for the page and header, `paper` for file sheets and controls, and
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

- **Display.** Newsreader for the page title (34–64px) and citation specimen heading
  (30–48px). The source and findings headings use the smaller title role (24px on
  wide screens).
- **Body.** IBM Plex Sans for prose, labels, actions and finding descriptions.
- **Code.** IBM Plex Mono for source, output, filenames, field names, line references
  and rule identifiers. Source text and gutter numbers share the same size and line
  height, including the larger mobile editor text (16px).

## Layout

Use a centered container (1280px max) with a source-to-findings column ratio of
2.45:1. Separate the findings with a vertical rule. At 800px and below, put findings
directly after the source and use a horizontal rule. Put the citation specimen below
both in either layout. Page gutters step from 32px to 18px at 800px and to 12px at
400px.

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

Use a tinted filename strip over the paper sheet. The source sheet pairs a native
editor with a numbered gutter. The output sheet uses the same header and code face
without a gutter. Keep whitespace-sensitive files horizontally scrollable.

Place **Copy file** and **Download file** before the preview. Offer the citation ZIP
separately. Label package templates as incomplete and keep copy icons labelled.
Follow the [draft and export rules](../PRODUCT.md#playground). Keep optional name
correction separate from export eligibility. Field lookup runs without the converter.

### Findings and source jump

Group findings under named severity headings with counts. Separate rows with a
fine rule, set field terms in monospace and keep rule links distinct from line
controls. Rule links open in a new tab and carry an inline external-link icon.

**Line N** is an underlined monospace button when a finding has a known line in
the editable file. It moves focus to the native editor, selects that line and
scrolls it into view. The gutter marks errors and warnings on their source lines.
When no location is known, omit the line control. When an edit makes findings
stale, show an explicit notice and disable the old line controls and findings
exports until a new check completes. Findings refresh automatically after a short
pause in editing.

### Colophon

Use the shared colophon. The theme button names the destination theme and remembers
an explicit choice. Without JavaScript, the theme follows the system.

## Do's and Don'ts

### Do

- **Do** keep source, findings and specimen in that order on narrow screens.
- **Do** use the same code rhythm in the editor and its gutter.
- **Do** keep the shared visual family across citesync, codemeta-drift and
  sourceledger without sharing a logo or stylesheet.

### Don't

- **Don't** give the source and findings equal weight or put the specimen in a
  competing pane.
- **Don't** make a severity or stale result depend on color alone.
