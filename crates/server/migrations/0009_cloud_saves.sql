-- Cloud saves for Classic runs (#61; docs/ARCHITECTURE.md, Server).
--
-- One save per account and package. The bytes are the client's own `saves/<game id>.save` file:
-- an opaque BLOB the server stores and returns but never decodes or executes.
CREATE TABLE saves (
    account_id INTEGER NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    package_id TEXT NOT NULL,
    bytes      BLOB NOT NULL,
    updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')),
    PRIMARY KEY (account_id, package_id)
);
