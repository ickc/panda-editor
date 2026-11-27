# Notebook fixtures: Jupytext as the oracle

`make.py` makes up notebooks (never anyone's document: every cell is in
the script) and asks Jupytext what it does with them. The tests
(`crates/panda-core/tests/notebook.rs`, and `cell_options_are_read_as_jupytext_reads_them`
in `src/notebook/tests.rs`) read what it wrote, so `cargo test` needs
neither Jupytext nor the network.

Made with Jupytext 1.19.7 and nbformat 5.11.1 (`cases/versions.json`), by
this command, from the repository's root:

    pixi exec -s jupytext -s nbformat -- python -I crates/panda-core/tests/notebook/make.py

It replaces `cases/`. Jupytext gives new cells random identifiers, so a
run changes those in `cases/update/` and `cases/fromtext/`; the tests
ignore them.

What is in `cases/`:

- `NAME.ipynb`: 25 notebooks named for what they hold (fences of every
  length, region markers inside cells, magics, metadata, front matter,
  blank lines, line endings, Unicode, filters, ...) and 40 random ones
  made of hostile lines (seed 20261127).
- `NAME.md`: `jupytext --to md NAME.ipynb`. Panda's text must be the same,
  byte for byte, and put back must give `NAME.ipynb` byte for byte.
- `update/NAME.EDIT.md` and `update/NAME.EDIT.ipynb`: an edited text (one
  cell changed, a cell inserted, removed, moved, tags changed, the
  kernel's name changed; written by Jupytext from an edited copy of the
  notebook) and `jupytext --update --to ipynb` of `NAME.ipynb` from it.
- `fromtext/NAME.ipynb`: `jupytext --to ipynb` of `NAME.md`.
- `options.json`: Jupytext's `text_to_metadata` of 39 cell option lines.
