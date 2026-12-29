-- Android resource names are only unique within a region. Existing rows
-- and inserts from older CN workers retain their original meaning.
ALTER TABLE versions
    ADD COLUMN region text NOT NULL DEFAULT 'CN' CHECK (region IN ('CN', 'TW', 'KR', 'JP', 'EN')),
    DROP CONSTRAINT versions_res_unique,
    ADD UNIQUE (region, res);

-- Only pending submissions live here. Publishing a version and requesting
-- extraction commit together. Historical imports never populate the queue.
CREATE TABLE torappu_jobs (
    -- Kubernetes may retain the last Job across a database restore or downgrade.
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    version_id integer NOT NULL UNIQUE REFERENCES versions ON DELETE CASCADE,
    previous_version_id integer NOT NULL REFERENCES versions,
    retry_at timestamptz NOT NULL DEFAULT now()
);
