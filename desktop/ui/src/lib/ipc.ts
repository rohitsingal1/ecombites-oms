// Calls into the Rust backend. Errors arrive as one plain-language string.
// Secrets are sent to the backend once, when typed, and never come back: profiles carry only
// masked hints. Nothing here uses localStorage or any other browser storage.
import { invoke as tauriInvoke } from "@tauri-apps/api/core";

/** True when running inside the Tauri shell (false in a plain browser, e.g. `vite` alone). */
export const inTauri = "__TAURI_INTERNALS__" in window;
/** True in a web browser reaching the app through "Access from anywhere". */
export const inWeb = !inTauri;

/** Links shown before login, where a browser has no session to ask the backend (same as core::update). */
export const SITE_URL = "https://apps.ecombites.com/";
export const COMMUNITY_URL = "https://chat.whatsapp.com/JXnb4ZMEYtU5R2rZ6OZtVe";

/** Fired when the browser login ended (logged out, timed out, or locked on the main computer). */
export const LOGGED_OUT = "oms-logged-out";

/** Call a backend command: through Tauri on the desktop, through the app's web server in a browser. */
async function invoke<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  if (inTauri) return tauriInvoke<T>(cmd, args);
  const res = await fetch(`/api/call/${cmd}`, {
    method: "POST",
    credentials: "same-origin",
    headers: { "content-type": "application/json", "x-ecombites": "1" },
    body: JSON.stringify(args ?? {}),
  });
  const body = await res.json().catch(() => "The main computer didn't answer. Is the app still running there?");
  if (res.status === 401) window.dispatchEvent(new CustomEvent(LOGGED_OUT, { detail: String(body) }));
  if (!res.ok) throw typeof body === "string" ? body : "Something went wrong.";
  return body as T;
}

// ---------- browser login (Access from anywhere) ----------

export interface WebMe {
  logged_in: boolean;
  version: string;
}
export async function webMe(): Promise<WebMe> {
  const res = await fetch("/api/me", { credentials: "same-origin" });
  if (!res.ok) throw "The main computer didn't answer. Is the app still running there?";
  return res.json();
}
export async function webLogin(password: string, code: string): Promise<void> {
  const res = await fetch("/api/login", {
    method: "POST",
    credentials: "same-origin",
    headers: { "content-type": "application/json", "x-ecombites": "1" },
    body: JSON.stringify({ password, code }),
  });
  if (!res.ok) throw await res.json().catch(() => "The main computer didn't answer.");
}
export async function webLogout(): Promise<void> {
  await fetch("/api/logout", { method: "POST", credentials: "same-origin", headers: { "x-ecombites": "1" } }).catch(() => {});
}

export interface AppInfo {
  name: string;
  version: string;
}

export interface Status {
  set_up: boolean;
  unlocked: boolean;
  /** Password accepted; two-step login waits for the 6-digit code. */
  needs_code: boolean;
  secret_store: string | null;
}

export interface Marketplace {
  id: string;
  channel: string;
  name: string;
  country_code: string;
  currency: string;
  channel_marketplace_id: string | null;
  api_region: string | null;
}

/** Credential kinds are defined by the backend's channel registry. */
export type CredentialKind = string;
export type Fulfilment = "seller" | "channel";

export interface CredentialField {
  kind: CredentialKind;
  label: string;
  help: string;
  optional: boolean;
}

export interface SettingField {
  key: string;
  label: string;
  help: string;
  placeholder: string;
  optional: boolean;
}

export interface HelpLink {
  id: string;
  label: string;
  url: string;
}

export interface GuideStep {
  title: string;
  body: string[];
  links: string[];
}

export interface ChannelSpec {
  id: string;
  name: string;
  kind: "marketplace" | "webstore" | "custom";
  api: "api" | "files_only";
  fulfilment: { mode: Fulfilment; label: string }[];
  credentials: CredentialField[];
  settings: SettingField[];
  files: string[];
  guide: GuideStep[];
  links: HelpLink[];
}

export interface CredentialHint {
  kind: CredentialKind;
  label: string;
  optional: boolean;
  hint: string | null;
}

