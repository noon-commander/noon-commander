# 0132. One look for headings

- Status: Accepted
- Date: 2026-12-07
- Amends: [ADR 0086](0086-groups-of-keys-live-in-the-preset.md)

## Context

The lists, as the key hints of Ctrl+k and the location menu, set their headings apart by color alone, `Navigation` over its rows. The help drew the titles of the parts of a section bold on a line across, `── Panels ──`, and the names of the groups of keys under them as the lists do, each from code of its own. With the frame, the line beside the sidebar, the scroll bar, and the branches of the groups under Keys, the lines across the text made the help busy, and the same `Navigation` over the same keys looked unlike in the two windows. In the terminal theme the color of titles is the text's, so a heading of a list did not stand out at all.

## Decision

- **Every heading is drawn by one function**, `window::heading_line`, in the lists and in the help: after as many faint `#` as it is deep, as Markdown writes titles (`glyphs::HEADING`, the same with icons and without, in the faint color of the brackets of boxes, `dialog_bracket`), its text, bold, in the color of titles, cut at its end.
- **The headings of the key hints of Ctrl+k are `#`**, `# Navigation`, as the names of the groups of keys in the help. The groups of the location menu, Favorites, Mounts, and SFTP, are no part of a text but the places of a short menu: their headings are 0 deep, their text alone.
- **The titles of the help are as deep as they stand**: `# Panels` the titles of the parts of a section, over the groups of keys, the facts of About, and the points of the tips; `## Navigation` the name of a group of keys under such a title, and `# Navigation` where none is over it, as in the viewer's (`help::levels`).
- **A blank line goes over a heading but the first**, and but one right under a title or 0 deep: it comes with the heading, which `picker::push_heading` puts in the lines of a list and `help::push_title` in the text of the help, so that no code puts one of its own over a heading.
- **Nothing under a heading goes in**: the `#` say how deep it is. The rows of the lists keep the cell they always had.
- **No background**: a band across the text, in the colors of the column headers or in the color of titles laid faint over the dialog, was tried and drew the eye more than the text; it showed in some themes only.

## Consequences

- No line crosses the text of the help or a list but those that join the frame.
- Headings look the same in every theme, the terminal theme too, where the color of titles is the text's; a title and the name of a group under it differ by their `#` alone.
- `^` in a regular expression of the search of the help finds the start of the text of a title, after its `#`.
