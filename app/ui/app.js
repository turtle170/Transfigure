// The Transfigure window. All file work happens in Rust (src/main.rs); this only draws.
const T = window.__TAURI__;
const invoke = T.core.invoke;
const $ = (id) => document.getElementById(id);

const state = { files: [], target: null, quality: "balanced", platform: "macos", busy: false };
const GROUP_NAMES = { "Convert": "Convert", "Extract": "Unpack", "Compress": "Compress", "Needs a tool": "Needs a free add-on" };

function el(tag, cls, text) {
  const e = document.createElement(tag);
  if (cls) e.className = cls;
  if (text != null) e.textContent = text;
  return e;
}

function size(n) {
  if (!n) return "";
  const u = ["B", "KB", "MB", "GB", "TB"];
  let i = 0;
  while (n >= 1000 && i < u.length - 1) { n /= 1000; i++; }
  return `${n < 10 && i ? n.toFixed(1) : Math.round(n)} ${u[i]}`;
}

function show(view) {
  for (const v of ["empty", "choose", "results"]) $(v).hidden = v !== view;
}

const fileName = (p) => p.split(/[\\/]/).filter(Boolean).pop() || p;

// ---- adding files ---------------------------------------------------------------

async function addPaths(paths) {
  const fresh = paths.filter((p) => !state.files.some((f) => f.path === p));
  if (!fresh.length || state.busy) return;
  show("choose");
  $("targets-title").textContent = "Looking at your files…";
  const infos = await invoke("inspect", { paths: fresh });
  state.files.push(...infos);
  renderChoose();
}

async function pick(directory) {
  const r = await T.dialog.open({ multiple: !directory, directory });
  if (!r) return;
  addPaths(Array.isArray(r) ? r : [r]);
}

// ---- choosing ---------------------------------------------------------------------

/** Targets every (readable) file can become, in the first file's order. */
function commonTargets() {
  const ok = state.files.filter((f) => !f.error);
  if (!ok.length) return [];
  return ok[0].targets.filter((t) => ok.every((f) => f.targets.some((u) => u.id === t.id && u.group === t.group)));
}

function renderChoose() {
  const list = $("file-list");
  list.replaceChildren();
  state.files.forEach((f, i) => {
    const li = el("li", "file" + (f.error ? " bad" : ""));
    li.append(el("div", "name", f.name));
    const meta = f.error ? "can't read this file" : [f.is_dir ? "Folder" : f.format || "Unknown format", size(f.size)].filter(Boolean).join(" · ");
    li.append(el("div", "meta", meta));
    const x = el("button", "x", "×");
    x.title = "Remove";
    x.onclick = () => { state.files.splice(i, 1); state.files.length ? renderChoose() : reset(); };
    li.append(x);
    list.append(li);
  });
  const n = state.files.length;
  $("files-title").textContent = n === 1 ? "1 file" : `${n} files`;
  $("targets-title").textContent = "Turn into";

  const targets = commonTargets();
  if (state.target && !targets.some((t) => key(t) === state.target)) state.target = null;
  const groups = $("target-groups");
  groups.replaceChildren();
  let current = null, chips = null;
  for (const t of targets) {
    if (t.group !== current) {
      current = t.group;
      groups.append(el("div", "group", GROUP_NAMES[t.group] || t.group));
      chips = el("div", "chips");
      groups.append(chips);
    }
    const c = el("button", "chip" + (t.needs ? " needs" : ""));
    c.setAttribute("aria-pressed", String(key(t) === state.target));
    c.append(el("span", "t", t.label));
    c.append(el("span", "e", t.needs ? t.needs.replace("needs ", "needs ") : "." + t.ext));
    if (t.lossy && !t.needs) c.append(el("span", "lossy", "smaller file"));
    c.onclick = () => { state.target = key(t); renderChoose(); };
    chips.append(c);
  }
  $("no-targets").hidden = targets.length > 0 || !state.files.some((f) => !f.error);
  renderNote(targets.find((t) => key(t) === state.target));
}

const key = (t) => `${t.group}:${t.id}`;

function renderNote(t) {
  const note = $("note");
  const go = $("go");
  note.replaceChildren();
  $("quality").classList.toggle("off", !t || t.group === "Extract");
  const ready = state.files.filter((f) => !f.error).length;
  go.textContent = ready > 1 ? `Convert ${ready} files` : "Convert";
  if (!t) {
    go.disabled = true;
    note.textContent = "Pick what your files should become.";
    return;
  }
  if (t.needs) {
    go.disabled = true;
    const tool = t.needs.replace("needs ", "");
    note.append(el("span", "warn", `${t.label} needs ${tool}, a free add-on.`));
    t.needs_ids.forEach((id, i) => {
      const b = el("button", "btn", `Get ${tool.split(" + ")[i] || tool}`);
      b.onclick = () => getTool(id, b);
      note.append(b);
    });
    return;
  }
  go.disabled = false;
  const out = state.files.find((f) => !f.error);
  const where = state.platform === "windows" ? "folder" : "folder";
  // "JPEG is lossy" means nothing to most people; say what it means for them.
  const plain = t.notes.map((n) => n.replace(/^(.+) is lossy$/, "$1 files are smaller but lose a little quality"));
  note.textContent = (plain.length ? plain.join(" · ") + ". " : "") + `Saved next to the original, in the same ${where}.`;
}

