// Render the install guides to GIFs: node docs/install-guides/render.mjs [scene…]
// Needs Google Chrome and ffmpeg. Each scene's timeline is stepped frame by frame, so
// the GIFs are exact and the same every time.
import { spawn, execFileSync } from "node:child_process";
import { mkdtempSync, writeFileSync, rmSync, mkdirSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, dirname } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const out = join(here, "..", "assets", "install");
const FPS = 15;
const SCENES = { "mac-1-open": 8, "mac-2-blocked": 7.5, "mac-3-allow": 12.5, "windows": 13 };
const want = process.argv.slice(2).length ? process.argv.slice(2) : Object.keys(SCENES);
const chrome = process.env.CHROME || "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome";
mkdirSync(out, { recursive: true });

const profile = mkdtempSync(join(tmpdir(), "tfg-guides-"));
const proc = spawn(chrome, ["--headless=new", "--disable-gpu", "--hide-scrollbars", "--remote-debugging-port=9333", `--user-data-dir=${profile}`, "--allow-file-access-from-files", "about:blank"], { stdio: "ignore" });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

async function target() {
  for (let i = 0; i < 50; i++) {
    try {
      const list = await (await fetch("http://127.0.0.1:9333/json")).json();
      const page = list.find((t) => t.type === "page");
      if (page) return page.webSocketDebuggerUrl;
    } catch {}
    await sleep(200);
  }
  throw new Error("Chrome didn't start");
}

const ws = new WebSocket(await target());
await new Promise((r) => (ws.onopen = r));
let id = 0;
const waiting = new Map();
ws.onmessage = (m) => {
  const msg = JSON.parse(m.data);
  if (msg.id && waiting.has(msg.id)) { waiting.get(msg.id)(msg); waiting.delete(msg.id); }
};
const send = (method, params = {}) => new Promise((r) => { const n = ++id; waiting.set(n, r); ws.send(JSON.stringify({ id: n, method, params })); });

await send("Page.enable");
await send("Emulation.setDeviceMetricsOverride", { width: 960, height: 600, deviceScaleFactor: 1, mobile: false });
for (const name of want) {
  const frames = mkdtempSync(join(tmpdir(), `tfg-${name}-`));
  await send("Page.navigate", { url: `file://${join(here, name + ".html")}?render` });
  await sleep(800);
  const n = Math.round(SCENES[name] * FPS);
  for (let f = 0; f < n; f++) {
    await send("Runtime.evaluate", { expression: `setTime(${(f * 1000) / FPS})` });
    const shot = await send("Page.captureScreenshot", { format: "png" });
    writeFileSync(join(frames, `f${String(f).padStart(4, "0")}.png`), Buffer.from(shot.result.data, "base64"));
  }
  const gif = join(out, `${name}.gif`);
  execFileSync("ffmpeg", ["-y", "-loglevel", "error", "-framerate", String(FPS), "-i", join(frames, "f%04d.png"),
    "-vf", "split[a][b];[a]palettegen=max_colors=160:stats_mode=diff[p];[b][p]paletteuse=dither=bayer:bayer_scale=4:diff_mode=rectangle", "-loop", "0", gif]);
  rmSync(frames, { recursive: true });
  console.log(`${name}.gif`);
}
ws.close();
proc.kill();
await new Promise((r) => proc.once("exit", r));
try { rmSync(profile, { recursive: true, force: true }); } catch {}
