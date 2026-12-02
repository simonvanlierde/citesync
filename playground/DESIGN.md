---
name: "citesync"
description: "University Press / Monograph design system for software citation files and documentation."
colors: {"ground": "#f4f1ea", "paper": "#faf8f4", "ink": "#1b1a18", "muted": "#59554d", "line": "#cbc5b8", "control": "#8a8478", "rule-strong": "#1b1a18", "accent": "#0f5c43", "wash": "#eaece6", "brand": "#f4f1ea", "on-brand": "#1b1a18", "brand-muted": "#59554d", "note": "#7c4a03", "note-wash": "#fcf0d5", "danger": "#9b2226", "danger-wash": "#fbeaea", "nav-active": "#e7e2d7", "dark-ground": "#181715", "dark-paper": "#21201d", "dark-ink": "#ece8df", "dark-muted": "#b5afa3", "dark-line": "#3d3a34", "dark-control": "#7d786c", "dark-rule-strong": "#ece8df", "dark-accent": "#7fd1b0", "dark-wash": "#272925", "dark-brand": "#181715", "dark-on-brand": "#ece8df", "dark-brand-muted": "#b5afa3", "dark-nav-active": "#2a2824", "dark-note": "#f7d288", "dark-note-wash": "#3d2e14", "dark-danger": "#f5a3a5", "dark-danger-wash": "#3a1d1f"}
typography: {"display": {"fontFamily": "\"Newsreader\", Georgia, serif", "fontSize": "32px", "fontWeight": 400, "lineHeight": 1.2, "letterSpacing": "-.015em"}, "headline": {"fontFamily": "IBM Plex Sans, Arial, sans-serif", "fontSize": "24px", "fontWeight": 600, "lineHeight": 1.25}, "title": {"fontFamily": "IBM Plex Sans, Arial, sans-serif", "fontSize": "18px", "fontWeight": 600, "lineHeight": 1.25}, "body": {"fontFamily": "IBM Plex Sans, Arial, sans-serif", "fontSize": "16px", "fontWeight": 400, "lineHeight": 1.55}, "reading": {"fontFamily": "IBM Plex Sans, Arial, sans-serif", "fontSize": "17px", "fontWeight": 400, "lineHeight": 1.7}, "label": {"fontFamily": "IBM Plex Sans, Arial, sans-serif", "fontSize": "14px", "fontWeight": 500, "lineHeight": 1.55}, "code": {"fontFamily": "\"IBM Plex Mono\", ui-monospace, \"Cascadia Code\", monospace", "fontSize": "14px", "fontWeight": 400, "lineHeight": 1.7}}
rounded: {"control": "2px", "panel": "2px"}
spacing: {"space-1": "4px", "space-2": "8px", "space-3": "12px", "space-4": "16px", "space-6": "24px", "space-8": "32px"}
components: {"button-primary": {"backgroundColor": "{colors.accent}", "textColor": "{colors.paper}", "rounded": "{rounded.control}", "padding": "8px 14px"}, "button-secondary": {"backgroundColor": "{colors.paper}", "textColor": "{colors.ink}", "rounded": "{rounded.control}", "padding": "8px 14px"}, "button-link": {"backgroundColor": "transparent", "textColor": "{colors.accent}", "rounded": "{rounded.control}", "padding": "8px 14px"}, "input": {"backgroundColor": "{colors.paper}", "textColor": "{colors.ink}", "rounded": "{rounded.control}", "padding": "9px 12px"}, "site-navigation": {"backgroundColor": "{colors.brand}", "textColor": "{colors.brand-muted}", "rounded": "{rounded.control}", "padding": "8px 12px"}, "entry-tabs": {"backgroundColor": "{colors.wash}", "textColor": "{colors.accent}", "rounded": "{rounded.control}", "padding": "8px 14px"}, "workspace-panel": {"backgroundColor": "{colors.paper}", "textColor": "{colors.ink}", "rounded": "{rounded.panel}", "padding": "20px"}, "code-block": {"backgroundColor": "{colors.wash}", "textColor": "{colors.ink}", "rounded": "{rounded.control}", "padding": "16px 64px 16px 16px"}, "disclosure": {"textColor": "{colors.ink}", "typography": "{typography.label}"}}
---

# Design system

The playground and docs use the same paper background, ink rule, green accent and
wordmark. Use the tokens above for new work. Keep the visual family across citesync,
codemeta-drift and sourceledger without sharing a logo or stylesheet.

## Style

- Use semantic colors in both themes. Use crimson (`danger`) for errors and destructive
  actions, amber (`note`) for warnings and actionable notices, and always state the
  problem in text. Keep control borders at 3:1 contrast against the input background.
- Use Newsreader for display and major workspace headings, IBM Plex Sans for prose and
  controls, and IBM Plex Mono for code. Limit documentation prose to 75ch. Wrap commands
  in the docs and keep whitespace-sensitive files horizontally scrollable in the playground.
- Use visible keyboard focus and 44px targets for playground controls. Preserve system
  colors in forced-colors mode. Keep copy icons labelled.

## Playground

- Align source and output toolbars at wide widths. Reserve room for copy feedback so it
  does not shift the preview. Stack the panes on narrow screens.
- Place **Copy file** and **Download file** before the preview. Offer the citation ZIP
  separately. Label package templates as incomplete.
- Keep labels and hints visible. Put version and licence help in disclosures. File
  pickers support name and group filtering as well as keyboard selection.
- Activate entry tabs with Enter or Space. Preserve focus and the cursor during refresh.
  Announce loading, errors and completed actions without announcing each keystroke.
- Switch between **Generate** and **Validate** in the workspace mode bar above the panes.
  **Validate** swaps the output pane for findings, keeps previous findings dimmed and marked
  stale while editing, groups findings under severity headings with color-coded badges,
  monospace terms and linked rules, and runs on a button (or Ctrl/⌘ + Enter), not per
  keystroke. Rule links open in a new tab with an inline external-link icon.
- Follow the [draft and export rules](../PRODUCT.md#playground). Keep optional name
  correction separate from export eligibility. Field lookup runs without the converter.

## Documentation

Keep navigation usable without JavaScript. Preserve heading links and label horizontally
scrollable tables. Use the shared colophon. The theme button names the destination
theme and remembers an explicit choice. Without JavaScript, the theme follows the system.
