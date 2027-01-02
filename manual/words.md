---
title: The words
---

What Panda calls things, and what each one means.
The same words are used in the menus, the command list and this manual.

## Libraries and drafts

**Library**
: A folder you open in Panda.
  Panda lists its files, searches them and keeps their history.
  Each library is restricted until you trust it on your device (see [Start here](index.md)).

**Draft**
: A note started with New Note (Cmd-N, or Ctrl-N) in the application, before you choose where it lives.
  Drafts are kept together in a library of their own, called Drafts.

**The library switcher**
: In the applications, the library's name at the top of the files is also a button.
  It lists your libraries: the one you are in first, with a tick, and then the others, each with where it is in small grey words.
  A dot after a name means a window shows that library already.
  Choose one to go there, or "Open a folder…" to add another.
  Ctrl-R opens the list from the keyboard, and so does File > Switch Library… on a computer.
  "⋯" beside a library, or a right click on it, offers Forget, which takes it off the list and keeps its history.
  In a web browser the name is plain text, since the page serves one library only.

## Kinds of file

What a file is, told from its name.
Each kind opens in its own view (below).

**Note**
: A Markdown file: `.md`, `.markdown`, `.qmd` or `.Rmd`.

**Outline**
: A TaskPaper file (`.taskpaper`): projects, tasks and notes, one to a line.
  Cmd-D marks a task done, and an outline can be filtered by a query.

**Notebook**
: A Jupyter notebook (`.ipynb`).
  Panda shows its cells as one text, with their outputs under them.
  It runs a cell only when you connect the notebook to a Jupyter server, in a library you trust.
  Then "Notebook: run above", "run below" and "run from here", in the command list or by a right-click on a cell's run button, run the cells on one side of the cursor, stopping at the first error.

**Table file**
: A file of comma- or tab-separated values (`.csv`, `.tsv`).
  An edit changes the cells it touches and nothing else in the file.
  One of more than 2,000,000 rows or 100,000 columns opens as text.

**File of text**
: Code, settings and plain text, such as `.py`, `.toml` or `.txt`: the characters as they are, coloured by their language.
  Panda changes nothing in such a file but what you type.

## Views

How the editor shows a file.
Changing the view changes how the file is drawn, nothing else: it is the same file, saved the same way.

**Document**
: The text styled as you type it.
  Headings are larger, the Markdown marks hide when the cursor is away from them, and formulas and pictures are drawn in place.
  A picture is drawn when it is alone on its line, written `![text](file.png)` or by reference (`![text][name]`, with `[name]: file.png` anywhere in the note).
  Notes, outlines and notebooks open as documents.

**Table**
: A grid of cells.
  Table files open as tables.

**Text**
: The characters as they are, in one font of fixed width, with the lines numbered and coloured by the file's language.
  Files of text open as text.

"Show as text" and "Show as document", in the command list and in the View menu, change the view of a note or an outline; "Show as text" and "Show as table" change a table file's.
A note shown as text keeps its keys (Enter still goes on with a list) and its preview.
In the text view, "View: show whitespace" shows each tab as an arrow and each space as a faint dot, except a single space between two words, as VS Code's "boundary" does.
A non-breaking space is a small ring, and every other space of Unicode's (an em space, a thin space, an ideographic space, …) a faint box; hold the pointer over one to read its name.
Spaces at a line's end are on a tint. No character moves when it is turned on.
Characters of no width (a zero-width space, a word joiner, a byte-order mark) are a dot in every view, shown or not.

**The table editor**
: Not a view but a panel over one table inside a note: its cells in a grid, as in a spreadsheet.
  Option-Cmd-Enter (Ctrl-Alt-Enter elsewhere) opens it when the cursor is in a table.

  With a cell selected, paste puts a block of cells copied from a spreadsheet there, the table growing to hold it; select several cells (Shift and the arrows, or drag) to copy them to one.

  In a table of more than 2,000 cells a long line of a cell is cut with "…" in the grid; editing the cell shows all of it.

![The table editor open over a note.](pictures/table.png)

## Tabs

**Tab**
: Every file you open is a tab in its library's window.
  The row of tabs shows above the editor once two or more are open.
  Cmd-click (Ctrl-click elsewhere) on a file opens it in a new tab; in the applications, Cmd-T asks for a file to open in a new tab and Cmd-W closes the tab.

