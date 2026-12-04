-- Port lifecycle: one status per game and one verdict per tested engine revision (#62;
-- docs/format/game-metadata.md, Port status and Fidelity proof).
--
-- `port_status` is the server half of the catalog: the package on disk never holds it, so a
-- republish cannot erase it. A game with no row has no status (absent is unknown, not a default).
-- The fidelity columns are NULL until an admin records a proof, so `fidelity` is absent too.
--
-- `upgrade_verdicts` records what one engine revision did to the game's stored verified runs.
-- `differences` is a JSON array of {run_id, field, expected, actual}; it is NULL for safe,
-- unproven and failed. A SAFE row is what marks a revision tested; a NOT SAFE row never does.

CREATE TABLE port_status (
    package_id          TEXT PRIMARY KEY,
    status              TEXT NOT NULL CHECK (status IN ('beta', 'ranked', 'loved')),
    fidelity_state      TEXT CHECK (fidelity_state IN ('proven', 'unproven')),
    trace_cases         INTEGER,
    verified_clears     INTEGER,
    fidelity_checked_at TEXT, -- UTC ISO-8601; set with the status, NULL while unknown
    set_by              INTEGER REFERENCES accounts (id) ON DELETE SET NULL,
    set_at              TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
);

CREATE TABLE upgrade_verdicts (
    id            INTEGER PRIMARY KEY,
    package_id    TEXT NOT NULL,
    from_revision INTEGER NOT NULL, -- the last SAFE revision the check started from
    to_revision   INTEGER NOT NULL, -- the catalog package's declared revision
    gameplay_hash BLOB, -- the catalog entry's, so a failed check still names the package
    verdict       TEXT NOT NULL CHECK (verdict IN ('safe', 'not-safe', 'unproven', 'failed')),
    differences   TEXT,
    checked_at    TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    UNIQUE (package_id, to_revision)
);

-- The admin queue lists NOT SAFE reports newest first.
CREATE INDEX upgrade_verdicts_reports ON upgrade_verdicts (verdict, checked_at);
