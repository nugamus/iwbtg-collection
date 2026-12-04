# iwbtg-server

axum + SQLite: accounts, catalog downloads, replay intake, the admin review queue, account bans
and the removal list. `cargo run -p iwbtg-server` listens on 127.0.0.1:8080 (`--bind`/`IWBTG_BIND`),
database `data/iwbtg.db` (`--db`/`IWBTG_DB`), catalog `IWBTG_CATALOG_DIR`, takedown contact
`IWBTG_TAKEDOWN_CONTACT` (unset, `GET /takedown` leaves the link out).

- Entry: `src/main.rs` (config, listeners), `src/lib.rs` (router), one module per area (`auth`,
  `admin`, `boards`, `catalog`, `claims`, `lifecycle`, `submissions`, `reports`, `verify`,
  `replays`, `saves`, `profile`, `removal`, `takedown`, `pages`, `rate_limit`, `mail`, `health`).
- Migrations: `migrations/` (run at startup). Deployment: `deploy/` (`docker compose up -d --build`
  in that folder; secrets only in `/srv/iwbtg/*.env`).
- Tests: `cargo nextest run -p iwbtg-server` (in-process, no port).

## Port lifecycle

A game has at most one server-owned status, `beta`, `ranked` or `loved`, stored in
`port_status` with the fidelity proof (`state` proven/unproven, `trace_cases`,
`verified_clears`, `checked_at`) and the admin and time that set it. `/catalog.json` joins the
status and fidelity into the package half by game `id` at request time; the file on disk never
holds them, so a republish cannot erase them, and a game with no row has neither field. Set it
on the admin listener with `POST /status/{package_id}` (or the queue page's form, which posts
`/status`), TOTP-gated like the review actions.

At startup the server compares each catalog package's declared `engine_rev` with the game's last
SAFE revision. Above it, an `iwbtg-server upgrade` child re-runs every `verified` run stored for
that game and writes one `upgrade_verdicts` row: `safe`, `not-safe` (with the differing runs and
fields), `unproven` (no verified run) or `failed` (the child crashed or timed out; retried). Only
SAFE advances the revision. A NOT SAFE report appears under Engine upgrade reports in the admin
queue and is mailed to the admin accounts when `SMTP_URL`/`MAIL_FROM` are set. Nothing exists
above `engine_rev` 0 yet, so the trigger is inert until a second revision ships. Board
carry-over is #930.

## Profiles

`GET /u/{username}` serves a public, read-only profile of one account (m5 C16): the name, join
date, the games and maps it has cleared, each board's personal best and death count, and the deaths
of all its verified runs. Classic is local-only and never uploaded, so the page is Time Attack
only. It counts a run exactly as `GET /replays/{id}` serves one: `verified` with both `ticks` and
`deaths` set, and not quarantined. A deleted or banned account is 404. The page never reads the
email and issues no session.


## Replay verification

`POST /submissions` queues a `verify_jobs` row; the worker started by `serve` runs each job as
`iwbtg-server verify --run <id>` in a child process: at most two at once, with a cleared
environment, a wall-clock timeout, `kill_on_drop` and (Unix) memory and CPU rlimits. The child
re-simulates with `format::verify` and writes the outcome; a child that crashes or times out only
fails its job, and its run stays `pending`. A replay over the package's `max_ticks` is rejected
before the sim runs. Without `IWBTG_CATALOG_DIR` there is nothing to verify against and the worker
stays off.

## Ranked seeds

A ranked online run's RNG seed comes from the server, not the client: the server issues it signed,
single-use and bound to the account, the map and the time, and a submission ranks only with the
seed it issued. A run carrying the client's own seed (an offline run) stays `pending` for review
instead of ranking at once. Seed reuse is flagged only within one player's runs (#164). #790
decided this policy; the issue route and the intake check are not built yet.

## Cloud saves

