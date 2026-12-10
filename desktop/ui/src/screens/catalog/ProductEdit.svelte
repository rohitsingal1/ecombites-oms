<script lang="ts">
  import { onMount } from "svelte";
  import { saveProduct, type Category, type Product, type ProductForm, type TaxGroup } from "../../lib/ipc";
  import { pushKeys } from "../../lib/keys";
  import { formKeys } from "../../lib/formkeys";
  import { mmToCm, paiseInput, pct, rupees } from "../../lib/format";

  let {
    product,
    categories,
    taxGroups,
    onback,
  }: { product: Product | null; categories: Category[]; taxGroups: TaxGroup[]; onback: () => void } = $props();

  const blank = (p: Product | null): ProductForm => ({
    sku: p?.sku ?? "",
    title: p?.title ?? "",
    category_id: p?.category_id ?? null,
    tax_group_id: p?.tax_group_id ?? null,
    hsn: p?.hsn ?? "",
    mrp: paiseInput(p?.mrp_paise ?? null),
    cost: paiseInput(p?.cost_paise ?? null),
    weight_g: p?.weight_g?.toString() ?? "",
    length_cm: mmToCm(p?.length_mm ?? null),
    width_cm: mmToCm(p?.width_mm ?? null),
    height_cm: mmToCm(p?.height_mm ?? null),
  });

  let id = $state<string | null>(null);
  let f = $state<ProductForm>(blank(null));
  let saved = $state("");
  let error = $state("");
  let note = $state("");
  let warn = $state(false);
  let busy = $state(false);
  let form: HTMLFormElement | undefined = $state();
  const dirty = () => JSON.stringify(f) !== saved;

  const group = $derived(taxGroups.find((g) => g.id === f.tax_group_id));

  onMount(() => {
    id = product?.id ?? null;
    f = blank(product);
    saved = JSON.stringify(f);
    queueMicrotask(() => form?.querySelector("input")?.focus());
    return pushKeys(formKeys({ form: () => form, save: () => void save(), back: onback, dirty, onwarn: (w) => (warn = w) }));
  });

  async function save() {
    if (busy) return;
    busy = true;
    error = "";
    note = "";
    try {
      const p = await saveProduct(id, f);
      id = p.id;
      f = blank(p);
      saved = JSON.stringify(f);
      note = "Saved.";
    } catch (e) {
      error = String(e);
    } finally {
      busy = false;
    }
  }
</script>

<h2>{id ? `Edit ${f.sku || "product"}` : "Add a product"}</h2>
<form bind:this={form} onsubmit={(e) => (e.preventDefault(), save())} autocomplete="off">
  <label>Your SKU <input bind:value={f.sku} disabled={busy} spellcheck="false" /></label>
  <label>Name <input bind:value={f.title} disabled={busy} /></label>
  <label>
    Category <span class="small">(decides the commission rate)</span>
    <select bind:value={f.category_id} disabled={busy}>
      <option value={null}>— none yet —</option>
      {#each categories as c (c.id)}<option value={c.id}>{c.name}</option>{/each}
    </select>
  </label>
  <label>
    GST rate group
    <select bind:value={f.tax_group_id} disabled={busy}>
      <option value={null}>— none yet —</option>
      {#each taxGroups as g (g.id)}<option value={g.id}>{g.name}</option>{/each}
    </select>
  </label>
  {#if group}
    <p class="muted small">
      {group.slabs.map((s) => (s.upto_paise === null ? `${pct(s.rate_bp)}% above` : `${pct(s.rate_bp)}% up to ${rupees(s.upto_paise)}`)).join(" · ")}
    </p>
  {/if}
  <label>HSN code <input bind:value={f.hsn} placeholder={group?.hsn ?? "4, 6 or 8 digits"} disabled={busy} inputmode="numeric" /></label>
  <div class="two">
    <label>MRP (₹) <input bind:value={f.mrp} disabled={busy} inputmode="decimal" /></label>
    <label>Purchase cost (₹) <input bind:value={f.cost} disabled={busy} inputmode="decimal" /></label>
  </div>
  <h3>Packed size <span class="small muted">(to check weight and shipping fees)</span></h3>
  <label>Packed weight (grams) <input bind:value={f.weight_g} disabled={busy} inputmode="numeric" /></label>
  <div class="three">
    <label>Length (cm) <input bind:value={f.length_cm} disabled={busy} inputmode="decimal" /></label>
    <label>Width (cm) <input bind:value={f.width_cm} disabled={busy} inputmode="decimal" /></label>
    <label>Height (cm) <input bind:value={f.height_cm} disabled={busy} inputmode="decimal" /></label>
  </div>
  <p class="muted small">Channels charge on the higher of the packed weight and the box's volume weight, so enter both if you can.</p>
</form>

{#if note}<p class="muted">{note}</p>{/if}
{#if warn}<p class="warn">You have unsaved changes. <kbd>Esc</kbd> again to discard, <kbd>Ctrl+S</kbd> to save.</p>{/if}
{#if error}<p class="error" role="alert">{error}</p>{/if}
<p class="hint"><kbd>Enter</kbd> Next field · <kbd>Ctrl+S</kbd> Save · <kbd>Esc</kbd> Back</p>

<style>
  h3 { margin: 1.2rem 0 0.4rem; font-size: 1.05rem; }
  .small { font-size: 0.85rem; }
  .two, .three { display: grid; gap: 0 1rem; max-width: 28rem; }
  .two { grid-template-columns: 1fr 1fr; }
  .three { grid-template-columns: 1fr 1fr 1fr; }
</style>
