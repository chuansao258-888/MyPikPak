CREATE TABLE transfer_segments (
  transfer_id TEXT NOT NULL,
  segment_index INTEGER NOT NULL CHECK (segment_index >= 0),
  start_offset INTEGER NOT NULL CHECK (start_offset >= 0),
  end_offset INTEGER NOT NULL CHECK (end_offset > start_offset),
  downloaded_bytes INTEGER NOT NULL DEFAULT 0 CHECK (downloaded_bytes >= 0 AND downloaded_bytes <= end_offset - start_offset),
  updated_at INTEGER NOT NULL,
  PRIMARY KEY (transfer_id, segment_index),
  FOREIGN KEY (transfer_id) REFERENCES transfers(transfer_id) ON DELETE CASCADE
);
CREATE INDEX transfer_segments_by_transfer ON transfer_segments(transfer_id, segment_index);
