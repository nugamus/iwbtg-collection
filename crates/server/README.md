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

