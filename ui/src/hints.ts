// Whether the page shows keys beside commands (DESIGN, "Commands and keys":
// the keys shown). Where the primary pointer is a finger and no keyboard
// has been seen, a key beside a command ("Shift-Cmd-P" in a phone's menu)
// is noise: none is shown. A keyboard is seen by a key pressed with
// Cmd, Ctrl or Option (Alt), which a screen's keyboard never sends; from
// then on, until the page is loaded again, the keys are shown (an iPad
// with its keyboard). A computer's pointer is fine: keys always.

let keyboardSeen = false;

window.addEventListener(
  "keydown",
  (e) => {
    if (e.isTrusted && (e.metaKey || e.ctrlKey || e.altKey)) keyboardSeen = true;
  },
  { capture: true },
);

/** Whether a command's keys are shown beside it (the menus, the command
 * list). */
export function keyHints(): boolean {
  return keyboardSeen || !window.matchMedia("(pointer: coarse)").matches;
}
