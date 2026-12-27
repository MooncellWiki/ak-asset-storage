ALTER TABLE launcher_releases
    DROP CONSTRAINT launcher_releases_region_check,
    ADD CONSTRAINT launcher_releases_region_check CHECK (region IN ('CN', 'TW', 'KR', 'JP', 'EN'));
