-- SCRX line U (R6), append-only.
-- Factory family of the normalized code (censored / heyzo / fc2 / tokyo_hot /
-- d2pass_* / carib / unknown). Existing rows stay NULL until the next discover
-- recomputes it from the folder name + largest video name.
ALTER TABLE library_works ADD COLUMN code_kind TEXT NULL;
