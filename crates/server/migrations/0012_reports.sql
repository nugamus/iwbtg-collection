-- In-client bug reports (#197; docs/ARCHITECTURE.md, Reports).
--
-- One row per report the client sends from its script error screen: the player's note, the tail
-- of the client log and the newest replay (NULL when the client had none), plus the GitHub issue
-- it became. The database is the only writable path in production, so the attachments live here
-- rather than in a folder. There is deliberately no public download route.
--
-- `github_issue` is NULL until GitHub accepted the issue; `github_error` says why it did not.
-- An anonymous report is the point, so `account_id` is NULL unless a session came with it.

CREATE TABLE reports (
    id            INTEGER PRIMARY KEY,
    account_id    INTEGER REFERENCES accounts (id) ON DELETE SET NULL,
    description   TEXT NOT NULL,
    client        TEXT NOT NULL,
    log           BLOB NOT NULL,
    replay        BLOB,
    replay_sha256 BLOB,
    github_issue  INTEGER,
    github_error  TEXT,
    created_at    TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
);

CREATE INDEX reports_created ON reports (created_at);
