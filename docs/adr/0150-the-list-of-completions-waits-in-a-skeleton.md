# 0150. The list of completions waits in a skeleton

- Status: Accepted
- Date: 2026-12-09
- Amends: [ADR 0037](0037-spinners.md), [ADR 0125](0125-the-list-of-completions-filters-as-it-is-typed.md), [ADR 0126](0126-one-pop-up-list-for-combo-boxes-and-completions.md), [ADR 0127](0127-tab-goes-round-a-combo-box-and-ctrl-d-lists-in-place.md)

## Context

Tab, Shift+Tab, and Ctrl+d list the directory of the path they complete in a task, through the session of its host on a host. Until the names came, nothing showed: on a slow host, or with `--slow-tasks`, a Tab looked as if it had done nothing, and keys went to the field as if no list were coming. A character typed meanwhile dropped the names of a Tab, and Enter confirmed the dialog or ran the command with what was typed.

Ctrl+d in the list ([ADR 0127](0127-tab-goes-round-a-combo-box-and-ctrl-d-lists-in-place.md)) kept the list, which took its keys, until the names came: a match chosen meanwhile went in, though the names to come might not have it, and an edit into another directory, Left, and Right closed the list until they came. ADR 0037 has every list whose rows come late show a skeleton, and ADR 0068 and [ADR 0149](0149-dots-in-a-title-wait-for-what-the-window-shows.md) have the rows of the last answer take nothing while the next is on its way.

## Decision

- **The list is open from the key that lists its names**: from Tab, Shift+Tab, or Ctrl+d on, the keys are the list's (context `completion`, `command_completion` over the command line), before anything shows. Esc and Ctrl+e close it, and Enter, as in the list, the names coming too late; edits filter the names to come, those of a Tab too, a `/` listing the directory it names; Left and Right, and the keys after Ctrl+s, work as in the list.
- **A skeleton stands for its rows once the wait shows**, 150 ms after that key: the frame of the list, where it would go, with a faint bar where each name would start, which the shine crosses, and the glyphs of how it matches on its bottom line; no scroll bar. Under a field it is as wide as the field; over the command line 15 cells, as vim's 'pumwidth', its bars under the word. It has as many rows as the last list had as its names came, one the first time in a run, so that the frame does not grow when the rows come. A quick listing shows nothing.
- **The list that showed stays while the next names are on their way**, after Ctrl+d in it, an edit into another directory, Left, or Right, then a skeleton of its size stands for its rows, as in ADR 0149. The wait goes on from the first key whose names have not come: Ctrl+d again during it does not show the rows again.
- **Its rows take nothing meanwhile**, from the start of the wait, not from when the skeleton shows, as a veiled panel ([ADR 0068](0068-a-panel-hides-the-rows-it-leaves.md)): Tab, Shift+Tab, Up, Down, the page keys, Ctrl+y, clicks, and the wheel on them do nothing, as the names to come may not have them.

## Consequences

- A Tab shows that it works, under the field or over the command line, wherever the names come from.
- A key typed in the first 150 ms after a Tab goes to the list, not to the field: Enter closes the list rather than confirm the dialog or run the command, and a second Enter does that.
- Moves in a list that Ctrl+d lists again wait for the names, where ADR 0127 had them put in the matches of the last list.
- The list of completions waits as every list whose rows come late does ([ADR 0037](0037-spinners.md)); the pop-up list draws the skeleton in its frame (`PopUpList::render_skeleton`), which the list of a combo box, whose rows are there at once, does not need.
