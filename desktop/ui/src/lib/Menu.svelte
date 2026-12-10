<script lang="ts" module>
  export interface MenuItem {
    id: string;
    title: string;
    /** single-key shortcut, shown on screen */
    key?: string;
    note?: string;
    disabled?: boolean;
  }
</script>

<script lang="ts">
  // Keyboard list: ↑/↓ move, Enter choose, letter shortcuts, / filters. Esc clears the filter,
  // then calls `onescape` (go back); without it Esc falls through to the quit prompt.
  import { onMount } from "svelte";
  import { pushKeys } from "./keys";

  let {
    items,
    label,
    onchoose,
    onkey,
    onescape,
  }: {
    items: MenuItem[];
    label: string;
    onchoose: (item: MenuItem) => void;
    /** extra keys for the parent screen; return true if handled */
    onkey?: (e: KeyboardEvent, current: MenuItem | undefined) => boolean;
    /** Esc when no filter is active (usually "go back"); unset at the root so Esc can quit */
    onescape?: () => void;
  } = $props();

  let cursor = $state(0);
  let filter = $state("");
  let filtering = $state(false);
  let filterEl: HTMLInputElement | undefined = $state();

  const visible = $derived(items.filter((a) => a.title.toLowerCase().includes(filter.trim().toLowerCase())));
  const pos = $derived(Math.min(cursor, Math.max(visible.length - 1, 0)));

  onMount(() => pushKeys(onKey));

  function choose(i: MenuItem | undefined) {
    if (i && !i.disabled) onchoose(i);
  }

  function onKey(e: KeyboardEvent): boolean {
    if (e.key === "Escape") {
      if (filtering) return (filtering = false), (filter = ""), true;
      if (onescape) return onescape(), true;
      return false;
    }
    if (e.key === "ArrowDown") return (cursor = Math.min(pos + 1, visible.length - 1)), true;
    if (e.key === "ArrowUp") return (cursor = Math.max(pos - 1, 0)), true;
    if (e.key === "Enter") return choose(visible[pos]), true;
    if (filtering) return false; // letters go into the filter box
    if (onkey?.(e, visible[pos])) return true;
    if (e.ctrlKey || e.metaKey || e.altKey) return false;
    if (e.key === "/") {
      filtering = true;
      queueMicrotask(() => filterEl?.focus());
      return true;
    }
    const hit = items.find((a) => a.key && a.key === e.key.toLowerCase());
    if (hit) return choose(hit), true;
    return false;
  }
</script>

{#if filtering}
  <input bind:this={filterEl} bind:value={filter} placeholder="Type to filter…" aria-label="Filter" />
{/if}
<ul class="menu" role="listbox" aria-label={label}>
  {#each visible as a, i (a.id)}
    <li role="option" aria-selected={i === pos}>
      <button class:active={i === pos} disabled={a.disabled} onclick={() => choose(a)}>
        {#if a.key}<kbd>{a.key.toUpperCase()}</kbd>{/if}
        {a.title}
        {#if a.note}<span class="note">{a.note}</span>{/if}
      </button>
    </li>
  {/each}
  {#if visible.length === 0}<li class="muted">No match</li>{/if}
</ul>

<style>
  .note { color: var(--muted); font-size: 0.85rem; margin-left: 0.5rem; }
  button.active .note { color: inherit; opacity: 0.85; }
  button:disabled { opacity: 0.55; cursor: default; }
</style>
