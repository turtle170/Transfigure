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

LOGO = """<svg viewBox="0 0 32 32" aria-hidden="true"><defs><linearGradient id="g" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="#a99bff"/><stop offset="1" stop-color="#38bdf8"/></linearGradient></defs><rect x="2" y="2" width="28" height="28" rx="8" fill="#15151c" stroke="url(#g)" stroke-width="2"/><path d="M9 11h14M16 11v12" stroke="url(#g)" stroke-width="3" stroke-linecap="round"/><path d="M19 19l4 4-4 4" fill="none" stroke="#38bdf8" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" transform="translate(-1 -4)"/></svg>"""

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
<meta property="og:image" content="/assets/demo.gif">
<meta name="theme-color" content="#0b0b0f">
<link rel="icon" href="/favicon.svg" type="image/svg+xml">
<link rel="stylesheet" href="/style.css">
<script src="/site.js" defer></script>
</head>
<body>
<a class="skip" href="#main">Skip to content</a>
<header class="site">
  <div class="wrap">
    <a class="brand" href="/">{LOGO}<span>Transfigure</span></a>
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
    for gif in ("demo.gif", "bench.gif"):
        src = ROOT.parent / "docs" / "assets" / gif
        if src.exists():
            shutil.copy2(src, assets / gif)
    (PUBLIC / "favicon.svg").write_text(LOGO.replace(' aria-hidden="true"', ' xmlns="http://www.w3.org/2000/svg"'))


if __name__ == "__main__":
    main()
