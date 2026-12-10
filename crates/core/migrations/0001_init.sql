-- Milestone 2: settings, marketplaces, seller profiles, credential hints.
-- Secrets themselves are NEVER stored here: only the last few characters, for display.
-- The ledger tables (orders, settlements, returns, ...) arrive in milestone 3.

CREATE TABLE settings (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);

-- One row per sales channel storefront. Marketplace-agnostic: Flipkart, Meesho etc. add rows.
CREATE TABLE marketplaces (
    id                     TEXT PRIMARY KEY,          -- our id, e.g. 'amazon.in'
    channel                TEXT NOT NULL,             -- 'amazon', 'flipkart', 'meesho', ...
    name                   TEXT NOT NULL,             -- shown to the seller
    country_code           TEXT NOT NULL,
    currency               TEXT NOT NULL,
    channel_marketplace_id TEXT,                      -- the channel's own id (Amazon: A21TJRUUN4KGV)
    api_region             TEXT                       -- Amazon SP-API region: 'na' | 'eu' | 'fe'
);

INSERT INTO marketplaces (id, channel, name, country_code, currency, channel_marketplace_id, api_region)
VALUES ('amazon.in', 'amazon', 'Amazon.in', 'IN', 'INR', 'A21TJRUUN4KGV', 'eu');

-- A seller account on one channel. A seller may have several (e.g. two Amazon accounts).
CREATE TABLE profiles (
    id                TEXT PRIMARY KEY,               -- UUIDv7
    name              TEXT NOT NULL UNIQUE COLLATE NOCASE,
    marketplace_id    TEXT NOT NULL REFERENCES marketplaces(id),
    ads_profile_id    TEXT,                           -- Amazon Ads profile id (not secret)
    last_test_at      TEXT,                           -- RFC 3339
    last_test_ok      INTEGER,                        -- 1 / 0
    last_test_message TEXT,
    created_at        TEXT NOT NULL,
    updated_at        TEXT NOT NULL
);

-- Which credentials a profile has, with a masked hint ("••••3f9a"). The secret lives in the
-- OS keychain or the encrypted credential vault, never in this database.
CREATE TABLE credential_hints (
    profile_id TEXT NOT NULL REFERENCES profiles(id) ON DELETE CASCADE,
    kind       TEXT NOT NULL,
    hint       TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    PRIMARY KEY (profile_id, kind)
);
