-- Where each channel account's automatic sync got to, per feed ('orders', 'stock').
CREATE TABLE sync_state (
    profile_id   TEXT NOT NULL REFERENCES profiles(id) ON DELETE CASCADE,
    feed         TEXT NOT NULL CHECK (feed IN ('orders', 'stock')),
    cursor       TEXT,              -- e.g. the newest "modified" time already read (GMT)
    last_run_at  TEXT,
    last_ok      INTEGER,
    last_message TEXT,
    PRIMARY KEY (profile_id, feed)
);
