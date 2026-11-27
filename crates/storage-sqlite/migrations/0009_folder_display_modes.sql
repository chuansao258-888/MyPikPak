-- R59-D: per-folder display mode memory (sort + view + global flags).
CREATE TABLE folder_display_modes (
  account_scope TEXT NOT NULL,
  folder_key TEXT NOT NULL,
  sort_field TEXT CHECK (sort_field IS NULL OR sort_field IN ('name', 'modifiedAt', 'sizeBytes')),
  sort_direction TEXT CHECK (sort_direction IS NULL OR sort_direction IN ('asc', 'desc')),
  pin_folders_top INTEGER CHECK (pin_folders_top IS NULL OR pin_folders_top IN (0, 1)),
  view_type TEXT CHECK (view_type IS NULL OR view_type IN ('grid', 'list')),
  order_setting_global INTEGER NOT NULL DEFAULT 0 CHECK (order_setting_global IN (0, 1)),
  view_setting_global INTEGER NOT NULL DEFAULT 0 CHECK (view_setting_global IN (0, 1)),
  updated_at INTEGER NOT NULL,
  PRIMARY KEY (account_scope, folder_key)
);

CREATE INDEX idx_folder_display_modes_evict
  ON folder_display_modes (account_scope, updated_at, folder_key);
