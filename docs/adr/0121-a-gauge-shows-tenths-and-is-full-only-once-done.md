# 0121. A gauge shows tenths and is full only once done

- Status: Accepted
- Date: 2026-12-03

## Context

The gauges of a job, of the file at hand, and of the viewer's Reading window, the list of jobs, and the corner said how far they were in whole percent, to the nearest. From 99.5% on they said `100%`, and the bar, rounded to its cells, was full even sooner: at 98.75% on a bar of 40. The last half percent of a file of 10 GiB is 50 MiB, a minute over a link of 1 MiB/s, which the window showed as done while it went on. A whole percent of such a file also stood still for as long, though the job moved.

## Decision

- **Tenths of a percent**: every gauge, the list of jobs, and the corner say how far it is with one digit after the decimal separator of the region, `37.5%`, through Fluent's `NUMBER` with one fraction digit, which `noc_locale` writes (ADR 0035).
- **Full only once done**: rounded to the nearest tenth, but `99.9%` at most until all of it is done, and the bar a cell short of full until then (`window::tenths`, `window::gauge`).

## Consequences

- `100.0%` and a full bar mean that the bytes or the entries are all done; a job or a file near its end shows `99.9%`.
- The percentage takes two cells more, so the bar of a gauge is two cells shorter; the column of the list of jobs has room for `100.0%`.
- The window, its row in the list of jobs, and the corner draw on every tenth, ten times as often as on every percent, which the pace of frames still bounds.
- Other percentages, the free space of a panel, the position in the viewer and the help, and Ctrl+g, stay whole: they tell where something is, not how long to wait.
