-- 0005_play_history.sql · 追加式迁移（RD-06）；0001..0004 只读，前缀校验拒绝改写。
CREATE TABLE play_history (
  account_scope  TEXT    NOT NULL,
  entry_id       TEXT    NOT NULL,
  entry_name     TEXT    NOT NULL,
  category       TEXT    NOT NULL CHECK (category IN ('video','image','audio')),
  status         TEXT    NOT NULL CHECK (status IN ('resumable','unavailable')),
  position_ms    INTEGER NOT NULL CHECK (position_ms >= 0),
  duration_ms    INTEGER NOT NULL DEFAULT 0 CHECK (duration_ms >= 0),
  session_epoch  INTEGER NOT NULL CHECK (session_epoch >= 0),
  updated_at     INTEGER NOT NULL,
  PRIMARY KEY (account_scope, entry_id),
  CHECK (status <> 'resumable' OR duration_ms > 0 OR category = 'image')
);

CREATE INDEX idx_play_history_recent
  ON play_history (account_scope, updated_at DESC);
CREATE INDEX idx_play_history_status
  ON play_history (account_scope, status, updated_at DESC);

CREATE TABLE play_history_meta (
  account_scope       TEXT    NOT NULL PRIMARY KEY,
  history_clear_epoch INTEGER NOT NULL DEFAULT 0 CHECK (history_clear_epoch >= 0)
);
