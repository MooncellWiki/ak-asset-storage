-- Refuse to lose the region of an existing archive or a queued submission.
LOCK TABLE versions, torappu_jobs IN ACCESS EXCLUSIVE MODE;
DO $$
BEGIN
    IF EXISTS (SELECT FROM torappu_jobs) THEN
        RAISE EXCEPTION 'Cannot downgrade with pending Torappu jobs';
    END IF;
    IF EXISTS (SELECT FROM versions WHERE region <> 'CN') THEN
        RAISE EXCEPTION 'Cannot downgrade with non-CN Android archives';
    END IF;
END $$;
DROP TABLE torappu_jobs;
ALTER TABLE versions
    DROP COLUMN region,
    ADD CONSTRAINT versions_res_unique UNIQUE (res);
