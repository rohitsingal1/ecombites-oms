<script lang="ts">
  import { onMount } from "svelte";
  import {
    addCommissionRule,
    addShippingRule,
    catalog,
    deleteRule,
    feeRules,
    type Category,
    type ChannelSpec,
    type CommissionForm,
    type CommissionRule,
    type Marketplace,
    type RulesData,
    type ShippingForm,
    type ShippingRule,
  } from "../../lib/ipc";
  import { pushKeys } from "../../lib/keys";
  import { formKeys } from "../../lib/formkeys";
  import { isoToDmy, paiseInput, pct, rupees } from "../../lib/format";
  import Menu, { type MenuItem } from "../../lib/Menu.svelte";
  import Confirm from "../../lib/Confirm.svelte";

  let { marketplace, spec, onback }: { marketplace: Marketplace; spec: ChannelSpec | null; onback: () => void } = $props();

  let rules = $state<RulesData>({ commission: [], shipping: [] });
  let categories = $state<Category[]>([]);
  let error = $state("");
  let confirm = $state<{ id: string; text: string } | null>(null);
  // The rule being replaced when a form was opened from an existing rule.
  let replacing = $state<string | null>(null);
  let cform = $state<CommissionForm | null>(null);
  let sform = $state<ShippingForm | null>(null);
  let form: HTMLFormElement | undefined = $state();

  const OPEN = "2000-01-01";
  const modes = $derived(spec?.fulfilment ?? []);
  const modeLabel = (m: string | null) => (m === null ? (modes.length > 1 ? "both" : "") : (modes.find((x) => x.mode === m)?.label ?? m));
  const catName = (id: string | null) => (id === null ? "All categories" : (categories.find((c) => c.id === id)?.name ?? "deleted category"));
  const dates = (from: string, to: string | null) =>
    from === OPEN && !to ? "" : `${from === OPEN ? "until" : `from ${isoToDmy(from)}`}${to ? `${from === OPEN ? "" : " until"} ${isoToDmy(to)}` : ""}`;
  const grams = (g: number) => (g >= 1000 && g % 1000 === 0 ? `${g / 1000} kg` : `${g} g`);

  function describeC(r: CommissionRule): string {
    const price =
      r.price_from_paise === 0 && r.price_to_paise === null
        ? "any price"
        : r.price_to_paise === null
          ? `above ${rupees(r.price_from_paise)}`
          : `${rupees(r.price_from_paise)} – ${rupees(r.price_to_paise)}`;
    const fee = `${pct(r.commission_bp)}%${r.fixed_fee_paise ? ` + ${rupees(r.fixed_fee_paise)} fixed` : ""}`;
    return [modeLabel(r.fulfilment), price, fee, dates(r.valid_from, r.valid_to)].filter(Boolean).join(" · ");
  }

  function describeS(r: ShippingRule): string {
    const band = r.weight_to_g === null ? `${grams(r.weight_from_g)} and above` : `${grams(r.weight_from_g)} – ${grams(r.weight_to_g)}`;
    const fee = `${rupees(r.base_fee_paise)}${r.step_g ? ` + ${rupees(r.step_fee_paise)} per extra ${grams(r.step_g)}` : ""}`;
    return [r.zone ? `${r.zone} zone` : "any zone", modeLabel(r.fulfilment), fee, dates(r.valid_from, r.valid_to)].filter(Boolean).join(" · ") + ` (${band})`;
  }

  async function refresh() {
    try {
      const [r, c] = await Promise.all([feeRules(marketplace.id), catalog()]);
      rules = r;
      categories = c.categories;
    } catch (e) {
      error = String(e);
    }
  }
  onMount(refresh);

  const items = $derived<MenuItem[]>([
    { id: "__c", title: "Add a commission rate", key: "a" },
    { id: "__s", title: "Add a weight/shipping fee", key: "s" },
    ...rules.commission.map((r) => ({ id: r.id, title: `Commission: ${catName(r.category_id)}`, note: describeC(r) })),
    ...rules.shipping.map((r) => ({ id: r.id, title: `Weight fee: ${r.weight_to_g === null ? `${grams(r.weight_from_g)}+` : `${grams(r.weight_from_g)}–${grams(r.weight_to_g)}`}`, note: describeS(r) })),
  ]);

  const emptyC = (): CommissionForm => ({
    marketplace_id: marketplace.id, category_id: null, fulfilment: "", price_from: "", price_to: "",
    commission: "", fixed_fee: "", valid_from: "", valid_to: "",
  });
  const emptyS = (): ShippingForm => ({
    marketplace_id: marketplace.id, fulfilment: "", zone: "", weight_from_g: "", weight_to_g: "",
    base_fee: "", step_g: "", step_fee: "", valid_from: "", valid_to: "",
  });

  function open(id: string) {
    error = "";
    replacing = null;
    if (id === "__c") return void (cform = emptyC());
    if (id === "__s") return void (sform = emptyS());
    const c = rules.commission.find((r) => r.id === id);
    if (c) {
      replacing = id;
      cform = {
        marketplace_id: marketplace.id, category_id: c.category_id, fulfilment: c.fulfilment ?? "",
        price_from: c.price_from_paise ? paiseInput(c.price_from_paise) : "", price_to: paiseInput(c.price_to_paise),
        commission: pct(c.commission_bp), fixed_fee: c.fixed_fee_paise ? paiseInput(c.fixed_fee_paise) : "",
        valid_from: c.valid_from === OPEN ? "" : c.valid_from, valid_to: c.valid_to ?? "",
      };
      return;
    }
    const s = rules.shipping.find((r) => r.id === id);
    if (s) {
      replacing = id;
      sform = {
        marketplace_id: marketplace.id, fulfilment: s.fulfilment ?? "", zone: s.zone ?? "",
        weight_from_g: s.weight_from_g ? String(s.weight_from_g) : "", weight_to_g: s.weight_to_g?.toString() ?? "",
        base_fee: paiseInput(s.base_fee_paise), step_g: s.step_g?.toString() ?? "",
        step_fee: s.step_fee_paise ? paiseInput(s.step_fee_paise) : "",
        valid_from: s.valid_from === OPEN ? "" : s.valid_from, valid_to: s.valid_to ?? "",
      };
    }
  }

  function close() {
    cform = null;
    sform = null;
    replacing = null;
  }

  $effect(() => {
    if (!cform && !sform) return;
    queueMicrotask(() => form?.querySelector<HTMLElement>("input, select")?.focus());
    return pushKeys(formKeys({ form: () => form, save: () => void save(), back: close }));
  });

  async function save() {
    error = "";
    try {
      if (cform) await addCommissionRule(cform);
      else if (sform) await addShippingRule(sform);
      // Changing a rule = add the new one, then remove the old one.
      if (replacing) await deleteRule(replacing);
      close();
      await refresh();
    } catch (e) {
      error = String(e);
    }
  }

  async function remove(id: string) {
    confirm = null;
    try {
      await deleteRule(id);
      await refresh();
    } catch (e) {
      error = String(e);
    }
  }

  function keys(e: KeyboardEvent, cur: MenuItem | undefined): boolean {
    if (e.key === "Delete" && cur && !cur.id.startsWith("__")) {
      return (confirm = { id: cur.id, text: `${cur.title} (${cur.note})` }), true;
    }
    return false;
  }
