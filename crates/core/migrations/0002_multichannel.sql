-- Multi-channel model: channel accounts, catalogue, fee rules, one common ledger,
-- returns, reconciliation problems and claims.
--
-- Every channel (Amazon, Flipkart, Meesho, own website...) writes into the SAME tables. A
-- connector or a file importer only has to turn its data into orders / order_lines /
-- ledger_entries / returns rows; reconciliation is written once, on top of these.
-- Amounts are integer paise. Rates are basis points (1% = 100 bp).

-- Storefronts. Which channels exist and what they need is defined in code (core::channels);
-- this table is the foreign-key target and holds per-storefront facts.
ALTER TABLE marketplaces ADD COLUMN volumetric_divisor INTEGER NOT NULL DEFAULT 5000;

INSERT INTO marketplaces (id, channel, name, country_code, currency) VALUES
    ('flipkart.in',  'flipkart',    'Flipkart',               'IN', 'INR'),
    ('meesho.in',    'meesho',      'Meesho',                 'IN', 'INR'),
    ('myntra.in',    'myntra',      'Myntra',                 'IN', 'INR'),
    ('ajio.in',      'ajio',        'AJIO',                   'IN', 'INR'),
    ('jiomart.in',   'jiomart',     'JioMart',                'IN', 'INR'),
    ('shopify',      'shopify',     'Shopify store',          'IN', 'INR'),
    ('woocommerce',  'woocommerce', 'WooCommerce store',      'IN', 'INR'),
    ('custom',       'custom',      'Other channel (files)',  'IN', 'INR');

-- Channel accounts (table keeps its milestone-2 name, "profiles").
ALTER TABLE profiles ADD COLUMN fulfilment TEXT NOT NULL DEFAULT 'seller'
    CHECK (fulfilment IN ('seller', 'channel'));          -- who ships: you, or the channel (FBA, Flipkart Smart)
ALTER TABLE profiles ADD COLUMN status TEXT NOT NULL DEFAULT 'active'
    CHECK (status IN ('active', 'paused', 'broken'));     -- broken = keys stopped working
ALTER TABLE profiles ADD COLUMN sync_orders    INTEGER NOT NULL DEFAULT 1;
ALTER TABLE profiles ADD COLUMN sync_payments  INTEGER NOT NULL DEFAULT 1;
ALTER TABLE profiles ADD COLUMN sync_inventory INTEGER NOT NULL DEFAULT 0;
ALTER TABLE profiles ADD COLUMN settings TEXT NOT NULL DEFAULT '{}';   -- non-secret JSON (shop domain, site URL)
ALTER TABLE profiles ADD COLUMN invoice_prefix     TEXT;
ALTER TABLE profiles ADD COLUMN credit_note_prefix TEXT;

-- ------------------------------------------------------------------ catalogue

CREATE TABLE categories (
    id   TEXT PRIMARY KEY,
    name TEXT NOT NULL UNIQUE COLLATE NOCASE
);

-- GST rate can depend on the selling price (e.g. apparel). A group is a list of slabs.
CREATE TABLE tax_groups (
    id   TEXT PRIMARY KEY,
    name TEXT NOT NULL UNIQUE COLLATE NOCASE,
    hsn  TEXT
);
CREATE TABLE tax_slabs (
    tax_group_id TEXT NOT NULL REFERENCES tax_groups(id) ON DELETE CASCADE,
    upto_paise   INTEGER,                    -- inclusive upper price limit per unit; NULL = no limit
    rate_bp      INTEGER NOT NULL CHECK (rate_bp BETWEEN 0 AND 10000)
);
CREATE INDEX tax_slabs_group ON tax_slabs(tax_group_id);

