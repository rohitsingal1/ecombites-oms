<script lang="ts">
  import { onMount } from "svelte";
  import {
    cancelOrder,
    dispatchOrders,
    editOrder,
    markDelivered,
    order,
    packOrder,
    setShipment,
    type OrderEditForm,
    type OrderRow,
    type Stage,
  } from "../../lib/ipc";
  import { pushKeys } from "../../lib/keys";
  import { formKeys } from "../../lib/formkeys";
  import { isoToDmy, rupees } from "../../lib/format";
  import Confirm from "../../lib/Confirm.svelte";
  import StageBadge from "./StageBadge.svelte";
  import ScanPack from "./ScanPack.svelte";

  let { id, onback, onreturn }: { id: string; onback: () => void; onreturn: (orderId: string) => void } = $props();

  type Mode = "view" | "ship" | "edit" | "cancel" | "pack";
  let o = $state<OrderRow | null>(null);
  let mode = $state<Mode>("view");
  let courier = $state("");
  let awb = $state("");
  let reason = $state("");
  let ef = $state<OrderEditForm>({ ship_by: "", payment: "", buyer_name: "", notes: "" });
  let asking = $state<null | { q: string; detail: string; yes: () => void }>(null);
  let note = $state("");
  let error = $state("");
  let form: HTMLFormElement | undefined = $state();

  const STEPS: { s: Stage; label: string }[] = [
    { s: "new", label: "New" },
    { s: "picking", label: "Picklist" },
    { s: "packed", label: "Packed" },
    { s: "ready", label: "Courier & AWB" },
    { s: "dispatched", label: "Dispatched" },
  ];
  const ORDER: Stage[] = ["new", "picking", "packed", "ready", "dispatched", "done"];
  const open = $derived(o ? ["new", "picking", "packed", "ready"].includes(o.stage) : false);
  const mine = $derived(o?.fulfilment === "seller");

  async function load() {
    try {
      o = await order(id);
    } catch (e) {
      error = String(e);
    }
  }
  onMount(() => {
    void load();
    return pushKeys(viewKeys);
  });

  function viewKeys(e: KeyboardEvent): boolean {
    if (mode !== "view" || asking) return false;
    if (e.key === "Escape") return onback(), true;
    if (e.ctrlKey || e.metaKey || e.altKey || !o) return false;
    const k = e.key.toLowerCase();
    if (k === "k" && mine && (o.stage === "new" || o.stage === "picking")) return start("pack"), true;
    if (k === "h" && mine && open) return start("ship"), true;
    if (k === "d" && mine && (o.stage === "packed" || o.stage === "ready")) return confirmDispatch(), true;
    if (k === "x" && open) return start("cancel"), true;
    if (k === "v" && o.stage === "dispatched") return void act(() => markDelivered(id), "Marked delivered."), true;
    if (k === "e") return start("edit"), true;
    if (k === "r" && ["dispatched", "done"].includes(o.stage)) return onreturn(id), true;
    return false;
  }

  function start(m: Mode) {
    if (!o) return;
    error = "";
    note = "";
    if (m === "ship") {
      courier = o.courier ?? "";
      awb = o.awb ?? "";
    }
    if (m === "edit") ef = { ship_by: o.ship_by ?? "", payment: o.payment ?? "", buyer_name: o.buyer_name ?? "", notes: o.notes ?? "" };
    if (m === "cancel") reason = "";
    mode = m;
    queueMicrotask(() => form?.querySelector<HTMLElement>("input, select, textarea")?.focus());
  }

  // Form keys for ship / edit / cancel (pack has its own screen part).
  $effect(() => {
    if (mode === "view" || mode === "pack") return;
    const m = mode;
    return pushKeys(
      formKeys({
        form: () => form,
        save: () => void (m === "ship" ? saveShip() : m === "edit" ? saveEdit() : doCancel()),
        back: () => (mode = "view"),
      }),
    );
  });

  async function act(f: () => Promise<unknown>, done: string) {
    error = "";
    try {
      await f();
      note = done;
      mode = "view";
      await load();
    } catch (e) {
      error = String(e);
    }
  }

  const saveShip = () => act(() => setShipment(id, courier, awb), "Courier and AWB saved.");
  const saveEdit = () => act(() => editOrder(id, ef), "Saved.");
  function doCancel() {
    asking = {
      q: `Cancel order ${o?.channel_order_id}?`,
      detail: "Its items are free to sell again. Cancel it on the channel too if the channel doesn't know yet.",
      yes: () => ((asking = null), void act(() => cancelOrder(id, reason || null), "Order cancelled.")),
    };
  }
  function confirmDispatch() {
    asking = {
      q: `Dispatch order ${o?.channel_order_id} now?`,
      detail: "Its items leave your shelf and stock goes down.",
      yes: () => ((asking = null), void act(() => dispatchOrders([id]), "Dispatched.")),
    };
  }
