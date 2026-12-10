<script lang="ts">
  // Stock per product: on the shelf, blocked by open orders, kept back (buffer), available to
  // sell, damaged. Count stock (C), set rules (R), see the movement ledger (L), transfer (T),
  // write off damaged units (X).
  import { onMount } from "svelte";
  import {
    catalog,
    countStock,
    setStockRule,
    stock,
    stockLedger,
    stockRule,
    todayIso,
    transferStock,
    writeOffBad,
    type StockLedger,
    type StockRow,
    type Warehouse,
  } from "../../lib/ipc";
  import { pushKeys } from "../../lib/keys";
  import { formKeys } from "../../lib/formkeys";
  import { isoToDmy } from "../../lib/format";
  import DataTable, { type Column } from "../../lib/DataTable.svelte";

  let { onback }: { onback: () => void } = $props();

  type Mode = "list" | "count" | "rule" | "ledger" | "transfer" | "writeoff";
  let mode = $state<Mode>("list");
  let rows = $state<StockRow[]>([]);
  let warehouses = $state<Warehouse[]>([]);
  let wh = $state<string>(""); // "" = all
  let show = $state<"all" | "low" | "out">("all");
  let cur = $state<StockRow | undefined>();
  let target = $state<StockRow | null>(null);
  let f = $state({ a: "", b: "", c: "", d: "", e: "" });
  let ledger = $state<StockLedger | null>(null);
  let note = $state("");
  let error = $state("");
  let form: HTMLFormElement | undefined = $state();

  async function refresh() {
    try {
      rows = (await stock(wh || null)).filter((r) => r.active);
    } catch (e) {
      error = String(e);
    }
  }
  onMount(() => {
    catalog()
      .then((c) => (warehouses = c.warehouses.filter((w) => w.kind === "own")))
      .catch(() => {});
    void refresh();
  });

  const visible = $derived(rows.filter((r) => (show === "low" ? r.low : show === "out" ? r.available === 0 && !r.is_combo : true)));
  const totals = $derived({
    good: rows.filter((r) => !r.is_combo).reduce((s, r) => s + r.good, 0),
    blocked: rows.reduce((s, r) => s + r.blocked, 0),
    bad: rows.reduce((s, r) => s + r.bad, 0),
    low: rows.filter((r) => r.low).length,
    out: rows.filter((r) => r.available === 0 && !r.is_combo).length,
  });

  const cols: Column[] = [
    { key: "sku", label: "Product" },
    { key: "good", label: "On shelf", align: "right" },
    { key: "blocked", label: "In open orders", align: "right" },
    { key: "buffer", label: "Kept back", align: "right" },
    { key: "available", label: "Available", align: "right" },
    { key: "bad", label: "Damaged", align: "right" },
    { key: "sync", label: "Channels get" },
  ];
  const SYNC: Record<string, string> = { full: "all available", split: "split by share", manual: "fixed numbers", off: "not synced" };

  function startMode(m: Mode, r: StockRow | undefined) {
    if (!r) return;
    error = "";
    note = "";
    target = r;
    const first = wh || warehouses[0]?.id || "";
    if (m === "count") f = { a: String(r.good), b: first, c: todayIso(), d: "", e: "" };
    if (m === "transfer") f = { a: "", b: first, c: warehouses.find((w) => w.id !== first)?.id ?? "", d: "", e: "" };
    if (m === "writeoff") f = { a: String(r.bad), b: first, c: "", d: "", e: "" };
    if (m === "ledger") {
      const d = new Date();
      const from = `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-01`;
      f = { a: from, b: todayIso(), c: "", d: "", e: "" };
      void loadLedger();
    }
    if (m === "rule") {
      stockRule(r.product_id)
        .then((x) => (f = { a: String(x.buffer || ""), b: x.low_at === null ? "" : String(x.low_at), c: x.sync_mode, d: "", e: "" }))
        .catch((e) => (error = String(e)));
    }
    mode = m;
    queueMicrotask(() => form?.querySelector<HTMLElement>("input, select")?.focus());
  }

  async function loadLedger() {
    if (!target) return;
    try {
      ledger = await stockLedger(target.product_id, wh || null, f.a, f.b);
      error = "";
    } catch (e) {
      error = String(e);
    }
  }

  $effect(() => {
    const m = mode;
    if (m === "list") return;
    return pushKeys(formKeys({ form: () => form, save: () => void save(m), back: () => (mode = "list") }));
  });

  async function save(m: Mode) {
    if (!target) return;
    error = "";
    try {
      if (m === "count") {
        const diff = await countStock({ product_id: target.product_id, warehouse_id: f.b, counted: f.a, date: f.c, note: f.d });
        note = diff === 0 ? "Count matches. Nothing changed." : `Stock ${diff > 0 ? "increased" : "reduced"} by ${Math.abs(diff)}.`;
      } else if (m === "rule") {
        await setStockRule(target.product_id, { buffer: f.a, low_at: f.b, sync_mode: f.c });
        note = "Saved.";
      } else if (m === "transfer") {
        await transferStock(target.product_id, f.b, f.c, f.a);
        note = "Moved.";
      } else if (m === "writeoff") {
        await writeOffBad(target.product_id, f.b, f.a, f.d);
        note = "Written off.";
      } else if (m === "ledger") {
        return void loadLedger();
      }
      mode = "list";
      await refresh();
    } catch (e) {
      error = String(e);
    }
  }

  function keys(e: KeyboardEvent, r: StockRow | undefined): boolean {
    if (e.ctrlKey || e.metaKey || e.altKey) return false;
    const k = e.key.toLowerCase();
    if (k === "w") {
      const ids = ["", ...warehouses.map((w) => w.id)];
      wh = ids[(ids.indexOf(wh) + 1) % ids.length];
      void refresh();
      return true;
    }
    if (k === "1") return (show = "all"), true;
    if (k === "2") return (show = "low"), true;
    if (k === "3") return (show = "out"), true;
    if (!r) return false;
    if (r.is_combo && ["c", "t", "x"].includes(k)) {
      error = "A combo's stock comes from its parts: count or move the parts.";
      return true;
    }
    if (k === "c") return startMode("count", r), true;
    if (k === "r") return startMode("rule", r), true;
    if (k === "l") return startMode("ledger", r), true;
    if (k === "t" && warehouses.length > 1) return startMode("transfer", r), true;
    if (k === "x" && r.bad > 0) return startMode("writeoff", r), true;
    return false;
  }

  const whName = $derived(warehouses.find((w) => w.id === wh)?.name ?? "All your warehouses");
