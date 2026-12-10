// UI preview only (never shipped): fakes the Tauri backend with invented data so screens can
// be looked at in a plain browser. Run `npm run preview-ui`, open /preview/.
// All names, SKUs and numbers here are made up.

const today = new Date().toISOString().slice(0, 10);
const day = (n: number) => new Date(Date.now() + n * 864e5).toISOString().slice(0, 10);
const mp = (id: string, channel: string, name: string) => ({ id, channel, name, country_code: "IN", currency: "INR", channel_marketplace_id: null, api_region: null });

const profiles = [
  { id: "p1", name: "Amazon main", marketplace: mp("amazon.in", "amazon", "Amazon India"), channel_name: "Amazon", fulfilment: "seller", status: "active", sync_orders: true, sync_payments: true, sync_inventory: true, settings: {}, invoice_prefix: null, credit_note_prefix: null, last_test_at: null, last_test_ok: true, last_test_message: null, credentials: [] },
  { id: "p2", name: "Amazon FBA", marketplace: mp("amazon.in", "amazon", "Amazon India"), channel_name: "Amazon", fulfilment: "channel", status: "active", sync_orders: true, sync_payments: true, sync_inventory: false, settings: {}, invoice_prefix: null, credit_note_prefix: null, last_test_at: null, last_test_ok: true, last_test_message: null, credentials: [] },
  { id: "p3", name: "Flipkart", marketplace: mp("flipkart.in", "flipkart", "Flipkart"), channel_name: "Flipkart", fulfilment: "seller", status: "active", sync_orders: true, sync_payments: true, sync_inventory: true, settings: {}, invoice_prefix: null, credit_note_prefix: null, last_test_at: null, last_test_ok: null, last_test_message: null, credentials: [] },
  { id: "p4", name: "My website", marketplace: mp("woocommerce", "woocommerce", "WooCommerce"), channel_name: "WooCommerce", fulfilment: "seller", status: "active", sync_orders: true, sync_payments: false, sync_inventory: true, settings: {}, invoice_prefix: null, credit_note_prefix: null, last_test_at: null, last_test_ok: null, last_test_message: null, credentials: [] },
];
const products = [
  ["KURTA-BLU-M", "Cotton kurta, blue, M", 79900],
  ["KURTA-BLU-L", "Cotton kurta, blue, L", 79900],
  ["DUPATTA-RED", "Printed dupatta, red", 34900],
  ["MUG-WHT", "Ceramic mug, white", 24900],
  ["MUG-SET-2", "Mug set of 2", 44900],
].map(([sku, title, mrp], i) => ({ id: `pr${i}`, sku, title, category_id: null, tax_group_id: null, hsn: null, mrp_paise: mrp, cost_paise: null, weight_g: 300, length_mm: null, width_mm: null, height_mm: null, is_combo: sku === "MUG-SET-2", active: true }));