</script>

{#if o}
  <div class="page-head">
    <div>
      <h2>Order {o.channel_order_id} <StageBadge stage={o.stage} /></h2>
      <p>{o.profile_name} ({o.channel_name}) · ordered {isoToDmy(o.order_date)} · {rupees(o.total_paise)}{o.manual ? " · typed in" : ""}</p>
    </div>
  </div>

  {#if mine && o.stage !== "cancelled"}
    <ol class="steps" aria-label="Progress">
      {#each STEPS as s (s.s)}
        {@const reached = ORDER.indexOf(o.stage) >= ORDER.indexOf(s.s)}
        <li class:done={reached} class:now={o.stage === s.s}>{s.label}</li>
      {/each}
    </ol>
  {:else if o.fulfilment === "channel"}
    <p class="badge blue">Shipped by {o.channel_name}: nothing to pack. Status from the channel: {o.status}.</p>
  {/if}

  <div class="cols">
    <section class="card">
      <h3>Items</h3>
      <table class="data">
        <thead><tr><th>Item</th><th class="r">Qty</th><th class="r">Amount</th></tr></thead>
        <tbody>
          {#each o.items as it (it.line_id)}
            <tr>
              <td>
                <strong>{it.product_sku ?? it.channel_sku}</strong>
                {#if !it.product_id}<span class="badge red">not linked to a product</span>{/if}
                <div class="dim">{it.title ?? ""}{it.product_sku && it.product_sku !== it.channel_sku ? ` · channel SKU ${it.channel_sku}` : ""}</div>
              </td>
              <td class="r">{it.qty}</td>
              <td class="r">{rupees(it.price_paise)}</td>
            </tr>
          {/each}
        </tbody>
      </table>
      {#if o.unmapped}<p class="warn small">Link the item to your product in Products & listings → Listings before packing.</p>{/if}
    </section>
    <section class="card">
      <h3>Delivery</h3>
      <dl class="facts">
        <dt>Buyer</dt><dd>{o.buyer_name ?? "—"}</dd>
        <dt>Ship to</dt><dd>{[o.ship_to_city, o.ship_to_state, o.ship_to_pincode].filter(Boolean).join(", ") || "—"}</dd>
        <dt>Payment</dt><dd>{o.payment === "cod" ? "Cash on delivery" : o.payment === "prepaid" ? "Prepaid" : "—"}</dd>
        <dt>Ship by</dt><dd>{o.ship_by ? isoToDmy(o.ship_by) : "—"}</dd>
        <dt>Courier / AWB</dt><dd>{o.awb ? `${o.courier ?? ""} ${o.awb}` : "—"}</dd>
        {#if o.dispatched_on}<dt>Dispatched</dt><dd>{isoToDmy(o.dispatched_on)}</dd>{/if}
        {#if o.invoice_no}<dt>Invoice</dt><dd>{o.invoice_no}</dd>{/if}
        <dt>Channel status</dt><dd>{o.status}</dd>
      </dl>
      {#if o.notes}<p class="notes">{o.notes}</p>{/if}
    </section>
  </div>

  {#if mode === "pack"}
    <ScanPack
      {o}
      onpacked={async (scanned) => {
        await act(() => packOrder(id, scanned), scanned.length ? "Box checked and packed." : "Packed.");
      }}
      onback={() => (mode = "view")}
    />
  {:else if mode === "ship"}
    <section class="card">
      <h3>Courier and AWB</h3>
      <form bind:this={form} onsubmit={(e) => (e.preventDefault(), saveShip())} autocomplete="off" class="form-grid">
        <label>Courier <input bind:value={courier} placeholder="e.g. Delhivery, India Post" /></label>
        <label>AWB / tracking number <input bind:value={awb} spellcheck="false" /></label>
      </form>
      <p class="hint"><kbd>Enter</kbd> Next / Save · <kbd>Esc</kbd> Cancel</p>
    </section>
  {:else if mode === "edit"}
    <section class="card">
      <h3>Edit order details</h3>
      <form bind:this={form} onsubmit={(e) => (e.preventDefault(), saveEdit())} autocomplete="off" class="form-grid">
        <label>Ship by <input type="date" bind:value={ef.ship_by} /></label>
        <label>
          Payment
          <select bind:value={ef.payment}>
            <option value="">Not known</option><option value="prepaid">Prepaid</option><option value="cod">Cash on delivery</option>
          </select>
        </label>
        <label>Buyer name <input bind:value={ef.buyer_name} /></label>
        <label>Notes <input bind:value={ef.notes} /></label>
      </form>
      <p class="hint"><kbd>Enter</kbd> Next / Save · <kbd>Ctrl+S</kbd> Save · <kbd>Esc</kbd> Cancel</p>
    </section>
  {:else if mode === "cancel"}
    <section class="card">
      <h3>Cancel this order</h3>
      <form bind:this={form} onsubmit={(e) => (e.preventDefault(), doCancel())} autocomplete="off">
        <label>Reason (optional) <input bind:value={reason} placeholder="e.g. buyer cancelled, out of stock" /></label>
      </form>
      <p class="hint"><kbd>Enter</kbd> Cancel the order · <kbd>Esc</kbd> Keep it</p>
    </section>
  {/if}

  {#if asking}<Confirm question={asking.q} detail={asking.detail} onyes={asking.yes} onno={() => (asking = null)} />{/if}
  {#if note}<p class="ok" aria-live="polite">{note}</p>{/if}
  {#if error}<p class="error" role="alert">{error}</p>{/if}

  {#if mode === "view"}
    <p class="hint">
      {#if mine && (o.stage === "new" || o.stage === "picking")}<span><kbd>K</kbd> Pack (scan to check)</span>{/if}
      {#if mine && open}<span><kbd>H</kbd> Courier & AWB</span>{/if}
      {#if mine && (o.stage === "packed" || o.stage === "ready")}<span><kbd>D</kbd> Dispatch</span>{/if}
      {#if o.stage === "dispatched"}<span><kbd>V</kbd> Delivered</span>{/if}
      {#if ["dispatched", "done"].includes(o.stage)}<span><kbd>R</kbd> Record a return</span>{/if}
      {#if open}<span><kbd>X</kbd> Cancel order</span>{/if}
      <span><kbd>E</kbd> Edit</span>
      <span><kbd>Esc</kbd> Back</span>
    </p>
  {/if}
{:else if error}
  <p class="error" role="alert">{error}</p>
{:else}
  <p class="muted">Loading…</p>
{/if}

<style>
  h2 :global(.badge) { vertical-align: middle; font-size: 0.8rem; margin-left: 0.4rem; }
  .cols { display: grid; grid-template-columns: repeat(auto-fit, minmax(22rem, 1fr)); gap: 1rem; align-items: start; }
  .cols .card { max-width: none; margin: 0; }
  table.data tbody tr { cursor: default; }
  .notes { white-space: pre-wrap; background: var(--panel-2); border: 1px solid var(--line); border-radius: 8px; padding: 0.5rem 0.7rem; margin: 0.8rem 0 0; font-size: 0.9rem; }
  .steps { list-style: none; display: flex; gap: 0; padding: 0; margin: 0 0 1rem; max-width: 52rem; counter-reset: s; }
  .steps li {
    flex: 1; position: relative; text-align: center; font-size: 0.8rem; color: var(--muted); padding-top: 1.7rem; counter-increment: s;
  }
  .steps li::before {
    content: counter(s); position: absolute; top: 0; left: 50%; transform: translateX(-50%); width: 1.4rem; height: 1.4rem; border-radius: 50%;
    background: var(--panel); border: 2px solid var(--line-strong); display: grid; place-items: center; font-size: 0.72rem; font-weight: 700; z-index: 1;
  }
  .steps li:not(:first-child)::after { content: ""; position: absolute; top: 0.65rem; right: 50%; width: 100%; height: 2px; background: var(--line-strong); }
  .steps li.done { color: var(--fg); }
  .steps li.done::before { background: var(--ok); border-color: var(--ok); color: #fff; content: "✓"; }
  .steps li.done::after { background: var(--ok); }
  .steps li.now { font-weight: 700; }
</style>
