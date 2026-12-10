-- Order processing, stock and returns handling for orders the seller ships.
--
-- orders.status stays what the channel says. orders.stage is the seller's own work on the
-- order: new -> picking -> packed -> ready (courier + AWB) -> dispatched. Orders the channel
-- fulfils (FBA, Flipkart Smart) and orders already shipped when first seen are 'done'.

CREATE TABLE picklists (
    id           TEXT PRIMARY KEY,
    name         TEXT NOT NULL,
    warehouse_id TEXT NOT NULL REFERENCES warehouses(id) ON DELETE RESTRICT,
    status       TEXT NOT NULL DEFAULT 'open' CHECK (status IN ('open', 'done', 'cancelled')),
    created_at   TEXT NOT NULL,
    closed_at    TEXT
);

ALTER TABLE orders ADD COLUMN stage TEXT NOT NULL DEFAULT 'new'
    CHECK (stage IN ('new', 'picking', 'packed', 'ready', 'dispatched', 'done', 'cancelled'));
ALTER TABLE orders ADD COLUMN payment TEXT CHECK (payment IN ('prepaid', 'cod'));
ALTER TABLE orders ADD COLUMN ship_by TEXT;              -- YYYY-MM-DD, the channel's dispatch-by date
ALTER TABLE orders ADD COLUMN buyer_name TEXT;
ALTER TABLE orders ADD COLUMN ship_to_city TEXT;
ALTER TABLE orders ADD COLUMN courier TEXT;
ALTER TABLE orders ADD COLUMN awb TEXT;
ALTER TABLE orders ADD COLUMN picklist_id TEXT REFERENCES picklists(id) ON DELETE SET NULL;
ALTER TABLE orders ADD COLUMN packed_at TEXT;
ALTER TABLE orders ADD COLUMN dispatched_on TEXT;        -- YYYY-MM-DD
ALTER TABLE orders ADD COLUMN notes TEXT;
ALTER TABLE orders ADD COLUMN manual INTEGER NOT NULL DEFAULT 0;   -- typed in by the seller

UPDATE orders SET stage = CASE
    WHEN status = 'cancelled' THEN 'cancelled'
    WHEN fulfilment = 'channel' OR status IN ('shipped', 'delivered', 'returned') THEN 'done'
    ELSE 'new' END;

CREATE INDEX orders_stage ON orders(stage, ship_by);
CREATE INDEX orders_awb ON orders(awb) WHERE awb IS NOT NULL;

-- Stock is a ledger of movements, never a stored count. + in, - out. 'bad' stock (damaged
-- returns) is tracked but never sold or pushed to channels.
CREATE TABLE purchases (
    id           TEXT PRIMARY KEY,
    vendor       TEXT NOT NULL,
    bill_no      TEXT,
    bill_date    TEXT NOT NULL,
    warehouse_id TEXT NOT NULL REFERENCES warehouses(id) ON DELETE RESTRICT,
    notes        TEXT,
    created_at   TEXT NOT NULL
);

CREATE TABLE stock_moves (
    id               TEXT PRIMARY KEY,
    product_id       TEXT NOT NULL REFERENCES products(id) ON DELETE CASCADE,
    warehouse_id     TEXT NOT NULL REFERENCES warehouses(id) ON DELETE CASCADE,
    qty              INTEGER NOT NULL CHECK (qty <> 0),
    condition        TEXT NOT NULL DEFAULT 'good' CHECK (condition IN ('good', 'bad')),
    kind             TEXT NOT NULL CHECK (kind IN ('opening', 'purchase', 'sale', 'sale_reversed',
                        'return', 'adjust', 'transfer', 'write_off')),
    moved_on         TEXT NOT NULL,           -- YYYY-MM-DD
    order_id         TEXT REFERENCES orders(id) ON DELETE SET NULL,
    return_id        TEXT REFERENCES returns(id) ON DELETE SET NULL,
    purchase_id      TEXT REFERENCES purchases(id) ON DELETE CASCADE,
    unit_cost_paise  INTEGER,
    note             TEXT,
    row_key          TEXT UNIQUE,             -- makes automatic moves idempotent
    created_at       TEXT NOT NULL
);
CREATE INDEX stock_moves_product ON stock_moves(product_id, warehouse_id, moved_on);

-- Per-product stock rules.
CREATE TABLE stock_rules (
    product_id   TEXT PRIMARY KEY REFERENCES products(id) ON DELETE CASCADE,
    buffer       INTEGER NOT NULL DEFAULT 0 CHECK (buffer >= 0),     -- never offered to channels
    low_at       INTEGER CHECK (low_at >= 0),                         -- warn at or below
    sync_mode    TEXT NOT NULL DEFAULT 'full'
        CHECK (sync_mode IN ('full', 'split', 'manual', 'off'))
);

-- How each listing takes part in stock sync.
ALTER TABLE listings ADD COLUMN max_qty INTEGER CHECK (max_qty >= 0);         -- cap per listing
ALTER TABLE listings ADD COLUMN share_pct INTEGER CHECK (share_pct BETWEEN 0 AND 100);  -- for 'split'
ALTER TABLE listings ADD COLUMN manual_qty INTEGER CHECK (manual_qty >= 0);   -- for 'manual'
ALTER TABLE listings ADD COLUMN pushed_qty INTEGER;
ALTER TABLE listings ADD COLUMN pushed_at TEXT;
ALTER TABLE listings ADD COLUMN push_error TEXT;

-- Returns handled at the seller's warehouse.
ALTER TABLE returns ADD COLUMN warehouse_id TEXT REFERENCES warehouses(id) ON DELETE SET NULL;
ALTER TABLE returns ADD COLUMN awb TEXT;
ALTER TABLE returns ADD COLUMN action TEXT
    CHECK (action IN ('restocked', 'damaged', 'claim', 'refund_pending', 'done'));
ALTER TABLE returns ADD COLUMN notes TEXT;
ALTER TABLE returns ADD COLUMN manual INTEGER NOT NULL DEFAULT 0;
