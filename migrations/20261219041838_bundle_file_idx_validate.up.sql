-- A retry of an interrupted concurrent build can skip an invalid index.
DO $$
BEGIN
    IF NOT EXISTS (
        SELECT 1 FROM pg_index
        WHERE indexrelid = to_regclass('bundles_file_version_idx') AND indisvalid
    ) THEN
        RAISE EXCEPTION 'bundles_file_version_idx is missing or invalid; run "sqlx migrate revert" then "sqlx migrate run" to rebuild it';
    END IF;
END $$;
