# iwbtg-server

axum + SQLite: accounts, catalog downloads, replay intake, the admin review queue, account bans
and the removal list. `cargo run -p iwbtg-server` listens on 127.0.0.1:8080 (`--bind`/`IWBTG_BIND`),
database `data/iwbtg.db` (`--db`/`IWBTG_DB`), catalog `IWBTG_CATALOG_DIR`.

- Entry: `src/main.rs` (config, listeners), `src/lib.rs` (router), one module per area (`auth`,
  `admin`, `catalog`, `submissions`, `replays`, `removal`, `rate_limit`, `mail`, `health`).
- Migrations: `migrations/` (run at startup). Deployment: `deploy/` (`docker compose up -d --build`
  in that folder; secrets only in `/srv/iwbtg/*.env`).
- Tests: `cargo nextest run -p iwbtg-server` (in-process, no port).
- Missing: the verification worker and board reads (see ARCHITECTURE.md, Server).

## Bans

The review queue's `Ban` action sets `accounts.banned_at` (UTC ISO-8601) and deletes the account's
sessions in the same transaction. A banned account gets the same generic sign-in failure as an
unknown one, and every authenticated route refuses a session issued before the ban. The reason is
the `run_reviews.note` on the run that confirmed the cheating.

Unbanning is a support action, run by hand on the database:

```sql
UPDATE accounts SET banned_at = NULL WHERE id = ?;
```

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
