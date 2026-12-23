---
title: A tour
---

This page has one of everything Panda draws, to be changed and broken.
Do it in a copy: `panda try` makes one from a terminal, and in the Mac application Help > Try Panda on a Copy does.
Panda keeps every earlier version, so nothing here can be lost: the clock at the top of the right sidebar lists them.

## Words

Type anywhere, and the preview follows.
Words can be **strong**, *emphasised*, ~~struck out~~ or `code`, and [a link](index.md) goes to another page.
Put the cursor in one of them: its marks show while you are there, and hide when you leave.

> A quotation is set apart by a bar.

## Things to do

- [x] Open the tour
- [ ] Tick this box, with a click
- [ ] Press Enter at the end of this line: the list goes on
    - [ ] and Tab moves an item in

## A table

Click in the table, then "Edit table": the arrow keys, Tab and Enter move from cell to cell, and a row or a column can be dragged.

| Bamboo       | Metres | cm a day |
| ------------ | -----: | -------: |
| Moso         |     28 |      100 |
| Black bamboo |      9 |       30 |
| Arrow bamboo |      3 |       10 |

: How tall three bamboos grow, and how fast, in round numbers

## A formula

Formulas are TeX, drawn where they stand: $h(t) = h_0 e^{kt}$ in a line, or on their own.

$$
\frac{dh}{dt} = k h \left(1 - \frac{h}{H}\right)
$$

## A figure

![A stand of bamboo. Drop a picture of your own into the note to add one.](examples/bamboo.svg)

## Code

```python
def height(day, start=0.2, rate=0.35, full=28):
    """How tall a shoot is after some days, in metres."""
    grown = start * 2.718 ** (rate * day)
    return full * grown / (full + grown - start)
```

A footnote is written beside what it explains, and set at the end.[^1]

[^1]: Like this one. In the preview, the number goes there and back.

## Other files

A library holds more than notes.
Open each of these from the files at the left:

- [rainfall.csv](examples/rainfall.csv), a table in a file of its own, edited in the same grid;
- [rainfall.ipynb](examples/rainfall.ipynb), a Jupyter notebook, edited as text with its results under each cell;
- [week.taskpaper](examples/week.taskpaper), a TaskPaper outline: Cmd-D or Ctrl-D marks a task done, and the filter shows what is left.

## The same pages as a site

These pages are also a web site, made by [para](https://github.com/ickc/parasite) from this folder and the few lines of `parasite.toml`.
Click the globe at the top, or choose "Site view" in Panda's menu: the note you are writing shows as its page of the site, with the site's look and its links.
Its links walk the site: each page opens with its text beside it.
