-- TRF-U01: durable create intent and remote references for upload recovery.
ALTER TABLE upload_tasks ADD COLUMN create_issued INTEGER NOT NULL DEFAULT 0 CHECK (create_issued IN (0,1));
ALTER TABLE upload_tasks ADD COLUMN remote_file_id TEXT;
ALTER TABLE upload_tasks ADD COLUMN remote_task_id TEXT;
