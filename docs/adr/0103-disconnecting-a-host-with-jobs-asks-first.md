# 0103. Disconnecting a host with jobs asks first

- Status: Accepted
- Date: 2026-11-26
- Amends: [ADR 0064](0064-jobs-wait-for-a-lost-host.md), [ADR 0099](0099-connection-asks-about-a-host-that-says-nothing.md)

## Context

Abort of a job asks first ([ADR 0102](0102-abort-asks-first.md)), but four other ways ended every job on a host at once: Cancel in Connection after a lost connection ([ADR 0064](0064-jobs-wait-for-a-lost-host.md)), Cancel in Connection about a host that says nothing ([ADR 0099](0099-connection-asks-about-a-host-that-says-nothing.md)), F8 or `d d` in the location menu, and F9 → Go → Disconnect host. Connection opens on its own over whatever is on screen when a link fails, and takes Esc, `q`, Ctrl+c, and F10 as Cancel, so a key meant for something else threw away the copies the lost host had kept waiting for it.

## Decision

- **Disconnecting a host that jobs work on asks first**, whichever of the four ways does it: `2 jobs are running on web. Disconnect and stop them?`, with Yes and No, No the default, in the colors of warnings (`Purpose::Disconnect`). The count has the jobs that wait their turn, as they end too.
- **Connection keeps its answer until then.** Its question, with the answer, waits in the new one: Yes gives that answer, as if no question had come; No gives Connection back as it was, to answer again. The question about a host that says nothing goes, with the one about its jobs, once the server speaks again or the connection ends, as it went alone before.
- **Without jobs on the host, nothing asks**, as before. Retry, Reconnect, and Wait never ask.

## Consequences

- Giving up a lost host with jobs on it takes more keys: Esc, then Alt+y, or Left and Enter.
- A connection that ends on its own, or that the user ends from outside, still ends its jobs without asking: nobody chose it there.
