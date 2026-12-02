# 0109. A delete counts bytes but goes by its entries

- Status: Accepted
- Date: 2026-12-02

## Context

While a job counted what it had to do, its window said only how many entries it had found, `1,234 found`, though a copy and a checksum sum the sizes of the files as they count. A delete knew nothing of sizes, and its window said `150 of 1,234` to the end, with nothing of how much it was removing, or had removed.

A delete gets the sizes for nothing: the listings it walks give each entry's metadata, and it looks at each target it was given. But removing a file takes as long whatever its size, so its bytes tell nothing of how far it is in time, unlike those of a copy or a checksum, which read or write them. A shred, to come, writes over what it removes, so its bytes are its work.

## Decision

- **Counting says the size**: `Event::Scanning` carries the bytes of the files found so far, next to the entries, from every job that counts, and the window says `1,234 found, 4.2G`, a size of none too (`0B`).
- **A delete counts bytes**: it sums the sizes of the files as it counts, those of a file alone, as a copy does (`job::file_size`), and reports those of the files removed or skipped as it goes (`bytes_done`, `bytes_total`), so that its window says `150 of 1,234, 1.2G of 4.2G`. It reads nothing for them, so `bytes_copied` stays zero.
- **Its pace follows its entries** (`JobView::paced_by_entries`): its gauge, its percentage in the list of jobs and the corner, and its clock go by the entries, and it shows neither speed nor time left, as before. A job whose bytes are its work, a copy, a checksum, and a shred to come, goes by its bytes where it has any.

## Consequences

- A delete's gauge and its bytes may tell different shares: `12%` with half of the bytes gone, after a few big files.
- Its bytes are those of the files as listed, not the space that removing them frees: a file with other hard links frees nothing, and counts each time.
