# 0191. Button labels in F4 recovery

- Status: Accepted
- Date: 2026-12-23
- Amends: [ADR 0190](0190-recover-an-edit-after-a-failed-upload.md)

## Context

In F4 recovery, **Connect** also sent the edited copy as soon as the connection succeeded. **Show in panel** opened a new tab for each copy. The labels left these effects implicit.

## Decision

| Where | Label in ADR 0190 | Current label |
| ----- | ----------------- | ------------- |
| Default after an upload failure while connected | Retry | **Retry upload** |
| Default after an upload failure while offline | Connect | **Connect and upload** |
| The original changed during editing | Rename… | **Use another name…** |
| Recovery or quit warning with one copy | Show in panel | **Show in tab** |
| Quit warning with several copies | Show in panel | **Show in tabs** |
| SFTP timeout | Cancel | **Disconnect** |

The SFTP timeout dialog offers **Reconnect**, **Wait** and **Disconnect**. The separate question after a lost connection keeps **Retry** and **Cancel**.

## Consequences

Button order, shortcuts and defaults stay the same. After a failed transfer, Enter retries the upload, connecting first if necessary. After review or an editor error with verified changes, Enter reopens the copy and **Upload** sends it. In the quit warning, opening the copies in tabs cancels quitting.
