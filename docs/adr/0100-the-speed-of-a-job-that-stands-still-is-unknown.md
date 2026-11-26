# 0100. The speed of a job that stands still is unknown

- Status: Accepted
- Date: 2026-11-26
- Amends: [ADR 0050](0050-time-left-of-a-job.md)

## Context

ADR 0050 made the time left unknown, `-:--`, once a job stands still: no report for longer than twice its usual pauses, five seconds at least. The speed beside it was that of the last five seconds by the clock, so it fell second by second while nothing came, `0B/s` at the stall, beside a time left that kept to the pace behind it, then beside `-:--`. The two said different things of the same moment.

The time the job stood still also stayed in the speed's five seconds: once data moved again, the speed started from a fraction of what the link carried and took five seconds to come back, while the time left, whose `Forecast` leaves that time out (`still`), went on at once. After a host that said nothing for half a minute ([ADR 0099](0099-connection-asks-about-a-host-that-says-nothing.md)), a copy at 1 MiB/s showed under 80K/s.

## Decision

- **The speed is that of the last report**: of the five seconds of work up to it. Between reports it stays as it was, as the time left does.
- **It is unknown while the job stands still**, `-`, as the time left is, by the same rule (`Forecast::stands`, which `Forecast::left` uses too); and both are unknown while a host the job works on says nothing, from the first second of it.
- **The time it stood still is not in it.** The speed's samples are taken in the time the job worked, without what it stood still beyond its usual pauses, as the `Forecast` counts it; so after a stall the speed goes on from about where it was. Pauses the job takes as it works stay in it, as in the pace.
- `Forecast` stays as it is (ADR 0056): it only tells whether the job stands, when it last reported, and the time it worked, which it kept already.

## Consequences

- The time line says one thing at a time: a speed and a time left that hold between reports, or `-:--` and `-` together.
- A job that stops without a word shows its last speed for up to five seconds, then `-`.
- After a stall the first five seconds of speed lean on the work before it: a link that came back slower shows the old speed until the new one has filled them. A file that moved within a stall counts as moved in no time, so the speed may come out up to a fifth high for those seconds.
