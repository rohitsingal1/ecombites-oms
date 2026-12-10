<script lang="ts">
  // All orders, by stage of your own work on them. Select several with Space, then put them
  // on a picklist (P) or dispatch them (D). Channel-shipped orders appear under "All".
  import { onMount } from "svelte";
  import {
    createPicklist,
    dispatchOrders,
    listProfiles,
    orders,
    todayIso,
    type OrderRow,
    type Profile,
    type Stage,
  } from "../../lib/ipc";
  import { isoToDmy, rupees } from "../../lib/format";
  import DataTable, { type Column } from "../../lib/DataTable.svelte";
  import Confirm from "../../lib/Confirm.svelte";
  import StageBadge from "./StageBadge.svelte";

  type Tab = Stage | "late" | "all";
  let {
    stage = null,
    onopen,
    onnew,
    onpack,
    onback,
  }: { stage?: Stage | "late" | null; onopen: (id: string) => void; onnew: () => void; onpack: () => void; onback: () => void } = $props();

  const TABS: { t: Tab; label: string }[] = [
    { t: "new", label: "New" },
    { t: "picking", label: "On picklist" },
    { t: "packed", label: "Packed" },
    { t: "ready", label: "Ready to ship" },
    { t: "dispatched", label: "Dispatched" },
    { t: "late", label: "Late / due today" },
    { t: "all", label: "All" },
  ];

  let tab = $state<Tab>("new");
  let rows = $state<OrderRow[]>([]);
  let accounts = $state<Profile[]>([]);
  let account = $state<string>("");
  let search = $state("");
  let selected = $state<string[]>([]);
  let loading = $state(false);
  let note = $state("");
  let error = $state("");
  let asking = $state<null | { q: string; detail: string; yes: () => void }>(null);
  let searchEl: HTMLInputElement | undefined = $state();

  async function refresh() {
    loading = true;
    error = "";
    try {
      const today = todayIso();
      const filter =
        tab === "all"
          ? { search: search || null, profile_id: account || null }
          : tab === "late"
            ? { ship_by_until: today, search: search || null, profile_id: account || null }
            : { stage: tab, search: search || null, profile_id: account || null };
      let r = await orders(filter);
      if (tab === "late") r = r.filter((o) => ["new", "picking", "packed", "ready"].includes(o.stage));
      rows = r;
      selected = selected.filter((id) => rows.some((o) => o.id === id));
    } catch (e) {
      error = String(e);
    } finally {
      loading = false;
    }
  }

  onMount(() => {
    if (stage) tab = stage;
    listProfiles().then((p) => (accounts = p)).catch(() => {});
    void refresh();
  });

  function setTab(t: Tab) {
    tab = t;
    selected = [];
    note = "";
    void refresh();
  }

  const cols: Column[] = [
    { key: "order", label: "Order" },
    { key: "account", label: "Channel" },
    { key: "items", label: "Items" },
    { key: "ship", label: "Ship by" },
    { key: "stage", label: "Stage" },
    { key: "total", label: "Value", align: "right" },
  ];

  const today = todayIso();
  const targets = (cur: OrderRow | undefined) => (selected.length ? [...selected] : cur ? [cur.id] : []);

  async function picklist(ids: string[]) {
    if (!ids.length) return;
    error = "";
    try {
      const p = await createPicklist(ids, null);
      note = `${p.name}: ${ids.length} order(s), ${p.items.reduce((s, i) => s + i.qty, 0)} unit(s) to pick. Open Picklists (Alt+P) to print it.`;
      selected = [];
      await refresh();
    } catch (e) {
      error = String(e);
    }
  }

  function dispatch(ids: string[]) {
    if (!ids.length) return;
    asking = {
      q: `Dispatch ${ids.length} order(s) now?`,
      detail: "They leave your shelf: stock goes down and the orders move to Dispatched.",
      yes: async () => {
        asking = null;
        try {
          const n = await dispatchOrders(ids);
          note = `${n} order(s) dispatched.`;
          selected = [];
          await refresh();
        } catch (e) {
          error = String(e);
        }
      },
    };
  }

  function keys(e: KeyboardEvent, cur: OrderRow | undefined): boolean {
    if (e.ctrlKey || e.metaKey || e.altKey) return false;
    const k = e.key.toLowerCase();
    const i = Number(e.key);
    if (i >= 1 && i <= TABS.length) return setTab(TABS[i - 1].t), true;
    if (k === "n") return onnew(), true;
    if (k === "k") return onpack(), true;
    if (k === "s") return queueMicrotask(() => searchEl?.focus()), true;
    if (k === "c") {
      const ids = accounts.map((a) => a.id);
      const at = ids.indexOf(account);
      account = at + 1 < ids.length ? ids[at + 1] : at === ids.length - 1 ? "" : ids[0] ?? "";
      void refresh();
      return true;
    }
    if (k === "p" && (tab === "new" || tab === "late")) return void picklist(targets(cur)), true;
    if (k === "d") return dispatch(targets(cur)), true;
    return false;
  }

  function searchKeys(e: KeyboardEvent) {
    if (e.key === "Enter") {
      e.preventDefault();
      e.stopPropagation();
      searchEl?.blur();
      void refresh();
    }
  }

  const accountName = $derived(accounts.find((a) => a.id === account)?.name ?? "All channels");
  const selTotal = $derived(rows.filter((r) => selected.includes(r.id)).reduce((s, r) => s + r.total_paise, 0));
