# 0148. Callouts look as marked rows

- Status: Accepted
- Date: 2026-12-09
- Amends: [ADR 0040](0040-one-picker-for-every-list.md), [ADR 0061](0061-a-picker-is-a-part-of-a-dialog.md), [ADR 0104](0104-pause-holds-a-job-between-its-steps.md), [ADR 0147](0147-the-search-of-a-tree-counts-on-the-line-over-its-buttons.md)

## Context

What a window says apart from what it shows took a look of its own in each place: the limit and the errors of the search of a tree were bold, in the color of warnings; why a list has no rows, or that nothing matches, was plain text where the rows go; a host that does not answer and a pause in the window of a job were bold, in the color of warnings, as the verdict of the checksums was bold in the color of titles or of errors; and why a value cannot be used in the Configuration dialog filled its two lines with red. Nothing told what is to know from what went wrong, and the red of the Configuration dialog glared.

A marked row of a panel keeps the colors of its name: a bar `▌` in the frame beside it, and in the Noon and Catppuccin themes the color of the mark faint under it, show the mark. That reads well, and keeps the text readable in every theme.

## Decision

- **A callout says something apart from the rest of a window, by its kind**: info, success, warning, or error (`window::Callout`).
- **It looks as a marked row**: a bar on either side of each of its lines, in the margins inside the frame, `▌` on the left and `▐` on the right, against the frame, in a color of its kind, and under them, across both margins, that color faint over the dialog's, which keeps the colors of the text (`Theme::callout`). Then a blank, its icon in the color of the bars, and a blank before its text, whose lines line up under the first.
- **The icons** are Material Design ones of the Nerd Fonts, an outlined information, check in a circle, alert, and cross in a circle; without `ui.icons`, `i`, `✓`, `!`, and `✗`.
- **The colors**: in the Noon themes teal, green, the orange of the text that warns, and red; in the Catppuccin ones blue, green, peach, and red. mc-classic, whose 16 colors have none between them and its gray dialogs, and `terminal` have the bars and the icon alone, as their marked rows have the bar alone. Where the faint color would be that of text fields, as in 256 colors in the dark themes, whose grays lie close together, there is none either: a callout must not look like a field.
- **The callouts**: what a list says in place of its rows, why they did not load and why the filter is no regular expression in an error, that there are none or nothing matches in an info; the limit of the search of a tree, a warning, and its errors, an error, under its rows; in the window of a job, a host that is lost or does not answer, a warning, and a pause, an info; the verdict of the checksums, success or error; in the Configuration dialog, the hint of a setting that takes effect only after a restart, an info, which keeps its faint text, and why a value cannot be used, an error.

## Consequences

- A callout's text has three cells less than the room inside the window.
- The kinds tell apart by their icon in every theme, and by their color where the theme has colors.
- The text that warns or tells a failure inside a line, as the counts of a job, and the cards of the location menu keep their colors: a background under a part of a line, with no bar beside it, would look out of place.
