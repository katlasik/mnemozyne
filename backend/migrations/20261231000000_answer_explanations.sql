-- The game summary's explanation of a wrong answer and the title of a Wikipedia article about it, written by the LLM
-- after the game (ADR 0049); NULL for correct answers and until the explanation is ready.
ALTER TABLE game_answers ADD COLUMN explanation TEXT, ADD COLUMN article TEXT;
