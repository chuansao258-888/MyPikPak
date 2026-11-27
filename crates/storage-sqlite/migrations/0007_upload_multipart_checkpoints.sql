-- 0007_upload_multipart_checkpoints.sql · persistent multipart upload checkpoints (PERF-F04 / P7).
CREATE TABLE upload_multipart_checkpoints (
  transfer_id TEXT PRIMARY KEY NOT NULL,
  upload_id TEXT NOT NULL,
  remote_file_id TEXT NOT NULL,
  part_bytes INTEGER NOT NULL CHECK (part_bytes > 0),
  updated_at INTEGER NOT NULL,
  FOREIGN KEY (transfer_id) REFERENCES upload_tasks(upload_id) ON DELETE CASCADE
);

CREATE TABLE upload_multipart_done_parts (
  transfer_id TEXT NOT NULL,
  part_number INTEGER NOT NULL CHECK (part_number >= 1 AND part_number <= 10000),
  etag TEXT NOT NULL,
  PRIMARY KEY (transfer_id, part_number),
  FOREIGN KEY (transfer_id) REFERENCES upload_multipart_checkpoints(transfer_id) ON DELETE CASCADE
);
