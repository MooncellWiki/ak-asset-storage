-- Version IDs intentionally run opposite to release order.
INSERT INTO versions (id, res, client, is_ready, hot_update_list) VALUES
    (1, '2026-02', 'test', true, '{}'),
    (2, '2026-01', 'test', true, '{}');
INSERT INTO files (id, hash, size) VALUES
    (1, repeat('a', 64), 10),
    (2, repeat('b', 64), 20);
INSERT INTO bundles (id, version, file, path) VALUES
    (1, 2, 1, 'a%_.ab'),
    (2, 1, 1, 'a%_.ab'),
    (3, 1, 2, 'a%_.ab'),
    (4, 1, 1, 'old.ab'),
    (5, 1, 1, 'axy.ab');
UPDATE bundles SET path = 'dir/a%_.ab' WHERE id = 4;

-- Insert the first path in sort order last, beyond the candidate cap.
INSERT INTO bundles (id, version, file, path)
SELECT i + 10, 1, 1, 'wide/' || lpad(i::text, 4, '0')
FROM generate_series(4097, 1, -1) i;
