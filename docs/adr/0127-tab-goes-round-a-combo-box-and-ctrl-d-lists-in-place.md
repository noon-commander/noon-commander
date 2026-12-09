# 0127. Tab goes round a combo box, and Ctrl+d lists in place

- Status: Accepted; amended by [ADR 0150](0150-the-list-of-completions-waits-in-a-skeleton.md): while the names come again, the rows of the list take no keys, and a skeleton of its size stands for them once the wait shows
- Date: 2026-12-06
- Amends: [ADR 0057](0057-combo-boxes.md), [ADR 0125](0125-the-list-of-completions-filters-as-it-is-typed.md)

## Context

The list of a combo box and the list of completions are one pop-up list ([ADR 0126](0126-one-pop-up-list-for-combo-boxes-and-completions.md)), but their keys still differed where they need not. In the list of completions Tab and Shift+Tab go through the matches, as in vim's pop-up menu of the command line; in the open list of a combo box they did nothing, as it is modal.

Ctrl+d in the list of completions started a new listing of what was in the field: the list closed until the names came, and showed again, a blink, longer on a host. With a directory chosen, it listed that directory, which Right is for.

## Decision

- **Tab and Shift+Tab move the cursor of the open list of a combo box round**: Tab from the last row to the first, Shift+Tab from the first to the last, as many rows as a count says, as in the list of completions. Moving still does not change the choice; Enter does.
- **Ctrl+d in the list of completions lists what was typed again, in place**: it puts back what was typed, with none chosen, and lists its directory again, as Ctrl+d lists it from the field. The list stays, and takes its keys, until the names come, and they replace its matches; nothing matching closes it. A list moved in meanwhile stays as it is, and the names wait for its next edit. Ctrl+Space does the same.

## Consequences

- The keys of the two lists agree on Tab and Shift+Tab.
- Ctrl+d no longer blinks, and shows the names as they are now, so it reads the list again after files change.
- Going into the directory chosen is Right's alone.
