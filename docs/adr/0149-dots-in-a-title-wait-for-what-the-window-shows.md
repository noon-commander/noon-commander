# 0149. Dots in a title wait for what the window shows

- Status: Accepted
- Date: 2026-12-09
- Amends: [ADR 0037](0037-spinners.md), [ADR 0040](0040-one-picker-for-every-list.md), [ADR 0147](0147-the-search-of-a-tree-counts-on-the-line-over-its-buttons.md)

## Context

The dots in front of a title said that something waited, whatever it was. In a panel, the viewer, and the location menu they wait for what the title names: the directory, the file, the places. The search of a tree (`f /`, `f f`) turned them too, for what its fields find: on every key typed in its text, its title started to turn, over the rows of the last search, as though the whole dialog were loading again, while its fields, its buttons, and where it searches stayed as they were. The zoxide window turned them for every keyword, over the rows of the last answer. A job's window and the sizes of the location menu had already left the title still for a wait of a part of the window ([ADR 0037](0037-spinners.md), [ADR 0074](0074-the-location-menu-shows-its-rows-before-the-volumes-answer.md)).

The rows of the last answer stayed until the next one came, Enter on them going to a row that the new answer might not have.

## Decision

- **Dots in front of a title say that the window waits for what it shows**: its list, its directory, or its file has not come yet, as it opens or reloads it whole. A panel, the viewer, the location menu as it opens and on R, the zoxide window as it opens, and a notice of ssh turn them.
- **What answers input in a window waits where it comes, and the title stays still**: the keywords of the zoxide window in its plain mode, and the fields of the search of a tree, which it searches for as it opens too, empty. Until their first rows come, a skeleton stands in their place, as before.
- **The rows of the last answer stay while the next is young, then a skeleton stands for them**: once the wait has taken as long as a spinner waits, as many lines of skeleton as they took, crossed by the shine, so that the box keeps its size and quick answers do not flicker. The wait goes on from the first key whose answer has not come, as the rows are as old from then: a new wait on each key would show them again between skeletons. The search starts 150 ms after the last key; its wait shows that much later (`Wait::later`), so that a quick search shows no skeleton either. Its callouts go with its rows, and in place of its count it says `Searching…`, as zero would say that the next found nothing before it knows.
- **The rows of the last answer take no Enter**, from when the new one is asked for, as a veiled panel ([ADR 0068](0068-a-panel-hides-the-rows-it-leaves.md)): in the search of a tree neither Go to, View, nor Edit, and in the zoxide window not Enter. Opening a row that the answer to what was typed may not have would go where the user did not mean.
- **While a search goes on, before its first row too, the dots turn in front of its count**, on the line over the buttons, in place of its icon, as in the title of a panel, so that the count does not move: `╟─ ⠹ 12 lines in 3 files ──`, so that a long search with no new match does not look done. Once it ends they go.

## Consequences

- `Loading::ask` waits for what was typed and `Loading::reload` for the whole list; only the first turns no dots in the title (`Loading::title_wait`, `Loading::typed`).
- `picker::Waiting` has no dots: a window without `Loading` waits for what its fields find.
- Enter typed right after a key in the zoxide window or the search of a tree does nothing until the answer comes.
