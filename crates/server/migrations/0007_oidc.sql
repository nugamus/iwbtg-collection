-- Google and Discord OIDC sign-in (#158; docs/ARCHITECTURE.md, Accounts and sign-in).
--
-- One row per started sign-in. Only the SHA-256 of the `state` is stored: the callback looks the
-- row up by that hash and deletes it in the same statement, so a replayed callback finds nothing.
-- The `nonce` and the PKCE verifier stay server-side and die with the row after ten minutes.
CREATE TABLE oidc_states (
    state_hash    BLOB PRIMARY KEY, -- SHA-256 of the state parameter
    provider      TEXT NOT NULL, -- 'google' | 'discord'
    nonce         TEXT NOT NULL, -- checked against the ID token
    code_verifier TEXT NOT NULL, -- PKCE verifier (RFC 7636)
    created_at    TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    expires_at    TEXT NOT NULL
);

CREATE INDEX oidc_states_expires ON oidc_states (expires_at);

-- A provider identity that has not picked a player name yet. The browser carries the one-time
-- token in a cookie; only its SHA-256 is stored, and the name form consumes the row.
CREATE TABLE oidc_pending (
    token_hash     BLOB PRIMARY KEY, -- SHA-256 of the one-time cookie token
    provider       TEXT NOT NULL, -- 'google' | 'discord'
    subject        TEXT NOT NULL, -- the provider's stable user id
    email          TEXT, -- lowercased; only when the provider verified it
    email_verified INTEGER NOT NULL DEFAULT 0,
    created_at     TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    expires_at     TEXT NOT NULL
);

CREATE INDEX oidc_pending_expires ON oidc_pending (expires_at);
