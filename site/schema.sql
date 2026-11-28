-- Feedback from the website. Apply with:
--   wrangler d1 execute transfigure-feedback --remote --file schema.sql
CREATE TABLE IF NOT EXISTS feedback (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  created_at TEXT NOT NULL,
  kind TEXT NOT NULL,
  message TEXT NOT NULL,
  version TEXT,
  email TEXT,
  country TEXT,
  user_agent TEXT
);
CREATE INDEX IF NOT EXISTS feedback_created ON feedback (created_at);

-- Salted hashes of IPs, kept for one hour to rate-limit submissions.
CREATE TABLE IF NOT EXISTS rate_limit (
  who TEXT NOT NULL,
  created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS rate_limit_who ON rate_limit (who);
CREATE INDEX IF NOT EXISTS rate_limit_created ON rate_limit (created_at);
