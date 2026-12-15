-- Board reads (#57): the death count and package version a verified run was checked against.
--
-- `deaths` is NULL until the verifier has reproduced the run, like `ticks`: a run is
-- board-visible only when both are set. `version` is the catalog package version whose
-- `gameplay_hash` matched the replay, or NULL when the catalog did not name one. The
-- `run_reviews.state` 'banned' value (0006) is written by the review queue's Ban action.
ALTER TABLE runs ADD COLUMN deaths INTEGER;
ALTER TABLE runs ADD COLUMN version TEXT;

-- The deaths-ordered board read: fewest deaths first, then time, then the earlier submission.
CREATE INDEX runs_board_deaths ON runs (package_id, map_id, mods, gameplay_hash, deaths, ticks, submitted_at);