export interface Profile {
  id: string;
  name: string;
  marketplace: Marketplace;
  channel_name: string;
  fulfilment: Fulfilment;
  status: "active" | "paused" | "broken";
  sync_orders: boolean;
  sync_payments: boolean;
  sync_inventory: boolean;
  settings: Record<string, string>;
  invoice_prefix: string | null;
  credit_note_prefix: string | null;
  last_test_at: string | null;
  last_test_ok: boolean | null;
  last_test_message: string | null;
  credentials: CredentialHint[];
}

export interface ProfileInput {
  name: string;
  marketplace_id: string;
  fulfilment: Fulfilment;
  settings: Record<string, string>;
  sync_orders: boolean;
  sync_payments: boolean;
  sync_inventory: boolean;
  paused: boolean;
  invoice_prefix: string | null;
  credit_note_prefix: string | null;
}

export interface ChecklistItem {
  id: string;
  done: boolean;
  count: number;
  text: string;
}

export interface SavedCredential {
  hint: string;
  warning: string | null;
}

export interface TestOutcome {
  ok: boolean;
  headline: string;
  details: string[];
}

/** Help link ids come from the channel registry (e.g. "flipkart.api-docs"). */
export type HelpTopic = string;


export const appInfo = (): Promise<AppInfo> =>
  invoke("app_info");

export const status = (): Promise<Status> => invoke("status");
export const createPassword = (password: string): Promise<Status> => invoke("create_password", { password });
export const unlock = (password: string): Promise<Status> => invoke("unlock", { password });
/** Desktop: lock (for browsers too). Browser: log this browser out. */
export const lock = (): Promise<void> => (inTauri ? invoke("lock") : webLogout());
export const changePassword = (old: string, next: string): Promise<void> =>
  invoke("change_password", { old, new: next });

export const listChannels = (): Promise<ChannelSpec[]> => invoke("list_channels");
export const setupChecklist = (): Promise<ChecklistItem[]> => invoke("setup_checklist");
export const listMarketplaces = (): Promise<Marketplace[]> => invoke("list_marketplaces");
export const listProfiles = (): Promise<Profile[]> => invoke("list_profiles");
export const getProfile = (id: string): Promise<Profile> => invoke("get_profile", { id });
export const saveProfile = (id: string | null, input: ProfileInput): Promise<Profile> =>
  invoke("save_profile", { id, input });
export const deleteProfile = (id: string): Promise<void> => invoke("delete_profile", { id });

export const setCredential = (profileId: string, kind: CredentialKind, value: string): Promise<SavedCredential> =>
  invoke("set_credential", { profileId, kind, value });
export const clearCredential = (profileId: string, kind: CredentialKind): Promise<void> =>
  invoke("clear_credential", { profileId, kind });
export const testConnection = (profileId: string): Promise<TestOutcome> => invoke("test_connection", { profileId });

/** Open an official page: by the backend on the desktop, in a new tab in a browser. */
export async function openHelp(topic: HelpTopic): Promise<void> {
  if (inTauri) return invoke("open_help", { topic });
  const url = await invoke<string>("open_help", { topic });
  window.open(url, url.startsWith("mailto:") ? "_self" : "_blank", "noopener");
}

/** Lock and exit. */
export async function quitApp(): Promise<void> {
  if (inTauri) await invoke("quit_app");
  else await webLogout();
}

/** Intercept the window close button; `handler` should show the quit prompt. */
export async function onCloseRequested(handler: () => void): Promise<() => void> {
  if (!inTauri) return () => {};
  const { getCurrentWindow } = await import("@tauri-apps/api/window");
  return getCurrentWindow().onCloseRequested((e) => {
    e.preventDefault();
    handler();
  });
}

// ------------------------------------------------------------------ catalogue and fee rules
// Typed values (rupees, %, cm, grams, dates) are sent as text; the backend parses and checks
// them, so the UI does no money maths.

