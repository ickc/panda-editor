"""Make the notebook fixtures: made-up notebooks, and what Jupytext does with
them (its text, its `--update` of a notebook from an edited text, its
`--to ipynb` of a text). See README.md beside this file for the command.

Every notebook here is made up by this script (never anyone's document).
Deterministic: a fixed seed; Jupytext's new cell ids are random, which the
tests ignore.
"""

import copy
import json
import os
import random
import shutil
import subprocess
import sys

import nbformat
from nbformat.v4 import new_code_cell, new_markdown_cell, new_notebook, new_raw_cell

HERE = os.path.dirname(os.path.abspath(__file__))
CASES = os.path.join(HERE, "cases")
KERNEL_PY = {"display_name": "Python 3", "language": "python", "name": "python3"}
KERNEL_R = {"display_name": "R", "language": "R", "name": "ir"}
KERNEL_JL = {"display_name": "Julia 1.11", "language": "julia", "name": "julia-1.11"}
LANG_PY = {"name": "python", "version": "3.14.0", "mimetype": "text/x-python"}


def nb(cells, kernel=KERNEL_PY, **meta):
    n = new_notebook()
    if kernel is not None:
        n.metadata["kernelspec"] = dict(kernel)
    n.metadata.update(meta)
    n.cells = cells
    return n


def code(src, **md):
    c = new_code_cell(src)
    c.metadata.update(md)
    return c


def mdc(src, **md):
    c = new_markdown_cell(src)
    c.metadata.update(md)
    return c


def raw(src, **md):
    c = new_raw_cell(src)
    c.metadata.update(md)
    return c


def with_outputs(c, n):
    """A code cell with outputs of every kind (made up)."""
    c.execution_count = n
    c.outputs = [
        nbformat.v4.new_output("stream", name="stdout", text="line one\nline two\n"),
        nbformat.v4.new_output(
            "execute_result",
            data={"text/plain": "42", "text/html": "<b>42</b>"},
            execution_count=n,
        ),
        nbformat.v4.new_output(
            "display_data",
            data={
                "image/png": "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==",
                "text/plain": "<Figure>",
            },
        ),
        nbformat.v4.new_output(
            "error",
            ename="ValueError",
            evalue="bad",
            traceback=["\x1b[0;31mValueError\x1b[0m: bad"],
        ),
    ]
    return c


