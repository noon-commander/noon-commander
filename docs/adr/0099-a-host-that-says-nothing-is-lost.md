# 0099. A host that says nothing is lost

- Status: Accepted
- Date: 2026-11-26

## Context

A copy from one host to another stood still for hours after a link that was bad for a while. Its read requests had gone out and TCP had delivered them, but no answer came: the connection was gone at the other end. ssh had nothing left to send, so the kernel sent nothing again, and the master stayed `ESTABLISHED` with empty queues; `ServerAliveInterval` is 0 unless the config sets it, and TCP keepalive asks only after two hours of quiet. Nothing noticed, so the connection was not lost for the app, and the Retry of [ADR 0064](0064-jobs-wait-for-a-lost-host.md) never came. Closing the master by hand (`ssh -O exit`) made the job wait for the host and go on after Retry.

A keepalive that Noon Commander adds to ssh depends on the user's config, and covers only a connection that is gone, not an `sftp-server` that hangs, such as on a disk that does not answer. A probe of the connection beside the SFTP channel would tell the two apart, at the cost of a second mechanism. A timeout of each request is wrong for reads and writes in flight: 64 of them queue 2 MiB, which a slow link takes longer than any short timeout to carry.

## Decision

- **No byte while requests wait is the measure.** `SftpFs::from_pipes` counts the packets that go over the pipes each way, by their lengths: SFTP answers each request with exactly one packet, so the requests that wait are those sent less those answered. `SftpFs::silence` tells how long they have had no byte from the server, counted from the last byte, or from the request that came after a quiet spell; `None` while none waits. A slow server, or a slow link, sends something now and then.
- **The connection is lost after `ssh.sftp_timeout_secs` of it**, 60 by default. The task of the host looks each second; past the timeout it ends the connection as a lost one, with the reason `No answer for 60 seconds`: the Connection dialog asks, and the jobs on the host wait for Retry, as for any lost connection. Closing the connection ends the pipes, so the requests that wait fail.
- **An idle connection asks.** Once nothing has gone either way for half the timeout, at most 30 seconds, the task asks the server the canonical form of `/`, which it answers from memory, waking no disk; the timeout then holds for that request as for any other. So a connection that is gone while nothing waits is found too, without waiting for the next request.
- **`0` waits forever.** The Configuration dialog has the setting under SSH, and a change counts at the next check. An idle connection then asks nothing.
- Nothing is added to ssh's command line, and nothing probes the connection.

## Consequences

- A copy whose connection dies without a word stops for a minute, not for hours, and goes on after Retry.
- An `sftp-server` that hangs is caught as well; Retry connects again and starts the file again, which may hang again.
- A server that is busy longer than the timeout without a byte, such as one that writes a large file to a slow disk as it closes it, counts as lost, and Retry writes that file again. Such a server needs a longer timeout, or 0.
- A connection that is gone while nothing waits is found within 30 seconds and the timeout; until then the panels on the host show it as connected. Each connected host sends a request of some 30 bytes every 30 seconds while idle, which also keeps the mappings of NAT on the way.
- The panels' listings count as well, as they go over the same session.
