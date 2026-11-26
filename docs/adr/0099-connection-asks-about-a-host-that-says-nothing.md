# 0099. Connection asks about a host that says nothing

- Status: Accepted
- Date: 2026-11-26

## Context

A copy from one host to another stood still for hours after a link that was bad for a while. Its read requests had gone out and TCP had delivered them, but no answer came: the connection was gone at the other end. ssh had nothing left to send, so the kernel sent nothing again, and the master stayed `ESTABLISHED` with empty queues; `ServerAliveInterval` is 0 unless the config sets it, and TCP keepalive asks only after two hours of quiet. Nothing noticed, so the connection was not lost for the app, and the Retry of [ADR 0064](0064-jobs-wait-for-a-lost-host.md) never came. Closing the master by hand (`ssh -O exit`) made the job wait for the host and go on after Retry.

A keepalive that Noon Commander adds to ssh depends on the user's config, and covers only a connection that is gone, not an `sftp-server` that hangs, such as on a disk that does not answer. A probe of the connection beside the SFTP channel would tell the two apart, at the cost of a second mechanism. A timeout of each request is wrong for reads and writes in flight: 64 of them queue 2 MiB, which a slow link takes longer than any short timeout to carry.

A connection given up at the timeout alone would also take with it a server that is busy for long, such as one that writes a large file to a slow disk as it closes it, and Retry would write the file again. To ask costs nothing more: after a lost connection, Retry is a key too.

## Decision

- **No byte while requests wait is the measure.** `SftpFs::from_pipes` counts the packets that go over the pipes each way, by their lengths: SFTP answers each request with exactly one packet, so the requests that wait are those sent less those answered. `SftpFs::silent_since` tells since when they have had no byte from the server: the last byte, or the request that came after a quiet spell; `None` while none waits. A slow server, or a slow link, sends something now and then.
- **The jobs on the host say so after 5 seconds of it**, or the timeout if that is shorter: their windows say `web has not answered for 0:25` in place of what they do, with the time running, and the list of jobs `no answer`. The task of the host looks each second, and tells the app since when the server has been quiet (`Done::Quiet`), and that it has said something again (`Done::Heard`).
- **Connection asks after `ssh.sftp_timeout_secs` of it**, 60 by default: the task tells the app of each whole timeout of the silence (`Done::Silent`, with its seconds), and `Done::Heard` closes the question. Connection says `web has not answered for 60 seconds`, with Reconnect, the default, Wait, and Cancel:
  - Reconnect ends the connection and connects again at once, without a second question. The requests that wait fail as the pipes end, and the jobs on the host wait for the next connection and go on there, as after Retry.
  - Wait keeps the connection; the question comes again after another timeout, `for 120 seconds`.
  - Cancel, as Esc, disconnects the host, and its jobs end, as Cancel does after a lost connection.
  - One question at a time for a host; a connection that ends takes its question with it.
- **An idle connection asks.** Once nothing has gone either way for half the timeout, at most 30 seconds, the task asks the server the canonical form of `/`, which it answers from memory, waking no disk; the timeout then holds for that request as for any other. So a connection that is gone while nothing waits is found too, without waiting for the next request.
- **`0` waits forever.** The Configuration dialog has the setting under SSH, and a change counts at the next check. An idle connection then asks nothing.
- Nothing is added to ssh's command line, and nothing probes the connection.

## Consequences

- A copy whose connection dies without a word stops for a minute, not for hours, and goes on after Reconnect.
- An `sftp-server` that hangs is asked about as well; Reconnect starts the file again, which may hang again.
- A server that is busy longer than the timeout keeps its connection with Wait, and nothing is written again. One that is often so needs a longer timeout, or 0.
- Nothing happens without the user: a connection gone overnight waits for an answer, as a lost one waits for Retry.
- A connection that is gone while nothing waits is found within 30 seconds and the timeout; until then the panels on the host show it as connected. Each connected host sends a request of some 30 bytes every 30 seconds while idle, which also keeps the mappings of NAT on the way.
- The panels' listings count as well, as they go over the same session.
