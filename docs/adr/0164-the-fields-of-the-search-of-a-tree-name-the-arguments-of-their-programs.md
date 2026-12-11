# 0164. The fields of the search of a tree name the arguments of their programs

- Status: Accepted
- Date: 2026-12-10
- Amends: [ADR 0027](0027-search-of-a-whole-tree.md), [ADR 0047](0047-search-fields-remember-their-way-and-case.md), [ADR 0160](0160-by-name-the-search-of-a-tree-takes-fds-pattern-and-excludes.md)

## Context

By name, the label of Pattern named the arguments fd takes it with other than its defaults, `Pattern:` for a regular expression with smart case (ADR 0160); in the Text mode the fields were `Text:` and `Files:`, and said nothing of ripgrep's. `Exclude (separated by spaces):` told how to type the globs in its label, which grew long, while `Files:`, which takes them so too, did not tell it.

ripgrep took each glob with a case of its own: with smart case, `--iglob *.rs --glob !Target`, as `!Target` has a capital letter and `*.rs` not (ADR 0047). No label could name one argument for them, and one capital letter in the field told case apart in some globs and not in others.

Fields that search showed no placeholder, as their glyphs end them.

## Decision

- **In the Text mode the fields are Pattern and Glob**, as by name: the first is the pattern, in both tabs, its letter `p`; the second, Glob, its letter `l`, as `g` is Go to's.
- **The label of Pattern names the arguments ripgrep takes it with**: `--fixed-strings` but for a regular expression, ripgrep's default, and its case always, `--case-sensitive` too, as `Pattern (--fixed-strings --smart-case):` or `Pattern (--case-sensitive):`, from what builds ripgrep's command line (`ripgrep::Query::pattern_flags`), as fd's does (ADR 0160). The case shows in every state, though case is ripgrep's default.
- **By name, the label of Pattern names fd's syntax always**, `--regex` too, fd's default, which fd now gets: `Pattern (--regex):`. fd has no argument for smart case, so smart case shows none. No label of Pattern is bare in either tab.
- **ripgrep takes every glob with one argument**, `--glob` or `--iglob` (`ripgrep::Query::glob_flag`): with smart case, case counts in all of them once one of them has a capital letter, as the text's smart case counts for the whole text. The label of Glob names it, `Glob (--iglob):` or `Glob (--glob):`, and follows what is typed.
- **How to type the globs is a placeholder**: `separated by spaces`, faint in the second field of both tabs while it is empty; the label of Exclude is `Exclude glob (--exclude):`, which says what the field takes and, as the others, the argument its program takes it with, one that never changes, as fd tells case apart in every `--exclude`. A field that searches shows its placeholder left of its glyphs (`dialog::draw_field`).

## Consequences

- The labels say what runs, in both tabs, and a switch of the case of the globs or a capital letter typed changes the label at once.
- With smart case, `*.rs !Target` no longer finds `foo.RS`; case ignored does.
- The default case of the text shows as `Pattern (--smart-case):` in the Text mode.
- fd before 7.4, which has no `--regex` (Debian 10's `fdfind` 7.2), no longer searches by name with a regular expression, its default; it exits with a usage error, and the search shows nothing found.
- Alt+L goes to Glob; in the open list of Options it checks `--follow`, as Alt+P checks `--full-path` by name rather than go to Pattern.
