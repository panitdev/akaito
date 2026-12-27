-- Older pins cannot prove that Git never ran. Require the original
-- receipt for every one of them, even when the checkout is missing.
ALTER TABLE checkout ADD COLUMN add_claimed INTEGER NOT NULL DEFAULT 0
    CHECK (add_claimed IN (0, 1));
UPDATE checkout SET add_claimed=1 WHERE base_revision IS NOT NULL;
CREATE TRIGGER checkout_add_once BEFORE UPDATE OF add_claimed ON checkout
WHEN OLD.add_claimed=1 AND NEW.add_claimed IS NOT 1
BEGIN SELECT RAISE(ABORT,'immutable_checkout_claim'); END;