export interface Category { id: string; name: string }
export interface TaxSlab { upto_paise: number | null; rate_bp: number }
export interface TaxGroup { id: string; name: string; hsn: string | null; slabs: TaxSlab[] }
export interface Product {
  id: string; sku: string; title: string; category_id: string | null; tax_group_id: string | null;
  hsn: string | null; mrp_paise: number | null; cost_paise: number | null; weight_g: number | null;
  length_mm: number | null; width_mm: number | null; height_mm: number | null; is_combo: boolean; active: boolean;
}
export interface Warehouse {
  id: string; name: string; kind: "own" | "channel"; profile_id: string | null;
  code: string | null; state_code: string | null; pincode: string | null;
}
export interface CatalogData { products: Product[]; categories: Category[]; tax_groups: TaxGroup[]; warehouses: Warehouse[] }
export type ListingState = "mapped" | "unmapped" | "ignored";
export interface Listing {
  id: string; profile_id: string; channel_sku: string; channel_item_id: string | null; title: string | null;
  product_id: string | null; product_sku: string | null; state: ListingState;
}
export interface ProductForm {
  sku: string; title: string; category_id: string | null; tax_group_id: string | null; hsn: string;
  mrp: string; cost: string; weight_g: string; length_cm: string; width_cm: string; height_cm: string;
}
export interface TaxGroupForm { name: string; hsn: string; slabs: { upto: string; rate: string }[] }
export type Zone = "local" | "regional" | "national";
export interface CommissionRule {
  id: string; marketplace_id: string; category_id: string | null; fulfilment: Fulfilment | null;
  price_from_paise: number; price_to_paise: number | null; commission_bp: number; fixed_fee_paise: number;
  valid_from: string; valid_to: string | null;
}
export interface ShippingRule {
  id: string; marketplace_id: string; fulfilment: Fulfilment | null; zone: Zone | null;
  weight_from_g: number; weight_to_g: number | null; base_fee_paise: number; step_g: number | null;
  step_fee_paise: number; valid_from: string; valid_to: string | null;
}
export interface RulesData { commission: CommissionRule[]; shipping: ShippingRule[] }
export interface CommissionForm {
  marketplace_id: string; category_id: string | null; fulfilment: string; price_from: string; price_to: string;
  commission: string; fixed_fee: string; valid_from: string; valid_to: string;
}
export interface ShippingForm {
  marketplace_id: string; fulfilment: string; zone: string; weight_from_g: string; weight_to_g: string;
  base_fee: string; step_g: string; step_fee: string; valid_from: string; valid_to: string;
}

export const catalog = (): Promise<CatalogData> => invoke("catalog");
export const saveProduct = (id: string | null, form: ProductForm): Promise<Product> => invoke("save_product", { id, form });
export const setProductActive = (id: string, active: boolean): Promise<void> => invoke("set_product_active", { id, active });
export const addCategory = (name: string): Promise<Category> => invoke("add_category", { name });
export const deleteCategory = (id: string): Promise<void> => invoke("delete_category", { id });
export const addTaxGroup = (form: TaxGroupForm): Promise<TaxGroup> => invoke("add_tax_group", { form });
export const deleteTaxGroup = (id: string): Promise<void> => invoke("delete_tax_group", { id });
export const addWarehouse = (name: string, stateCode: string, pincode: string): Promise<void> =>
  invoke("add_warehouse", { name, stateCode, pincode });
export const listings = (profileId: string | null, state: ListingState | null): Promise<Listing[]> =>
  invoke("listings", { profileId, state });
export const mapListing = (listingId: string, productId: string | null): Promise<void> => invoke("map_listing", { listingId, productId });
export const ignoreListing = (listingId: string): Promise<void> => invoke("ignore_listing", { listingId });
export const feeRules = (marketplaceId: string): Promise<RulesData> => invoke("fee_rules", { marketplaceId });
export const addCommissionRule = (form: CommissionForm): Promise<void> => invoke("add_commission_rule", { form });
export const addShippingRule = (form: ShippingForm): Promise<void> => invoke("add_shipping_rule", { form });
export const deleteRule = (id: string): Promise<void> => invoke("delete_rule", { id });

// ------------------------------------------------------------------ money check and claims