</script>

<h2>Fee rules: {marketplace.name}</h2>

{#if cform}
  <h3>{replacing ? "Change commission rate" : "Add a commission rate"}</h3>
  <form bind:this={form} onsubmit={(e) => (e.preventDefault(), save())} autocomplete="off">
    <label>
      Category
      <select bind:value={cform.category_id}>
        <option value={null}>All categories (default rate)</option>
        {#each categories as c (c.id)}<option value={c.id}>{c.name}</option>{/each}
      </select>
    </label>
    {#if modes.length > 1}
      <label>
        Applies to
        <select bind:value={cform.fulfilment}>
          <option value="">Both ways of shipping</option>
          {#each modes as m (m.mode)}<option value={m.mode}>{m.label}</option>{/each}
        </select>
      </label>
    {/if}
    <div class="two">
      <label>Selling price from (₹) <input bind:value={cform.price_from} placeholder="0" inputmode="decimal" /></label>
      <label>up to (₹) <input bind:value={cform.price_to} placeholder="no limit" inputmode="decimal" /></label>
    </div>
    <div class="two">
      <label>Commission (%) <input bind:value={cform.commission} inputmode="decimal" /></label>
      <label>Fixed/closing fee per item (₹) <input bind:value={cform.fixed_fee} placeholder="0" inputmode="decimal" /></label>
    </div>
    <div class="two">
      <label>Valid from <input type="date" bind:value={cform.valid_from} /></label>
      <label>Valid until <input type="date" bind:value={cform.valid_to} /></label>
    </div>
    <p class="muted small">Price is per item, as the buyer pays it (including GST). A category rate wins over the default rate.</p>
  </form>
{:else if sform}
  <h3>{replacing ? "Change weight/shipping fee" : "Add a weight/shipping fee"}</h3>
  <form bind:this={form} onsubmit={(e) => (e.preventDefault(), save())} autocomplete="off">
    {#if modes.length > 1}
      <label>
        Applies to
        <select bind:value={sform.fulfilment}>
          <option value="">Both ways of shipping</option>
          {#each modes as m (m.mode)}<option value={m.mode}>{m.label}</option>{/each}
        </select>
      </label>
    {/if}
    <label>
      Zone
      <select bind:value={sform.zone}>
        <option value="">Any zone</option>
        <option value="local">Local (same city area)</option>
        <option value="regional">Regional (same state)</option>
        <option value="national">National</option>
      </select>
    </label>
    <div class="two">
      <label>Weight from (grams) <input bind:value={sform.weight_from_g} placeholder="0" inputmode="numeric" /></label>
      <label>up to, not including (grams) <input bind:value={sform.weight_to_g} placeholder="no limit" inputmode="numeric" /></label>
    </div>
    <label>Fee for this weight band (₹) <input bind:value={sform.base_fee} inputmode="decimal" /></label>
    <div class="two">
      <label>Then for every extra (grams) <input bind:value={sform.step_g} placeholder="e.g. 500" inputmode="numeric" /></label>
      <label>add (₹) <input bind:value={sform.step_fee} inputmode="decimal" /></label>
    </div>
    <div class="two">
      <label>Valid from <input type="date" bind:value={sform.valid_from} /></label>
      <label>Valid until <input type="date" bind:value={sform.valid_to} /></label>
    </div>
    <p class="muted small">
      Example: “up to 500 g ₹39” is one band; “500 g and above: ₹39, then ₹12 for every extra 500 g” is another.
      Weight is the higher of the packed weight and the box's volume weight. Zones are estimated from PIN codes, so
      leave Zone as “Any” if the channel charges one fee everywhere.
    </p>
  </form>
{:else}
  <p class="muted">
    {rules.commission.length} commission rate(s), {rules.shipping.length} weight fee band(s).
    {#if rules.commission.length === 0}Start with a default commission rate for all categories, then add category rates.{/if}
  </p>
  <Menu {items} label="Fee rules" onchoose={(i) => open(i.id)} onkey={keys} onescape={onback} />
{/if}

{#if confirm}
  {@const c = confirm}
  <Confirm question="Delete this rule?" detail={c.text} onyes={() => remove(c.id)} onno={() => (confirm = null)} />
{/if}
{#if error}<p class="error" role="alert">{error}</p>{/if}
<p class="hint">
  {#if cform || sform}
    <kbd>Enter</kbd> Next field · <kbd>Ctrl+S</kbd> Save · <kbd>Esc</kbd> Cancel
  {:else}
    <kbd>A</kbd> Add commission · <kbd>S</kbd> Add weight fee · <kbd>Enter</kbd> Change · <kbd>Delete</kbd> Delete · <kbd>Esc</kbd> Back
  {/if}
</p>

<style>
  h3 { margin: 0.6rem 0; font-size: 1.05rem; }
  .two { display: grid; grid-template-columns: 1fr 1fr; gap: 0 1rem; max-width: 28rem; }
  .small { font-size: 0.85rem; max-width: 40rem; }
</style>
