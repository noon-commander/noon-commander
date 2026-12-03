# 0117. The counts of a job share one line

- Status: Accepted
- Date: 2026-12-03
- Amends: [ADR 0110](0110-a-job-tells-its-files-from-its-directories.md), [ADR 0111](0111-a-job-tells-what-it-skipped-and-its-failures.md), [ADR 0116](0116-the-pace-of-a-job-follows-its-gauge.md)

## Context

The window of a job said its files and its directories on one line, `Files 150/1,000   Dirs 12/234`, and what it skipped and its failures on another under its time, `Skipped 3   Errors 2`, empty until the first. A part that was zero was left out of either, so the line of the counts shifted as a kind came, and the line under the time stood blank in nearly every job. With a failure, the whole of it was in bold and the color of what warns, the words as much as the counts, and entries skipped alone did not stand out at all.

## Decision

- **One line, with the time**: `F: 150/1,000   D: 12/234   S: 3   E: 2`, and the time against its right side, `Time: 0:10`, right under the line of the bytes of the job, its colon under that of the time left and its number right-aligned with it, so the time the job has worked stands under the time it has left ([ADR 0116](0116-the-pace-of-a-job-follows-its-gauge.md)). As the job counts, what it left follows the size of the files, and its time is not known yet, as an unknown time left: `F: 1,000   D: 234   4.2G   S: 0   E: 1        Time: -:--`.
- **A letter for each count**: `F:` files, `D:` directories, `S:` skipped, `E:` errors, and `Time:` for the time, so that the whole line fits beside the time on a common terminal, with room for large numbers. The words of the line under the time before took as much room as its numbers.
- **Over the gauge of the job, a line across the frame**, `╟───╢` as over the buttons, which sets the job as a whole, its gauge, its bytes, and its counts, apart from what it does now, the entry at hand and the gauge of its file over the line.
- **Every part, always**: a kind there is none of says `D: 0/0`, or `D: 0` as the job counts, and nothing left says `S: 0   E: 0`, so that no part comes or goes and the line does not shift. A move that renames still shows its entries, `3/5   S: 0   E: 0`. A job that waits its turn has an empty line, as it knows nothing yet.
- **The number stands out, not the line**: once not zero, the number of the entries skipped is in bold and the color of what warns, and that of the failures in bold and the color of errors (`dialog_warning_text`, `dialog_error_text`); the words, and a zero, are as the rest of the line. A name skipped as it was taken now stands out too: the count is small, and it is worth a look before the job ends.
- **The number is found in its message**: the line takes `job-skipped` and `job-errors` whole, and colors the number where the message has it, as the formats of the region write it, so that a language keeps its own order of the word and the number. A message that writes it otherwise shows it uncolored.
- The parts are spans (`Text::Spans`). A line too long for the window keeps its time whole and cuts the counts at their end, where it was cut in the middle.

## Consequences

- The window of every job is a line shorter: the line across takes the place of the line of what it left, and the counts that of the time. It never grows nor shifts as the job leaves something.
- A copy of files alone, and every checksum, says `D: 0/0`.
- The letters are to be learned; each stands where its word stood, in the same order, and Fluent says what each counts.
- On a narrow terminal, or with large numbers grouped, the end of the counts goes first: `Errors` before the rest, the time last.