export type ProblemStatus = "open" | "claimed" | "resolved" | "dismissed";
export interface Problem {
  id: string; profile_id: string; kind: string; title: string;
  channel_order_id: string | null; channel_sku: string | null;
  expected_paise: number; actual_paise: number; amount_paise: number;
  explanation: string; status: ProblemStatus; claim_id: string | null; detected_on: string;
}
export interface RunSummary {
  lines_checked: number; lines_skipped: number; problems_open: number;
  new_problems: number; cleared: number; open_amount_paise: number;
}
export type ClaimStatus = "draft" | "submitted" | "approved" | "rejected" | "paid";
export interface Claim {
  id: string; profile_id: string; title: string; details: string; case_ref: string | null;
  status: ClaimStatus; expected_paise: number; recovered_paise: number;
  submitted_on: string | null; follow_up_on: string | null; problem_ids: string[];
}
export interface ClaimForm { status: ClaimStatus | null; case_ref: string; recovered: string; submitted_on: string; follow_up_on: string }
export interface ReconSettings { threshold_paise: number; payment_wait_days: number; return_wait_days: number }
export interface ReconSettingsForm { threshold: string; payment_wait_days: string; return_wait_days: string }

export const runMoneyCheck = (): Promise<RunSummary> => invoke("run_money_check");
export const problems = (status: ProblemStatus | null): Promise<Problem[]> => invoke("problems", { status });
export const dismissProblems = (ids: string[]): Promise<void> => invoke("dismiss_problems", { ids });
export const reopenProblem = (id: string): Promise<void> => invoke("reopen_problem", { id });
export const createClaim = (problemIds: string[], title: string | null): Promise<Claim> => invoke("create_claim", { problemIds, title });
export const claims = (): Promise<Claim[]> => invoke("claims");
export const updateClaim = (id: string, form: ClaimForm): Promise<Claim> => invoke("update_claim", { id, form });
export const reconSettings = (): Promise<ReconSettings> => invoke("recon_settings");
export const saveReconSettings = (form: ReconSettingsForm): Promise<ReconSettings> => invoke("save_recon_settings", { form });

// ------------------------------------------------------------------ backup and restore

export interface BackupInfo { version: number; created_at: string; app_version: string }
export interface PickedBackup { path: string; info: BackupInfo }
export interface RestoreOutcome { status: Status; previous_folder: string | null; accounts: number; keys_not_restored: number }

/** Asks where to save; null if cancelled, else the saved path. */
export const createBackup = (password: string): Promise<string | null> => invoke("create_backup", { password });
export const pickBackupFile = (): Promise<PickedBackup | null> => invoke("pick_backup_file");
export const restoreBackup = (path: string, backupPassword: string, appPassword: string): Promise<RestoreOutcome> =>
  invoke("restore_backup", { path, backupPassword, appPassword });

// ------------------------------------------------------------------ operations

