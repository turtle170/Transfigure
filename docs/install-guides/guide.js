// Tiny timeline engine for the install guides. Each scene defines DURATION (seconds)
// and scene(t). render.mjs calls setTime(ms) per frame; opened in a browser it loops.
const ease = (p) => (p < 0.5 ? 2 * p * p : 1 - Math.pow(-2 * p + 2, 2) / 2);
const clamp = (x) => Math.max(0, Math.min(1, x));
const $ = (s) => document.querySelector(s);

/** Value at time t from [[time, value], …]; values are numbers or [x, y]. */
function track(t, keys) {
  if (t <= keys[0][0]) return keys[0][1];
  for (let i = 1; i < keys.length; i++) {
    const [t0, v0] = keys[i - 1], [t1, v1] = keys[i];
    if (t <= t1) {
      const p = ease(clamp((t - t0) / (t1 - t0 || 1)));
      return Array.isArray(v0) ? v0.map((a, j) => a + (v1[j] - a) * p) : v0 + (v1 - v0) * p;
    }
  }
  return keys[keys.length - 1][1];
}

/** Show `el` from a (fade in over d) until b (fade out). */
function show(el, t, a, b = Infinity, d = 0.25) {
  if (typeof el === "string") el = $(el);
  const o = clamp((t - a) / d) * (1 - clamp((t - b) / 0.2));
  el.style.opacity = o;
  el.style.visibility = o > 0 ? "visible" : "hidden";
  return o;
}

/** Pop-in scale for dialogs. */
function pop(el, t, a, b = Infinity) {
  if (typeof el === "string") el = $(el);
  const o = show(el, t, a, b, 0.18);
  const s = 0.92 + 0.08 * ease(clamp((t - a) / 0.18));
  el.style.transform = (el.dataset.base || "") + ` scale(${s})`;
  return o;
}

/** Centre of an element, in stage coordinates. */
function center(sel, dx = 0, dy = 0) {
  const r = $(sel).getBoundingClientRect();
  return [r.left + r.width / 2 + dx, r.top + r.height / 2 + dy];
}

const CURSOR_MAC = `<svg viewBox="0 0 20 30" width="34" height="50"><path d="M2 2 L2 23 L7 18.5 L10.5 27 L14 25.5 L10.6 17.3 L17 17.3 Z" fill="#000" stroke="#fff" stroke-width="1.6" stroke-linejoin="round"/></svg>`;
const CURSOR_WIN = `<svg viewBox="0 0 20 30" width="34" height="50"><path d="M2 2 L2 23 L7 18.5 L10.5 27 L14 25.5 L10.6 17.3 L17 17.3 Z" fill="#fff" stroke="#000" stroke-width="1.4" stroke-linejoin="round"/></svg>`;

/** Place the cursor along `keys`; `clicks` are times when it clicks. */
function cursor(t, keys, clicks = []) {
  const [x, y] = track(t, keys);
  const c = $("#cursor");
  const pressed = clicks.some((k) => t >= k && t < k + 0.12);
  c.style.transform = `translate(${x - 3}px, ${y - 3}px) scale(${pressed ? 0.9 : 1})`;
  clicks.forEach((k, i) => {
    let r = document.getElementById("rip" + i);
    if (!r) { r = document.createElement("div"); r.id = "rip" + i; r.className = "ripple"; $("#stage").append(r); }
    const p = (t - k) / 0.45;
    r.style.left = x + "px"; r.style.top = y + "px";
    r.style.opacity = p >= 0 && p <= 1 ? 1 - p : 0;
    r.style.transform = `scale(${0.4 + p})`;
  });
}

/** Captions: [[from, "1", "text"], …]; the last one whose time has come is shown. */
function captions(t, list) {
  let cur = null;
  for (const c of list) if (t >= c[0]) cur = c;
  const el = $("#caption");
  if (!cur) { el.style.opacity = 0; return; }
  if (el.dataset.key !== String(cur[0])) {
    el.dataset.key = String(cur[0]);
    el.innerHTML = (cur[1] ? `<span class="n">${cur[1]}</span>` : "") + `<span>${cur[2]}</span>`;
  }
  el.style.opacity = clamp((t - cur[0]) / 0.2);
}

window.setTime = (ms) => scene(ms / 1000);
window.addEventListener("load", () => {
  document.getElementById("cursor").innerHTML = window.WINDOWS ? CURSOR_WIN : CURSOR_MAC;
  if (new URLSearchParams(location.search).has("render")) { scene(0); return; }
  const start = performance.now();
  const loop = () => { scene(((performance.now() - start) / 1000) % DURATION); requestAnimationFrame(loop); };
  loop();
});
