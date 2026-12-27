-- Restoring the previous constraint fails atomically if TW records exist.
ALTER TABLE launcher_releases
    DROP CONSTRAINT launcher_releases_region_check,
    ADD CONSTRAINT launcher_releases_region_check CHECK (region IN ('CN', 'KR', 'JP', 'EN'));