def named_cases():
    cases = {}
    cases["sample"] = nb(
        [
            mdc("# Title\n\nSome *prose*."),
            mdc("A second cell.\n\n```python\nnot_a_cell = 1\n```"),
            with_outputs(code("import math\nprint(math.pi)", tags=["parameters"]), 1),
            code("s = '''\n```\n'''"),
            raw("<b>raw</b>"),
            mdc("two blanks\n\n\ninside"),
            code(""),
        ],
        language_info=LANG_PY,
    )
    cases["empty"] = nb([])
    cases["no_kernel"] = nb([code("x = 1"), mdc("text")], kernel=None)
    cases["r_kernel"] = nb([code("x <- c(1, 2)\nprint(x)"), mdc("prose"), code("%%python\nprint(1)")], kernel=KERNEL_R)
    cases["julia"] = nb([code("x = [1, 2]"), code("%%bash\nls -l"), mdc("## Head")], kernel=KERNEL_JL)
    cases["magics"] = nb(
        [
            code("%%bash\necho hi"),
            code("%%bash -e\necho hi"),
            code("%%time\nx = 1"),
            code("%matplotlib inline\nimport x"),
            code("%time x = 1  # escape"),
            code("!ls"),
            code("%%html\n<b>x</b>"),
            code("%%"),
            code("%% some args\nx"),
            mdc("%%html\n<i>in markdown</i>"),
        ]
    )
    cases["metadata"] = nb(
        [
            code("x = 1", tags=["a", "b"], slideshow={"slide_type": "slide"}),
            code("y = 2", collapsed=True, scrolled=False, ExecuteTime={"start": "x"}),
            code("z = 3", tags=[]),
            mdc("Prose with metadata", tags=["note"]),
            mdc("Title cell", title="A title"),
            raw("raw with metadata", raw_mimetype="text/latex"),
            raw("active raw", active="ipynb,md"),
            raw("tag-active raw", tags=["active-md"]),
            code("v = 1", lines_to_next_cell=2),
            code("w = 2", jupyter={"source_hidden": True}),
            code("u = 3", **{"bad key": 1}),
            code("q = 4", custom={"nested": [1, 2.5, None, True, "é"]}),
            code("f = 5", value=1e-05, big=12345678901234567890),
        ]
    )
    cases["front_matter"] = nb(
        [raw("---\ntitle: A notebook\nauthor: Someone\n---"), mdc("Body"), code("x = 1")]
    )
    cases["front_matter_spaced"] = nb([raw("\n---\ntitle: T\n---\n\n"), code("x = 1")])
    cases["fences"] = nb(
        [
            code("print('```')"),
            code("```\n````\n`````"),
            code("````python\nx"),
            mdc("```\nplain fence\n```"),
            mdc("```text\nnot code\n```"),
            mdc("~~~python\ntilde fence\n~~~"),
            mdc("```python\ncode in markdown\n```"),
            mdc("```{python}\nquarto\n```"),
            mdc("```R\nr code\n```"),
            mdc("```python .noeval\nnot run\n```"),
            mdc("    indented\n    code"),
        ]
    )
    cases["regions"] = nb(
        [
            mdc("<!-- #region -->\ninside\n<!-- #endregion -->"),
            mdc("<!-- #raw -->\nx"),
            mdc("text\n<!-- #endregion -->"),
            raw("<!-- #endraw -->"),
            mdc("<!-- plain html comment -->"),
            code("x = '<!-- #region -->'"),
        ]
    )
    cases["blank_lines"] = nb(
        [
            mdc("a\n"),
            mdc("b\n\n"),
            mdc("\nc"),
            mdc("\n\nd\n\n\n"),
            mdc(""),
            mdc(""),
            code("\n"),
            code("x\n\n"),
            raw(""),
            mdc("   "),
            code("  "),
        ]
    )
    cases["headers"] = nb(
        [
            mdc("---\nnot: a header\n---"),
            mdc("---"),
            mdc("jupyter:\n  kernelspec: x"),
            code("---"),
            raw("---\nraw: second\n---"),
        ]
    )
    cases["unicode"] = nb(
        [
            mdc("é ü ß 中文 😀 \u2028 sep"),
            code("s = 'naïve'  # 日本"),
            mdc("form\x0cfeed and \x1c sep"),
        ],
        kernel={"display_name": "Pythön 3 ✓", "language": "python", "name": "python3"},
    )
    cases["line_endings"] = nb(
        [mdc("crlf\r\nline\r\n"), code("x = 1\r\ny = 2"), mdc("lone\rcr"), code("a\r")]
    )
    cases["long_lines"] = nb(
        [mdc("word " * 400), code("x = '" + "y" * 5000 + "'")],
        kernel={"display_name": "A kernel with a very long display name " * 3, "language": "python", "name": "p"},
    )
    cases["jupytext_meta"] = nb(
        [code("x = 1", tags=["t"]), mdc("m")],
        jupytext={"formats": "ipynb,md", "cell_metadata_filter": "-all", "notebook_metadata_filter": "-all"},
    )
    cases["paired"] = nb([code("x = 1")], jupytext={"formats": "ipynb,md"})
    cases["filters"] = nb(
        [code("x", tags=["t"], other=1), mdc("m", other=2)],
        language_info=LANG_PY,
        jupytext={"notebook_metadata_filter": "language_info", "cell_metadata_filter": "tags"},
    )
    cases["split_at_heading"] = nb(
        [mdc("# One\ntext"), mdc("## Two\ntext"), mdc("plain\n# Three")],
        jupytext={"split_at_heading": True},
    )
    cases["cell_metadata_json"] = nb(
        [code("x", tags=["a"]), mdc("m", tags=["b"])], jupytext={"cell_metadata_json": True}
    )
    cases["hide_notebook_metadata"] = nb([code("x")], jupytext={"hide_notebook_metadata": True})
    cases["main_language"] = nb([code("x")], kernel=None, jupytext={"main_language": "python"})
    cases["quotes"] = nb(
        [
            code("s = '''\nopen"),
            mdc("after an open string"),
            code("t = \"\"\"\n```\n\"\"\""),
            code("u = '```'\n```"),
        ]
    )
    cases["other_languages"] = nb(
        [code("%%R\nx <- 1"), code("%%javascript\nconsole.log(1)"), code("%%sql\nSELECT 1"), code("%%latex\n$x$")]
    )
    return cases