async function getTool(id, button) {
  button.disabled = true;
  button.textContent = "Getting it…";
  const r = await invoke("get_tool", { id });
  if (r === "installed") {
    await reinspect();
  } else {
    const note = $("note");
    note.replaceChildren(el("span", null, "The download page is open in your browser. Install it, then "));
    const again = el("button", "btn", "Check again");
    again.onclick = reinspect;
    note.append(again);
  }
}

async function reinspect() {
  const paths = state.files.map((f) => f.path);
  state.files = await invoke("inspect", { paths });
  renderChoose();
}

// ---- converting -------------------------------------------------------------------

async function go() {
  const t = commonTargets().find((x) => key(x) === state.target);
  if (!t || t.needs) return;
  const files = state.files.filter((f) => !f.error);
  state.busy = true;
  show("results");
  $("again").disabled = true;
  $("results-title").textContent = files.length > 1 ? `Converting ${files.length} files to ${t.label}…` : `Converting to ${t.label}…`;
  const list = $("result-list");
  list.replaceChildren();
  const rows = files.map((f) => {
    const li = el("li", "res");
    const st = el("span", "st");
    st.append(el("span", "spin"));
    const body = el("div", "body");
    body.append(el("div", "from", f.name), el("div", "to", "waiting…"));
    li.append(st, body);
    list.append(li);
    return li;
  });
  let finished = 0;
  const unlisten = await T.event.listen("progress", ({ payload: p }) => {
    const li = rows[p.index];
    if (!li) return;
    const to = li.querySelector(".to");
    if (p.state === "running") { to.textContent = "working…"; return; }
    finished++;
    $("meter-fill").style.width = `${(finished / rows.length) * 100}%`;
    li.classList.add(p.state);
    li.querySelector(".st").textContent = p.state === "done" ? "✓" : "✕";
    if (p.state === "done") {
      to.textContent = "→ " + fileName(p.output);
      const b = el("button", "btn", state.platform === "macos" ? "Show in Finder" : state.platform === "windows" ? "Show in Explorer" : "Show in folder");
      b.onclick = () => invoke("reveal", { path: p.output });
      li.append(b);
    } else {
      to.textContent = p.error || "failed";
    }
  });
  $("meter-fill").style.width = "0";
  const results = await invoke("convert", { paths: files.map((f) => f.path), target: t.id, quality: state.quality });
  unlisten();
  const bad = results.filter((r) => r.state === "failed").length;
  const good = results.length - bad;
  $("results-title").textContent = bad === 0 ? (good === 1 ? "Done" : `Done: ${good} files`) : good === 0 ? "That didn't work" : `${good} done, ${bad} didn't work`;
  $("again").disabled = false;
  state.busy = false;
}

function reset() {
  state.files = [];
  state.target = null;
  show("empty");
}

// ---- wiring -----------------------------------------------------------------------

$("pick-files").onclick = () => pick(false);
$("pick-folder").onclick = () => pick(true);
$("add-more").onclick = () => pick(false);
$("clear").onclick = reset;
$("go").onclick = go;
$("again").onclick = reset;
for (const b of $("quality").querySelectorAll("button")) {
  b.onclick = () => {
    state.quality = b.dataset.q;
    for (const o of $("quality").querySelectorAll("button")) o.setAttribute("aria-checked", String(o === b));
  };
}

T.webview.getCurrentWebview().onDragDropEvent(({ payload }) => {
  const over = payload.type === "enter" || payload.type === "over";
  $("drop").classList.toggle("over", over && !$("empty").hidden);
  $("dragging").hidden = !(over && $("empty").hidden && !state.busy);
  if (payload.type === "drop" && payload.paths && payload.paths.length) {
    $("drop").classList.remove("over");
    $("dragging").hidden = true;
    if (!$("results").hidden && !state.busy) reset();
    addPaths(payload.paths);
  }
});

invoke("platform").then((p) => {
  state.platform = p;
  document.body.classList.add(p === "macos" ? "mac" : p === "windows" ? "win" : "linux");
  if (p === "macos") $("drop").querySelector(".sub").textContent = "Photos, documents, videos, music, data and folders. Nothing leaves this Mac.";
});

// Used by the browser preview (docs screenshots); inert in the app.
window.addEventListener("mock-add", async (e) => {
  await addPaths(e.detail);
  const stage = new URLSearchParams(location.search).get("stage");
  if (stage === "chosen" || stage === "done") {
    const chip = [...document.querySelectorAll(".chip")].find((c) => c.textContent.startsWith("JPEG"));
    chip && chip.click();
  }
  if (stage === "done") go();
});