export type Stage = "new" | "picking" | "packed" | "ready" | "dispatched" | "done" | "cancelled";
export interface OrderItem {
  line_id: string; channel_sku: string; product_id: string | null; product_sku: string | null;
  title: string | null; qty: number; price_paise: number;
}
export interface OrderRow {
  id: string; profile_id: string; profile_name: string; channel_name: string; channel_order_id: string;
  order_date: string; status: string; stage: Stage; fulfilment: string; payment: string | null;
  ship_by: string | null; buyer_name: string | null; ship_to_city: string | null; ship_to_state: string | null;
  ship_to_pincode: string | null; courier: string | null; awb: string | null; invoice_no: string | null;
  picklist_id: string | null; dispatched_on: string | null; notes: string | null; manual: boolean;
  total_paise: number; items: OrderItem[]; unmapped: boolean;
}
export interface OrderFilter { stage?: Stage | null; profile_id?: string | null; search?: string | null; ship_by_until?: string | null; limit?: number | null }
export interface StageCounts { new: number; picking: number; packed: number; ready: number; late: number; due_today: number; unmapped: number; dispatched_today: number }
export interface ReturnCounts { expected: number; overdue: number; received_this_month: number; damaged_open: number }
export interface WeekRow { profile_name: string; orders: number; value_paise: number }
export interface Dashboard {
  today: string; orders: StageCounts; returns: ReturnCounts; low_stock: number; out_of_stock: number;
  stock_to_push: number; push_failed: number; unmapped_listings: number; open_problems: number;
  open_problem_paise: number; claims_follow_up_due: number; claims_waiting_paise: number; week: WeekRow[];
}
export interface PickItem { product_id: string; sku: string; title: string; qty: number; on_shelf: number }
export interface Picklist {
  id: string; name: string; warehouse_id: string; warehouse_name: string; status: string; created_at: string;
  orders: string[]; orders_left: number; items: PickItem[];
}
export interface ManualLineForm { product_id: string; qty: string; unit_price: string }
export interface ManualOrderForm {
  profile_id: string; order_id: string; order_date: string; payment: string; buyer_name: string; city: string;
  state: string; pincode: string; ship_by: string; shipping: string; notes: string; lines: ManualLineForm[];
}
export interface OrderEditForm { ship_by: string; payment: string; buyer_name: string; notes: string }
export type SyncMode = "full" | "split" | "manual" | "off";
export interface StockRow {
  id: string; product_id: string; sku: string; title: string; is_combo: boolean; active: boolean; good: number; bad: number;
  blocked: number; buffer: number; available: number; low_at: number | null; low: boolean; sync_mode: SyncMode;
}
export interface StockRule { buffer: number; low_at: number | null; sync_mode: SyncMode }
export interface StockRuleForm { buffer: string; low_at: string; sync_mode: string }
export interface StockCountForm { product_id: string; warehouse_id: string; counted: string; date: string; note: string }
export interface MoveRow {
  moved_on: string; kind: string; kind_label: string; warehouse_name: string; condition: "good" | "bad";
  qty: number; balance_good: number; reference: string | null; note: string | null;
}
export interface StockLedger { opening_good: number; moves: MoveRow[]; closing_good: number; closing_bad: number }
export interface PurchaseLineForm { product_id: string; qty: string; unit_cost: string }
export interface PurchaseForm { vendor: string; bill_no: string; bill_date: string; warehouse_id: string; notes: string; lines: PurchaseLineForm[] }
export interface Purchase { id: string; vendor: string; bill_no: string | null; bill_date: string; warehouse_name: string; items: number; units: number; total_paise: number }
export interface PushLine {
  id: string; listing_id: string; profile_id: string; profile_name: string; channel_sku: string; product_id: string; product_sku: string;
  mode: SyncMode; available: number; qty: number; pushed_qty: number | null; pushed_at: string | null;
  push_error: string | null; changed: boolean;
}
export interface ListingSyncForm { max_qty: string; share_pct: string; manual_qty: string }
export interface ReturnRow {
  id: string; profile_id: string; profile_name: string; channel_order_id: string; order_id: string | null;
  order_line_id: string | null; channel_sku: string | null; product_id: string | null; product_sku: string | null;
  title: string | null; kind: "customer" | "undelivered"; status: "expected" | "received" | "lost"; qty: number;
  good_qty: number; bad_qty: number; initiated_on: string; received_on: string | null; reason: string | null;
  warehouse_id: string | null; awb: string | null; action: string | null; notes: string | null; fulfilment: string;
}
export interface ReturnFilter { status?: string | null; profile_id?: string | null; search?: string | null }
export interface ReceiveForm { good: string; bad: string; received_on: string; warehouse_id: string; notes: string }
export interface ManualReturnForm { order_id: string; order_line_id: string; qty: string; kind: string; initiated_on: string; reason: string; awb: string }
export interface Received { missing: number; action: string }
export interface ScanResult { orders: OrderRow[]; returns: ReturnRow[] }

export const dashboard = (): Promise<Dashboard> => invoke("dashboard");
export const orders = (filter: OrderFilter): Promise<OrderRow[]> => invoke("orders", { filter });
export const order = (id: string): Promise<OrderRow> => invoke("order", { id });
export const scan = (text: string): Promise<ScanResult> => invoke("scan", { text });
export const createManualOrder = (form: ManualOrderForm): Promise<OrderRow> => invoke("create_manual_order", { form });
export const editOrder = (id: string, form: OrderEditForm): Promise<OrderRow> => invoke("edit_order", { id, form });
export const createPicklist = (orderIds: string[], warehouseId: string | null): Promise<Picklist> =>
  invoke("create_picklist", { orderIds, warehouseId });
