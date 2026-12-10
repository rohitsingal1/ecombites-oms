<script lang="ts">
  // Returns: scan the parcel (order id / AWB / return id), count good and damaged units,
  // and the stock is updated. Missing or damaged units become a possible claim in the money check.
  import { onMount } from "svelte";
  import {
    catalog,
    closeReturn,
    createManualReturn,
    markReturnLost,
    order as getOrder,
    receiveReturn,
    reopenReturn,
    returns,
    scan,
    todayIso,
    type ManualReturnForm,
    type OrderRow,
    type ReceiveForm,
    type ReturnRow,
    type Warehouse,
  } from "../../lib/ipc";
  import { pushKeys } from "../../lib/keys";
  import { formKeys } from "../../lib/formkeys";
  import { isoToDmy } from "../../lib/format";
  import DataTable, { type Column } from "../../lib/DataTable.svelte";
  import Confirm from "../../lib/Confirm.svelte";

  let {
    orderId = null,
    returnId = null,
    onback,
    onorder,
  }: { orderId?: string | null; returnId?: string | null; onback: () => void; onorder: (id: string) => void } = $props();

  type Tab = "expected" | "received" | "lost" | "all";
  type Mode = { kind: "list" } | { kind: "receive"; r: ReturnRow } | { kind: "new"; o: OrderRow } | { kind: "find" };
  const TABS: { t: Tab; label: string }[] = [
    { t: "expected", label: "On the way" },
    { t: "received", label: "Received" },
    { t: "lost", label: "Lost" },
    { t: "all", label: "All" },
  ];

  let tab = $state<Tab>("expected");
  let mode = $state<Mode>({ kind: "list" });
  let rows = $state<ReturnRow[]>([]);
  let warehouses = $state<Warehouse[]>([]);
  let code = $state("");
  let rf = $state<ReceiveForm>({ good: "", bad: "", received_on: todayIso(), warehouse_id: "", notes: "" });
  let nf = $state<ManualReturnForm>({ order_id: "", order_line_id: "", qty: "1", kind: "customer", initiated_on: todayIso(), reason: "", awb: "" });
  let asking = $state<null | { q: string; detail: string; yes: () => void }>(null);
  let note = $state("");
  let error = $state("");
  let form: HTMLFormElement | undefined = $state();
  let codeEl: HTMLInputElement | undefined = $state();

  async function refresh() {
    try {
      rows = await returns({ status: tab === "all" ? null : tab });
    } catch (e) {
      error = String(e);
    }
  }

  onMount(async () => {
    catalog().then((c) => (warehouses = c.warehouses.filter((w) => w.kind === "own"))).catch(() => {});
    await refresh();
    if (orderId) {
      try {
        startNew(await getOrder(orderId));
      } catch (e) {
        error = String(e);
      }
    } else if (returnId) {
      const all = await returns({});
      const r = all.find((x) => x.id === returnId);
      if (r) startReceive(r);
    }
  });

  const cols: Column[] = [
    { key: "order", label: "Order" },
    { key: "item", label: "Item" },
    { key: "kind", label: "Type" },
    { key: "dates", label: "Started / received" },
    { key: "result", label: "Result" },
  ];

  function setTab(t: Tab) {
    tab = t;
    void refresh();
  }

  function startReceive(r: ReturnRow) {
    error = "";
    note = "";
    rf = {
      good: r.status === "received" ? String(r.good_qty) : String(r.qty),
      bad: r.status === "received" ? String(r.bad_qty) : "0",
      received_on: r.received_on ?? todayIso(),
      warehouse_id: r.warehouse_id ?? warehouses[0]?.id ?? "",
      notes: r.notes ?? "",
    };
    mode = { kind: "receive", r };
    queueMicrotask(() => form?.querySelector<HTMLElement>("input")?.focus());
  }

  function startNew(o: OrderRow) {
    error = "";
    nf = { order_id: o.id, order_line_id: o.items[0]?.line_id ?? "", qty: "1", kind: "customer", initiated_on: todayIso(), reason: "", awb: "" };
    mode = { kind: "new", o };
    queueMicrotask(() => form?.querySelector<HTMLElement>("select, input")?.focus());
  }

  // Keys for the forms.
  $effect(() => {
    const m = mode;
    if (m.kind === "list" || asking) return;
    if (m.kind === "find") {
      return pushKeys((e) => {
        if (e.key === "Escape") return (mode = { kind: "list" }), true;
        if (e.key === "Enter") return void findForNew(), true;
        return false;
      });
    }
    return pushKeys(
      formKeys({
        form: () => form,
        save: () => void (m.kind === "receive" ? saveReceive(m.r) : saveNew()),
        back: () => (mode = { kind: "list" }),
      }),
    );
  });

  async function act(f: () => Promise<unknown>, done: string) {
    error = "";
    try {
      await f();
      note = done;
      await refresh();
    } catch (e) {
      error = String(e);
    }
  }

  async function saveReceive(r: ReturnRow) {
    error = "";
    try {
      const got = await receiveReturn(r.id, rf);
      note =
        got.action === "restocked"
          ? "Received. Good units are back in stock."
          : got.missing
            ? `Received, but ${got.missing} unit(s) are missing. Run the money check to claim them.`
            : "Received. Damaged units are kept aside (not for sale). Run the money check to claim them.";
      mode = { kind: "list" };
      await refresh();
    } catch (e) {
      error = String(e);
    }
  }

  async function saveNew() {
    error = "";
    try {
      const r = await createManualReturn(nf);
      note = `Return recorded for order ${r.channel_order_id}. Receive it here when the parcel arrives.`;
      mode = { kind: "list" };
      tab = "expected";
      await refresh();
    } catch (e) {
      error = String(e);
    }
  }

  async function quickScan() {
    error = "";
    note = "";
    const t = code.trim();
    if (!t) return;
    try {
      const r = await scan(t);
      const open = r.returns.filter((x) => x.status === "expected");
      if (open.length) startReceive(open[0]);
      else if (r.returns.length) startReceive(r.returns[0]);
      else if (r.orders.length) {
        note = `No return recorded for order ${r.orders[0].channel_order_id} yet: record it now.`;
        startNew(r.orders[0]);
      } else error = `Nothing matches “${t}”.`;
      code = "";
    } catch (e) {
      error = String(e);
    }
  }

  async function findForNew() {
    const t = code.trim();
    if (!t) return;
    try {
      const r = await scan(t);
      if (r.orders.length) startNew(r.orders[0]);
      else error = `No order matches “${t}”.`;
      code = "";
    } catch (e) {
      error = String(e);
    }
  }

  function keys(e: KeyboardEvent, cur: ReturnRow | undefined): boolean {
    if (e.ctrlKey || e.metaKey || e.altKey) return false;
    const k = e.key.toLowerCase();
    const i = Number(e.key);
    if (i >= 1 && i <= TABS.length) return setTab(TABS[i - 1].t), true;
    if (k === "s") return queueMicrotask(() => codeEl?.focus()), true;
    if (k === "n") return (mode = { kind: "find" }), (code = ""), queueMicrotask(() => codeEl?.focus()), true;
    if (!cur) return false;
    if (k === "l" && cur.status === "expected")
      return (
        (asking = {
          q: `Mark the return for ${cur.channel_order_id} as lost?`,
          detail: "Use this when the courier or channel lost it. The money check will list it to claim.",
          yes: () => ((asking = null), void act(() => markReturnLost(cur.id, ""), "Marked lost.")),
        }),
        true
      );
    if (k === "o" && cur.status === "lost") return void act(() => reopenReturn(cur.id), "Reopened."), true;
    if (k === "c" && cur.status === "received" && cur.action !== "done") return void act(() => closeReturn(cur.id), "Marked as dealt with."), true;
    if (k === "v" && cur.order_id) return onorder(cur.order_id), true;
    return false;
  }

  function codeKeys(e: KeyboardEvent) {
    if (e.key === "Enter" && mode.kind === "list") {
      e.preventDefault();
      e.stopPropagation();
      void quickScan();
    }
  }

  const ACTION: Record<string, [string, string]> = {
    restocked: ["back in stock", "green"],
    damaged: ["damaged — sort out", "red"],
    claim: ["missing units — claim", "red"],
    refund_pending: ["refund pending", "amber"],
    done: ["done", ""],
  };
