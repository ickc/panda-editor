// Images pasted or dropped into the text (DESIGN, "Images pasted or
// dropped"). The page sends the bytes, and the name of a
// dropped file as a suggestion, to the server (`POST /attach`), which
// decides where the image goes and its name, and refuses what is not an
// image it takes; the page then writes `![](relative/path.png)` where the
// image was pasted or dropped, through the editor as typing is. Nothing is
// written when the server refuses, and the notice says why. A paste that
// holds text pastes the text (some programs put both on the clipboard);
// files that are not images are left to CodeMirror (a text file dropped is
// its text).

import { EditorSelection, type Extension, StateEffect, StateField } from "@codemirror/state";
import { EditorView } from "@codemirror/view";

import { serverAddress } from "./address";
import { markdownLink } from "./paths";

/** The most the server takes, in bytes (panda-core's `IMAGE_MAX`): the
 * server decides; this only spares sending a file it would refuse. */
export const IMAGE_MAX = 20_000_000;

/** What the images need of the page. */
export interface ImageHooks {
  /** The note the text is, now (a rename changes it). */
  note(): string;
  /** Whether `view` is still the open note's (else the link has nowhere
   * to go). */
  current(view: EditorView): boolean;
  /** Says something in the notice; `clear` takes it away if it still
   * says that. */
  tell(text: string): void;
  clear(text: string): void;
}

/** Where the links of images on their way will go: positions of the
 * text, moved by every change (text typed right there stays after them,
 * since it was typed after the paste). */
const addWait = StateEffect.define<{ id: number; pos: number }>();
const endWait = StateEffect.define<number>();
const waiting = StateField.define<ReadonlyMap<number, number>>({
  create: () => new Map(),
  update(value, tr) {
    let next: Map<number, number> | null = null;
    const own = () => (next ??= new Map(value));
    if (tr.docChanged) for (const [id, pos] of value) own().set(id, tr.changes.mapPos(pos, -1));
    for (const e of tr.effects) {
      if (e.is(addWait)) own().set(e.value.id, e.value.pos);
      else if (e.is(endWait)) own().delete(e.value);
    }
    return next ?? value;
  },
});
let nextId = 1;

/** Whether `f` looks like an image (the server judges by its bytes; an
 * iPhone's HEIC is sent too, so that the person hears why it is not
 * taken). */
function looksLikeImage(f: File): boolean {
  return f.type.startsWith("image/") || /\.(png|jpe?g|gif|webp|heic|heif|avif|svg)$/i.test(f.name);
}

/** The files of a paste: a clipboard's items (some engines give an image
 * only there), else its files. */
function pastedFiles(data: DataTransfer): File[] {
  const out: File[] = [];
  for (const item of Array.from(data.items ?? [])) {
    if (item.kind !== "file") continue;
    const f = item.getAsFile();
    if (f !== null) out.push(f);
  }
  return out.length > 0 ? out : Array.from(data.files ?? []);
}

/** Sends one image; its path in the library, or an error whose message is
 * for the person. */
async function upload(note: string, file: File, named: boolean): Promise<string> {
  if (file.size > IMAGE_MAX) throw new Error(`it is larger than ${IMAGE_MAX / 1_000_000} MB, the most Panda takes`);
  const query = new URLSearchParams({ note });
  if (named && file.name !== "") query.set("name", file.name);
  let res: Response;
  try {
    res = await fetch(serverAddress(`attach?${query}`), { method: "POST", body: file, credentials: "same-origin" });
  } catch {
    throw new Error("the server could not be reached");
  }
  let answer: { path?: string; message?: string } = {};
  try {
    answer = await res.json();
  } catch {
    // (no JSON: the status says enough)
  }
  if (!res.ok || typeof answer.path !== "string") {
    throw new Error(answer.message ?? `the server answered ${res.status}`);
  }
  return answer.path;
}

/** Saves `files` and writes their links at `pos` (moved by what is typed
 * meanwhile), one change: one undo. */
async function add(view: EditorView, hooks: ImageHooks, files: File[], pos: number, named: boolean, left: number): Promise<void> {
  const id = nextId++;
  view.dispatch({ effects: addWait.of({ id, pos }) });
  const note = hooks.note();
  const adding = files.length === 1 ? "Adding the image…" : `Adding ${files.length} images…`;
  hooks.tell(adding);
  const saved: string[] = [];
  const refused: string[] = [];
  // (one at a time: the server takes them so too)
  for (const f of files) {
    try {
      saved.push(await upload(note, f, named));
    } catch (e) {
      const what = named && f.name !== "" ? f.name : "the image";
      refused.push(`${what} was not added: ${e instanceof Error ? e.message : String(e)}.`);
    }
  }
  const said: string[] = [...refused];
  if (left > 0) said.push(`${left === 1 ? "A file that is not an image was" : `${left} files that are not images were`} left out: only images are added.`);
  if (saved.length > 0) {
    if (hooks.current(view)) {
      const at = view.state.field(waiting).get(id) ?? view.state.selection.main.head;
      const from = hooks.note();
      const text = saved.map((p) => "!" + markdownLink("", from, p)).join("\n\n");
      const sel = view.state.selection.main;
      view.dispatch({
        changes: { from: at, insert: text },
        effects: endWait.of(id),
        // the cursor after the links, if it was where they went (any
        // other cursors stay where they were)
        ...(sel.empty && sel.head === at
          ? { selection: view.state.selection.map(view.state.changes({ from: at, insert: text })).replaceRange(EditorSelection.cursor(at + text.length)) }
          : {}),
        userEvent: "input.paste",
        scrollIntoView: true,
      });
    } else {
      said.push(`Saved as ${saved.join(", ")}; ${note} was closed before the link could be written.`);
    }
  } else if (hooks.current(view)) {
    view.dispatch({ effects: endWait.of(id) });
  }
  if (said.length > 0) hooks.tell(said.join(" "));
  else hooks.clear(adding);
}

/** The editor's part: a paste of images (and no text), and a drop of
 * files that holds images. */
export function images(hooks: ImageHooks): Extension {
  return [
    waiting,
    EditorView.domEventHandlers({
      paste(event, view) {
        const data = event.clipboardData;
        if (!data) return false;
        // text and an image together (as some programs copy): the text
        if (data.getData("text/plain") !== "") return false;
        const files = pastedFiles(data);
        const found = files.filter(looksLikeImage);
        if (found.length === 0) return false;
        event.preventDefault();
        // (a pasted image's name is the system's, "image.png": the server
        // names it by the time)
        void add(view, hooks, found, view.state.selection.main.head, false, files.length - found.length);
        return true;
      },
      drop(event, view) {
        const files = Array.from(event.dataTransfer?.files ?? []);
        const found = files.filter(looksLikeImage);
        // (no image: CodeMirror's own drop, of text or of a text file)
        if (found.length === 0) return false;
        event.preventDefault();
        const pos = view.posAtCoords({ x: event.clientX, y: event.clientY }) ?? view.state.selection.main.head;
        void add(view, hooks, found, pos, true, files.length - found.length);
        return true;
      },
    }),
  ];
}

/** A file dropped anywhere else on the page would make the browser show it
 * in the page's place: it does nothing instead. */
export function keepPageOnDrop(): void {
  const files = (e: DragEvent) => Array.from(e.dataTransfer?.types ?? []).includes("Files");
  window.addEventListener("dragover", (e) => {
    if (files(e)) e.preventDefault();
  });
  window.addEventListener("drop", (e) => {
    if (files(e)) e.preventDefault();
  });
}
