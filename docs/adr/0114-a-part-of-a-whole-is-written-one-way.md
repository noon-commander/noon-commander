# 0114. A part of a whole is written one way

- Status: Accepted
- Date: 2026-12-03

## Context

A part of a whole was written three ways. The frame of a panel and the location menu wrote the free space of a volume of its size with a slash between blanks, `212G / 994G`; Ctrl+g and the title of the viewer wrote where they are with a slash alone, `5/42`, `1.5M/4.0M`, as vim's ruler does; the window of a job and the Reading window wrote `150 of 1,000` and `4.0M of 16.0M`. Each message had its own slash or its own word, so nothing kept them alike.

## Decision

- **A slash alone, no blanks**: `212G/994G`, `5/42`, `Files 150/1,000   Dirs 12/234   1.2G/4.2G`, `At 32.0M/100M`, as vim and mc write a position. It is short, which a frame and a title need.
- **One message**: `pair` writes every pair; the messages that hold one take it whole (`panel-space`, `message-panel-info`, `job-files`, `viewer-read-at`, …). Fluent passes no variables to a term, so the code puts each pair together with `fl!("pair", …)`, numbers as numbers, in the formats of the region.
- **The viewer is given it**: `noc-viewer`, with text of its own, cannot read the app's messages, so `Viewer::render` takes a function that writes a pair, as it takes one that writes a size. Its lines are written in the formats of the region before, and its `?` for lines not known yet is its own text (`viewer-lines-unknown`). Its seven messages of the position are three: as it goes, at the end, and following, whatever the pair holds.
- **Pairs in rows line up**: `cells::PairColumns`, from the location menu, pads each part on the left to the widest in its column, so that the slashes line up, `212G/ 994G` over `12.0G/64.0G`: a short second part leaves blanks after the slash rather than move it. Under the gauges of a job, where each pair starts a line of its own and what follows it stands in a column of its own, the pairs are written as they are, against the left side ([ADR 0115](0115-the-bytes-of-a-job-follow-its-gauge.md)).
- Words stay words: the card of a volume says `12.0G free of 64.0G (18%)`, and a speed is `2.0M/s`.

## Consequences

- The free space in the frame of a panel and the sizes in the location menu take two cells fewer.
- A translation changes the look of every pair in one place, but cannot write one pair differently from the others.