export const picklists = (includeClosed: boolean): Promise<Picklist[]> => invoke("picklists", { includeClosed });
export const picklist = (id: string): Promise<Picklist> => invoke("picklist", { id });
export const cancelPicklist = (id: string): Promise<void> => invoke("cancel_picklist", { id });
export const packOrder = (id: string, scanned: string[]): Promise<OrderRow> => invoke("pack_order", { id, scanned });
export const setShipment = (id: string, courier: string, awb: string): Promise<OrderRow> => invoke("set_shipment", { id, courier, awb });
export const dispatchOrders = (ids: string[]): Promise<number> => invoke("dispatch_orders", { ids });
export const cancelOrder = (id: string, reason: string | null): Promise<void> => invoke("cancel_order", { id, reason });
export const markDelivered = (id: string): Promise<void> => invoke("mark_delivered", { id });

/** Stock rows get `id` = product id so they work in DataTable. */
export const stock = async (warehouseId: string | null): Promise<StockRow[]> =>
  ((await invoke("stock", { warehouseId })) as Omit<StockRow, "id">[]).map((r) => ({ ...r, id: r.product_id }));
export const countStock = (form: StockCountForm): Promise<number> => invoke("count_stock", { form });
export const transferStock = (productId: string, from: string, to: string, qty: string): Promise<void> =>
  invoke("transfer_stock", { productId, from, to, qty });
export const writeOffBad = (productId: string, warehouseId: string, qty: string, note: string): Promise<void> =>
  invoke("write_off_bad", { productId, warehouseId, qty, note });
export const stockLedger = (productId: string, warehouseId: string | null, from: string, to: string): Promise<StockLedger> =>
  invoke("stock_ledger", { productId, warehouseId, from, to });
export const stockRule = (productId: string): Promise<StockRule> => invoke("stock_rule", { productId });
export const setStockRule = (productId: string, form: StockRuleForm): Promise<void> => invoke("set_stock_rule", { productId, form });
export const addPurchase = (form: PurchaseForm): Promise<void> => invoke("add_purchase", { form });
export const purchases = (): Promise<Purchase[]> => invoke("purchases");
export const pushPlan = async (): Promise<PushLine[]> =>
  ((await invoke("push_plan")) as Omit<PushLine, "id">[]).map((r) => ({ ...r, id: r.listing_id }));
export const setListingSync = (listingId: string, form: ListingSyncForm): Promise<void> => invoke("set_listing_sync", { listingId, form });
export const markStockUpdated = (listingIds: string[]): Promise<number> => invoke("mark_stock_updated", { listingIds });

export const returns = (filter: ReturnFilter): Promise<ReturnRow[]> => invoke("returns", { filter });
export const createManualReturn = (form: ManualReturnForm): Promise<ReturnRow> => invoke("create_manual_return", { form });
export const receiveReturn = (id: string, form: ReceiveForm): Promise<Received> => invoke("receive_return", { id, form });
export const markReturnLost = (id: string, notes: string): Promise<void> => invoke("mark_return_lost", { id, notes });
export const reopenReturn = (id: string): Promise<void> => invoke("reopen_return", { id });
export const closeReturn = (id: string): Promise<void> => invoke("close_return", { id });

/** Today as yyyy-mm-dd in local time. */
export function todayIso(): string {
  const d = new Date();
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
}

// ---------------------------------------------------------------- channel sync

export interface SyncReport {
  orders_read: number;
  orders_saved: number;
  orders_skipped: number;
  stock_sent: number;
  stock_failed: number;
  problems: string[];
}

export interface SyncState {
  profile_id: string;
  feed: "orders" | "stock";
  cursor: string | null;
  last_run_at: string | null;
  last_ok: boolean | null;
  last_message: string | null;
}

/** Channels the app can sync automatically. */
export const SYNC_CHANNELS = ["woocommerce"];

export const syncAccount = (profileId: string): Promise<SyncReport> => invoke("sync_account", { profileId });
export const syncStates = (): Promise<SyncState[]> => invoke("sync_states");

