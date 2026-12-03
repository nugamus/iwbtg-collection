-- What a deleted account releases (#1052; docs/ARCHITECTURE.md, Server).
--
-- The soft delete keeps the row, so the partial `accounts_email` index would hold the address
-- forever and the person could never register again. Clearing the address when `deleted_at` is
-- set frees it. `username_canonical` stays untouched and unique across deleted rows, so nobody
-- can pose as the old account.

CREATE TRIGGER accounts_clear_email_on_delete
AFTER UPDATE OF deleted_at ON accounts
WHEN NEW.deleted_at IS NOT NULL AND NEW.email IS NOT NULL
BEGIN
    UPDATE accounts SET email = NULL, email_verified = 0 WHERE id = NEW.id;
END;

-- Rows that were already soft-deleted when this migration lands.
UPDATE accounts SET email = NULL, email_verified = 0 WHERE deleted_at IS NOT NULL;