</script>

<div class="page-head">
  <div>
    <h2>Inventory</h2>
    <p>Available = on shelf − in open orders − kept back.</p>
  </div>
</div>

{#if warehouses.length === 0}
  <p class="warn">Add your warehouse first (Products & listings → Warehouses), then count your stock here.</p>
{/if}

{#if mode === "list"}
  <div class="stats">
    <div class="stat"><span class="label">Units on shelves</span><span class="value">{totals.good}</span><span class="sub">{whName}</span></div>
    <div class="stat"><span class="label">In open orders</span><span class="value">{totals.blocked}</span><span class="sub">not yet dispatched</span></div>
    <div class="stat {totals.low ? 'attention' : ''}"><span class="label">Low stock</span><span class="value">{totals.low}</span><span class="sub">at or below your warning level</span></div>
    <div class="stat {totals.out ? 'alert' : ''}"><span class="label">Out of stock</span><span class="value">{totals.out}</span><span class="sub">nothing available to sell</span></div>
    <div class="stat"><span class="label">Damaged units</span><span class="value">{totals.bad}</span><span class="sub">kept aside, not for sale</span></div>
  </div>

  <div class="tabs">
    <button class:on={show === "all"} onclick={() => (show = "all")}><kbd>1</kbd>All</button>
    <button class:on={show === "low"} onclick={() => (show = "low")}><kbd>2</kbd>Low</button>
    <button class:on={show === "out"} onclick={() => (show = "out")}><kbd>3</kbd>Out of stock</button>
    <span class="wh"><kbd>W</kbd> {whName}</span>
  </div>

  {#key show + wh}
    <DataTable
      rows={visible}
      columns={cols}
      label="Stock"
      bind:current={cur}
      text={(r) => `${r.sku} ${r.title}`}
      onchoose={(r) => startMode("count", r)}
      onkey={keys}
      onescape={onback}
      empty="No products yet. Add them in Products & listings."
    >
      {#snippet cell(r: StockRow, c: Column)}
        {#if c.key === "sku"}
          <strong>{r.sku}</strong>{#if r.is_combo}<span class="badge blue">combo</span>{/if}
          <div class="dim">{r.title}</div>
        {:else if c.key === "good"}{r.good}
        {:else if c.key === "blocked"}{r.blocked || ""}
        {:else if c.key === "buffer"}{r.buffer || ""}
        {:else if c.key === "available"}
          <strong class:low={r.low} class:out={r.available === 0}>{r.available}</strong>
          {#if r.low_at !== null}<div class="dim">warn at {r.low_at}</div>{/if}
        {:else if c.key === "bad"}{r.bad || ""}
        {:else if c.key === "sync"}<span class="dim">{SYNC[r.sync_mode]}</span>
        {/if}
      {/snippet}
    </DataTable>
  {/key}
{:else if target}
  <section class="card">
    <h3>
      {mode === "count" ? "Count stock" : mode === "rule" ? "Stock rules" : mode === "ledger" ? "Stock ledger" : mode === "transfer" ? "Move stock" : "Write off damaged units"}:
      {target.sku}
    </h3>
    <form bind:this={form} onsubmit={(e) => (e.preventDefault(), save(mode))} autocomplete="off" class="form-grid">
      {#if mode === "count"}
        <label>Good units you counted <input bind:value={f.a} inputmode="numeric" /></label>
        <label>Warehouse <select bind:value={f.b}>{#each warehouses as w (w.id)}<option value={w.id}>{w.name}</option>{/each}</select></label>
        <label>Date <input type="date" bind:value={f.c} /></label>
        <label>Note <input bind:value={f.d} placeholder="e.g. monthly count" /></label>
      {:else if mode === "rule"}
        <label>Keep back (never offered to channels) <input bind:value={f.a} inputmode="numeric" placeholder="0" /></label>
        <label>Warn when available falls to <input bind:value={f.b} inputmode="numeric" placeholder="no warning" /></label>
        <label>
          Channels get
          <select bind:value={f.c}>
            <option value="full">All available stock on every listing</option>
            <option value="split">Available stock split by each listing's share</option>
            <option value="manual">A fixed number per listing</option>
            <option value="off">Don't change quantities on channels</option>
          </select>
        </label>
      {:else if mode === "transfer"}
        <label>Units to move <input bind:value={f.a} inputmode="numeric" /></label>
        <label>From <select bind:value={f.b}>{#each warehouses as w (w.id)}<option value={w.id}>{w.name}</option>{/each}</select></label>
        <label>To <select bind:value={f.c}>{#each warehouses as w (w.id)}<option value={w.id}>{w.name}</option>{/each}</select></label>
      {:else if mode === "writeoff"}
        <label>Damaged units to write off <input bind:value={f.a} inputmode="numeric" /></label>
        <label>Warehouse <select bind:value={f.b}>{#each warehouses as w (w.id)}<option value={w.id}>{w.name}</option>{/each}</select></label>
        <label>Reason <input bind:value={f.d} placeholder="e.g. thrown away, sent back to supplier" /></label>
      {:else if mode === "ledger"}
        <label>From <input type="date" bind:value={f.a} onchange={loadLedger} /></label>
        <label>To <input type="date" bind:value={f.b} onchange={loadLedger} /></label>
      {/if}
    </form>
    {#if mode === "rule"}
      <p class="muted small">Share percentages and fixed numbers are set per listing in Channel stock (<kbd>Alt+Y</kbd>).</p>
    {/if}
    {#if mode === "ledger" && ledger}
      <div class="table-wrap">
        <table class="data">
          <thead><tr><th>Date</th><th>What</th><th>Warehouse</th><th>Reference</th><th class="r">Change</th><th class="r">Good after</th></tr></thead>
          <tbody>
            <tr class="muted"><td>{isoToDmy(f.a)}</td><td colspan="4">Opening</td><td class="r">{ledger.opening_good}</td></tr>
            {#each ledger.moves as m, i (i)}
              <tr>
                <td>{isoToDmy(m.moved_on)}</td>
                <td>{m.kind_label}{#if m.condition === "bad"} <span class="badge red">damaged</span>{/if}</td>
                <td>{m.warehouse_name}</td>
                <td class="dim">{[m.reference, m.note].filter(Boolean).join(" · ")}</td>
                <td class="r" class:neg={m.qty < 0}>{m.qty > 0 ? `+${m.qty}` : m.qty}</td>
                <td class="r">{m.condition === "good" ? m.balance_good : ""}</td>
              </tr>
            {/each}
            <tr class="strong"><td>{isoToDmy(f.b)}</td><td colspan="4">Closing{ledger.closing_bad ? ` (plus ${ledger.closing_bad} damaged)` : ""}</td><td class="r">{ledger.closing_good}</td></tr>
          </tbody>
        </table>
      </div>
    {/if}
    <p class="hint">{#if mode !== "ledger"}<kbd>Enter</kbd> Next / Save ·{/if} <kbd>Esc</kbd> Back</p>
  </section>
{/if}

{#if note}<p class="ok" aria-live="polite">{note}</p>{/if}
{#if error}<p class="error" role="alert">{error}</p>{/if}

{#if mode === "list"}
  <p class="hint">
    <span><kbd>Enter</kbd>/<kbd>C</kbd> Count stock</span><span><kbd>R</kbd> Rules</span><span><kbd>L</kbd> Ledger</span>
    {#if warehouses.length > 1}<span><kbd>T</kbd> Move</span>{/if}
    <span><kbd>X</kbd> Write off damaged</span><span><kbd>W</kbd> Warehouse</span><span><kbd>/</kbd> Filter</span><span><kbd>Esc</kbd> Back</span>
  </p>
{/if}

<style>
  .low { color: var(--warn-c); }
  .out { color: var(--bad); }
  .neg { color: var(--bad); }
  .wh { margin-left: auto; color: var(--muted); font-size: 0.85rem; align-self: center; padding: 0 0.4rem; }
  .stats .stat { cursor: default; }
  tr.strong td { font-weight: 700; }
  table.data tbody tr { cursor: default; }
  .card { max-width: 62rem; }
</style>
