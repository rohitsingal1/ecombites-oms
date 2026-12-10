<script lang="ts">
  // Bar at the top of every screen: broken channel accounts, failed syncs, stock that couldn't
  // be sent, and a new version. Reloaded whenever the screen changes (`refresh` bumps).
  // Dismissed notices stay hidden until the app is locked or restarted.
  import { notices, openHelp, type Notice } from "./ipc";
  import Icon from "./Icon.svelte";

  let { refresh, ongo }: { refresh: number; ongo: (screen: string) => void } = $props();

  let list = $state<Notice[]>([]);
  let hidden = $state<string[]>([]);

  $effect(() => {
    void refresh;
    notices().then((n) => (list = n), () => (list = []));
  });

  const shown = $derived(list.filter((n) => !hidden.includes(n.id)));

  function act(n: Notice) {
    ongo(n.go);
  }
</script>

{#if shown.length}
  <div class="bar no-print" role="status" aria-live="polite">
    {#each shown.slice(0, 3) as n (n.id)}
      <div class="notice {n.level}">
        <Icon name={n.level === "info" ? "info" : "alert"} size={16} />
        <span class="t">{n.text}</span>
        <button class="act" onclick={() => act(n)}>{n.go === "update" ? "Update" : "Fix"}</button>
        <button class="x" onclick={() => (hidden = [...hidden, n.id])} aria-label="Hide this notice"><Icon name="x" size={14} /></button>
      </div>
    {/each}
    {#if shown.length > 3}<div class="more">+{shown.length - 3} more</div>{/if}
  </div>
{/if}

<style>
  .bar { display: grid; gap: 0.35rem; margin-bottom: 1rem; }
  .notice {
    display: flex; align-items: center; gap: 0.6rem; padding: 0.45rem 0.6rem 0.45rem 0.8rem; border-radius: 8px;
    font-size: 0.88rem; border: 1px solid;
  }
  .notice.bad { background: var(--bad-soft); color: var(--bad); border-color: color-mix(in srgb, var(--bad) 30%, transparent); }
  .notice.warn { background: var(--warn-soft); color: var(--warn-c); border-color: color-mix(in srgb, var(--warn-c) 30%, transparent); }
  .notice.info { background: var(--accent-soft); color: var(--accent); border-color: color-mix(in srgb, var(--accent) 30%, transparent); }
  .notice :global(svg) { flex: none; }
  .t { flex: 1; min-width: 0; color: var(--fg); line-height: 1.4; }
  /* Global buttons are full width; these sit at the end of the line at their own size. */
  .act, .x { flex: none; width: auto; }
  .act { font-weight: 600; white-space: nowrap; text-align: center; color: inherit; padding: 0.15rem 0.6rem; border: 1px solid currentColor; border-radius: 6px; background: transparent; }
  .x { color: var(--muted); padding: 0.2rem; background: transparent; border: 0; display: grid; place-items: center; }
  .more { font-size: 0.8rem; color: var(--muted); padding-left: 0.3rem; }
</style>
