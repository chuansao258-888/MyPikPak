-- SAI-R6: the finished run keeps the name of the file that was uploaded.
ALTER TABLE subtitle_ai_runs ADD COLUMN uploaded_name TEXT;
