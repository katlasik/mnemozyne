-- Accounts are identified by e-mail. The column stays nullable: accounts made before this have no
-- e-mail, can no longer log in and register again. The API requires an e-mail for every new account.
ALTER TABLE users ADD COLUMN email TEXT;
CREATE UNIQUE INDEX users_email_lower_key ON users (lower(email));

-- the player name is public (shown to other players), so "Ola" and "ola" count as the same name
ALTER TABLE users DROP CONSTRAINT users_name_key;
CREATE UNIQUE INDEX users_name_lower_key ON users (lower(name));
