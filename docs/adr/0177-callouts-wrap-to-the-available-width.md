# 0177. Callouts wrap to the available width

- Status: Accepted
- Date: 2026-12-14
- Amends [ADR 0148](0148-callouts-look-as-marked-rows.md) and [ADR 0147](0147-the-search-of-a-tree-counts-on-the-line-over-its-buttons.md)

## Context

A long path could push the reason for a partial comparison past the right edge of the viewer. In other windows some callouts wrapped and others lost the end of the message even when the window had room for it.

## Decision

All four kinds of callout wrap between words and inside words wider than a line. The icon appears once, and the text lines up below the first line. The window measures the wrapped rows at its current width. If they exceed the space available, the last visible row ends with the usual cut mark.

## Consequences

The viewer and lists scroll below or above the callout, keeping a row of content where possible. The search limit and errors can take more than two rows between them. Dialogs leave room for their controls. In Configuration a callout can extend above the two rows reserved for hints.