function mkOrder(i: number, stage: string, profile = profiles[i % 2 === 0 ? 0 : 2]) {
  const p = products[i % 4];
  return {
    id: `o${i}`, profile_id: profile.id, profile_name: profile.name, channel_name: profile.channel_name,
    channel_order_id: profile.id === "p1" ? `171-55${i}2391-77${i}10` : `OD10${i}88${i}421`, order_date: day(-((i % 4) + 1)),
    status: stage === "dispatched" ? "shipped" : "pending", stage, fulfilment: profile.fulfilment, payment: i % 3 ? "prepaid" : "cod",
    ship_by: day((i % 3) - 1), buyer_name: ["A. Sharma", "R. Iyer", "M. Khan", "S. Das"][i % 4], ship_to_city: ["Pune", "Chennai", "Lucknow", "Kolkata"][i % 4],
    ship_to_state: null, ship_to_pincode: "411001", courier: stage === "ready" || stage === "dispatched" ? "Delhivery" : null,
    awb: stage === "ready" || stage === "dispatched" ? `1490${i}2283${i}` : null, invoice_no: null, picklist_id: null,
    dispatched_on: stage === "dispatched" ? today : null, notes: null, manual: false, total_paise: p.mrp_paise * (1 + (i % 2)),
    items: [{ line_id: `l${i}`, channel_sku: p.sku, product_id: i === 3 ? null : p.id, product_sku: i === 3 ? null : p.sku, title: p.title, qty: 1 + (i % 2), price_paise: p.mrp_paise * (1 + (i % 2)) }],
    unmapped: i === 3,
  };
}
const allOrders = [
  ...[0, 1, 2, 3, 4].map((i) => mkOrder(i, "new")),
  ...[5, 6].map((i) => mkOrder(i, "picking")),
  mkOrder(7, "packed"),
  ...[8, 9].map((i) => mkOrder(i, "ready")),
  ...[10, 11, 12].map((i) => mkOrder(i, "dispatched")),
  mkOrder(13, "done", profiles[1]),
];
const stockRows = products.map((p, i) => ({
  product_id: p.id, sku: p.sku, title: p.title, is_combo: p.is_combo, active: true,
  good: [24, 3, 0, 40, 20][i], bad: [1, 0, 0, 2, 0][i], blocked: [3, 2, 0, 4, 0][i], buffer: [2, 0, 0, 0, 1][i],
  available: [19, 1, 0, 36, 18][i], low_at: [5, 5, null, 10, null][i], low: [false, true, false, false, false][i], sync_mode: "full",
}));
const returnsRows = [
  { id: "r1", profile_id: "p1", profile_name: "Amazon main", channel_order_id: "171-5512391-7710", order_id: "o10", order_line_id: "l10", channel_sku: "KURTA-BLU-M", product_id: "pr0", product_sku: "KURTA-BLU-M", title: "Cotton kurta, blue, M", kind: "customer", status: "expected", qty: 1, good_qty: 0, bad_qty: 0, initiated_on: day(-3), received_on: null, reason: "size too small", warehouse_id: null, awb: "RT88123", action: null, notes: null, fulfilment: "seller" },
  { id: "r2", profile_id: "p3", profile_name: "Flipkart", channel_order_id: "OD10118814", order_id: "o11", order_line_id: "l11", channel_sku: "MUG-WHT", product_id: "pr3", product_sku: "MUG-WHT", title: "Ceramic mug, white", kind: "undelivered", status: "received", qty: 2, good_qty: 1, bad_qty: 1, initiated_on: day(-9), received_on: day(-2), reason: null, warehouse_id: "w1", awb: null, action: "damaged", notes: null, fulfilment: "seller" },
];
const plan = [
  { listing_id: "li1", profile_id: "p1", profile_name: "Amazon main", channel_sku: "KURTA-BLU-M", product_id: "pr0", product_sku: "KURTA-BLU-M", mode: "full", available: 19, qty: 19, pushed_qty: 22, pushed_at: day(-1) + "T10:00:00Z", push_error: null, changed: true },
  { listing_id: "li2", profile_id: "p3", profile_name: "Flipkart", channel_sku: "KURTA-BLU-M-FK", product_id: "pr0", product_sku: "KURTA-BLU-M", mode: "full", available: 19, qty: 19, pushed_qty: 22, pushed_at: day(-1) + "T10:00:00Z", push_error: null, changed: true },
  { listing_id: "li3", profile_id: "p4", profile_name: "My website", channel_sku: "KURTA-BLU-L", product_id: "pr1", product_sku: "KURTA-BLU-L", mode: "full", available: 1, qty: 1, pushed_qty: 1, pushed_at: day(-1) + "T10:00:00Z", push_error: null, changed: false },
];