FRAGMENTS = [
    "",
    "",
    "",
    "   ",
    "x = 1",
    "print('hi')",
    "# Heading",
    "## Sub",
    "    indented",
    "```",
    "````",
    "```python",
    "```python tags=[\"x\"]",
    "```R",
    "```text",
    "~~~",
    "<!-- #region -->",
    "<!-- #endregion -->",
    "<!-- #raw -->",
    "<!-- #endraw -->",
    "<!-- #md -->",
    "---",
    "jupyter:",
    "'''",
    '"""',
    "%%bash",
    "%matplotlib inline",
    "é ü 中文 😀",
    "a" * 300,
    "- item",
    "> quote",
]


def random_source(rng):
    n = rng.choice([0, 1, 1, 2, 3, 4, 6])
    lines = [rng.choice(FRAGMENTS) for _ in range(n)]
    sep = rng.choice(["\n"] * 8 + ["\r\n", "\r"])
    s = sep.join(lines)
    if rng.random() < 0.3:
        s += "\n" * rng.choice([1, 1, 2, 3])
    return s


def random_cases(count, seed):
    rng = random.Random(seed)
    out = {}
    for k in range(count):
        cells = []
        for _ in range(rng.randint(0, 8)):
            kind = rng.choice(["code", "code", "markdown", "markdown", "raw"])
            src = random_source(rng)
            md = {}
            if rng.random() < 0.2:
                md["tags"] = rng.choice([["a"], ["x", "y"], []])
            cells.append({"code": code, "markdown": mdc, "raw": raw}[kind](src, **md))
        kernel = rng.choice([KERNEL_PY, KERNEL_PY, KERNEL_R, None])
        out[f"random_{k:02d}"] = nb(cells, kernel=kernel)
    return out


def edits(n, rng):
    """Edited copies of a notebook (no outputs: the text has none): one
    cell changed, a cell inserted, removed, moved, tags changed, the
    kernel's name changed."""
    out = {}
    cells = n.cells
    if not cells:
        e = copy.deepcopy(n)
        e.cells.append(new_markdown_cell("A new cell."))
        out["insert"] = e
        return out
    i = rng.randrange(len(cells))
    e = copy.deepcopy(n)
    e.cells[i].source = e.cells[i].source + "\nedited = True" if e.cells[i].source else "edited = True"
    out["edit"] = e
    e = copy.deepcopy(n)
    e.cells.insert(rng.randrange(len(cells) + 1), new_code_cell("inserted = 1"))
    out["insert"] = e
    e = copy.deepcopy(n)
    del e.cells[i]
    out["remove"] = e
    if len(cells) >= 2:
        e = copy.deepcopy(n)
        c = e.cells.pop(0)
        e.cells.append(c)
        out["move"] = e
    e = copy.deepcopy(n)
    for c in e.cells:
        if c.cell_type == "code":
            c.metadata["tags"] = ["changed"]
            break
    out["tags"] = e
    if "kernelspec" in n.metadata:
        e = copy.deepcopy(n)
        e.metadata["kernelspec"]["display_name"] = "Renamed"
        out["kernel"] = e
    return out


