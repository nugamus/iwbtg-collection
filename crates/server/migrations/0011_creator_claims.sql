-- Creator claims, game pages and takedown requests (#74; docs/format/game-metadata.md).
--
-- A claim is verified by moderator approval, not an email flag: a signed-in account with an
-- `approved` row is the "verified creator" until email verification exists. One claim per
-- account and package, and at most one approved claimant per package.
--
-- `game_pages` holds the server half of the catalog overlay. The catalog file on disk stays
-- package-only, so a republish cannot erase these fields.

CREATE TABLE creator_claims (
    package_id   TEXT NOT NULL,
    account_id   INTEGER NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    state        TEXT NOT NULL DEFAULT 'pending', -- pending | approved | rejected
    evidence     TEXT NOT NULL,
    requested_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    decided_by   INTEGER REFERENCES accounts (id) ON DELETE SET NULL,
    decided_at   TEXT,
    PRIMARY KEY (package_id, account_id)
);

CREATE UNIQUE INDEX creator_claims_one_approved
    ON creator_claims (package_id) WHERE state = 'approved';

CREATE TABLE game_pages (
    package_id       TEXT PRIMARY KEY,
    description      TEXT NOT NULL DEFAULT '',
    reuse_locked     INTEGER NOT NULL DEFAULT 0, -- asset-reuse opt-out
    approved_version TEXT,
    updated_by       INTEGER REFERENCES accounts (id) ON DELETE SET NULL,
    updated_at       TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
);

CREATE TABLE takedown_requests (
    package_id   TEXT NOT NULL,
    account_id   INTEGER NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    reason       TEXT,
    requested_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    state        TEXT NOT NULL DEFAULT 'pending' -- pending | accepted | rejected (#68)
);

CREATE INDEX takedown_requests_queue ON takedown_requests (state, requested_at);
