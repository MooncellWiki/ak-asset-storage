-- Wait for pending submissions before removing the queue.
LOCK TABLE torappu_jobs IN ACCESS EXCLUSIVE MODE;
DO $$
BEGIN
    IF EXISTS (SELECT FROM torappu_jobs) THEN
        RAISE EXCEPTION 'Cannot downgrade with pending Torappu jobs';
    END IF;
END $$;
DROP TABLE torappu_jobs;
