<script lang="ts">
  import { onMount } from "svelte";
  import { catalog, setProductActive, type CatalogData, type Product } from "../../lib/ipc";
  import { rupees } from "../../lib/format";
  import Menu, { type MenuItem } from "../../lib/Menu.svelte";
  import ProductEdit from "./ProductEdit.svelte";

  let { onback }: { onback: () => void } = $props();

  let data = $state<CatalogData | null>(null);
  let editing = $state<{ id: string | null } | null>(null);
  let error = $state("");

  async function refresh() {
    try {
      data = await catalog();
    } catch (e) {
      error = String(e);
    }
  }
  onMount(refresh);

  function missing(p: Product): string[] {
    const m = [];
    if (!p.category_id) m.push("category");
    if (p.weight_g === null && (p.length_mm === null || p.width_mm === null || p.height_mm === null)) m.push("weight");
    if (!p.tax_group_id) m.push("GST group");
    return m;
  }

  function note(p: Product): string {
    if (!p.active) return "retired";
    const cat = data?.categories.find((c) => c.id === p.category_id)?.name;
    const parts = [cat, p.mrp_paise !== null ? `MRP ${rupees(p.mrp_paise)}` : null, p.weight_g !== null ? `${p.weight_g} g` : null].filter(Boolean);
    const m = missing(p);
    if (m.length) parts.push(`missing: ${m.join(", ")}`);
    return parts.join(" · ");
  }

  const items = $derived<MenuItem[]>([
    { id: "__new", title: "Add a product", key: "n" },
    ...(data?.products ?? []).map((p) => ({ id: p.id, title: p.title ? `${p.sku} — ${p.title}` : p.sku, note: note(p) })),
  ]);

  async function toggle(id: string) {
    const p = data?.products.find((x) => x.id === id);
    if (!p) return;
    try {
      await setProductActive(id, !p.active);
      await refresh();
    } catch (e) {
      error = String(e);
    }
  }

  function extraKeys(e: KeyboardEvent, cur: MenuItem | undefined): boolean {
    if (e.ctrlKey || e.metaKey || e.altKey || !cur || cur.id === "__new") return false;
    if (e.key.toLowerCase() === "r") return void toggle(cur.id), true;
    return false;
  }
</script>

{#if editing && data}
  <ProductEdit
    product={data.products.find((p) => p.id === editing!.id) ?? null}
    categories={data.categories}
    taxGroups={data.tax_groups}
    onback={() => ((editing = null), refresh())}
  />
{:else}
  <h2>Products</h2>
  <p class="muted">Your own SKUs. Channel listings link to these.</p>
  {#if data}
    <Menu {items} label="Products" onchoose={(i) => (editing = { id: i.id === "__new" ? null : i.id })} onkey={extraKeys} onescape={onback} />
  {/if}
  {#if error}<p class="error" role="alert">{error}</p>{/if}
  <p class="hint"><kbd>Enter</kbd> Edit · <kbd>N</kbd> Add · <kbd>R</kbd> Retire / bring back · <kbd>/</kbd> Filter · <kbd>Esc</kbd> Back</p>
{/if}
