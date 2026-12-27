-- Existing publications are CN. The same version and even the same manifest
-- can be published independently in more than one region.
ALTER TABLE launcher_releases
    ADD COLUMN region text NOT NULL DEFAULT 'CN' CHECK (region IN ('CN', 'KR', 'JP', 'EN')),
    ADD COLUMN backup_file_path text,
    DROP CONSTRAINT launcher_releases_package_version_manifest_md5_key,
    ADD UNIQUE (region, package_version, manifest_md5);
ALTER TABLE launcher_releases RENAME COLUMN encrypted_manifest TO raw_manifest;

-- Keep existing MD5 keys unchanged. Yostar reports unsigned decimal CRC64/XZ.
-- The prefix keeps the two content namespaces distinct, including in FKs.
ALTER TABLE launcher_blobs RENAME COLUMN md5 TO checksum;
ALTER TABLE launcher_entries RENAME COLUMN md5 TO checksum;
ALTER TABLE launcher_blobs
    DROP CONSTRAINT launcher_blobs_md5_check,
    ADD CONSTRAINT launcher_blobs_checksum_check CHECK (
        checksum ~ '^[0-9a-f]{32}$' OR checksum ~ '^crc64:(0|[1-9][0-9]{0,19})$'
    );

CREATE OR REPLACE VIEW launcher_release_progress AS
SELECT r.id, r.package_version, r.game_version, r.file_path, r.manifest_md5,
       r.discovered_at, r.ready_at,
       count(e.path) AS total_files,
       count(b.sha256) AS archived_files,
       coalesce(sum(e.size), 0)::bigint AS total_bytes,
       coalesce(sum(e.size) FILTER (WHERE b.sha256 IS NOT NULL), 0)::bigint AS archived_bytes,
       r.region
FROM launcher_releases r
LEFT JOIN launcher_entries e ON e.release_id = r.id
LEFT JOIN launcher_blobs b ON (b.checksum, b.size) = (e.checksum, e.size)
GROUP BY r.id;