CREATE TABLE products (
    id           TEXT PRIMARY KEY,
    sku          TEXT NOT NULL UNIQUE COLLATE NOCASE,   -- your own SKU
    title        TEXT NOT NULL DEFAULT '',
    category_id  TEXT REFERENCES categories(id) ON DELETE SET NULL,
    tax_group_id TEXT REFERENCES tax_groups(id) ON DELETE SET NULL,
    hsn          TEXT,
    mrp_paise    INTEGER,
    cost_paise   INTEGER,
    weight_g     INTEGER,                    -- packed weight
    length_mm    INTEGER,
    width_mm     INTEGER,
    height_mm    INTEGER,
    is_combo     INTEGER NOT NULL DEFAULT 0,
    active       INTEGER NOT NULL DEFAULT 1,
    created_at   TEXT NOT NULL,
    updated_at   TEXT NOT NULL
);

CREATE TABLE product_components (
    combo_id     TEXT NOT NULL REFERENCES products(id) ON DELETE CASCADE,
    component_id TEXT NOT NULL REFERENCES products(id) ON DELETE RESTRICT,
    qty          INTEGER NOT NULL CHECK (qty > 0),
    PRIMARY KEY (combo_id, component_id)
);

-- Own warehouses, and channel fulfilment centres (FBA BLR7, Flipkart FCs) found in data.
CREATE TABLE warehouses (
    id         TEXT PRIMARY KEY,
    name       TEXT NOT NULL,
    kind       TEXT NOT NULL CHECK (kind IN ('own', 'channel')),
    profile_id TEXT REFERENCES profiles(id) ON DELETE CASCADE,  -- set for channel FCs
    code       TEXT,                                            -- e.g. BLR7
    state_code TEXT,                                            -- GST state code, e.g. 29
    pincode    TEXT,
    created_at TEXT NOT NULL
);
CREATE UNIQUE INDEX warehouses_code ON warehouses(ifnull(profile_id, ''), code) WHERE code IS NOT NULL;

-- What each channel calls your product, linked to your own SKU.
CREATE TABLE listings (
    id              TEXT PRIMARY KEY,
    profile_id      TEXT NOT NULL REFERENCES profiles(id) ON DELETE CASCADE,
    channel_sku     TEXT NOT NULL,           -- seller SKU on the channel
    channel_item_id TEXT,                    -- ASIN / FSN / listing id
    title           TEXT,
    product_id      TEXT REFERENCES products(id) ON DELETE SET NULL,
    ignored         INTEGER NOT NULL DEFAULT 0,  -- seller chose not to manage it
    created_at      TEXT NOT NULL,
    updated_at      TEXT NOT NULL,
    UNIQUE (profile_id, channel_sku)
);

-- ------------------------------------------------------------------ fee rules

-- Commission and fixed/closing fee by category, price band and date. category_id NULL is
-- the default for the whole storefront; fulfilment NULL applies to both modes.
CREATE TABLE commission_rules (
    id               TEXT PRIMARY KEY,
    marketplace_id   TEXT NOT NULL REFERENCES marketplaces(id),
    category_id      TEXT REFERENCES categories(id) ON DELETE CASCADE,
    fulfilment       TEXT CHECK (fulfilment IN ('seller', 'channel')),
    price_from_paise INTEGER NOT NULL DEFAULT 0,      -- inclusive, per unit
    price_to_paise   INTEGER,                         -- inclusive; NULL = no limit
    commission_bp    INTEGER NOT NULL CHECK (commission_bp BETWEEN 0 AND 10000),
    fixed_fee_paise  INTEGER NOT NULL DEFAULT 0,
    valid_from       TEXT NOT NULL DEFAULT '2000-01-01',
    valid_to         TEXT                             -- inclusive; NULL = open
);

