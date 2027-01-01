---
title: Other files in a note
---

A note can show what is in another file of the library: a program's source, a part of a longer text, a table kept as CSV.
The preview shows it in place, and shows it again when that file changes.

## A file's text

Name the file on a code block, from the note's own folder:

````markdown
``` {.python include="../src/plot.py" start-line=10 end-line=24}
```
````

## A note inside another

On a div, the file is read as Markdown, with its pictures, its links and the files it includes itself:

```markdown
::: {include="chapters/intro.md" shift-heading-level-by=1}
:::
```

## A CSV table

A code block with the class `csv-table` becomes a table, of its own text or of a file's:

````markdown
``` {.csv-table include="heights.csv" header-cols=1}
```
````

Columns of numbers are set to the right.
To give the table a caption, put a div of the same class around the code block and write the caption in it.

## What to know

- **Only files of the library** are shown, and no hidden ones.
  A note you opened alone, without its folder, shows none.
- **The text in the preview is the file as saved.** To change it, open that file.
- **Refresh Preview** (Cmd-R, or F5 on Windows and Linux) reads the files again.
  You need it only where Panda is not told of changes, as in some network folders.
  In a web browser, load the page again.
- **Notebooks and formats other than Markdown, CSV and TSV** are not shown in a div: the preview says so in their place, and the [Site view](words.md#a-para-site) shows them.
- **Past 1 MB** of other files in one note, the rest is left out, and the preview says so.

When you publish the note with pandoc or para, [panclude](https://github.com/ickc/panclude) and [csv-table](https://github.com/ickc/csv-table) do the same there; their pages have every option.