// Automatic sync (runs in the backend while the app is unlocked).
export type SyncEvery = "auto" | "min2" | "min5" | "min15" | "min30";
export interface AutoSettings { every: SyncEvery; peak: boolean }
export interface AutoSyncStatus {
  settings: AutoSettings;
  /** Channel accounts synced automatically. */
  accounts: number;
  paused: boolean;
  syncing: boolean;
  last_ok_ago_secs: number | null;
  next_in_secs: number | null;
  problem: string | null;
}
export const autoSyncStatus = (): Promise<AutoSyncStatus> => invoke("auto_sync_status");
export const setAutoSync = (settings: AutoSettings): Promise<AutoSyncStatus> => invoke("set_auto_sync", { settings });
export const pauseAutoSync = (paused: boolean): Promise<AutoSyncStatus> => invoke("pause_auto_sync", { paused });
/** Close button: hide to the tray. False if this desktop has no tray. */
export const hideWindow = (): Promise<boolean> => (inTauri ? invoke("hide_window") : Promise.resolve(false));
export const autostart = (): Promise<boolean> => invoke("autostart");
export const setAutostart = (on: boolean): Promise<boolean> => invoke("set_autostart", { on });

/** "Synced 2 min ago", "Syncing…", "Paused", "Sync problem", or "" when nothing syncs. */
export function syncLabel(s: AutoSyncStatus | null): string {
  if (!s || s.accounts === 0) return "";
  if (s.paused) return "Sync paused";
  if (s.syncing) return "Syncing…";
  if (s.problem) return "Sync problem";
  const t = s.last_ok_ago_secs;
  if (t === null) return "Waiting to sync";
  if (t < 90) return "Synced just now";
  if (t < 3600) return `Synced ${Math.floor(t / 60)} min ago`;
  return `Synced ${Math.floor(t / 3600)} h ago`;
}

// ---------------------------------------------------------------- notices and updates

export interface Notice {
  id: string;
  level: "bad" | "warn" | "info";
  text: string;
  /** Screen that fixes it: "profiles", "channelStock" or "update". */
  go: string;
}

export interface UpdateSettings {
  enabled: boolean;
  latest: string | null;
  checked_at: string | null;
}

export const appVersion = (): Promise<string> => invoke("app_version");
export const notices = (): Promise<Notice[]> => invoke("notices");
export const updateSettings = (): Promise<UpdateSettings> => invoke("update_settings");
export const setUpdateCheck = (on: boolean): Promise<UpdateSettings> => invoke("set_update_check", { on });
export const checkForUpdate = (force: boolean): Promise<UpdateSettings> => invoke("check_for_update", { force });

// ---------- two-step login ----------

export interface TwoFactorStatus {
  enabled: boolean;
  recovery_left: number;
}
export interface TwoFactorSetup {
  /** Key in groups of four, for typing into the phone. */
  secret: string;
  /** QR code as SVG markup (shown as an image). */
  qr_svg: string;
}
export const verifyCode = (code: string): Promise<Status> => invoke("verify_code", { code });
export const twoFactorStatus = (): Promise<TwoFactorStatus> => invoke("two_factor_status");
export const beginTwoFactor = (): Promise<TwoFactorSetup> => invoke("begin_two_factor");
export const confirmTwoFactor = (code: string): Promise<string[]> => invoke("confirm_two_factor", { code });
export const disableTwoFactor = (code: string): Promise<TwoFactorStatus> => invoke("disable_two_factor", { code });

// ---------- in-app update ----------

export interface AvailableUpdate {
  version: string;
  notes: string | null;
}
export interface UpdateProgress {
  done: number;
  total: number | null;
}
/** Newer version this copy can install itself (null for unsigned builds or when up to date). */
export const findUpdate = (): Promise<AvailableUpdate | null> => invoke("find_update");
/** Download, check signature, install, restart. The app locks before installing. */
export const installUpdate = (): Promise<void> => invoke("install_update");
export async function onUpdateProgress(f: (p: UpdateProgress) => void): Promise<() => void> {
  if (!inTauri) return () => {};
  const { listen } = await import("@tauri-apps/api/event");
  return listen<UpdateProgress>("update-progress", (e) => f(e.payload));
}

// ---------- access from anywhere (desktop only) ----------

export interface WebAccessInfo {
  on: boolean;
  state: "starting" | "on" | "failed" | null;
  url: string | null;
  qr_svg: string | null;
  message: string | null;
  browsers: number;
  available: boolean;
}
export const webAccess = (): Promise<WebAccessInfo> => invoke("web_access");
export const setWebAccess = (on: boolean): Promise<WebAccessInfo> => invoke("set_web_access", { on });
