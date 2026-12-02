# iwbtg-server

axum + SQLite: accounts, catalog downloads, replay intake, the admin review queue and the removal
list. `cargo run -p iwbtg-server` listens on 127.0.0.1:8080 (`--bind`/`IWBTG_BIND`), database
`data/iwbtg.db` (`--db`/`IWBTG_DB`), catalog `IWBTG_CATALOG_DIR`.

- Entry: `src/main.rs` (config, listeners), `src/lib.rs` (router), one module per area (`auth`,
  `admin`, `catalog`, `submissions`, `replays`, `removal`, `rate_limit`, `mail`, `health`).
- Migrations: `migrations/` (run at startup). Deployment: `deploy/` (`docker compose up -d --build`
  in that folder; secrets only in `/srv/iwbtg/*.env`).
- Tests: `cargo nextest run -p iwbtg-server` (in-process, no port).
- Missing: the verification worker and board reads (see ARCHITECTURE.md, Server).
