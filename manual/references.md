---
title: Numbers and references
---

Panda can number a note's figures, tables, equations and sections, and turn `@fig:bamboo` into "Figure 2", with a link to it.
The numbers in the preview follow your typing: put a figure before another, and every number after it changes at once.

It does so in a note that asks for it, with a line at the top:

```yaml
---
xref: true
---
```

In a folder that is a para site, a note needs no such line when the site's `parasite.toml` has `pandoc-xref` among its filters: `{ builtin = "pandoc-xref" }`, which needs nothing installed and no trust, or the program.

Give a thing a name in braces, then use the name:

```markdown
![A stand of bamboo](bamboo.svg){#fig:bamboo}

| Bamboo | Metres |
| ------ | -----: |
| Moso   |     28 |

: How tall it grows {#tbl:heights}

[$$h(t) = h_0 e^{kt}$$]{#eq:growth}

As @fig:bamboo and @tbl:heights show, and [@eq:growth] explains.
```

That reads "As Figure 1 and Table 1 show, and (Equation (1)) explains."
`[-@fig:bamboo]` gives the number alone.
At the start of a sentence, `@Fig:bamboo` gives the name a capital, if you have named figures "fig."
A heading marked `{.unnumbered}` is called by its title, and `\nameref{fig:bamboo}` gives the title or the caption of anything.
A name that nothing in the note has stays as you wrote it, as a citation does.

Numbers within each section (Figure 2.1), theorems, images beside each other, listings and kinds of your own are [pandoc-xref](https://github.com/ickc/pandoc-xref)'s, whose page has them all.
It is also the filter that gives the same numbers when pandoc makes a PDF, a Word document or a web page of the note.

- Sections are counted, but the preview does not show their numbers before the headings.
- A notebook's figures are not numbered yet.