-- Weight-based shipping / handling fee. fee = base + ceil((w - from) / step) * step_fee,
-- where w is the chargeable weight (max of dead and volumetric weight).
CREATE TABLE shipping_rules (
    id              TEXT PRIMARY KEY,
    marketplace_id  TEXT NOT NULL REFERENCES marketplaces(id),
    fulfilment      TEXT CHECK (fulfilment IN ('seller', 'channel')),
    zone            TEXT CHECK (zone IN ('local', 'regional', 'national')),  -- NULL = any
    weight_from_g   INTEGER NOT NULL DEFAULT 0,       -- inclusive
    weight_to_g     INTEGER,                          -- exclusive; NULL = no limit
    base_fee_paise  INTEGER NOT NULL,
    step_g          INTEGER,                          -- NULL = flat fee for the band
    step_fee_paise  INTEGER NOT NULL DEFAULT 0,
    valid_from      TEXT NOT NULL DEFAULT '2000-01-01',
    valid_to        TEXT
);

-- ------------------------------------------------------------------ common ledger

-- Raw sources (an uploaded file, an API pull). Every ledger row links back to one.
CREATE TABLE sources (
    id          TEXT PRIMARY KEY,
    profile_id  TEXT REFERENCES profiles(id) ON DELETE CASCADE,
    kind        TEXT NOT NULL CHECK (kind IN ('file', 'api', 'manual')),
    label       TEXT NOT NULL,               -- file name or API report name
    sha256      TEXT UNIQUE,                 -- files: same file twice is refused
    report_type TEXT,
    imported_at TEXT NOT NULL
);

CREATE TABLE orders (
    id               TEXT PRIMARY KEY,
    profile_id       TEXT NOT NULL REFERENCES profiles(id) ON DELETE CASCADE,
    channel_order_id TEXT NOT NULL,
    order_date       TEXT NOT NULL,          -- YYYY-MM-DD
    status           TEXT NOT NULL DEFAULT 'pending'
        CHECK (status IN ('pending', 'shipped', 'delivered', 'cancelled', 'returned')),
    fulfilment       TEXT CHECK (fulfilment IN ('seller', 'channel')),
    warehouse_id     TEXT REFERENCES warehouses(id) ON DELETE SET NULL,
    ship_to_state    TEXT,
    ship_to_pincode  TEXT,
    buyer_gstin      TEXT,                   -- set for B2B
    invoice_no       TEXT,
    source_id        TEXT REFERENCES sources(id) ON DELETE SET NULL,
    created_at       TEXT NOT NULL,
    updated_at       TEXT NOT NULL,
    UNIQUE (profile_id, channel_order_id)
);

CREATE TABLE order_lines (
    id                TEXT PRIMARY KEY,
    order_id          TEXT NOT NULL REFERENCES orders(id) ON DELETE CASCADE,
    line_ref          TEXT NOT NULL,         -- channel's order-item id (or SKU if none)
    listing_id        TEXT REFERENCES listings(id) ON DELETE SET NULL,
    channel_sku       TEXT NOT NULL,
    qty               INTEGER NOT NULL CHECK (qty > 0),
    item_price_paise  INTEGER NOT NULL,      -- what the buyer paid for the line, incl. GST
    shipping_paise    INTEGER NOT NULL DEFAULT 0,
    discount_paise    INTEGER NOT NULL DEFAULT 0,
    UNIQUE (order_id, line_ref)
);

-- One row per money movement, whatever the channel. Sign: + money to you, - money to the
-- channel. row_key makes imports idempotent (same row twice = no change).
CREATE TABLE ledger_entries (
    id               TEXT PRIMARY KEY,
    profile_id       TEXT NOT NULL REFERENCES profiles(id) ON DELETE CASCADE,
    posted_on        TEXT NOT NULL,          -- YYYY-MM-DD
    event            TEXT NOT NULL,          -- see core::ledger::Event
    amount_paise     INTEGER NOT NULL,
    channel_order_id TEXT,
    line_ref         TEXT,
    order_id         TEXT REFERENCES orders(id) ON DELETE SET NULL,
    order_line_id    TEXT REFERENCES order_lines(id) ON DELETE SET NULL,
    settlement_ref   TEXT,                   -- payout / settlement batch id
    description      TEXT,
    source_id        TEXT REFERENCES sources(id) ON DELETE CASCADE,
    row_key          TEXT NOT NULL UNIQUE
);
CREATE INDEX ledger_order ON ledger_entries(profile_id, channel_order_id);
CREATE INDEX ledger_line ON ledger_entries(order_line_id);

