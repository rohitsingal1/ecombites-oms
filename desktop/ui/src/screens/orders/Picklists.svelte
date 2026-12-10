<script lang="ts">
  // Picklists: what to take off the shelves for a batch of orders. Print one (Ctrl+P), walk the
  // shelves, then pack each order. A picklist closes itself when all its orders are packed.
  import { onMount } from "svelte";
  import { cancelPicklist, picklists, type Picklist } from "../../lib/ipc";
  import { pushKeys } from "../../lib/keys";
  import { when } from "../../lib/format";
  import DataTable, { type Column } from "../../lib/DataTable.svelte";
  import Confirm from "../../lib/Confirm.svelte";

  let { onback }: { onback: () => void } = $props();

  let rows = $state<Picklist[]>([]);
  let showClosed = $state(false);
  let open = $state<Picklist | null>(null);
  let asking = $state(false);
  let error = $state("");
  let note = $state("");

  async function refresh() {
    try {
      rows = await picklists(showClosed);
      if (open) open = rows.find((p) => p.id === open?.id) ?? null;
    } catch (e) {
      error = String(e);
    }
  }
  onMount(refresh);

  const cols: Column[] = [
    { key: "name", label: "Picklist" },
    { key: "wh", label: "Warehouse" },
    { key: "orders", label: "Orders", align: "right" },
    { key: "units", label: "Units", align: "right" },
    { key: "status", label: "Status" },
  ];

  function keys(e: KeyboardEvent): boolean {
    if (e.ctrlKey || e.metaKey || e.altKey) return false;
    if (e.key.toLowerCase() === "h") return (showClosed = !showClosed), void refresh(), true;
    return false;
  }

  $effect(() => {
    if (!open || asking) return;
    return pushKeys((e) => {
      if (e.key === "Escape") return (open = null), true;
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "p") return window.print(), true;
      if (e.key.toLowerCase() === "x" && open?.status === "open" && !e.ctrlKey) return (asking = true), true;
      return false;
    });
  });

  async function cancel() {
    asking = false;
    if (!open) return;
    try {
      await cancelPicklist(open.id);
      note = "Picklist cancelled. Orders not packed yet are back in New.";
      open = null;
      await refresh();
    } catch (e) {
      error = String(e);
    }
  }
</script>

{#if open}
  <div class="page-head">
    <div>
      <h2>{open.name}</h2>
      <p>{open.warehouse_name} · made {when(open.created_at)} · {open.orders.length} order(s), {open.orders_left} still to pack · {open.status}</p>
    </div>
    <div class="page-actions no-print">
      <button class="btn" onclick={() => window.print()}><kbd>Ctrl+P</kbd> Print</button>
    </div>
  </div>
  <div class="table-wrap print">
    <table class="data">
      <thead><tr><th style="width:2rem">✓</th><th>SKU</th><th>Product</th><th class="r">Pick</th><th class="r">On shelf</th></tr></thead>
      <tbody>
        {#each open.items as it (it.product_id)}
          <tr class:short={it.on_shelf < it.qty}>
            <td>☐</td><td><strong>{it.sku}</strong></td><td>{it.title}</td><td class="r"><strong>{it.qty}</strong></td>
            <td class="r">{it.on_shelf}{#if it.on_shelf < it.qty}<span class="badge red">short</span>{/if}</td>
          </tr>
        {/each}
      </tbody>
    </table>
    {#if open.items.length === 0}<div class="empty">Everything on this list is packed.</div>{/if}
  </div>
  <p class="muted small">Orders: {open.orders.join(", ")}</p>
  {#if asking}
    <Confirm question="Cancel this picklist?" detail="Orders not packed yet go back to New." onyes={cancel} onno={() => (asking = false)} />
  {/if}
  <p class="hint no-print"><span><kbd>Ctrl+P</kbd> Print</span>{#if open.status === "open"}<span><kbd>X</kbd> Cancel picklist</span>{/if}<span><kbd>Esc</kbd> Back</span></p>
{:else}
  <div class="page-head">
    <div>
      <h2>Picklists</h2>
      <p>Make one in Orders: <kbd>Space</kbd> to select, <kbd>P</kbd>.</p>
    </div>
  </div>
  {#key showClosed}
    <DataTable
      {rows}
      columns={cols}
      label="Picklists"
      text={(p) => `${p.name} ${p.orders.join(" ")}`}
      onchoose={(p) => (open = p)}
      onkey={keys}
      onescape={onback}
      empty={showClosed ? "No picklists yet." : "No open picklists."}
    >
      {#snippet cell(p: Picklist, c: Column)}
        {#if c.key === "name"}<strong>{p.name}</strong><div class="dim">{when(p.created_at)}</div>
        {:else if c.key === "wh"}{p.warehouse_name}
        {:else if c.key === "orders"}{p.orders.length}{#if p.orders_left && p.status === "open"}<div class="dim">{p.orders_left} to pack</div>{/if}
        {:else if c.key === "units"}{p.items.reduce((s, i) => s + i.qty, 0)}
        {:else if c.key === "status"}<span class="badge {p.status === 'open' ? 'amber' : p.status === 'done' ? 'green' : ''}">{p.status === "open" ? "picking" : p.status}</span>
        {/if}
      {/snippet}
    </DataTable>
  {/key}
  {#if note}<p class="ok">{note}</p>{/if}
  {#if error}<p class="error" role="alert">{error}</p>{/if}
  <p class="hint"><span><kbd>Enter</kbd> Open</span><span><kbd>H</kbd> {showClosed ? "Hide" : "Show"} closed</span><span><kbd>Esc</kbd> Back</span></p>
{/if}

<style>
  tr.short td { background: var(--warn-soft); }
  table.data tbody tr { cursor: default; }
  .print { max-height: none; }
</style>
