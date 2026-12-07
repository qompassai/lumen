# text-table/1 — lumen mirror of the localisation table (M-09)

**Format name:** `text-table/1` · **Version:** 0.1.0 (development
register) · **Status:** lumen-side mirror, Lane M-09 of the
extraction→adaptation implementation programme, 2026-12-07.
**Ardor shape of record:** `declare_text_table` (MAPPING.md row
M-09) — keyed text rows × N languages in one table, with named
sub-tables. This crate is that shape translated to lumen's own
conventions: a self-contained bundled crate on the
`lumen-combat-data` precedent (standalone workspace, excluded from
the root workspace explicitly, own gate runs), no MCP face, no
runtime dependency on any other engine.

**Ruling of record (Owner, 2026-12-07 ~13:03 PT, F-SM-1 fourth and
final family).** M-09 is reclassified as an SFW mechanism extract ON
THESE TERMS — format and machinery only (keying, per-language
column structure, fallback and validation behaviour); NO string
content from any source title crosses, and lumen-side strings are
authored lumen-side. Every string in this crate's fixtures and
tests was invented for this crate and is synthetic.

## 1. Document shape

One JSON object:

```json
{"format":"text-table/1","table_id":"...","default_language":"en","languages":["en","fr"],"rows":[{"key":"...","cells":{"en":"...","fr":"..."}}],"sub_tables":[{"sub_table_id":"...","rows":[...]}]}
```

- `format` — exactly `"text-table/1"` (else `LT-FORMAT`).
- `table_id` — non-empty string (else `LT-EMPTY-TABLE-ID`).
- `languages` — the per-language column structure: 1..=32 language
  tags, each non-empty, unique (`LT-DUPLICATE-LANGUAGE`), declared
  in lexicographic order (`LT-LANGUAGE-ORDER`). An empty list is
  `LT-EMPTY-LANGUAGES`.
- `default_language` — the fallback language; must be one of
  `languages` (`LT-DEFAULT-NOT-DECLARED`).
- `rows` — keyed text rows (see §2). At most 100 000 rows in a
  scope (`LT-UNBOUNDED`).
- `sub_tables` — named sub-tables (at most 64, `LT-UNBOUNDED`).
  Each carries the same row shape and inherits the table's language
  columns and default language. Sub-table ids are non-empty and
  unique (`LT-DUPLICATE-SUBTABLE`).

Unknown keys at any level are refused (`LT-SCHEMA`).

**Canonical form.** UTF-8, object keys sorted lexicographically at
every depth, compact separators, exactly one trailing newline. A
byte stream that parses but is not canonical is refused
(`LT-NON-CANONICAL`). Round-trip law: parse → serialise is
byte-identical for every conforming artefact.

## 2. Rows and keying

A row is `{"key": <string>, "cells": {<language>: <string>}}`.

- `key` — non-empty, at most 128 characters (`LT-EMPTY-KEY`,
  `LT-KEY-TOO-LONG`), unique within its scope — the main table, or
  one named sub-table (`LT-DUPLICATE-KEY`, naming the key and the
  scope). The same key in two different scopes is not a duplicate.
- `cells` — the row's per-language text. Every cell language must
  be a declared column (`LT-UNKNOWN-LANGUAGE-CELL`, naming the key
  and the language): a cell outside the declared column structure
  is a malformed row and is refused. Cell text is at most 8 192
  characters (`LT-CELL-TOO-LONG`).
- The default-language cell of every row must be present and
  non-empty (`LT-DEFAULT-CELL-EMPTY`, naming the key): the fallback
  of §3 must always have something to fall back to. A non-default
  cell may be absent or empty; that is a coverage gap (§4), not a
  structural error.

## 3. Fallback behaviour (pinned)

`lookup(key, language)` and `lookup_in(sub_table_id, key, language)`
return a `Lookup { text, language_used, fell_back }`:

1. `language` must be a declared column, else `LT-UNKNOWN-LANGUAGE`
   (naming it). `key` must exist in the scope, else
   `LT-UNKNOWN-KEY`; an unknown sub-table is `LT-UNKNOWN-SUBTABLE`.
2. If the row's cell for `language` is present and non-empty, the
   result is that text, `language_used = language`,
   `fell_back = false`.
3. Otherwise — the cell is absent **or empty**; the two are the
   same case — the result is the row's default-language text,
   `language_used = default_language`, `fell_back = true`. By §2
   the default cell is guaranteed present and non-empty, so a
   lookup over a declared key and language never fails for missing
   text and never returns an empty string.

## 4. Coverage reporting

`coverage()` (main scope) and `coverage_in(sub_table_id)` report,
for every non-default language in declared order, the sorted list
of keys whose cell for that language is absent or empty — the
missing-language coverage of the table, reported by name. A
language with no gaps appears with an empty list. Coverage is a
report, not a refusal: gaps are exactly what the §3 fallback covers
at lookup time.

## 5. Bounds and determinism

All bounds above are named refusals, never truncation. Parsing,
serialisation, lookup, and coverage are pure functions of the
document bytes: twin runs over the same bytes produce identical
canonical bytes, identical lookups, and identical coverage reports.
