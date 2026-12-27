-- Only pending submissions live here. Publishing a version and requesting
-- extraction commit together. Historical imports never populate the queue.
CREATE TABLE torappu_jobs (
    -- Kubernetes may retain the last Job across a database restore or downgrade.
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    launcher_release_id bigint UNIQUE REFERENCES launcher_releases ON DELETE CASCADE,
    version_id integer UNIQUE REFERENCES versions ON DELETE CASCADE,
    previous_version_id integer REFERENCES versions,
    retry_at timestamptz NOT NULL DEFAULT now(),
    CHECK (
        (launcher_release_id IS NOT NULL AND version_id IS NULL AND previous_version_id IS NULL)
        OR (launcher_release_id IS NULL AND version_id IS NOT NULL AND previous_version_id IS NOT NULL)
    )
);
