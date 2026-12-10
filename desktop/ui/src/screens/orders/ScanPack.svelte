<script lang="ts">
  // Scan each item into the box (barcode = SKU). When everything the order needs is scanned
  // it is packed automatically. Ctrl+Enter packs without scanning.
  import { onMount } from "svelte";
  import type { OrderRow } from "../../lib/ipc";
  import { pushKeys } from "../../lib/keys";

  let { o, onpacked, onback }: { o: OrderRow; onpacked: (scanned: string[]) => Promise<void> | void; onback: () => void } = $props();

  let code = $state("");
  let scanned = $state<string[]>([]);
  let warn = $state("");
  let el: HTMLInputElement | undefined = $state();

  // What the box should hold: by product SKU (combos as the combo itself; the backend also
  // accepts their parts and checks precisely).
  const need = $derived(
    o.items.map((i) => ({ key: (i.product_sku ?? i.channel_sku).toLowerCase(), alt: i.channel_sku.toLowerCase(), label: i.product_sku ?? i.channel_sku, qty: i.qty })),
  );
  const count = (k: string, alt: string) => scanned.filter((s) => s === k || s === alt).length;
  const complete = $derived(need.every((n) => count(n.key, n.alt) === n.qty) && scanned.length === need.reduce((s, n) => s + n.qty, 0));

  onMount(() => {
    el?.focus();
    return pushKeys((e) => {
      if (e.key === "Escape") return onback(), true;
      if ((e.ctrlKey || e.metaKey) && e.key === "Enter") return void onpacked([]), true;
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "z") return (scanned = scanned.slice(0, -1)), true;
      if (e.key === "Enter") return add(), true;
      return false;
    });
  });

  function add() {
    const c = code.trim().toLowerCase();
    code = "";
    warn = "";
    if (!c) return;
    const hit = need.find((n) => n.key === c || n.alt === c);
    if (!hit) {
      // Might be a combo part; let the backend decide when packing.
      warn = `“${c}” isn't one of this order's SKUs. If it's a part of a combo, keep scanning; the final check is exact.`;
    } else if (count(hit.key, hit.alt) >= hit.qty) {
      warn = `Already have all ${hit.qty} × ${hit.label}.`;
      return;
    }
    scanned = [...scanned, c];
    if (complete) void onpacked(scanned);
  }
</script>

<section class="card">
  <h3>Pack: scan each item into the box</h3>
  <input bind:this={el} bind:value={code} placeholder="Scan or type a SKU, then Enter" spellcheck="false" autocomplete="off" />
  <ul class="need">
    {#each need as n (n.key)}
      {@const c = count(n.key, n.alt)}
      <li class:done={c === n.qty}><span class="tick">{c === n.qty ? "✓" : "○"}</span> {n.label} <span class="num">{c} / {n.qty}</span></li>
    {/each}
  </ul>
  {#if warn}<p class="warn small">{warn}</p>{/if}
  <p class="hint"><kbd>Enter</kbd> Add scan · <kbd>Ctrl+Z</kbd> Undo last · <kbd>Ctrl+Enter</kbd> Pack without scanning · <kbd>Esc</kbd> Stop</p>
</section>

<style>
  input { max-width: 26rem; font-size: 1.05rem; }
  .need { list-style: none; padding: 0; margin: 0.8rem 0 0; display: grid; gap: 0.3rem; }
  .need li { display: flex; gap: 0.5rem; align-items: center; }
  .need .num { margin-left: auto; max-width: 6rem; color: var(--muted); }
  .need li.done { color: var(--ok); font-weight: 600; }
  .tick { width: 1.2rem; }
  .need { max-width: 26rem; }
</style>