let twoFa = { enabled: false, recovery_left: 0 };
let web: Record<string, unknown> = { on: false, state: null, url: null, qr_svg: null, message: null, browsers: 0, available: true };
let autoSync = { settings: { every: "auto", peak: false }, accounts: 1, paused: false, syncing: false, last_ok_ago_secs: 140, next_in_secs: 160, problem: null as string | null };
let bootOn = false;
const handlers: Record<string, (a: any) => unknown> = {
  app_info: () => ({ name: "ecombites OMS", version: "preview" }),
  status: () => ({ set_up: true, unlocked: !location.hash.startsWith("#locked"), needs_code: false, secret_store: "the system keychain" }),
  unlock: () => (location.hash === "#locked-2fa"
    ? { set_up: true, unlocked: false, needs_code: true, secret_store: null }
    : { set_up: true, unlocked: true, needs_code: false, secret_store: "the system keychain" }),
  verify_code: (a: { code: string }) => {
    if (a.code !== "123456") throw "That code is not correct. Check the time on your phone and try the newest code.";
    return { set_up: true, unlocked: true, needs_code: false, secret_store: "the system keychain" };
  },
  two_factor_status: () => ({ ...twoFa }),
  begin_two_factor: () => ({
    secret: "JBSW Y3DP EHPK 3PXP JBSW Y3DP EHPK 3PXP",
    qr_svg: '<svg xmlns="http://www.w3.org/2000/svg" width="200" height="200" viewBox="0 0 10 10"><rect width="10" height="10" fill="#fff"/><path d="M1 1h3v3H1zM6 1h3v3H6zM1 6h3v3H1zM5 5h1v1H5zM7 6h1v2H7z" fill="#000"/></svg>',
  }),
  confirm_two_factor: (a: { code: string }) => {
    if (a.code !== "123456") throw "That code is not correct. Check the time on your phone and try the newest code.";
    twoFa = { enabled: true, recovery_left: 8 };
    return ["k7m2-q9wx", "3hfp-zr8d", "x2vb-n6tj", "p4cs-8gwe", "m9ka-t3yh", "w6rd-5qnu", "e8zf-2mvc", "j5tx-h7bp"];
  },
  disable_two_factor: (a: { code: string }) => {
    if (a.code !== "123456") throw "That code is not correct. Check the time on your phone and try the newest code.";
    twoFa = { enabled: false, recovery_left: 0 };
    return { ...twoFa };
  },
  find_update: () => ({ version: "0.2.0", notes: "Two-step login.\nUpdate inside the app." }),
  install_update: () => new Promise(() => {}),
  web_access: () => ({ ...web }),
  set_web_access: (a: { on: boolean }) => {
    if (a.on && !twoFa.enabled) throw "Switch on two-step login first: browser logins always ask for a code.";
    web = a.on
      ? { on: true, state: "on", url: "https://calm-river-maple-stone.trycloudflare.com", qr_svg: '<svg xmlns="http://www.w3.org/2000/svg" width="200" height="200" viewBox="0 0 10 10"><rect width="10" height="10" fill="#fff"/><path d="M1 1h3v3H1zM6 1h3v3H6zM1 6h3v3H1zM5 5h1v1H5z" fill="#000"/></svg>', message: null, browsers: 1, available: true }
      : { on: false, state: null, url: null, qr_svg: null, message: null, browsers: 0, available: true };
    return { ...web };
  },
  lock: () => null,
  dashboard: () => ({
    today, orders: { new: 5, picking: 2, packed: 1, ready: 2, late: 2, due_today: 3, unmapped: 1, dispatched_today: 3 },
    returns: { expected: 1, overdue: 0, received_this_month: 1, damaged_open: 1 }, low_stock: 1, out_of_stock: 1,
    stock_to_push: 2, push_failed: 0, unmapped_listings: 1, open_problems: 4, open_problem_paise: 18640, claims_follow_up_due: 1,
    claims_waiting_paise: 9200, week: [
      { profile_name: "Amazon main", orders: 41, value_paise: 3120000 },
      { profile_name: "Flipkart", orders: 23, value_paise: 1584000 },
      { profile_name: "My website", orders: 6, value_paise: 512000 },
    ],
  }),
  setup_checklist: () => [
    { id: "accounts", done: true, count: 4, text: "Add your channel accounts" },
    { id: "keys", done: true, count: 0, text: "Enter API keys" },
    { id: "listings", done: false, count: 1, text: "Link 1 channel listing to your products" },
    { id: "weights", done: false, count: 2, text: "Enter weight or size for 2 products" },
    { id: "commission", done: false, count: 1, text: "Add commission rules for Flipkart" },
  ],
  list_profiles: () => profiles,
  get_profile: (a: { id: string }) => profiles.find((p) => p.id === a.id),
  list_marketplaces: () => profiles.map((p) => p.marketplace),
  list_channels: () => [
    {
      id: "woocommerce", name: "WooCommerce", kind: "webstore", api: "api",
      fulfilment: [{ mode: "seller", label: "You ship" }],
      credentials: [
        { kind: "woo_consumer_key", label: "Consumer key", help: "Starts with ck_", optional: false },
        { kind: "woo_consumer_secret", label: "Consumer secret", help: "Starts with cs_", optional: false },
      ],
      settings: [{ key: "site_url", label: "Shop address", help: "", placeholder: "https://www.myshop.in", optional: false }],
      files: [], guide: [], links: [],
    },
  ],
  orders: ({ filter }) => allOrders.filter((o) => (!filter.stage || o.stage === filter.stage) && (!filter.ship_by_until || (o.ship_by ?? "9") <= filter.ship_by_until)),
  order: ({ id }) => allOrders.find((o) => o.id === id),
  scan: ({ text }) => ({ orders: allOrders.filter((o) => o.channel_order_id === text || o.awb === text), returns: returnsRows.filter((r) => r.channel_order_id === text) }),
  catalog: () => ({ products, categories: [], tax_groups: [], warehouses: [{ id: "w1", name: "Main godown", kind: "own", profile_id: null, code: null, state_code: "27", pincode: "411001" }] }),
  stock: () => stockRows,
  push_plan: () => plan,
  app_version: () => "0.1.0",
  notices: () => [
    { id: "account:p4", level: "bad", text: "My website: the keys stopped working. Open the account and enter new keys.", go: "profiles" },
    { id: "update:0.2.0", level: "info", text: "Version 0.2.0 is available (you have 0.1.0). It's free.", go: "update" },
  ],
  update_settings: () => ({ enabled: true, latest: "0.2.0", checked_at: "2026-12-07T09:00:00Z" }),
  set_update_check: (a: { on: boolean }) => ({ enabled: a.on, latest: "0.2.0", checked_at: "2026-12-07T09:00:00Z" }),
  check_for_update: () => ({ enabled: true, latest: "0.2.0", checked_at: "2026-12-07T09:00:00Z" }),
  open_help: () => null,
  sync_account: () => ({ orders_read: 3, orders_saved: 2, orders_skipped: 1, stock_sent: 2, stock_failed: 0, problems: [] }),
  sync_states: () => [],
  auto_sync_status: () => autoSync,
  set_auto_sync: (a: { settings: { every: string; peak: boolean } }) => ((autoSync = { ...autoSync, settings: a.settings, next_in_secs: a.settings.peak ? 60 : 120 }), autoSync),
  pause_auto_sync: (a: { paused: boolean }) => ((autoSync = { ...autoSync, paused: a.paused }), autoSync),
  hide_window: () => false,
  autostart: () => bootOn,
  set_autostart: (a: { on: boolean }) => (bootOn = a.on),
  returns: ({ filter }) => returnsRows.filter((r) => !filter.status || r.status === filter.status),
  picklists: () => [{ id: "pl1", name: "Picklist 3 · " + today, warehouse_id: "w1", warehouse_name: "Main godown", status: "open", created_at: new Date().toISOString(), orders: ["171-5552391-7750", "OD10688642"], orders_left: 2, items: [{ product_id: "pr0", sku: "KURTA-BLU-M", title: "Cotton kurta, blue, M", qty: 2, on_shelf: 24 }, { product_id: "pr2", sku: "DUPATTA-RED", title: "Printed dupatta, red", qty: 1, on_shelf: 0 }] }],
  purchases: () => [{ id: "pu1", vendor: "Jaipur Prints", bill_no: "JP/2291", bill_date: day(-6), warehouse_name: "Main godown", items: 2, units: 60, total_paise: 1890000 }],
  problems: () => [],
  claims: () => [],
};

(window as any).__TAURI_INTERNALS__ = {
  metadata: { currentWindow: { label: "main" }, currentWebview: { windowLabel: "main", label: "main" } },
  transformCallback: (cb: unknown) => { const id = Math.floor(Math.random() * 1e9); (window as any)[`_${id}`] = cb; return id; },
  invoke: async (cmd: string, args: any) => {
    if (cmd.startsWith("plugin:")) return 0;
    const h = handlers[cmd];
    if (!h) throw `Preview: "${cmd}" isn't faked.`;
    return structuredClone(h(args ?? {}));
  },
};

await import("../src/main.ts");
