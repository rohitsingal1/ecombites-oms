<script lang="ts">
  // What needs doing today, across every channel. Each tile opens the screen that fixes it.
  import { onMount } from "svelte";
  import { dashboard, setupChecklist, type ChecklistItem, type Dashboard } from "../lib/ipc";
  import { pushKeys } from "../lib/keys";
  import { isoToDmy, rupees } from "../lib/format";

  let { ongo }: { ongo: (target: string) => void } = $props();

  let d = $state<Dashboard | null>(null);
  let checklist = $state<ChecklistItem[]>([]);
  let error = $state("");

  onMount(() => {
    Promise.all([dashboard(), setupChecklist()])
      .then(([a, b]) => ((d = a), (checklist = b)))
      .catch((e) => (error = String(e)));
    // Number keys open the tiles, in reading order.
    return pushKeys((e) => {
      if (e.ctrlKey || e.metaKey || e.altKey) return false;
      const t = tiles[Number(e.key) - 1];
      if (t) return ongo(t.go), true;
      return false;
    });
  });

  const todo = $derived(checklist.filter((c) => !c.done));

  interface Tile { label: string; value: string; sub: string; go: string; tone: "" | "alert" | "attention" | "good" }
  const tiles = $derived.by<Tile[]>(() => {
    if (!d) return [];
    const o = d.orders;
    const toPack = o.new + o.picking;
    return [
      { label: "To pack", value: String(toPack), sub: `${o.new} new · ${o.picking} on picklists`, go: "orders:new", tone: toPack ? "attention" : "good" },
      { label: "Ready to ship", value: String(o.packed + o.ready), sub: `${o.ready} with AWB · ${o.dispatched_today} sent today`, go: "orders:ready", tone: "" },
      { label: "Late or due today", value: String(o.late + o.due_today), sub: `${o.late} past ship-by · ${o.due_today} due today`, go: "orders-late", tone: o.late ? "alert" : o.due_today ? "attention" : "good" },
      { label: "Returns on the way", value: String(d.returns.expected), sub: `${d.returns.overdue} overdue · ${d.returns.damaged_open} damaged to sort`, go: "returns", tone: d.returns.overdue ? "alert" : "" },
      { label: "Low or out of stock", value: String(d.low_stock + d.out_of_stock), sub: `${d.out_of_stock} out · ${d.low_stock} low`, go: "inventory", tone: d.out_of_stock ? "alert" : d.low_stock ? "attention" : "good" },
      { label: "Channel stock to update", value: String(d.stock_to_push), sub: d.push_failed ? `${d.push_failed} failed` : "listings showing old quantities", go: "channel-stock", tone: d.push_failed ? "alert" : d.stock_to_push ? "attention" : "good" },
      { label: "Money owed to you", value: rupees(d.open_problem_paise), sub: `${d.open_problems} open problem(s)`, go: "problems", tone: d.open_problems ? "attention" : "good" },
      { label: "Claims waiting", value: rupees(d.claims_waiting_paise), sub: `${d.claims_follow_up_due} follow-up(s) due`, go: "claims", tone: d.claims_follow_up_due ? "alert" : "" },
    ];
  });
</script>

<div class="page-head">
  <div>
    <h2>Dashboard</h2>
    <p>{d ? `Today, ${isoToDmy(d.today)}` : "Loading…"} · everything that needs you, across every channel.</p>
  </div>
</div>

{#if error}<p class="error" role="alert">{error}</p>{/if}

{#if d}
  <div class="stats">
    {#each tiles as t, i (t.label)}
      <button class="stat {t.tone}" onclick={() => ongo(t.go)}>
        <span class="label">{t.label}<kbd>{i + 1}</kbd></span>
        <span class="value">{t.value}</span>
        <span class="sub">{t.sub}</span>
      </button>
    {/each}
  </div>

  <div class="cols">
    {#if todo.length}
      <section class="card">
        <h3>Finish setting up ({checklist.length - todo.length} of {checklist.length} done)</h3>
        <div class="bar"><span style="width:{Math.round(((checklist.length - todo.length) / Math.max(checklist.length, 1)) * 100)}%"></span></div>
        <ol>
          {#each todo.slice(0, 5) as t (t.id)}<li>{t.text}</li>{/each}
        </ol>
        {#if todo.length > 5}<p class="muted small">…and {todo.length - 5} more.</p>{/if}
      </section>
    {/if}

    <section class="card">
      <h3>Last 7 days</h3>
      {#if d.week.length === 0}
        <p class="muted">No orders in the last 7 days yet. Add channel accounts, type in an order (<kbd>Alt+O</kbd> then <kbd>N</kbd>), or wait for file import.</p>
      {:else}
        <table class="data">
          <thead><tr><th>Channel account</th><th class="r">Orders</th><th class="r">Value</th></tr></thead>
          <tbody>
            {#each d.week as w (w.profile_name)}
              <tr><td>{w.profile_name}</td><td class="r">{w.orders}</td><td class="r">{rupees(w.value_paise)}</td></tr>
            {/each}
            <tr class="total"><td>Total</td><td class="r">{d.week.reduce((s, w) => s + w.orders, 0)}</td><td class="r">{rupees(d.week.reduce((s, w) => s + w.value_paise, 0))}</td></tr>
          </tbody>
        </table>
      {/if}
      {#if d.orders.unmapped || d.unmapped_listings}
        <p class="warn small">
          {d.unmapped_listings} channel listing(s) aren't linked to your products{d.orders.unmapped ? `, holding up ${d.orders.unmapped} open order(s)` : ""}.
          <button class="link" onclick={() => ongo("catalog")}>Link them in Products & listings</button>
        </p>
      {/if}
    </section>
  </div>
{/if}

<p class="hint"><span><kbd>1</kbd>–<kbd>8</kbd> Open a tile</span><span><kbd>F2</kbd> Find order / AWB</span><span><kbd>Alt</kbd>+letter Go to a section</span><span><kbd>Esc</kbd> Quit</span></p>

<style>
  .cols { display: grid; grid-template-columns: repeat(auto-fit, minmax(22rem, 1fr)); gap: 1rem; align-items: start; }
  .cols .card { max-width: none; margin: 0; }
  ol { margin: 0.5rem 0 0; padding-left: 1.2rem; }
  li { margin: 0.25rem 0; }
  .bar { height: 6px; border-radius: 6px; background: var(--panel-2); border: 1px solid var(--line); overflow: hidden; }
  .bar span { display: block; height: 100%; background: var(--ok); }
  table.data tbody tr { cursor: default; }
  .total td { font-weight: 700; }
  .stat .label kbd { opacity: 0.7; }
</style>
