<script lang="ts">
  // Stock coming in from suppliers. Saving adds the units to the warehouse and updates each
  // product's last purchase price.
  import { onMount } from "svelte";
  import { addPurchase, catalog, purchases, todayIso, type Product, type Purchase, type PurchaseForm, type Warehouse } from "../../lib/ipc";
  import { pushKeys } from "../../lib/keys";
  import { formKeys } from "../../lib/formkeys";
  import { isoToDmy, rupees } from "../../lib/format";
  import DataTable, { type Column } from "../../lib/DataTable.svelte";

  let { onback }: { onback: () => void } = $props();

  let rows = $state<Purchase[]>([]);
  let products = $state<Product[]>([]);
  let warehouses = $state<Warehouse[]>([]);
  let adding = $state(false);
  let f = $state<PurchaseForm>(blank());
  let note = $state("");
  let error = $state("");
  let form: HTMLFormElement | undefined = $state();

  function blank(): PurchaseForm {
    return { vendor: "", bill_no: "", bill_date: todayIso(), warehouse_id: "", notes: "", lines: [{ product_id: "", qty: "", unit_cost: "" }] };
  }

  async function refresh() {
    try {
      rows = await purchases();
    } catch (e) {
      error = String(e);
    }
  }
  onMount(() => {
    catalog()
      .then((c) => {
        products = c.products.filter((p) => p.active && !p.is_combo);
        warehouses = c.warehouses.filter((w) => w.kind === "own");
      })
      .catch((e) => (error = String(e)));
    void refresh();
  });

  function start() {
    f = blank();
    f.warehouse_id = warehouses[0]?.id ?? "";
    note = "";
    error = "";
    adding = true;
    queueMicrotask(() => form?.querySelector<HTMLElement>("input")?.focus());
  }

  $effect(() => {
    if (!adding) return;
    const fk = formKeys({ form: () => form, save: () => void save(), back: () => (adding = false) });
    return pushKeys((e) => {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "i") return addLine(), true;
      const t = e.target as HTMLElement | null;
      if (e.key === "Enter" && t?.dataset.last === "1" && f.lines[f.lines.length - 1].product_id) return addLine(), true;
      return fk(e);
    });
  });

  function addLine() {
    f.lines = [...f.lines, { product_id: "", qty: "", unit_cost: "" }];
    queueMicrotask(() => {
      const s = form?.querySelectorAll<HTMLSelectElement>("select.product");
      s?.[s.length - 1]?.focus();
    });
  }

  async function save() {
    error = "";
    try {
      await addPurchase(f);
      note = "Purchase saved. Stock added.";
      adding = false;
      await refresh();
    } catch (e) {
      error = String(e);
    }
  }

  const cols: Column[] = [
    { key: "date", label: "Bill date" },
    { key: "vendor", label: "Supplier" },
    { key: "wh", label: "Warehouse" },
    { key: "units", label: "Units", align: "right" },
    { key: "total", label: "Value", align: "right" },
  ];

  function keys(e: KeyboardEvent): boolean {
    if (e.ctrlKey || e.metaKey || e.altKey) return false;
    if (e.key.toLowerCase() === "n") return start(), true;
    return false;
  }
</script>

<div class="page-head">
  <div>
    <h2>Purchases</h2>
    <p>Stock you buy, with its cost.</p>
  </div>
  {#if !adding}
    <div class="page-actions"><button class="btn primary" onclick={start}><kbd>N</kbd> New purchase</button></div>
  {/if}
</div>

{#if adding}
  <form bind:this={form} onsubmit={(e) => (e.preventDefault(), save())} autocomplete="off">
    <section class="card">
      <h3>Bill</h3>
      <div class="form-grid">
        <label>Supplier <input bind:value={f.vendor} /></label>
        <label>Bill number <input bind:value={f.bill_no} /></label>
        <label>Bill date <input type="date" bind:value={f.bill_date} /></label>
        <label>Into warehouse <select bind:value={f.warehouse_id}>{#each warehouses as w (w.id)}<option value={w.id}>{w.name}</option>{/each}</select></label>
      </div>
    </section>
    <section class="card">
      <h3>Products</h3>
      {#each f.lines as l, i (i)}
        <div class="line">
          <label>
            Product {i + 1}
            <select class="product" bind:value={l.product_id}>
              <option value="">Choose…</option>
              {#each products as p (p.id)}<option value={p.id}>{p.sku}{p.title ? ` — ${p.title}` : ""}</option>{/each}
            </select>
          </label>
          <label>Units <input bind:value={l.qty} inputmode="numeric" /></label>
          <label>Cost per unit (₹) <input bind:value={l.unit_cost} inputmode="decimal" placeholder="optional" data-last={i === f.lines.length - 1 ? "1" : "0"} /></label>
        </div>
      {/each}
      <button type="button" class="btn" onclick={addLine}><kbd>Ctrl+I</kbd> Add product</button>
    </section>
  </form>
  <p class="hint"><span><kbd>Enter</kbd> Next field</span><span><kbd>Ctrl+I</kbd> Add product</span><span><kbd>Ctrl+S</kbd> Save</span><span><kbd>Esc</kbd> Cancel</span></p>
{:else}
  <DataTable
    {rows}
    columns={cols}
    label="Purchases"
    text={(p) => `${p.vendor} ${p.bill_no ?? ""}`}
    onkey={keys}
    onescape={onback}
    empty="No purchases yet. Press N to record one."
  >
    {#snippet cell(p: Purchase, c: Column)}
      {#if c.key === "date"}{isoToDmy(p.bill_date)}
      {:else if c.key === "vendor"}<strong>{p.vendor}</strong>{#if p.bill_no}<div class="dim">bill {p.bill_no}</div>{/if}
      {:else if c.key === "wh"}{p.warehouse_name}
      {:else if c.key === "units"}{p.units}<div class="dim">{p.items} product(s)</div>
      {:else if c.key === "total"}{p.total_paise ? rupees(p.total_paise) : "—"}
      {/if}
    {/snippet}
  </DataTable>
  <p class="hint"><span><kbd>N</kbd> New purchase</span><span><kbd>/</kbd> Filter</span><span><kbd>Esc</kbd> Back</span></p>
{/if}

{#if note}<p class="ok" aria-live="polite">{note}</p>{/if}
{#if error}<p class="error" role="alert">{error}</p>{/if}

<style>
  .line { display: grid; grid-template-columns: minmax(16rem, 2fr) 7rem minmax(9rem, 1fr); gap: 0 0.8rem; max-width: 50rem; }
  .line label, .line input, .line select { max-width: none; }
</style>