</script>

<div class="page-head">
  <div>
    <h2>Returns</h2>
    <p>Scan a parcel to receive it.</p>
  </div>
  <div class="page-actions">
    <button class="btn" onclick={() => ((mode = { kind: "find" }), (code = ""))}><kbd>N</kbd> Record a return</button>
  </div>
</div>

{#if mode.kind === "receive"}
  {@const r = mode.r}
  <section class="card">
    <h3>Receive: order {r.channel_order_id}</h3>
    <p class="muted small">
      {r.profile_name} · {r.product_sku ?? r.channel_sku ?? "item"} × {r.qty} · {r.kind === "undelivered" ? "never delivered (RTO)" : "buyer return"}{r.reason ? ` · ${r.reason}` : ""}
      {#if r.fulfilment === "channel"} · <strong>went back to the channel's warehouse</strong> (your stock doesn't change){/if}
    </p>
    <form bind:this={form} onsubmit={(e) => (e.preventDefault(), saveReceive(r))} autocomplete="off" class="form-grid">
      <label>Good (can be sold again) <input bind:value={rf.good} inputmode="numeric" /></label>
      <label>Damaged / wrong item <input bind:value={rf.bad} inputmode="numeric" /></label>
      <label>Received on <input type="date" bind:value={rf.received_on} /></label>
      {#if r.fulfilment === "seller" && warehouses.length > 1}
        <label>
          Warehouse
          <select bind:value={rf.warehouse_id}>{#each warehouses as w (w.id)}<option value={w.id}>{w.name}</option>{/each}</select>
        </label>
      {/if}
      <label>Notes <input bind:value={rf.notes} placeholder="e.g. used, tag missing" /></label>
    </form>
    <p class="hint"><kbd>Enter</kbd> Next / Save · <kbd>Esc</kbd> Cancel</p>
  </section>
{:else if mode.kind === "new"}
  {@const o = mode.o}
  <section class="card">
    <h3>Record a return: order {o.channel_order_id}</h3>
    <form bind:this={form} onsubmit={(e) => (e.preventDefault(), saveNew())} autocomplete="off" class="form-grid">
      <label>
        Item
        <select bind:value={nf.order_line_id}>
          {#each o.items as it (it.line_id)}<option value={it.line_id}>{it.product_sku ?? it.channel_sku} (ordered {it.qty})</option>{/each}
        </select>
      </label>
      <label>Quantity <input bind:value={nf.qty} inputmode="numeric" /></label>
      <label>
        Type
        <select bind:value={nf.kind}>
          <option value="customer">Buyer returned it</option><option value="undelivered">Never delivered (RTO)</option>
        </select>
      </label>
      <label>Return started on <input type="date" bind:value={nf.initiated_on} /></label>
      <label>Reason <input bind:value={nf.reason} placeholder="e.g. size, damaged in transit" /></label>
      <label>Return AWB <input bind:value={nf.awb} spellcheck="false" /></label>
    </form>
    <p class="hint"><kbd>Enter</kbd> Next / Save · <kbd>Esc</kbd> Cancel</p>
  </section>
{:else}
  <div class="toolbar">
    <input bind:this={codeEl} bind:value={code} onkeydown={codeKeys} placeholder={mode.kind === "find" ? "Which order? Scan or type order id / AWB, then Enter" : "Scan a returned parcel: order id, AWB or return id — Enter"} spellcheck="false" autocomplete="off" />
  </div>
  {#if mode.kind === "list"}
    <div class="tabs" role="tablist">
      {#each TABS as t, i (t.t)}
        <button class:on={tab === t.t} role="tab" aria-selected={tab === t.t} onclick={() => setTab(t.t)}><kbd>{i + 1}</kbd>{t.label}</button>
      {/each}
    </div>
    {#key tab}
      <DataTable
        {rows}
        columns={cols}
        label="Returns"
        text={(r) => `${r.channel_order_id} ${r.awb ?? ""} ${r.product_sku ?? ""} ${r.channel_sku ?? ""}`}
        onchoose={startReceive}
        onkey={keys}
        onescape={onback}
        empty={tab === "expected" ? "No returns on the way." : "Nothing here."}
      >
        {#snippet cell(r: ReturnRow, c: Column)}
          {#if c.key === "order"}<strong>{r.channel_order_id}</strong><div class="dim">{r.profile_name}{r.awb ? ` · AWB ${r.awb}` : ""}</div>
          {:else if c.key === "item"}{r.qty} × {r.product_sku ?? r.channel_sku ?? "?"}<div class="dim">{r.title ?? ""}</div>
          {:else if c.key === "kind"}{r.kind === "undelivered" ? "Not delivered (RTO)" : "Buyer return"}{#if r.reason}<div class="dim">{r.reason}</div>{/if}
          {:else if c.key === "dates"}{isoToDmy(r.initiated_on)}<div class="dim">{r.received_on ? `received ${isoToDmy(r.received_on)}` : r.status === "lost" ? "lost" : "on the way"}</div>
          {:else if c.key === "result"}
            {#if r.status === "received"}
              <span class="num">{r.good_qty} good · {r.bad_qty} damaged</span>
              {#if r.action && ACTION[r.action]}<div><span class="badge {ACTION[r.action][1]}">{ACTION[r.action][0]}</span></div>{/if}
            {:else if r.status === "lost"}<span class="badge red">lost — claim</span>
            {:else}<span class="badge blue">expected</span>{/if}
          {/if}
        {/snippet}
      </DataTable>
    {/key}
  {:else}
    <p class="muted">Scan or type the order whose item is coming back. <kbd>Esc</kbd> to cancel.</p>
  {/if}
{/if}

{#if asking}<Confirm question={asking.q} detail={asking.detail} onyes={asking.yes} onno={() => (asking = null)} />{/if}
{#if note}<p class="ok" aria-live="polite">{note}</p>{/if}
{#if error}<p class="error" role="alert">{error}</p>{/if}

{#if mode.kind === "list"}
  <p class="hint">
    <span><kbd>S</kbd> Scan a parcel</span><span><kbd>Enter</kbd> Receive / correct</span><span><kbd>N</kbd> Record a return</span>
    <span><kbd>L</kbd> Lost</span><span><kbd>O</kbd> Reopen</span><span><kbd>C</kbd> Dealt with</span><span><kbd>V</kbd> View order</span>
    <span><kbd>1</kbd>–<kbd>4</kbd> Tabs</span><span><kbd>Esc</kbd> Back</span>
  </p>
{/if}

<style>
  .toolbar { margin-bottom: 0.4rem; }
  .toolbar input { max-width: 32rem; }
  .tabs kbd { font-size: 0.7rem; opacity: 0.7; }
</style>
