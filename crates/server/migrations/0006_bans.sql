-- Account bans (#1586: a ban follows only once cheating is confirmed, never on suspicion alone;
-- banned players lose their leaderboard access).
--
-- `banned_at` is UTC ISO-8601 like the other timestamps; NULL means not banned. Only the review
-- queue's `ban` action writes it (crates/server/src/admin.rs), and clearing it is the documented
-- unban support action (crates/server/README.md). The reason stays in `run_reviews.note`.
--
-- The `run_reviews.state` values (0004_review_queue.sql) gain 'banned'; a migration that has run
-- is never edited, so the new value is documented here instead.

ALTER TABLE accounts ADD COLUMN banned_at TEXT;
