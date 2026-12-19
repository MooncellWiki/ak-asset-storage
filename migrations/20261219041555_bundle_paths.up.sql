-- Search each distinct path once. A path left behind by a delete or rename
-- cannot produce a result: the page query still reads the matching bundles.
CREATE TABLE bundle_paths (
    path varchar(256) PRIMARY KEY
);

CREATE FUNCTION register_bundle_path() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    INSERT INTO bundle_paths (path) VALUES (NEW.path) ON CONFLICT DO NOTHING;
    RETURN NULL;
END
$$;

-- Install before the backfill in the same transaction so even an older
-- worker writing during a rolling upgrade cannot leave a gap.
CREATE TRIGGER register_bundle_path
    AFTER INSERT OR UPDATE OF path ON bundles
    FOR EACH ROW EXECUTE FUNCTION register_bundle_path();

INSERT INTO bundle_paths (path) SELECT DISTINCT path FROM bundles;
