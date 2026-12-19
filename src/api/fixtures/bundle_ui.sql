-- Release order differs from insert order after a backfill.
INSERT INTO versions (id, res, client, is_ready, hot_update_list) VALUES
    (1, '2026-04', 'test', true, '{}'),
    (2, '2026-03', 'test', true, '{}'),
    (3, '2026-02', 'test', true, '{}');
INSERT INTO files (id, hash, size) VALUES
    (1, repeat('a', 64), 10),
    (2, repeat('b', 64), 20);
INSERT INTO bundles (id, version, file, path) VALUES
    (1, 3, 1, 'a%_.ab'),
    (2, 2, 1, 'a%_.ab'),
    (3, 1, 1, 'a%_.ab'),
    (4, 1, 2, 'a%_.ab'),
    (5, 1, 1, 'dir/a%_.ab'),
    (6, 1, 1, 'axy.ab');
