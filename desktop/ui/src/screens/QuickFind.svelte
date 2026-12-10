<script lang="ts">
  // F2 anywhere: type or scan an order id, AWB, invoice or return id. Enter opens the match.
  import { onMount } from "svelte";
  import { scan, type ScanResult } from "../lib/ipc";
  import { pushKeys } from "../lib/keys";
  import { isoToDmy, rupees } from "../lib/format";

  let { onclose, onorder, onreturn }: { onclose: () => void; onorder: (id: string) => void; onreturn: (id: string) => void } = $props();

  let text = $state("");
  let res = $state<ScanResult | null>(null);
  let cur = $state(0);
  let error = $state("");
  let el: HTMLInputElement | undefined = $state();

  type Hit = { kind: "order" | "return"; id: string; title: string; note: string };
  const hits = $derived<Hit[]>([
    ...(res?.orders ?? []).map((o) => ({
      kind: "order" as const,
      id: o.id,
      title: `Order ${o.channel_order_id}`,
      note: `${o.profile_name} · ${isoToDmy(o.order_date)} · ${rupees(o.total_paise)} · ${o.stage}${o.awb ? ` · AWB ${o.awb}` : ""}`,
    })),
    ...(res?.returns ?? []).map((r) => ({
      kind: "return" as const,
      id: r.id,
      title: `Return for ${r.channel_order_id}`,
      note: `${r.profile_name} · ${r.product_sku ?? r.channel_sku ?? ""} × ${r.qty} · ${r.status}`,
    })),
  ]);

  onMount(() => {
    el?.focus();
    return pushKeys((e) => {
      if (e.key === "Escape") return onclose(), true;
      if (e.key === "ArrowDown") return (cur = Math.min(cur + 1, hits.length - 1)), true;
      if (e.key === "ArrowUp") return (cur = Math.max(cur - 1, 0)), true;
      if (e.key === "Enter") {
        if (res && hits[cur]) open(hits[cur]);
        else void find();
        return true;
      }
      return false;
    });
  });

  let timer: ReturnType<typeof setTimeout> | undefined;
  function typed() {
    res = null;
    clearTimeout(timer);
    timer = setTimeout(find, 250);
  }

  async function find() {
    error = "";
    if (!text.trim()) return void (res = null);
    try {
      res = await scan(text);
      cur = 0;
      // A scanner types the code then Enter: open a single match straight away.
    } catch (e) {
      error = String(e);
    }
  }

  function open(h: Hit) {
    if (h.kind === "order") onorder(h.id);
    else onreturn(h.id);
  }
</script>

<div class="scrim" role="presentation" onclick={onclose}>
  <div class="box" role="dialog" aria-label="Find an order" tabindex="-1" onclick={(e) => e.stopPropagation()} onkeydown={() => {}}>
    <input bind:this={el} bind:value={text} oninput={typed} placeholder="Scan or type an order id, AWB, invoice or return id" spellcheck="false" autocomplete="off" />
    {#if error}<p class="error">{error}</p>{/if}
    {#if res}
      {#if hits.length === 0}
        <p class="muted pad">Nothing matches “{text.trim()}” exactly. Search by part of an id in Orders (<kbd>/</kbd>).</p>
      {:else}
        <ul>
          {#each hits as h, i (h.kind + h.id)}
            <li>
              <button class:active={i === cur} onclick={() => open(h)}>
                <strong>{h.title}</strong><span class="note">{h.note}</span>
              </button>
            </li>
          {/each}
        </ul>
      {/if}
    {/if}
    <p class="hint pad"><kbd>Enter</kbd> Open · <kbd>↑</kbd><kbd>↓</kbd> Choose · <kbd>Esc</kbd> Close</p>
  </div>
</div>

<style>
  .scrim { position: fixed; inset: 0; background: rgb(15 23 42 / 0.45); display: grid; justify-items: center; align-items: start; padding-top: 12vh; z-index: 40; }
  .box { width: min(40rem, 92vw); background: var(--panel); border: 1px solid var(--line); border-radius: 12px; box-shadow: var(--shadow-lg); padding: 0.8rem; }
  input { max-width: none; font-size: 1.05rem; padding: 0.7rem 0.9rem; }
  ul { list-style: none; margin: 0.6rem 0 0; padding: 0; display: grid; gap: 0.15rem; max-height: 50vh; overflow: auto; }
  button { display: grid; gap: 0.1rem; }
  .note { font-size: 0.82rem; color: var(--muted); }
  button.active .note { color: inherit; opacity: 0.85; }
  .pad { padding: 0 0.3rem; margin: 0.6rem 0 0; }
</style>
