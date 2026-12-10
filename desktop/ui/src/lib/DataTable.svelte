<script lang="ts" module>
  export interface Column {
    key: string;
    label: string;
    align?: "left" | "right" | "center";
    width?: string;
  }
</script>

<script lang="ts" generics="T extends { id: string }">
  // Keyboard table: ↑/↓/PgUp/PgDn/Home/End move, Enter opens, Space selects (when
  // `selectable`), A selects all, / filters (on `text`), Esc clears the filter then goes back.
  import { onMount, type Snippet } from "svelte";
  import { pushKeys } from "./keys";

  let {
    rows,
    columns,
    cell,
    label,
    text = () => "",
    selectable = false,
    selected = $bindable([]),
    onchoose,
    onkey,
    onescape,
    empty = "Nothing here yet.",
    current = $bindable(undefined),
  }: {
    rows: T[];
    columns: Column[];
    cell: Snippet<[T, Column]>;
    label: string;
    /** text the / filter searches */
    text?: (r: T) => string;
    selectable?: boolean;
    selected?: string[];
    onchoose?: (r: T) => void;
    /** extra keys; return true if handled */
    onkey?: (e: KeyboardEvent, current: T | undefined) => boolean;
    onescape?: () => void;
    empty?: string;
    /** the row under the cursor (read it with bind:current) */
    current?: T | undefined;
  } = $props();

  let cursor = $state(0);
  let filter = $state("");
  let filtering = $state(false);
  let filterEl: HTMLInputElement | undefined = $state();
  let body: HTMLTableSectionElement | undefined = $state();

  const visible = $derived(
    filter.trim() ? rows.filter((r) => text(r).toLowerCase().includes(filter.trim().toLowerCase())) : rows,
  );
  const pos = $derived(Math.min(cursor, Math.max(visible.length - 1, 0)));
  $effect(() => {
    current = visible[pos];
  });
  $effect(() => {
    // keep the cursor row in view
    const el = body?.children[pos] as HTMLElement | undefined;
    el?.scrollIntoView({ block: "nearest" });
  });

  onMount(() => pushKeys(onKey));

  function move(to: number) {
    cursor = Math.max(0, Math.min(to, visible.length - 1));
  }

  function toggle(id: string) {
    selected = selected.includes(id) ? selected.filter((x) => x !== id) : [...selected, id];
  }

  function onKey(e: KeyboardEvent): boolean {
    // Typing in some other box on the screen (a search field): leave the keys to it.
    const t = e.target;
    const editable = t instanceof HTMLInputElement || t instanceof HTMLTextAreaElement || t instanceof HTMLSelectElement;
    if (editable && t !== filterEl && !(t instanceof HTMLInputElement && t.type === "checkbox")) {
      if (e.key === "Escape" || e.key === "ArrowDown") return (t as HTMLElement).blur(), true;
      return false;
    }
    if (e.key === "Escape") {
      if (filtering || filter) return (filtering = false), (filter = ""), true;
      if (selectable && selected.length) return (selected = []), true;
      if (onescape) return onescape(), true;
      return false;
    }
    if (e.key === "ArrowDown") return move(pos + 1), true;
    if (e.key === "ArrowUp") return move(pos - 1), true;
    if (e.key === "PageDown") return move(pos + 10), true;
    if (e.key === "PageUp") return move(pos - 10), true;
    if (e.key === "Enter") {
      if (filtering) return (filtering = false), true;
      const r = visible[pos];
      if (r && onchoose) onchoose(r);
      return true;
    }
    if (filtering) return false; // letters go into the filter box
    if (e.key === "Home") return move(0), true;
    if (e.key === "End") return move(visible.length - 1), true;
    if (onkey?.(e, visible[pos])) return true;
    if (e.ctrlKey || e.metaKey || e.altKey) return false;
    if (selectable && e.key === " " && visible[pos]) return toggle(visible[pos].id), move(pos + 1), true;
    if (selectable && e.key.toLowerCase() === "a") {
      const all = visible.map((r) => r.id);
      selected = all.every((id) => selected.includes(id)) ? [] : all;
      return true;
    }
    if (e.key === "/") {
      filtering = true;
      queueMicrotask(() => filterEl?.focus());
      return true;
    }
    return false;
  }
</script>

{#if filtering || filter}
  <input class="filter" bind:this={filterEl} bind:value={filter} placeholder="Type to filter… (Enter to keep, Esc to clear)" aria-label="Filter {label}" />
{/if}
<div class="table-wrap">
  <table class="data" aria-label={label}>
    <thead>
      <tr>
        {#if selectable}<th class="c" style="width:2.2rem" aria-label="Selected">✓</th>{/if}
        {#each columns as c (c.key)}
          <th class={c.align === "right" ? "r" : c.align === "center" ? "c" : ""} style={c.width ? `width:${c.width}` : ""}>{c.label}</th>
        {/each}
      </tr>
    </thead>
    <tbody bind:this={body}>
      {#each visible as r, i (r.id)}
        <tr
          class:cur={i === pos}
          class:sel={selected.includes(r.id)}
          aria-selected={i === pos}
          onclick={() => (cursor = i)}
          ondblclick={() => onchoose?.(r)}
        >
          {#if selectable}
            <td class="c">
              <input type="checkbox" checked={selected.includes(r.id)} onclick={(e) => (e.stopPropagation(), toggle(r.id))} tabindex="-1" aria-label="Select" />
            </td>
          {/if}
          {#each columns as c (c.key)}
            <td class={c.align === "right" ? "r" : c.align === "center" ? "c" : ""}>{@render cell(r, c)}</td>
          {/each}
        </tr>
      {/each}
    </tbody>
  </table>
  {#if visible.length === 0}<div class="empty">{filter ? "No match." : empty}</div>{/if}
</div>

<style>
  .filter { margin-bottom: 0.6rem; max-width: 24rem; }
  td input[type="checkbox"] { width: auto; margin: 0; }
</style>
