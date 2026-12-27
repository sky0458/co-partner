-- Original native accounts without an independent recovery credential remain NULL.
-- Enrollment is only during authenticated self-change or genuine new account enrollment.
ALTER TABLE oauth_accounts ADD COLUMN recovery_digest TEXT CHECK(recovery_digest IS NULL OR length(recovery_digest)=64);
ALTER TABLE oauth_accounts ADD COLUMN credential_revision INTEGER NOT NULL DEFAULT 1 CHECK(credential_revision>=1);
ALTER TABLE oauth_accounts ADD COLUMN credential_checkpoint TEXT;
ALTER TABLE oauth_accounts ADD COLUMN restore_locked INTEGER NOT NULL DEFAULT 0 CHECK(restore_locked IN (0,1));
ALTER TABLE oauth_admin_events ADD COLUMN credential_checkpoint TEXT;