# cell options as a fence or a region marker writes them: Jupytext's
# reading of each (`text_to_metadata`), for the tests of Panda's port
OPTIONS = [
    ("python", False),
    (" python", False),
    ("python tags=[\"a\", \"b\"]", False),
    ("python  tags=[\"parameters\"]  ", False),
    ("python active=\"ipynb\" hidden", False),
    ("python key=value", False),
    ("python key=\"unterminated", False),
    ("python a=1 b=2.5 c=true d=null e={\"x\": [1, 2]}", False),
    ("python a=1e-05 big=12345678901234567890", False),
    ("python tags=['single', 'quotes'] flag=True none=None", False),
    ("python {\"tags\": [\"json\"]}", False),
    ("python {not json}", False),
    ("R x=1", False),
    ("r x=1", False),
    ("wolfram language", False),
    ("wolfram language x=1", False),
    ("text", False),
    ("k=1k=1k=1", False),
    ("a = 1", False),
    ("--flag=1", False),
    ("python .noeval", False),
    ("python .class key=\"v\"", False),
    ("python bad key=1", False),
    ("python a.b=1 @c=2 d/e=3 f-g=4", False),
    ("python é=1", False),
    ("python x=\"é ü\"", False),
    ("", True),
    (" ", True),
    (" tags=[\"a\"]", True),
    (" A title", True),
    (" A title .class key=\"v\"", True),
    (" A title key=\"v\" other=1", True),
    (" title=\"x\"", True),
    (" {\"tags\": [\"j\"]}", True),
    (" Title {\"a\": 1}", True),
    (" hidden", True),
    (" a b c", True),
    (" key=", True),
    (" =1", True),
]


def write_nb(n, path):
    with open(path, "w", encoding="utf-8") as f:
        nbformat.write(n, f)


def jupytext(*args):
    subprocess.run(["jupytext", "--quiet", *args], check=True)


def main():
    if os.path.isdir(CASES):
        shutil.rmtree(CASES)
    os.makedirs(CASES)
    cases = named_cases()
    cases.update(random_cases(40, 20261127))
    rng = random.Random(1)

    # the notebooks, and Jupytext's text for each
    for name, n in cases.items():
        write_nb(n, os.path.join(CASES, name + ".ipynb"))
    jupytext("--to", "md", *[os.path.join(CASES, n + ".ipynb") for n in cases])

    # edited texts, and `jupytext --update` of the notebook from each
    upd = os.path.join(CASES, "update")
    os.makedirs(upd)
    names = []
    for name, n in cases.items():
        for kind, e in edits(n, rng).items():
            base = f"{name}.{kind}"
            shutil.copy(os.path.join(CASES, name + ".ipynb"), os.path.join(upd, base + ".ipynb"))
            text = subprocess.run(
                ["jupytext", "--quiet", "--to", "md", "--output", "-", "-"],
                input=nbformat.writes(e).encode(),
                capture_output=True,
                check=True,
            ).stdout
            with open(os.path.join(upd, base + ".md"), "wb") as f:
                f.write(text)
            names.append(base)
    jupytext("--update", "--to", "ipynb", *[os.path.join(upd, b + ".md") for b in names])

    # texts to notebooks (`jupytext --to ipynb`)
    txt = os.path.join(CASES, "fromtext")
    os.makedirs(txt)
    for name in cases:
        shutil.copy(os.path.join(CASES, name + ".md"), os.path.join(txt, name + ".md"))
    jupytext("--to", "ipynb", *[os.path.join(txt, n + ".md") for n in cases])

    from jupytext.cell_metadata import text_to_metadata

    with open(os.path.join(CASES, "options.json"), "w", encoding="utf-8") as f:
        out = []
        for text, allow_title in OPTIONS:
            lang, meta = text_to_metadata(text, allow_title=allow_title)
            out.append({"text": text, "allow_title": allow_title, "language": lang, "metadata": meta})
        json.dump(out, f, ensure_ascii=False, indent=1)
        f.write("\n")

    with open(os.path.join(CASES, "versions.json"), "w") as f:
        import jupytext as jt

        json.dump({"jupytext": jt.__version__, "nbformat": nbformat.__version__}, f)
        f.write("\n")
    print(f"{len(cases)} notebooks, {len(names)} updates", file=sys.stderr)


if __name__ == "__main__":
    main()
