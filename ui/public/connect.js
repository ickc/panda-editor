// "Open Remote…" (DESIGN, "A library over SSH", "In the applications"): the
// page of the near end's window (crates/panda-server/src/remote/window.rs).
// It shows the state it is told, and says what the person chose. What `ssh`
// and the other computer say is shown as text only.
"use strict";

const at = (id) => document.getElementById(id);
const post = (what, body) =>
  fetch(`connect/${what}`, { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify(body ?? {}) });

const dark = matchMedia("(prefers-color-scheme: dark)");
const ground = () => (document.documentElement.dataset.ground = dark.matches ? "ink" : "paper");
dark.addEventListener("change", ground);
ground();

/** What is shown now, so that a field is not touched while it is typed in. */
let phase = "";
let question = null;

function why(section, text) {
  const p = section.querySelector(".why");
  p.textContent = text ?? "";
  p.hidden = !text;
}

function fill(c) {
  at("host").value = c.host;
  at("path").value = c.path;
  at("jump").value = c.jump;
}

function kept(all) {
  const rows = all.map((c) => {
    const row = document.createElement("li");
    const button = document.createElement("button");
    button.type = "button";
    button.textContent = `${c.host}  ${c.path}${c.jump ? `  (through ${c.jump})` : ""}`;
    button.addEventListener("click", () => void post("open", c));
    row.append(button);
    return row;
  });
  at("kept").querySelector("ul").replaceChildren(...rows);
  at("kept").hidden = rows.length === 0;
}

function ask(q) {
  if (q?.id === question?.id) return;
  question = q;
  at("asked").hidden = q === null;
  at("cancel").hidden = q !== null;
  if (q === null) return;
  at("question").textContent = q.text;
  const field = at("answer");
  field.value = "";
  field.type = q.kind === "text" ? "text" : "password";
  at("see").checked = false;
  const typed = q.kind === "secret" || q.kind === "text";
  field.hidden = !typed;
  at("seen").hidden = q.kind !== "secret";
  at("yes").hidden = q.kind === "note";
  at("yes").textContent = q.kind === "yes" ? "Yes" : "Continue";
  (typed ? field : q.kind === "yes" ? at("no") : at("cancel")).focus();
}

function show(s) {
  at("form").hidden = s.phase !== "form";
  at("busy").hidden = s.phase !== "connecting" && s.phase !== "open";
  at("lost").hidden = s.phase !== "lost";
  why(at("form"), s.why);
  why(at("lost"), s.why);
  for (const b of document.querySelectorAll(".forget")) b.hidden = s.changed === null;
  at("back").hidden = !s["one-window"];
  at("by-itself").hidden = s.why !== null;
  at("doing").textContent = s.phase === "open" ? `Connected to ${s.host}` : s.host ? `Connecting to ${s.host}…` : "Connecting…";
  at("said").textContent = s.said.join("\n");
  ask(s.phase === "connecting" ? s.asked : null);
  if (s.phase === phase) return;
  phase = s.phase;
  if (phase === "form") {
    at("with").textContent = s.own
      ? "Over SSH. It asks for your password or code there, unless it knows Panda’s key."
      : "Over SSH, with your own ssh, its keys and its settings.";
    at("host").placeholder = s.own ? "me@box" : "me@box, or a name in ~/.ssh/config";
    at("key").hidden = !s.own;
    at("line").textContent = s.key ?? s["no-key"] ?? "";
    at("copy").hidden = s.key === null;
    kept(s.kept);
    if (s.to.host !== "") fill(s.to);
    at("host").focus();
  }
  if (phase === "lost") at("again").focus();
}

at("form").addEventListener("submit", (e) => {
  e.preventDefault();
  void post("open", { host: at("host").value, path: at("path").value, jump: at("jump").value });
});
at("asked").addEventListener("submit", (e) => {
  e.preventDefault();
  if (question === null) return;
  void post("answer", { id: question.id, text: question.kind === "yes" ? "yes" : at("answer").value });
  at("answer").value = "";
});
at("see").addEventListener("change", () => (at("answer").type = at("see").checked ? "text" : "password"));
for (const id of ["cancel", "no"]) at(id).addEventListener("click", () => void post("cancel"));
for (const b of document.querySelectorAll(".forget")) b.addEventListener("click", () => void post("forget"));
at("copy").addEventListener("click", () => {
  // (the page's address is no secure context everywhere: no clipboard API)
  getSelection().selectAllChildren(at("line"));
  document.execCommand("copy");
  at("copy").textContent = "Copied";
});
at("back").addEventListener("click", () => void post("leave"));
at("again").addEventListener("click", () => void post("open"));

void (async () => {
  let seen = "";
  for (;;) {
    try {
      const s = await (await fetch(`connect/state?${seen}`)).json();
      seen = s.version;
      show(s);
    } catch {
      // (the application is closing)
      await new Promise((done) => setTimeout(done, 1000));
    }
  }
})();
