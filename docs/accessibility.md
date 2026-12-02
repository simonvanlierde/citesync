# Accessibility

Use the skip link to go to the main content. To change themes, use the control in the
playground footer or documentation header. Without JavaScript, the site follows your
system theme.

## Use the playground

Use Tab to move between controls. In a file selector, type to filter names. Use the
arrow keys to move through options, Enter to select one or Escape to close the list.
In the entry tabs, use arrow keys to move focus and Enter or Space to switch views.
After **Validate** or **Fetch**, a summary such as "1 error, 2 warnings" is announced, and each
group of findings has a heading that names its severity. If focus is still on the button you chose,
it moves to the **Findings** heading; if you moved on while the check ran, focus stays where you are.
If a check fails, the reason is announced and focus moves the same way to the record box, so you can
paste the record instead.

The playground announces loading and errors. It disables exports while the result is
stale or invalid. It needs JavaScript, WebAssembly and a network connection.
You can also [use the command line](getting-started.md).

## Read the documentation

On a narrow screen, open **Navigation** to choose a guide. With JavaScript disabled,
use **Browse documentation**. Full-text search needs JavaScript.
Focus a wide table's scrollable region to scroll it with the arrow keys.

## Use the command line

Text findings spell out the severity and rule, even when colour is off. Results go to stdout. Messages about a failed run and progress go to stderr, except that JSON reports include errors in the output.

Use `--color never` on `check`, `lint` or `write` for plain text. An explicit `--color always` or `--color never` wins over all environment settings. With `--color auto` the first match wins:

1. A non-empty `NO_COLOR` turns colour off.
2. A non-empty `FORCE_COLOR` turns colour on, except `0` or `false` turns it off.
3. A non-empty `CLICOLOR_FORCE` other than `0` turns colour on.
4. `CLICOLOR=0` or `TERM=dumb` turns colour off.
5. Otherwise colour is on only when stdout is a terminal.

These settings affect text findings only. JSON, JSON Lines, GitHub annotations and SARIF do not use colour.

Console output is UTF-8 with LF line endings on every platform, including Windows.

## Checks and limitations

Automated tests cover Chromium, Firefox and WebKit, keyboard interactions, narrow
screens, light and dark themes, and selected axe rules. They do not establish WCAG
conformance. Screen-reader and physical iPhone Safari checks are still pending.

[Report an accessibility problem](https://github.com/simonvanlierde/citesync/issues)
with the page, the task you were trying to complete, and your browser or assistive technology.
