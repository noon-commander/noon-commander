# 0142. An edited copy asks before it replaces a file changed meanwhile

- Status: Accepted
- Date: 2026-12-08
- Amends: [ADR 0060](0060-the-question-about-a-taken-name.md)

## Context

F4 on a host edits a local copy, which goes back over the file once the editor changed it. It went back with `overwrite`, which replaces without asking, and nothing kept how the file was when it came. Another program or user that changed the file on the host while the copy was in the editor lost that change without a word.

## Decision

- **The copy goes back without `overwrite`**, so the copy job looks at the file on the host just before it writes, and asks about it as about any taken name (`Event::Exists`, with the file's size and time as they are then).
- **The app answers for a file as the copy came.** `edit` tells how the copy was before the editor ran: its size, and its time, which the copy job gave it from the file on the host. Where the file on the host has that size and that time, to the second, as SFTP keeps it, the app answers Overwrite at once, and nothing shows. A side that does not tell its size or time counts as changed. Only the file the copy came from is so: a name that Rename… gave the copy, taken too, is asked about as any taken name, and Abort there leaves the copy where the dialog of a copy that did not go back says.
- **A changed file asks one question**, in the colors of warnings, titled Edit: the path, `It changed while it was edited.`, a line for the edited copy and one for the file on the host, each with its size and time and each viewing its file, as the question of a copy has them, then where the copy stays. Overwrite replaces the file; Rename… puts the copy beside it, under a name free there that it offers; Cancel, the default, keeps the copy where the question said, with no other dialog after it, and the viewer on the file reads it again, as the host has it now. It is the question about a taken name of a copy job (`Purpose::Conflict`, `Answer::Job`), with its own words and buttons.

## Consequences

- One more look at the file on the host, a round trip, before each copy goes back.
- A change made while the copy goes back is still replaced, and so is one of the same size within the second of the time the copy came with. A file removed from the host meanwhile is made again, without a question.
- A file whose time the copy could not take, as from a server that does not tell it, asks each time.
- A copy kept by Cancel goes nowhere by itself: it stays in the runtime directory, as one that could not go back does, and the question is the only place that says where.
