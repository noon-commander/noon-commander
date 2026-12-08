# 0143. A viewer opens over the one on screen

- Status: Accepted
- Date: 2026-12-08

## Context

The app had one viewer. A viewer that opened while another was on screen closed it: the line of a question about a taken name, which views its file ([ADR 0060](0060-the-question-about-a-taken-name.md)), the log of this run (Ctrl+\\), and the checksums viewed as text. After the question, the log, or the checksums, the user was back in the panels, and the file viewed before, its place, and whether it followed the file, were gone. F4 from the viewer on a file on a host met this most: the question about a file changed meanwhile ([ADR 0142](0142-an-edited-copy-asks-before-it-replaces-a-file-changed-meanwhile.md)) views that file, and the viewer it was edited from closed.

## Decision

- **A viewer opens over the viewer on screen, which is there again once it closes**, as it was: its place, its wrapping, whether it follows the file, and the question it waits to give back. Each viewer keeps the one it covers (`Viewing.under`); the app keeps the one on screen, as before, so that what works on the viewer works on the one on screen.
- **Only the viewer on screen reads.** The one it covers stops the read of a part and the look at the file it follows that it has on their way, by its token, and takes a new id, so that an answer already sent is dropped, as for a viewer closed (`App::cover`). Once on screen again, it asks for what it still wants: what it wants is worked out from what it holds, so nothing has to be kept of what was on its way.
- **What changes a file reaches every viewer on it.** A file the editor changed is read again in each viewer on it, the one on screen at once, one under another once it is back; a job that ends takes its question from every viewer, as from the dialogs.
- **`] f` and `[ f`, and Ctrl+\\ in the log, view in place of the viewer on screen**, as they did, over the same one; the log that `] f` goes on from stays in front of the dialogs it covered.
- **No list of viewers.** Nothing goes from one to another but closing the one on screen.

## Consequences

- Each viewer under another holds the parts it read, up to `viewer.window_mib` (128 MiB). How many there can be is what can open over a viewer: a question, the log, the checksums, each over the one before.
- A viewer under another reads again, once back, the part it was reading when covered, from the start of that part.
- Quitting stops the viewer on screen; those under it have nothing on their way.
