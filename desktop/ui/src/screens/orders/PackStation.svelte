<script lang="ts">
  // Packing table: scan (or type) an order id / AWB → scan each item into the box → it is
  // packed → add the AWB if it has none → next order. Ready orders can be dispatched in a batch.
  import { onMount } from "svelte";
  import { dispatchOrders, orders, packOrder, scan, setShipment, type OrderRow } from "../../lib/ipc";
  import { pushKeys } from "../../lib/keys";
  import { rupees } from "../../lib/format";
  import Confirm from "../../lib/Confirm.svelte";
  import ScanPack from "./ScanPack.svelte";
  import StageBadge from "./StageBadge.svelte";

  let { onback, onopen }: { onback: () => void; onopen: (id: string) => void } = $props();

  type Step = "find" | "pack" | "awb";
  let step = $state<Step>("find");
  let code = $state("");
  let o = $state<OrderRow | null>(null);
  let courier = $state("");
  let awb = $state("");
  let ready = $state<OrderRow[]>([]);
  let packedToday = $state(0);
  let asking = $state(false);
  let note = $state("");
  let error = $state("");
  let findEl: HTMLInputElement | undefined = $state();
  let awbEl: HTMLInputElement | undefined = $state();

  async function loadReady() {
    try {
      const [a, b] = await Promise.all([orders({ stage: "ready" }), orders({ stage: "packed" })]);
      ready = [...a, ...b];
    } catch (e) {
      error = String(e);
    }
  }

  onMount(() => {
    void loadReady();
    findEl?.focus();
    return pushKeys((e) => {
      if (asking) return false;
      if (step === "find") {
        if (e.key === "Escape") return onback(), true;
        if (e.key === "Enter") return void find(), true;
        if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "d") return askDispatch(), true;
        return false;
      }
      if (step === "awb") {
        if (e.key === "Escape") return next(), true;
        if (e.key === "Enter") {
          if (document.activeElement !== awbEl) return awbEl?.focus(), true;
          return void saveAwb(), true;
        }
      }
      return false;
    });
  });

  function next() {
    step = "find";
    o = null;
    code = "";
    queueMicrotask(() => findEl?.focus());
  }

  async function find() {
    error = "";
    note = "";
    const t = code.trim();
    if (!t) return;
    try {
      const r = await scan(t);
      const mine = r.orders.filter((x) => x.fulfilment === "seller");
      if (mine.length === 0) {
        error = r.orders.length ? "That order is shipped by the channel, not by you." : `No order matches “${t}”.`;
        code = "";
        return;
      }
      const hit = mine[0];
      o = hit;
      if (hit.stage === "new" || hit.stage === "picking") step = "pack";
      else if (hit.stage === "packed") startAwb();
      else {
        note = `Order ${hit.channel_order_id} is already ${hit.stage === "ready" ? "ready to ship" : hit.stage}.`;
        code = "";
      }
    } catch (e) {
      error = String(e);
    }
  }

  async function packed(scanned: string[]) {
    if (!o) return;
    error = "";
    try {
      o = await packOrder(o.id, scanned);
      packedToday++;
      if (o.awb) {
        note = `Order ${o.channel_order_id} packed and ready to ship (AWB ${o.awb}).`;
        await loadReady();
        next();
      } else startAwb();
    } catch (e) {
      error = String(e);
    }
  }

  function startAwb() {
    step = "awb";
    courier = o?.courier ?? courier;
    awb = "";
    queueMicrotask(() => awbEl?.focus());
  }

  async function saveAwb() {
    if (!o) return;
    error = "";
    if (!awb.trim()) return next(); // leave it packed; AWB later
    try {
      o = await setShipment(o.id, courier, awb);
      note = `Order ${o.channel_order_id} is ready to ship.`;
      await loadReady();
      next();
    } catch (e) {
      error = String(e);
    }
  }

  function askDispatch() {
    if (ready.length) asking = true;
  }

  async function dispatchAll() {
    asking = false;
    try {
      const n = await dispatchOrders(ready.map((r) => r.id));
      note = `${n} order(s) handed to the courier. Stock updated.`;
      await loadReady();
    } catch (e) {
      error = String(e);
    }
  }
