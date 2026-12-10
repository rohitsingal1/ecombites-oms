<script lang="ts">
  import { onMount } from "svelte";
  import { catalog, listings, type CatalogData } from "../../lib/ipc";
  import Menu, { type MenuItem } from "../../lib/Menu.svelte";
  import Products from "./Products.svelte";
  import Categories from "./Categories.svelte";
  import TaxGroups from "./TaxGroups.svelte";
  import Listings from "./Listings.svelte";
  import Warehouses from "./Warehouses.svelte";

  let { onback }: { onback: () => void } = $props();

  type View = "menu" | "products" | "categories" | "gst" | "listings" | "warehouses";
  let view = $state<View>("menu");
  let data = $state<CatalogData | null>(null);
  let unlinked = $state(0);

  async function refresh() {
    data = await catalog().catch(() => null);
    unlinked = (await listings(null, "unmapped").catch(() => [])).length;
  }
  onMount(refresh);

  const items = $derived<MenuItem[]>([
    { id: "products", title: "Products", key: "p", note: `${data?.products.length ?? 0}` },
    { id: "categories", title: "Categories", key: "c", note: `${data?.categories.length ?? 0}` },
    { id: "gst", title: "GST rate groups", key: "g", note: `${data?.tax_groups.length ?? 0}` },
    { id: "listings", title: "Link channel listings to your products", key: "l", note: unlinked ? `${unlinked} not linked` : "all linked" },
    { id: "warehouses", title: "Warehouses", key: "w", note: `${data?.warehouses.length ?? 0}` },
  ]);

  function back() {
    view = "menu";
    void refresh();
  }
</script>

{#if view === "products"}
  <Products onback={back} />
{:else if view === "categories"}
  <Categories onback={back} />
{:else if view === "gst"}
  <TaxGroups onback={back} />
{:else if view === "listings"}
  <Listings onback={back} />
{:else if view === "warehouses"}
  <Warehouses onback={back} />
{:else}
  <h2>Catalogue</h2>
  <p class="muted">Your own products, shared by every channel. Set up categories and GST groups first, then products.</p>
  <Menu {items} label="Catalogue" onchoose={(i) => (view = i.id as View)} onescape={onback} />
  <p class="hint"><kbd>Enter</kbd> Open · <kbd>Esc</kbd> Back</p>
{/if}
