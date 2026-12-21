# 0184. Diff distinguishes tabs from spaces

- Status: Accepted
- Date: 2026-12-21
- Amends [ADR 0175](0175-f-d-shows-what-differs-in-the-viewer.md)

## Context

In `user 1\told` and `user 12\tnew`, the same tab takes two cells on the first line and one on the second. Comparing the displayed spaces highlighted the tab along with the changed words. Replacing a tab with spaces up to the same stop could also leave the change without a word highlight.

## Decision

In both formatted views of `f c`, compare each run of blanks with its tabs intact. While expanding tabs, record the byte ranges they occupy in the displayed text of added and removed lines. Compare the pieces of each word between tabs, including empty pieces for consecutive tabs.

Keep word boundaries on displayed graphemes and apply the 60% limit to displayed bytes. For example, `\told` and `\tnew` differ in six of their 22 displayed bytes, so both words still stand out.

## Consequences

An unchanged tab keeps the line background when the text before it changes width. A changed run of blanks can stand out even when it occupies the same cells on both lines. The tab ranges are needed only while comparing words. Tab stops, file headers and raw text stay as before.
