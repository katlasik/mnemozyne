-- Sign in with Google: the Google account's stable id (the ID token's `sub`) links it to one user.
-- Accounts made through Google have no password, so password login never matches them.
ALTER TABLE users ADD COLUMN google_sub TEXT;
CREATE UNIQUE INDEX users_google_sub_key ON users (google_sub);

ALTER TABLE users ALTER COLUMN password_hash DROP NOT NULL;
