<script lang="ts">
  import { onMount } from "svelte";
  import { addTaxGroup, catalog, deleteTaxGroup, type CatalogData, type TaxGroup, type TaxGroupForm } from "../../lib/ipc";
  import { pushKeys } from "../../lib/keys";
  import { formKeys } from "../../lib/formkeys";
  import { pct, rupees } from "../../lib/format";
  import Menu, { type MenuItem } from "../../lib/Menu.svelte";
  import Confirm from "../../lib/Confirm.svelte";

  let { onback }: { onback: () => void } = $props();

  let data = $state<CatalogData | null>(null);
  let adding = $state(false);
  let f = $state<TaxGroupForm>({ name: "", hsn: "", slabs: [{ upto: "", rate: "" }] });
  let confirm = $state<TaxGroup | null>(null);
  let error = $state("");
  let form: HTMLFormElement | undefined = $state();

  async function refresh() {
    try {
      data = await catalog();
    } catch (e) {
      error = String(e);
    }
  }
  onMount(refresh);

  function start() {
    f = { name: "", hsn: "", slabs: [{ upto: "", rate: "" }] };
    error = "";
    adding = true;
  }

  $effect(() => {
    if (!adding) return;
    queueMicrotask(() => form?.querySelector("input")?.focus());
    const keys = formKeys({ form: () => form, save: () => void save(), back: () => (adding = false) });
    return pushKeys((e) => {
      // Ctrl+Enter adds another price slab.
      if ((e.ctrlKey || e.metaKey) && e.key === "Enter") return addSlab(), true;
      return keys(e);
    });
  });

  function addSlab() {
    f.slabs.push({ upto: "", rate: "" });
    queueMicrotask(() => {
      const ins = form?.querySelectorAll<HTMLInputElement>(".slab input");
      ins?.[ins.length - 2]?.focus();
    });
  }

  async function save() {
    error = "";
    try {
      await addTaxGroup(f);
      adding = false;
      await refresh();
    } catch (e) {
      error = String(e);
    }
  }

  async function remove(g: TaxGroup) {
    confirm = null;
    try {
      await deleteTaxGroup(g.id);
      await refresh();
    } catch (e) {
      error = String(e);
    }
  }

  const describe = (g: TaxGroup) =>
    g.slabs.map((s) => (s.upto_paise === null ? `${pct(s.rate_bp)}%${g.slabs.length > 1 ? " above" : ""}` : `${pct(s.rate_bp)}% up to ${rupees(s.upto_paise)}`)).join(" · ");
  const items = $derived<MenuItem[]>([
    { id: "__new", title: "Add a GST rate group", key: "n" },
    ...(data?.tax_groups ?? []).map((g) => ({ id: g.id, title: g.name, note: describe(g) })),
  ]);
</script>

<h2>GST rate groups</h2>
<p class="muted">
  GST rate per kind of product. One line per price slab where the rate depends on price.
</p>

{#if adding}
  <form bind:this={form} onsubmit={(e) => (e.preventDefault(), save())} autocomplete="off">
    <label>Group name (e.g. “Apparel”) <input bind:value={f.name} /></label>
    <label>Usual HSN code (optional) <input bind:value={f.hsn} inputmode="numeric" /></label>
    <p class="muted small">Price limit is per piece, excluding GST. Leave it blank on the last line for “and above”.</p>
    {#each f.slabs as s, i}
      <div class="slab">
        <label>Price up to (₹) <input bind:value={s.upto} placeholder={i === f.slabs.length - 1 ? "blank = and above" : ""} inputmode="decimal" /></label>
        <label>GST rate (%) <input bind:value={s.rate} inputmode="decimal" /></label>
      </div>
    {/each}
    <button type="button" class="link" onclick={addSlab}><kbd>Ctrl+Enter</kbd> Add a price slab</button>
  </form>
  {#if error}<p class="error" role="alert">{error}</p>{/if}
  <p class="hint"><kbd>Enter</kbd> Next field · <kbd>Ctrl+S</kbd> Save · <kbd>Esc</kbd> Cancel</p>
{:else if data}
  <Menu
    {items}
    label="GST rate groups"
    onchoose={(i) => i.id === "__new" && start()}
    onkey={(e, cur) => {
      if (e.key === "Delete" && cur && cur.id !== "__new") return (confirm = data?.tax_groups.find((g) => g.id === cur.id) ?? null), true;
      return false;
    }}
    onescape={onback}
  />
  {#if error}<p class="error" role="alert">{error}</p>{/if}
  <p class="hint"><kbd>N</kbd> Add · <kbd>Delete</kbd> Delete · <kbd>Esc</kbd> Back</p>
{/if}

{#if confirm}
  {@const g = confirm}
  <Confirm question={`Delete the GST group "${g.name}"?`} detail="Products in it will need a new group." onyes={() => remove(g)} onno={() => (confirm = null)} />
{/if}

<style>
  .slab { display: grid; grid-template-columns: 1fr 1fr; gap: 0 1rem; max-width: 28rem; }
  .small { font-size: 0.85rem; }
  button.link { width: auto; color: var(--accent); padding: 0.2rem 0; }
</style>
