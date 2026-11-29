#!/usr/bin/env python3
"""Build the Transfigure site: wrap each page in site/pages/ with the shared layout.

    python3 site/build.py

Pages start with two lines, `title: …` and `description: …`, then the page body (HTML).
Output goes to site/public/<name>.html (index.html for the home page). The README GIFs are
copied from docs/assets/.
"""

import pathlib
import shutil

ROOT = pathlib.Path(__file__).resolve().parent
PAGES = ROOT / "pages"
PUBLIC = ROOT / "public"
REPO = "https://github.com/turtle170/Transfigure"

NAV = [
    ("index", "/", "Home"),
    ("features", "/features", "Features"),
    ("download", "/download", "Download"),
    ("about", "/about", "About"),
    ("feedback", "/feedback", "Feedback"),
]

LOGO = """<svg viewBox="0 0 1024 1024" aria-hidden="true"><defs><linearGradient id="forge" gradientUnits="userSpaceOnUse" x1="124" y1="382" x2="900" y2="648"><stop offset="0" stop-color="#FDBA74"/><stop offset=".45" stop-color="#F97316"/><stop offset="1" stop-color="#EA580C"/></linearGradient></defs><rect x="16" y="16" width="992" height="992" rx="216" fill="#14161B"/><rect x="20" y="20" width="984" height="984" rx="212" fill="none" stroke="#2E3138" stroke-width="16"/><rect x="124" y="382" width="260" height="260" rx="26" fill="url(#forge)"/><path d="M432 512H556" stroke="url(#forge)" stroke-width="56" stroke-linecap="round"/><path d="M518 458L572 512 518 566" fill="none" stroke="url(#forge)" stroke-width="56" stroke-linecap="round" stroke-linejoin="round"/><circle cx="764" cy="512" r="136" fill="url(#forge)"/></svg>"""

GITHUB = """<svg viewBox="0 0 16 16" aria-hidden="true"><path d="M8 0C3.58 0 0 3.58 0 8c0 3.54 2.29 6.53 5.47 7.59.4.07.55-.17.55-.38 0-.19-.01-.82-.01-1.49-2.01.37-2.53-.49-2.69-.94-.09-.23-.48-.94-.82-1.13-.28-.15-.68-.52-.01-.53.63-.01 1.08.58 1.23.82.72 1.21 1.87.87 2.33.66.07-.52.28-.87.51-1.07-1.78-.2-3.64-.89-3.64-3.95 0-.87.31-1.59.82-2.15-.08-.2-.36-1.02.08-2.12 0 0 .67-.21 2.2.82.64-.18 1.32-.27 2-.27.68 0 1.36.09 2 .27 1.53-1.04 2.2-.82 2.2-.82.44 1.1.16 1.92.08 2.12.51.56.82 1.27.82 2.15 0 3.07-1.87 3.75-3.65 3.95.29.25.54.73.54 1.48 0 1.07-.01 1.93-.01 2.2 0 .21.15.46.55.38A8.013 8.013 0 0016 8c0-4.42-3.58-8-8-8z"/></svg>"""


def layout(name: str, title: str, description: str, body: str) -> str:
    current = ' aria-current="page"'
    nav = "\n".join(
        f'      <a href="{href}"{current if key == name else ""}>{label}</a>' for key, href, label in NAV
    )
    full_title = "Transfigure: convert anything to anything" if name == "index" else f"{title} · Transfigure"
    return f"""<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{full_title}</title>
<meta name="description" content="{description}">
<meta property="og:title" content="{full_title}">
<meta property="og:description" content="{description}">
<meta property="og:image" content="https://transfigure.twgtsw.workers.dev/assets/social.png">
<meta property="og:image:width" content="1280">
<meta property="og:image:height" content="640">
<meta name="twitter:card" content="summary_large_image">
<meta name="theme-color" content="#0d0e11">
<link rel="icon" href="/favicon.ico?v=3" sizes="16x16 32x32 48x48">
<link rel="icon" href="/favicon.svg?v=3" type="image/svg+xml">
<link rel="icon" href="/assets/icon-32.png?v=3" sizes="32x32" type="image/png">
<link rel="apple-touch-icon" href="/assets/icon-180.png?v=3">
<link rel="stylesheet" href="/style.css">
<script src="/site.js" defer></script>
</head>
<body>
<a class="skip" href="#main">Skip to content</a>
<header class="site">
  <div class="wrap">
    <a class="brand" href="/">{LOGO}<span>Transfigure</span><span class="ver" data-latest-version>v0.1.0</span></a>
    <nav class="main" aria-label="Main">
{nav}
      <a class="gh-link" href="{REPO}">{GITHUB}<span>GitHub</span></a>
    </nav>
  </div>
</header>
<main id="main">
{body}
</main>
<footer class="site">
  <div class="wrap">
    <span>Transfigure is free and open source under the <a href="{REPO}/blob/main/LICENSE">Apache 2.0 licence</a>.</span>
    <span><a href="{REPO}">GitHub</a> · <a href="{REPO}/releases">Releases</a> · <a href="{REPO}/blob/main/docs/usage.md">Docs</a> · <a href="/feedback">Feedback</a></span>
  </div>
</footer>
</body>
</html>
"""


def main() -> None:
    for page in sorted(PAGES.glob("*.html")):
        text = page.read_text()
        head, body = text.split("\n---\n", 1)
        meta = dict(line.split(": ", 1) for line in head.strip().splitlines())
        out = PUBLIC / f"{page.stem}.html"
        out.write_text(layout(page.stem, meta["title"], meta["description"], body.strip()))
        print(f"built {out.relative_to(ROOT.parent)}")
    assets = PUBLIC / "assets"
    assets.mkdir(exist_ok=True)
    docs = ROOT.parent / "docs" / "assets"
    for gif in ("demo.gif", "bench.gif"):
        if (docs / gif).exists():
            shutil.copy2(docs / gif, assets / gif)
    for size in (180, 192, 512):
        shutil.copy2(docs / "icon" / f"icon-{size}.png", assets / f"icon-{size}.png")
    # The tab icon is its own drawing: the app icon's shapes are too small at 16 px.
    shutil.copy2(docs / "icon" / "favicon.svg", PUBLIC / "favicon.svg")
    shutil.copy2(docs / "icon" / "favicon.ico", PUBLIC / "favicon.ico")
    shutil.copy2(docs / "icon" / "favicon-32.png", assets / "icon-32.png")
    shutil.copy2(docs / "social.png", assets / "social.png")
    # Install guide GIFs (rendered by docs/install-guides/render.mjs).
    (assets / "install").mkdir(exist_ok=True)
    for gif in (docs / "install").glob("*.gif"):
        shutil.copy2(gif, assets / "install" / gif.name)

if __name__ == "__main__":
    main()