CREATE TABLE returns (
    id                TEXT PRIMARY KEY,
    profile_id        TEXT NOT NULL REFERENCES profiles(id) ON DELETE CASCADE,
    channel_order_id  TEXT NOT NULL,
    line_ref          TEXT,
    order_line_id     TEXT REFERENCES order_lines(id) ON DELETE SET NULL,
    channel_return_id TEXT,
    kind              TEXT NOT NULL CHECK (kind IN ('customer', 'undelivered')),
    status            TEXT NOT NULL DEFAULT 'expected' CHECK (status IN ('expected', 'received', 'lost')),
    qty               INTEGER NOT NULL CHECK (qty > 0),
    good_qty          INTEGER NOT NULL DEFAULT 0,
    bad_qty           INTEGER NOT NULL DEFAULT 0,
    initiated_on      TEXT NOT NULL,
    received_on       TEXT,
    reason            TEXT,
    source_id         TEXT REFERENCES sources(id) ON DELETE SET NULL,
    row_key           TEXT NOT NULL UNIQUE
);

-- ------------------------------------------------------------------ reconciliation

CREATE TABLE claims (
    id             TEXT PRIMARY KEY,
    profile_id     TEXT NOT NULL REFERENCES profiles(id) ON DELETE CASCADE,
    title          TEXT NOT NULL,
    details        TEXT NOT NULL DEFAULT '',
    case_ref       TEXT,                     -- the channel's case / ticket number
    status         TEXT NOT NULL DEFAULT 'draft'
        CHECK (status IN ('draft', 'submitted', 'approved', 'rejected', 'paid')),
    expected_paise INTEGER NOT NULL DEFAULT 0,
    recovered_paise INTEGER NOT NULL DEFAULT 0,
    submitted_on   TEXT,
    follow_up_on   TEXT,
    created_at     TEXT NOT NULL,
    updated_at     TEXT NOT NULL
);

-- Found by reconciliation. problem_key = kind + subject, so a re-run updates instead of
-- duplicating. Open problems that no longer hold are removed on the next run.
CREATE TABLE problems (
    id             TEXT PRIMARY KEY,
    problem_key    TEXT NOT NULL UNIQUE,
    profile_id     TEXT NOT NULL REFERENCES profiles(id) ON DELETE CASCADE,
    kind           TEXT NOT NULL,
    order_id       TEXT REFERENCES orders(id) ON DELETE CASCADE,
    order_line_id  TEXT REFERENCES order_lines(id) ON DELETE CASCADE,
    return_id      TEXT REFERENCES returns(id) ON DELETE CASCADE,
    expected_paise INTEGER NOT NULL,
    actual_paise   INTEGER NOT NULL,
    amount_paise   INTEGER NOT NULL,         -- what you are owed
    explanation    TEXT NOT NULL,
    status         TEXT NOT NULL DEFAULT 'open' CHECK (status IN ('open', 'claimed', 'resolved', 'dismissed')),
    claim_id       TEXT REFERENCES claims(id) ON DELETE SET NULL,
    detected_on    TEXT NOT NULL,
    updated_at     TEXT NOT NULL
);
CREATE INDEX problems_status ON problems(profile_id, status);

-- The Amazon Ads profile id moves into the generic per-account settings.
UPDATE profiles SET settings = json_object('ads_profile_id', ads_profile_id)
    WHERE ads_profile_id IS NOT NULL AND ads_profile_id <> '';
ALTER TABLE profiles DROP COLUMN ads_profile_id;
