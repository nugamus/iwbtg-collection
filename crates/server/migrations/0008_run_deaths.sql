-- The death count of a verified run, for boards and the public profile (#57, #60).
--
-- `deaths` is the run's own counter after its last tick, reproduced by the verifier like
-- `ticks`; NULL until the run is verified and whenever the verifier is an older build.
ALTER TABLE runs ADD COLUMN deaths INTEGER;

-- A player's own boards read by the profile page (#60): the same key as `runs_board`, with the
-- death count it shows.
CREATE INDEX runs_account_board ON runs (account_id, package_id, map_id, mods, gameplay_hash, ticks);
