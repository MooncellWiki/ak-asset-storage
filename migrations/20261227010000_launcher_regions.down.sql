-- Never silently discard archived releases on downgrade.
DO $$
BEGIN
    IF EXISTS (SELECT FROM launcher_releases WHERE region <> 'CN') THEN
        RAISE EXCEPTION 'Cannot downgrade with non-CN launcher releases';
    END IF;
END $$;

DROP VIEW launcher_release_progress;
ALTER TABLE launcher_releases
    DROP COLUMN region,
    DROP COLUMN backup_file_path,
    ADD UNIQUE (package_version, manifest_md5);
ALTER TABLE launcher_releases RENAME COLUMN raw_manifest TO encrypted_manifest;
ALTER TABLE launcher_blobs RENAME COLUMN checksum TO md5;
ALTER TABLE launcher_entries RENAME COLUMN checksum TO md5;
ALTER TABLE launcher_blobs
    DROP CONSTRAINT launcher_blobs_checksum_check,
    ADD CONSTRAINT launcher_blobs_md5_check CHECK (md5 ~ '^[0-9a-f]{32}$');

CREATE VIEW launcher_release_progress AS
SELECT r.id, r.package_version, r.game_version, r.file_path, r.manifest_md5,
       r.discovered_at, r.ready_at,
       count(e.path) AS total_files,
       count(b.sha256) AS archived_files,
       coalesce(sum(e.size), 0)::bigint AS total_bytes,
       coalesce(sum(e.size) FILTER (WHERE b.sha256 IS NOT NULL), 0)::bigint AS archived_bytes
FROM launcher_releases r
LEFT JOIN launcher_entries e ON e.release_id = r.id
LEFT JOIN launcher_blobs b ON (b.md5, b.size) = (e.md5, e.size)
GROUP BY r.id;
