-- no-transaction
-- Search by file/hash without walking all paths in every version.
CREATE INDEX CONCURRENTLY IF NOT EXISTS bundles_file_version_idx ON bundles (file, version);
