<script lang="ts">
  // Link each channel listing (seller SKU / ASIN / FSN) to one of your own products.
  import { onMount } from "svelte";
  import { catalog, ignoreListing, listings, listProfiles, mapListing, type Listing, type ListingState, type Product, type Profile } from "../../lib/ipc";
  import Menu, { type MenuItem } from "../../lib/Menu.svelte";

  let { onback }: { onback: () => void } = $props();

  let rows = $state<Listing[]>([]);
  let products = $state<Product[]>([]);
  let accounts = $state<Profile[]>([]);
  let show = $state<ListingState>("unmapped");
  let picking = $state<Listing | null>(null);
  let error = $state("");

  async function refresh() {
    try {
      const [l, c, a] = await Promise.all([listings(null, null), catalog(), listProfiles()]);
      rows = l;
      products = c.products.filter((p) => p.active);
      accounts = a;
    } catch (e) {
      error = String(e);
    }
  }
  onMount(refresh);

  const counts = $derived({
    unmapped: rows.filter((r) => r.state === "unmapped").length,
    mapped: rows.filter((r) => r.state === "mapped").length,
    ignored: rows.filter((r) => r.state === "ignored").length,
  });
  const account = (id: string) => accounts.find((a) => a.id === id)?.name ?? "";
  const items = $derived<MenuItem[]>(
    rows
      .filter((r) => r.state === show)
      .map((r) => ({
        id: r.id,
        title: r.channel_sku,
        note: [account(r.profile_id), r.channel_item_id, r.title, r.product_sku ? `→ ${r.product_sku}` : null].filter(Boolean).join(" · "),
      })),
  );

  async function act(f: () => Promise<void>) {
    error = "";
    try {
      await f();
      picking = null;
      await refresh();
    } catch (e) {
      error = String(e);
    }
  }

  function keys(e: KeyboardEvent, cur: MenuItem | undefined): boolean {
    if (e.ctrlKey || e.metaKey || e.altKey) return false;
    const k = e.key.toLowerCase();
    if (k === "1") return (show = "unmapped"), true;
    if (k === "2") return (show = "mapped"), true;
    if (k === "3") return (show = "ignored"), true;
    if (!cur) return false;
    if (k === "x") return void act(() => ignoreListing(cur.id)), true;
    if (k === "u" && show === "mapped") return void act(() => mapListing(cur.id, null)), true;
    return false;
  }
</script>

{#if picking}
  {@const l = picking}
  <h2>Link “{l.channel_sku}”</h2>
  <p class="muted">{account(l.profile_id)}{l.title ? ` · ${l.title}` : ""}. Which of your products is it? Type <kbd>/</kbd> to search.</p>
  <Menu
    items={products.map((p) => ({ id: p.id, title: p.sku, note: p.title }))}
    label="Your products"
    onchoose={(p) => act(() => mapListing(l.id, p.id))}
    onescape={() => (picking = null)}
  />
  {#if products.length === 0}<p class="warn">Add your products first (Catalogue → Products).</p>{/if}
  <p class="hint"><kbd>Enter</kbd> Link · <kbd>/</kbd> Search · <kbd>Esc</kbd> Cancel</p>
{:else}
  <h2>Channel listings</h2>
  <p class="muted">
    Same SKU links automatically; link the rest here.
  </p>
  <p class="tabs">
    <span class:on={show === "unmapped"}><kbd>1</kbd> Not linked ({counts.unmapped})</span>
    <span class:on={show === "mapped"}><kbd>2</kbd> Linked ({counts.mapped})</span>
    <span class:on={show === "ignored"}><kbd>3</kbd> Not managed ({counts.ignored})</span>
  </p>
  {#key show}
    <Menu {items} label="Listings" onchoose={(i) => (picking = rows.find((r) => r.id === i.id) ?? null)} onkey={keys} onescape={onback} />
  {/key}
  {#if rows.length === 0}<p class="muted">No listings yet. They'll appear after the first import or sync.</p>{/if}
  {#if error}<p class="error" role="alert">{error}</p>{/if}
  <p class="hint">
    <kbd>Enter</kbd> Link to a product · <kbd>X</kbd> Not managed here ·
    {#if show === "mapped"}<kbd>U</kbd> Unlink ·{/if}
    <kbd>/</kbd> Filter · <kbd>Esc</kbd> Back
  </p>
{/if}

<style>
  .tabs { display: flex; gap: 1.2rem; color: var(--muted); }
  .tabs .on { color: var(--fg); font-weight: 600; }
</style>