`GET`/`PUT`/`DELETE /saves/{package_id}` store a signed-in player's Classic save for one package
(#61). The bytes are the client's own `saves/<game id>.save` file, capped at 64 KiB on `PUT` and
never decoded. Each route needs a `Session` and is scoped to its account, so an unknown package
and another account's package both answer `404`; a `DELETE` is idempotent (`204`). Requests are
limited per `CF-Connecting-IP`; `X-Forwarded-For` is never read.

## Bug reports

`POST /reports` takes the client's script-error report as JSON: `description`, `client`,
`log_hex` and `replay_hex` (lowercase hex; the replay may be empty). It needs no session; a
session only fills `account_id`. The route caps the body at 4 MiB, the log at 256 KiB and the
replay at 1 MiB, decodes the replay with the same `iwbtg_sim::replay` as submissions, stores both
attachments in `reports` and opens one issue in `nugamus/iwbtg-collection` with the `triage`
label. Requests are limited to 5 per `CF-Connecting-IP` per hour; `X-Forwarded-For` is never read.

Filing needs `IWBTG_GITHUB_TOKEN`, a fine-grained PAT scoped to `nugamus/iwbtg-collection` with
Issues read/write and nothing else, in `/srv/iwbtg/server.env`. Unset, the route answers `503` and
stores nothing. GitHub failing answers `502` (the row stays, `github_error` says why and
`github_issue` is NULL), so the client does not retry and store a duplicate. The log and replay
never go into the public issue and there is no download route for them. Create the label once:

```sh
gh label create triage
```

## Privacy, export and deletion

`GET /privacy` is public: it says what the server stores (player name, optional email, Argon2id
password hash, 30-day sessions, linked Google/Discord subjects, submitted runs with their replay
bytes) and that `/account` is where to export or delete. `GET /account` (a `Session`) shows the
name, email, an export link and a CSRF-protected delete form. `GET /account/export` returns the
caller's account, identities, sessions and run metadata as an `account-export.json` attachment
with `Cache-Control: no-store`; replay blobs, `token_hash` and `password_hash` never leave the
server. `POST /account/delete` (a `Session` plus the CSRF pair) sets `deleted_at`, clears the email
and removes the account's `sessions`, `admin_sessions`, `password_credentials`, `identities` and
`password_resets` rows. The `accounts` row and its `runs` stay: the username is reserved and the
boards keep their entries, while the freed email can register a new account; a deleted account
cannot sign in.

## Sign-in

The native client asks for a player name and password and signs in with `POST /auth/login` (JSON),
or with the device code that **Sign in with a browser or phone** offers under that button (#55);
either way it keeps the refresh token in the OS keyring. Google and Discord sign-in is website only
and never inside the client (m5 boards W1–W4):

- `GET /auth/oidc/{provider}` (`google` or `discord`) redirects to the provider with a `state`, a
  `nonce` and a PKCE S256 challenge.
- `GET /auth/oidc/{provider}/callback` consumes the state, exchanges the code and verifies the ID
  token; an existing identity signs in, a new one continues to the name page.
- `GET`/`POST /auth/oidc/{provider}/name` picks the player name (3–15 characters).
- `GET`/`POST /auth/oidc/{provider}/password` sets an optional client password; "Skip for now"
  leaves none, and the account signs in with the device code.

Passwords are Argon2id. A password needs 15 characters, or 8-14 when it is not in the committed
breach list (`src/breached_passwords.txt`, the Probable-Wordlists v2 top 12,000); 15 or more is
accepted without the check. A breach hit answers the same JSON `400` as the length rule and never
echoes the password. The check is offline, so no third party receives the password or its hash.

A first sign-in creates the account: the name page picks the player name and the password page
sets an optional client password, so the account can sign in with `POST /auth/login` or the device
code. A second provider with the same verified email creates a separate account (no automatic
linking). Each provider is enabled only when its pair is set:
`GOOGLE_CLIENT_ID`/`GOOGLE_CLIENT_SECRET`, `DISCORD_CLIENT_ID`/`DISCORD_CLIENT_SECRET`, plus
`IWBTG_PUBLIC_URL` for the callback origin. Otherwise the routes answer 404. The OAuth apps and
the registered callback (`/auth/oidc/{provider}/callback`) live in `/srv/iwbtg/server.env` (#110).

## Bans

The review queue's `Ban` action sets `accounts.banned_at` (UTC ISO-8601) and deletes the account's
sessions in the same transaction. A banned account gets the same generic sign-in failure as an
unknown one, and every authenticated route refuses a session issued before the ban. The reason is
the `run_reviews.note` on the run that confirmed the cheating.

Unbanning is a support action, run by hand on the database:

```sql
UPDATE accounts SET banned_at = NULL WHERE id = ?;
```

## Creator claims

A signed-in account asks to be recognized as a game's creator with
`GET`/`POST /games/{package_id}/claim` (an evidence note: the original game page or another
contact). Only an id in `IWBTG_CATALOG_DIR/catalog.json` is accepted; an unknown id is 404, a
second claim by the same account is 409 and empty evidence is 400. A moderator approves or rejects
the claim from the admin queue (TOTP + CSRF), which is the "verified creator" check; there is no
email verification. One claim per account and package, and at most one approved claim per package.

`GET /creator` lists the signed-in account's claims. The approved claimant gets, for that game:

- `POST /creator/{package_id}` — the description (plain text, at most 4,000 characters) and the
  `reuse_locked` asset-reuse opt-out.
- `POST /creator/{package_id}/approve-version` — records the catalog's current `version` as
  acknowledged. It neither hides nor gates a download.
- `POST /creator/{package_id}/takedown` — queues a request (optional reason) and mails it to
  `IWBTG_ADMIN_EMAILS` (comma-separated) when `SMTP_URL`/`MAIL_FROM` are configured.

Every write records the account and the time. The description and `reuse_locked` are the server
half of `/catalog.json`: they are joined from `game_pages` when the catalog is served and never
written to the file on disk. Anyone other than the approved claimant gets 403, including a
pending claimant. The signed removal list stays `GET /removals.json`.

## Admin access

The review queue runs on its own listener. It is off unless `IWBTG_ADMIN_BIND` is set; bind that
listener to the tailnet address, never the public interface. With it set, two more values are
required, and a set but incomplete admin config is a fatal startup error, never a silent skip:

- `IWBTG_ADMIN_ACCOUNTS`: comma-separated account ids allowed on the admin listener.
- `IWBTG_ADMIN_TOTP_SECRET`: the base32 TOTP secret checked for those accounts.

`IWBTG_ADMIN_TOTP_SECRET` lives only in `/srv/iwbtg/server.env`, which is root-only, and never in
the checkout or git. In the compose deployment that file is the `env_file` for the `server`
service.

Enroll or rotate the secret:

1. Run `iwbtg-server --admin-new-secret` (or, from the checkout,
   `cargo run -p iwbtg-server -- --admin-new-secret`). It prints a `TOTP secret:` line and an
   `otpauth URL:` line, then exits.
2. Replace `IWBTG_ADMIN_TOTP_SECRET` in `/srv/iwbtg/server.env` with the printed secret.
3. Restart the process serving the admin listener so it re-reads the value. In the compose
   deployment, run `docker compose up -d` in `crates/server/deploy/`: it recreates the container
   and re-reads `env_file`. `docker compose restart` keeps the old environment and is not enough.
4. Import the printed `otpauth://` URL in the authenticator app, replacing the old entry.

After the restart, codes from the old secret are refused. Rotation does not end a session that is
already unlocked: a correct code wrote an eight-hour `__Host-iwbtg_admin` row in `admin_sessions`,
and that row keeps working until it expires.
