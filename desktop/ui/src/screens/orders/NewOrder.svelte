<script lang="ts">
  // Type in an order from your website, phone, WhatsApp or shop. Items are your own products.
  import { onMount } from "svelte";
  import {
    catalog,
    createManualOrder,
    listProfiles,
    todayIso,
    type ManualOrderForm,
    type Product,
    type Profile,
  } from "../../lib/ipc";
  import { pushKeys } from "../../lib/keys";
  import { formKeys } from "../../lib/formkeys";
  import { paiseInput } from "../../lib/format";

  let { onback, ondone }: { onback: () => void; ondone: (id: string) => void } = $props();

  let accounts = $state<Profile[]>([]);
  let products = $state<Product[]>([]);
  let f = $state<ManualOrderForm>({
    profile_id: "",
    order_id: "",
    order_date: todayIso(),
    payment: "prepaid",
    buyer_name: "",
    city: "",
    state: "",
    pincode: "",
    ship_by: "",
    shipping: "",
    notes: "",
    lines: [{ product_id: "", qty: "1", unit_price: "" }],
  });
  let error = $state("");
  let warn = $state(false);
  let busy = $state(false);
  let form: HTMLFormElement | undefined = $state();
  const blank = JSON.stringify(f);

  onMount(() => {
    Promise.all([listProfiles(), catalog()])
      .then(([p, c]) => {
        accounts = p.filter((a) => a.fulfilment === "seller");
        products = c.products.filter((x) => x.active);
        // Website / shop accounts first.
        const own = accounts.find((a) => ["shopify", "woocommerce", "custom"].includes(a.marketplace.id));
        f.profile_id = (own ?? accounts[0])?.id ?? "";
        queueMicrotask(() => form?.querySelector<HTMLElement>("select, input")?.focus());
      })
      .catch((e) => (error = String(e)));
    const fk = formKeys({ form: () => form, save: () => void save(), back: onback, dirty: () => JSON.stringify(f) !== blank, onwarn: (w) => (warn = w) });
    return pushKeys((e) => {
      const ctrl = e.ctrlKey || e.metaKey;
      if (ctrl && e.key.toLowerCase() === "i") return addLine(), true;
      if (ctrl && e.key === "Delete") return removeLine(), true;
      // Enter on an item's price adds the next item row instead of saving.
      const t = e.target as HTMLElement | null;
      if (e.key === "Enter" && t?.dataset.last === "1" && f.lines[f.lines.length - 1].product_id) return addLine(), true;
      return fk(e);
    });
  });

  function addLine() {
    f.lines = [...f.lines, { product_id: "", qty: "1", unit_price: "" }];
    queueMicrotask(() => {
      const sel = form?.querySelectorAll<HTMLSelectElement>("select.product");
      sel?.[sel.length - 1]?.focus();
    });
  }
  function removeLine() {
    if (f.lines.length > 1) f.lines = f.lines.slice(0, -1);
  }
  function picked(i: number) {
    const p = products.find((x) => x.id === f.lines[i].product_id);
    if (p && !f.lines[i].unit_price && p.mrp_paise !== null) f.lines[i].unit_price = paiseInput(p.mrp_paise);
  }

  async function save() {
    if (busy) return;
    error = "";
    busy = true;
    try {
      const o = await createManualOrder(f);
      ondone(o.id);
    } catch (e) {
      error = String(e);
    } finally {
      busy = false;
    }
  }
</script>

<div class="page-head">
  <div>
    <h2>New order</h2>
    <p>Website, phone, WhatsApp or shop orders. Leave the number empty to auto-number.</p>
  </div>
</div>

{#if accounts.length === 0 && !error}
  <p class="warn">Add a channel account you ship yourself first (Channel accounts → add, e.g. “Website” on WooCommerce or “Other channel”).</p>
{/if}

<form bind:this={form} onsubmit={(e) => (e.preventDefault(), save())} autocomplete="off">
  <section class="card">
    <h3>Order</h3>
    <div class="form-grid">
      <label>
        Channel account
        <select bind:value={f.profile_id}>
          {#each accounts as a (a.id)}<option value={a.id}>{a.name} ({a.channel_name})</option>{/each}
        </select>
      </label>
      <label>Order number <input bind:value={f.order_id} placeholder="automatic" spellcheck="false" /></label>
      <label>Order date <input type="date" bind:value={f.order_date} /></label>
      <label>
        Payment
        <select bind:value={f.payment}>
          <option value="prepaid">Prepaid</option><option value="cod">Cash on delivery</option><option value="">Not known</option>
        </select>
      </label>
      <label>Ship by <input type="date" bind:value={f.ship_by} /></label>
    </div>
  </section>

  <section class="card">
    <h3>Items</h3>
    {#each f.lines as l, i (i)}
      <div class="line">
        <label class="p">
          Product {i + 1}
          <select class="product" bind:value={l.product_id} onchange={() => picked(i)}>
            <option value="">Choose…</option>
            {#each products as p (p.id)}<option value={p.id}>{p.sku}{p.title ? ` — ${p.title}` : ""}</option>{/each}
          </select>
        </label>
        <label>Qty <input bind:value={l.qty} inputmode="numeric" /></label>
        <label>Price per unit incl. GST (₹) <input bind:value={l.unit_price} inputmode="decimal" data-last={i === f.lines.length - 1 ? "1" : "0"} /></label>
      </div>
    {/each}
    <div class="row">
      <button type="button" class="btn" onclick={addLine}><kbd>Ctrl+I</kbd> Add item</button>
      {#if f.lines.length > 1}<button type="button" class="btn" onclick={removeLine}><kbd>Ctrl+Del</kbd> Remove last</button>{/if}
    </div>
    <label class="ship">Shipping charged to the buyer (₹) <input bind:value={f.shipping} inputmode="decimal" placeholder="0" /></label>
  </section>

  <section class="card">
    <h3>Buyer</h3>
    <div class="form-grid">
      <label>Name <input bind:value={f.buyer_name} /></label>
      <label>City <input bind:value={f.city} /></label>
      <label>State <input bind:value={f.state} /></label>
      <label>PIN code <input bind:value={f.pincode} inputmode="numeric" maxlength="6" /></label>
      <label>Notes <input bind:value={f.notes} /></label>
    </div>
  </section>
</form>

{#if warn}<p class="warn">You have unsaved changes. <kbd>Esc</kbd> again to discard, <kbd>Ctrl+S</kbd> to save.</p>{/if}
{#if error}<p class="error" role="alert">{error}</p>{/if}
<p class="hint"><span><kbd>Enter</kbd> Next field</span><span><kbd>Ctrl+I</kbd> Add item</span><span><kbd>Ctrl+S</kbd> Save order</span><span><kbd>Esc</kbd> Back</span></p>

<style>
  .line { display: grid; grid-template-columns: minmax(16rem, 2fr) 6rem minmax(10rem, 1fr); gap: 0 0.8rem; max-width: 50rem; }
  .line label { max-width: none; }
  .line input, .line select { max-width: none; }
  .row { display: flex; gap: 0.5rem; margin-bottom: 0.8rem; }
  .ship { max-width: 20rem; }
</style>
