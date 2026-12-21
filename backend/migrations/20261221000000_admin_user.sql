-- A test account for editing questions: player name "admin", e-mail admin@mnemozyne.local. Only the argon2id hash of
-- its random password is here; the password itself is never committed.
INSERT INTO users (name, email, password_hash) VALUES (
    'admin',
    'admin@mnemozyne.local',
    '$argon2id$v=19$m=65536,t=3,p=4$cWAXgaQDVQJ1K9Qnwa08UA$jiGYQvO7frAJ5oJIOFKBm1O6JgvvcH2J3K3GOwLIjcA'
);
