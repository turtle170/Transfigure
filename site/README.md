# Transfigure website

A Cloudflare Worker serving static pages from `public/`, plus a small API in `src/worker.js`:

- `POST /api/feedback` stores feedback in the D1 database `transfigure-feedback` (rate-limited by a salted, hourly IP hash; raw IPs are never stored).
- `GET /api/latest` returns the latest release tag.
- `/install.sh` and `/install.ps1` redirect to the latest release's install scripts.

## Edit and deploy

Pages live in `pages/` (two header lines, `---`, then HTML). The shared header and footer are in `build.py`.

```bash
cd site
python3 build.py                 # writes public/*.html and copies the GIFs from docs/assets
wrangler dev                     # local preview (run the schema with --local first)
wrangler deploy
```

First-time setup on a new account: `wrangler d1 create transfigure-feedback` (update the id in `wrangler.jsonc`), `wrangler d1 execute transfigure-feedback --remote --file schema.sql`, and `wrangler secret put RATE_SALT`.

## Read feedback

```bash
wrangler d1 execute transfigure-feedback --remote \
  --command "SELECT id, created_at, kind, message, version, email FROM feedback ORDER BY id DESC LIMIT 20"
```
