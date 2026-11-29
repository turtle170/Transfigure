// Transfigure site worker: static pages come from ./public; this handles the dynamic bits.
//
//   POST /api/feedback   store feedback in D1 (rate-limited, no raw IPs kept)
//   GET  /api/latest     latest release version (cached for an hour)
//   GET  /install.sh     redirect to the latest install script
//   GET  /install.ps1    redirect to the latest PowerShell install script
//   GET  /get/mac        the app: latest .dmg (also /get/windows, /get/linux)

const REPO = "turtle170/Transfigure";
const KINDS = new Set(["idea", "bug", "format", "praise", "other"]);
const LIMIT_PER_HOUR = 5;
const APP_FILES = {
  "/get/mac": "Transfigure-mac.dmg",
  "/get/windows": "Transfigure-windows-setup.exe",
  "/get/linux": "Transfigure-linux.AppImage",
};

export default {
  async fetch(request, env, ctx) {
    const url = new URL(request.url);
    switch (url.pathname) {
      case "/install.sh":
      case "/install.ps1": {
        const file = url.pathname.endsWith(".sh") ? "transfigure-installer.sh" : "transfigure-installer.ps1";
        return Response.redirect(`https://github.com/${REPO}/releases/latest/download/${file}`, 302);
      }
      case "/get/mac":
      case "/get/windows":
      case "/get/linux":
        return Response.redirect(`https://github.com/${REPO}/releases/latest/download/${APP_FILES[url.pathname]}`, 302);
      case "/api/latest":
        return latest(request, ctx);
      case "/api/feedback":
        if (request.method !== "POST") return json({ error: "Use POST." }, 405, { allow: "POST" });
        return feedback(request, env);
      default:
        return env.ASSETS.fetch(request);
    }
  },
};

function json(body, status = 200, headers = {}) {
  return new Response(JSON.stringify(body), {
    status,
    headers: { "content-type": "application/json; charset=utf-8", "cache-control": "no-store", ...headers },
  });
}

async function latest(request, ctx) {
  const cache = caches.default;
  const key = new Request(new URL("/api/latest", request.url).toString());
  const hit = await cache.match(key);
  if (hit) return hit;
  // The releases/latest page redirects to /releases/tag/<version>; no API token or rate limit needed.
  let version = null;
  try {
    const r = await fetch(`https://github.com/${REPO}/releases/latest`, {
      method: "HEAD",
      redirect: "manual",
      headers: { "user-agent": "transfigure-site" },
    });
    const m = /\/releases\/tag\/([^/?#]+)$/.exec(r.headers.get("location") || "");
    if (m) version = decodeURIComponent(m[1]);
  } catch {}
  const res = new Response(JSON.stringify({ version }), {
    headers: {
      "content-type": "application/json; charset=utf-8",
      "cache-control": version ? "public, max-age=3600" : "no-store",
    },
  });
  if (version) ctx.waitUntil(cache.put(key, res.clone()));
  return res;
}

const clean = (v, max) => (typeof v === "string" ? v.trim().slice(0, max) : "");

async function sha256(text) {
  const bytes = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(text));
  return [...new Uint8Array(bytes)].map((b) => b.toString(16).padStart(2, "0")).join("");
}

async function feedback(request, env) {
  if (!(request.headers.get("content-type") || "").includes("application/json")) {
    return json({ error: "Send JSON." }, 415);
  }
  if (Number(request.headers.get("content-length") || 0) > 20000) {
    return json({ error: "That's too long." }, 413);
  }
  let data;
  try {
    data = await request.json();
  } catch {
    return json({ error: "That didn't look like a form submission." }, 400);
  }
  // Bots fill in the hidden "website" field; pretend it worked.
  if (clean(data.website, 200)) return json({ ok: true });

  const message = clean(data.message, 5000);
  if (message.length < 5) return json({ error: "Please write a few words first." }, 400);
  const kind = KINDS.has(data.kind) ? data.kind : "other";
  const version = clean(data.version, 200);
  const email = clean(data.email, 200);
  if (email && !/^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(email)) {
    return json({ error: "That email address doesn't look right. Leave it empty if you don't want a reply." }, 400);
  }

  // Rate limit by a salted hash of the IP, kept for an hour only.
  const ip = request.headers.get("cf-connecting-ip") || "unknown";
  const hour = Math.floor(Date.now() / 3_600_000);
  const who = await sha256(`${env.RATE_SALT || "transfigure"}:${hour}:${ip}`);
  const now = new Date().toISOString();
  await env.DB.prepare("DELETE FROM rate_limit WHERE created_at < ?")
    .bind(new Date(Date.now() - 3_600_000).toISOString())
    .run();
  const { n } = await env.DB.prepare("SELECT COUNT(*) AS n FROM rate_limit WHERE who = ?").bind(who).first();
  if (n >= LIMIT_PER_HOUR) {
    return json({ error: "Thanks, but that's a lot of feedback at once. Please try again in an hour." }, 429);
  }

  const country = request.cf && typeof request.cf.country === "string" ? request.cf.country : null;
  await env.DB.batch([
    env.DB.prepare("INSERT INTO rate_limit (who, created_at) VALUES (?, ?)").bind(who, now),
    env.DB.prepare(
      "INSERT INTO feedback (created_at, kind, message, version, email, country, user_agent) VALUES (?, ?, ?, ?, ?, ?, ?)",
    ).bind(now, kind, message, version || null, email || null, country, clean(request.headers.get("user-agent"), 300) || null),
  ]);
  return json({ ok: true }, 201);
}
