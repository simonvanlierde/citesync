# Accessibility

Use the skip link to go to the main content. To change themes, use the control in the
playground footer or documentation header. Without JavaScript, the site follows your
system theme.

## Use the playground

Use Tab to move between controls. In a file selector, type to filter names. Use the
arrow keys to move through options, Enter to select one or Escape to close the list.
In the tool tabs, the arrow keys switch tools. In the entry tabs, use arrow keys to
move focus and Enter or Space to switch views.
While you edit, focus stays where it is. When a check changes the status line, the
playground announces the new line once, such as "2 warnings. Fix lines 16 and 17 and they clear." The
findings list under the editor groups findings under headings that name the severity.
If a finding shows a **Line** button, select it to focus that line in the editor.
Press Ctrl/⌘ + Enter to check without waiting for the automatic refresh.

The playground announces loading and errors. It disables exports while the result is
stale or invalid. It needs JavaScript, WebAssembly and a network connection.
You can also [use the command line](getting-started.md).

## Read the documentation

On a narrow screen, open **Navigation** to choose a guide. With JavaScript disabled,
use **Browse documentation**. Full-text search needs JavaScript.
Focus a wide table's scrollable region to scroll it with the arrow keys.

## Use the command line

Findings and reports are plain text with no colour, and each finding names its rule. Results
go to stdout. Errors go to stderr, except with `--json`, where the
[error report](output.md#errors) goes to stdout.

## Checks and limitations

Automated tests cover Chromium, Firefox and WebKit, keyboard interactions, narrow
screens, light and dark themes, and selected axe rules. They do not establish WCAG
conformance. Screen-reader and physical iPhone Safari checks are still pending.

[Report an accessibility problem](https://github.com/simonvanlierde/citesync/issues)
with the page, the task you were trying to complete, and your browser or assistive technology.