</script>

<div class="page-head">
  <div>
    <h2>Pack & ship</h2>
    <p>Scan the order, then each item. Scanners work.</p>
  </div>
  <div class="page-actions">
    <span class="badge green">{packedToday} packed this session</span>
  </div>
</div>

<div class="cols">
  <div>
    {#if step === "find"}
      <section class="card">
        <h3>1. Which order?</h3>
        <input class="big" bind:this={findEl} bind:value={code} placeholder="Scan or type order id / AWB / invoice, then Enter" spellcheck="false" autocomplete="off" />
      </section>
    {:else if o}
      <section class="card">
        <h3>Order {o.channel_order_id} <StageBadge stage={o.stage} /></h3>
        <p class="muted small">{o.profile_name} · {o.items.reduce((s, i) => s + i.qty, 0)} unit(s) · {rupees(o.total_paise)}{o.payment === "cod" ? " · cash on delivery" : ""}</p>
        <button class="link" onclick={() => o && onopen(o.id)}>Open the full order</button>
      </section>
      {#if step === "pack"}
        <ScanPack {o} onpacked={packed} onback={next} />
      {:else if step === "awb"}
        <section class="card">
          <h3>2. Courier and AWB</h3>
          <div class="form-grid">
            <label>Courier <input bind:value={courier} placeholder="e.g. Delhivery" /></label>
            <label>AWB / tracking number <input bind:this={awbEl} bind:value={awb} spellcheck="false" placeholder="scan the label" /></label>
          </div>
          <p class="hint"><kbd>Enter</kbd> Save (empty = add later) · <kbd>Esc</kbd> Skip</p>
        </section>
      {/if}
    {/if}
    {#if note}<p class="ok" aria-live="polite">{note}</p>{/if}
    {#if error}<p class="error" role="alert">{error}</p>{/if}
  </div>

  <section class="card">
    <h3>Ready to hand over ({ready.length})</h3>
    {#if ready.length === 0}
      <p class="muted">Packed orders appear here until you dispatch them.</p>
    {:else}
      <ul class="ready">
        {#each ready.slice(0, 12) as r (r.id)}
          <li><span>{r.channel_order_id}</span><span class="muted">{r.awb ? `${r.courier ?? ""} ${r.awb}` : "no AWB yet"}</span></li>
        {/each}
      </ul>
      {#if ready.length > 12}<p class="muted small">…and {ready.length - 12} more.</p>{/if}
      <button class="btn primary" onclick={askDispatch}><kbd>Ctrl+D</kbd> Dispatch all {ready.length}</button>
    {/if}
  </section>
</div>

{#if asking}
  <Confirm
    question="Hand all {ready.length} order(s) to the courier now?"
    detail="They move to Dispatched and their items leave your stock."
    onyes={dispatchAll}
    onno={() => (asking = false)}
  />
{/if}

<p class="hint"><span><kbd>Enter</kbd> Find order</span><span><kbd>Ctrl+D</kbd> Dispatch all ready</span><span><kbd>Esc</kbd> Back</span></p>

<style>
  .cols { display: grid; grid-template-columns: minmax(24rem, 3fr) minmax(18rem, 2fr); gap: 1rem; align-items: start; }
  .cols .card { max-width: none; }
  .big { font-size: 1.1rem; padding: 0.7rem 0.9rem; max-width: none; }
  h3 :global(.badge) { margin-left: 0.4rem; vertical-align: middle; }
  .ready { list-style: none; padding: 0; margin: 0 0 0.8rem; display: grid; gap: 0.25rem; font-size: 0.9rem; }
  .ready li { display: flex; justify-content: space-between; gap: 1rem; border-bottom: 1px dashed var(--line); padding-bottom: 0.2rem; }
  @media (max-width: 1100px) { .cols { grid-template-columns: 1fr; } }
</style>
