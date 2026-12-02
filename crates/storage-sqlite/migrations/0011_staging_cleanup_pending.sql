-- TRF-D02: a staging file whose deletion failed keeps its owner record plus this retry marker.
ALTER TABLE transfers ADD COLUMN staging_cleanup_pending INTEGER NOT NULL DEFAULT 0 CHECK (staging_cleanup_pending IN (0,1));