</script>

<div class="page-head">
  <div>
    <h2>Orders</h2>
    <p>Picklist → pack → AWB → dispatch.</p>
  </div>
  <div class="page-actions">
    <button class="btn" onclick={onpack}><kbd>K</kbd> Pack & ship</button>
    <button class="btn primary" onclick={onnew}><kbd>N</kbd> New order</button>
  </div>
</div>

<div class="tabs" role="tablist">
  {#each TABS as t, i (t.t)}
    <button class:on={tab === t.t} role="tab" aria-selected={tab === t.t} onclick={() => setTab(t.t)}><kbd>{i + 1}</kbd>{t.label}</button>
  {/each}
</div>

<div class="toolbar">
  <input
    class="search"
    bind:this={searchEl}
    bind:value={search}
    onkeydown={searchKeys}
    placeholder="Search order id, AWB, invoice, buyer or SKU — Enter"
    spellcheck="false"
  />
  <span class="badge blue">{accountName}</span>
  {#if loading}<span class="muted small">Loading…</span>{/if}
  {#if selected.length}<span class="badge green">{selected.length} selected · {rupees(selTotal)}</span>{/if}
</div>

{#key tab}
  <DataTable
    {rows}
    columns={cols}
    label="Orders"
    selectable={tab !== "all" && tab !== "dispatched"}
    bind:selected
    text={(o) => `${o.channel_order_id} ${o.awb ?? ""} ${o.buyer_name ?? ""} ${o.items.map((i) => `${i.channel_sku} ${i.product_sku ?? ""}`).join(" ")}`}
    onchoose={(o) => onopen(o.id)}
    onkey={keys}
    onescape={onback}
    empty={tab === "new" ? "No new orders. New orders arrive from your channels, or press N to type one in." : "No orders here."}
  >
    {#snippet cell(o: OrderRow, c: Column)}
      {#if c.key === "order"}
        <strong>{o.channel_order_id}</strong>
        <div class="dim">{isoToDmy(o.order_date)}{o.buyer_name ? ` · ${o.buyer_name}` : ""}{o.ship_to_city ? ` · ${o.ship_to_city}` : ""}</div>
      {:else if c.key === "account"}
        {o.profile_name}
        <div class="dim">
          {o.fulfilment === "channel" ? "shipped by channel" : o.payment === "cod" ? "cash on delivery" : o.payment === "prepaid" ? "prepaid" : ""}
        </div>
      {:else if c.key === "items"}
        {#each o.items.slice(0, 2) as it (it.line_id)}
          <div>{it.qty} × {it.product_sku ?? it.channel_sku}{#if !it.product_id}<span class="badge red">not linked</span>{/if}</div>
        {/each}
        {#if o.items.length > 2}<div class="dim">+{o.items.length - 2} more</div>{/if}
      {:else if c.key === "ship"}
        {#if o.ship_by}
          <span class:late={o.ship_by < today && ["new", "picking", "packed", "ready"].includes(o.stage)}>{isoToDmy(o.ship_by)}</span>
        {:else}<span class="dim">—</span>{/if}
        {#if o.awb}<div class="dim">{o.courier ?? ""} {o.awb}</div>{/if}
      {:else if c.key === "stage"}
        <StageBadge stage={o.stage} />
      {:else if c.key === "total"}
        {rupees(o.total_paise)}
      {/if}
    {/snippet}
  </DataTable>
{/key}

{#if asking}<Confirm question={asking.q} detail={asking.detail} onyes={asking.yes} onno={() => (asking = null)} />{/if}
{#if note}<p class="ok" aria-live="polite">{note}</p>{/if}
{#if error}<p class="error" role="alert">{error}</p>{/if}

<p class="hint">
  <span><kbd>Enter</kbd> Open</span>
  {#if tab !== "all" && tab !== "dispatched"}<span><kbd>Space</kbd> Select · <kbd>A</kbd> All</span>{/if}
  {#if tab === "new" || tab === "late"}<span><kbd>P</kbd> Put on a picklist</span>{/if}
  <span><kbd>D</kbd> Dispatch</span>
  <span><kbd>S</kbd> Search · <kbd>/</kbd> Filter</span>
  <span><kbd>C</kbd> Channel</span>
  <span><kbd>1</kbd>–<kbd>7</kbd> Tabs</span>
  <span><kbd>Esc</kbd> Back</span>
</p>

<style>
  .toolbar { display: flex; gap: 0.6rem; align-items: center; margin-bottom: 0.7rem; flex-wrap: wrap; }
  .search { max-width: 26rem; }
  .late { color: var(--bad); font-weight: 600; }
  .tabs kbd { font-size: 0.7rem; opacity: 0.7; }
</style>
