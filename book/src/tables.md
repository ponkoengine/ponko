# Tables from a spreadsheet

> **Maturity: [experimental](maturity.md).** Game: none. Tests:
> `tests/tables.rs`. Platforms: only where that test runs. Graphics: not
> involved. Missing: a reference game with a table in it.

Items, enemies, prices, levels of difficulty: a list of things that differ
only in their numbers is easiest to balance in a spreadsheet. Save it as CSV
in `assets/`, and each row becomes a struct of the game.

```csv
id,name,price,damage,kind,seasons,days_to_grow,#balancing
turnip,Turnip seeds,20,,seed,spring; summer,3.5,cheap on purpose
bow,"Bow, short",65,2,weapon,,,
```

```rust
{{#include ../../tests/tables.rs:table}}
```

The first row names the columns, which are the fields of the struct. The first
column names the rows: `items["bow"]`, or `items.get("bow")` for a name that may
not be there. `for (id, item) in items` goes through all of them in the file's
order, and `items.rows()[2]` is the third.

Ask the table each time you need a number, as with
`ctx.world.resource::<Table<Item>>()["bow"].price`. With
[hot reload](data-files.md) on, saving in the spreadsheet then changes the
running game. Keep the `id` in components and save files, not the row.

## What a cell can say

| Field | Cell |
|---|---|
| `String` | the text; spaces around it don't count |
| `u32`, `f32` and other numbers | `40`, `1.5`, `-3`, `35%` for 0.35 |
| `bool` | `yes` or `no`, `true` or `false`, `1` or `0` |
| an `enum` without values | the name of the variant, as `serde` has it |
| `Vec<T>`, `Vec2`, `[f32; 3]` | the parts with `;` between them: `spring; summer` |
| `Color` | `#ff8800` |
| `Option<T>` | as `T`; an empty cell is `None` |
| a struct or a map | JSON: `{"wood": 3}` |

- An empty cell of any other field is a mistake, unless the field has
  `#[serde(default)]`. A text or a list may be empty.
- A column whose name begins with `#` is for people, and so is a row that
  begins with `#`: notes, formulas, headings. A column that no field takes is
  told once, as it may be a typing mistake.
- Two files with the same kind of row need a type each:
  `struct Seed(Item);` and `load_table::<Seed>`.

## From the spreadsheet

- **Excel**: Save As, *CSV UTF-8*. The plain *CSV* breaks letters such as `ü`,
  and the engine says so.
- **LibreOffice**: Save As, *Text CSV*, character set *UTF-8*.
- **Google Sheets**: File, Download, *Comma-separated values*.

Commas, semicolons and tabs between the cells are all read, and quotes and line
breaks in them. Where a program writes semicolons, a number may have a comma:
`1,5`.

## Mistakes

A mistake says where it is, counted as the spreadsheet counts, and all of them
are told at once:

```text
items.csv: row 14, price: "4O" is not a number
row 20, kind: "sead" isn't known, did you mean "seed"?
row 31, id: "bow" is the name of row 9 too
```

In setup `load_table` panics with it; `try_load_table` returns it. While the game
runs the old rows stay until the file is right. [`ponko cook`](cli.md#ponko-cook) and
`ponko package` refuse a table in which a row has no name, or one that another
has.

`Table::from_csv(text)` reads a table that comes from somewhere else, such as a
[mod](mods.md) or a server.

## In the editor

A double click on a CSV file in the editor's Files panel shows it as a table.
Click a cell and type; **Enter** goes down, **Tab** to the right, and cells copied
from a spreadsheet are pasted where the selection is. A name that is there twice
is red. Only the cells that change are written, so the file stays as the
spreadsheet made it.

All texts of a game in all its languages can stand in such a table too: see
[One table for all languages](localization.md#one-table-for-all-languages).