**Temporary tab**
: A plain click on a file opens it in the temporary tab, whose name is in italics.
  The next file you click takes its place, so reading from note to note does not fill the row with tabs.
  The tab becomes an ordinary one, kept open, as soon as you type in it, or when you double-click its name, or choose "Tab: keep this tab open" (File > Keep Tab Open in the application).
  A file opened by its name (Cmd-P) or by Cmd-click always gets an ordinary tab.

## The preview

**The preview**
: The pane beside the editor that shows the note as it reads, drawn by pandoc's rules.
  It is not a view: a note shown as text keeps it.
  It follows the cursor as you write, unless you turn "Reading follows writing" off in Panda's menu.
  It shows [other files that the note includes, and CSV tables](including.md) too.

## A para site

A folder with a `parasite.toml` in it is a **para site**: para builds a website from its notes, with the site's own theme, filters and links.
For a note or a notebook inside such a folder, Panda can show its page as para builds it, in the preview's place: the **Site view**.
This manual is such a site, so you can try it here.

![The Site view: a page of this manual beside its text.](pictures/site.png)

- **Turning it on.** The globe beside the preview's eye, at the top, or "Site view" in Panda's menu.
  On a phone, choose it in Panda's menu; it then takes Read's place.
  Panda remembers the choice for the library, on this device.
  For a note outside a site, and where Panda was built without para, there is no globe and the preview shows as usual.
- **While you write.** The page is made again half a second after you stop typing.
  Only the parts of the page that changed are put in, so it does not jump; a new title or another change to the page's head loads it again, at the same place.
  "Making this note's page…", "slow" and "could not make this page" (with para's message) are said in the status line; when a page cannot be made, the last one made stays.
  The first Site view in a restricted library on a computer (and again after an update of Panda's pandoc) first says "Preparing the Site view…": pandoc is compiled for this computer, once, which takes from half a minute to some minutes, and much memory.
  The App Store's build of the Mac application comes without pandoc: its first Site view downloads it, once (and again after an update of it), and says so; if that fails, the status line says why, with a Retry button.
- **A notebook** is shown as last saved, with the outputs in its file: its page is made again with the site, a few seconds after each save, by you or by Jupyter, and nothing in it is run.
  A notebook that the site does not publish (a draft, or one that `parasite.toml` leaves out: a collection takes notebooks only when its `ext` names `.ipynb`) has no page, and the status line says so.
- **Kept together by headings.** The Site view follows the editor by its headings: the heading at or above the editor's top line (or the cursor's line, when you move the cursor) is shown at the same height.
  Scrolling the Site view with the pointer in it moves the editor the same way.
  Clicking a heading in the Site view puts the cursor on that heading in the editor.
  A heading the page has no matching id for is skipped.
- **The whole site.** Behind the note's page Panda builds the rest of the site, into a folder of its own and never into yours, and again two seconds after each save.
  So the page has its sidebars and menus, and you can walk the site in the Site view: click its title for the front page, a tag for its posts.
  A page that is no note of yours (a list of posts, a tag, the search) shows with a strip above it: the arrow goes back, and it follows what you save.
  What could not be built is said in the status line; the rest is there.
- **Links.** A link to another note or notebook of the site opens it; links to other sites open in a new browser tab, as the preview's do.
- **In a restricted library**, the page loads nothing from other hosts (a theme's web fonts or MathJax from a CDN do not load), runs none of the site's own scripts (its theme's do run), finds nothing in the site's search, and of the site's filters only its wasm filters run; the status line says so once (its × puts the words away), and "Trust this library", under the shield, lifts it.
- **A site's programs, in a trusted library.** When the site's folder, or a folder above it in the library, has a pixi environment (a `pixi.toml`, or a `pyproject.toml` with a pixi table, and `pixi install` run there), the programs the site's build starts (filters such as `pandoc-crossref` or `pantable`, `pdf2svg`) are found in that environment first, as `pixi run` would find them.
  Panda never installs it: if the environment is not installed, the status line says so once, with the folder to run `pixi install` in.
  A restricted library never uses it.
  The App Store's build of the Mac application cannot run them: macOS's sandbox runs no program from a folder you opened.
- **What it is not.** The site is not published, and your own output folder is not touched: for that, build it with para.
