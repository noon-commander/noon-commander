# 0159. Tabs in a title take the colors of their window

- Status: Accepted; amended by [ADR 0163](0163-one-look-for-the-cursor-without-the-focus.md): the tab that shows is as the cursor of a list without the focus in every theme, in place of the tint of marks, but where the body is not the plain dialog's
- Date: 2026-12-09
- Amends: [ADR 0156](0156-tabs-in-the-title-of-a-window.md)

## Context

Since ADR 0156 the tabs in the title of a window, `╡ 1 fd │ 2 rg ╞`, took the colors of the line of tabs over a panel: the others and the `│` on its dark (`tab`), the one that shows in the panel's colors (`tab_active`). On a dialog that strip is a piece of the panels laid into its frame: the dark of the line of tabs and the base of the panels are colors the dialog has nowhere else, and in mc-classic, on the gray of dialogs, a blue tab reads as a piece of a panel seen through the frame. The numbers took the accent of the panels' side with the keys (`tab_number`), a light yellow in mc-classic that reads on that strip, but would not on the gray of mc-classic's dialogs, nor on a warning or an error.

A window already says what is chosen among rows without leaving its colors: a marked row of a panel keeps the colors of its text on the color of marks faint over the panel (`marked`), and a callout lays the color of its kind over the dialog the same way (ADR 0148).

## Decision

- **The tabs that do not show are faint on the window's body**, as the brackets of its boxes (`Colors::faint_style`, `dialog_bracket` in plain dialogs: `overlay1` in Catppuccin), and the `│` between tabs and the ends in the colors of the frame; the window's tone, a warning or an error, gives its own.
- **The tab that shows is a marked row of the window**, in bold: the body tinted with the color of marks (`mark`), as `tint` lays a mark over a panel, but laid over the window's body rather than the panel's base (`Theme::title_tab`). Where the theme has no color between them, as mc-classic, whose 16 colors have none, and the terminal theme, which has no colors, or where a fifth of the mark does not leave the body's color in 256 colors, as on most warnings and errors, it takes the colors of a button with the focus.
- **Every number is in the color of the window's letters** (`dialog_hotkey` and those of warnings and errors), as the number of a tab is its letter (ADR 0033, ADR 0156); on the focus's colors, in that of letters on the focus.
- The panels' tabs keep the line of tabs, `tab_active`, and `tab_number`; `tabs::tab_spans` still lays out a tab in either place, and `tabs::tab_styles` serves the panels alone.

## Consequences

- The tabs read as a part of the window, in its colors, the one that shows as chosen as a marked file is.
- A theme needs no color of its own for the tabs in a title; one with the color of marks over its dialogs, as Catppuccin and the Noon themes, tints the tab that shows; in other themes it takes the focus's colors.
- In 256 colors the tint can come out as the color of text fields, as in catppuccin-latte and noon-dark, where the tab that shows looks like a field in the frame.
