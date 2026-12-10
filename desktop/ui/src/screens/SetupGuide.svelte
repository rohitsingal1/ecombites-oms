<script lang="ts">
  // Step-by-step guide to setting up the seller's OWN API access on one channel. The steps
  // come from the backend's channel registry (written in our own words); each step links to
  // the channel's official page for the exact, current screens.
  import { onMount } from "svelte";
  import { listChannels, openHelp, type ChannelSpec } from "../lib/ipc";
  import { pushKeys } from "../lib/keys";
  import Menu from "../lib/Menu.svelte";

  let {
    channelId = null,
    onback,
    onaccounts,
  }: { channelId?: string | null; onback: () => void; onaccounts: () => void } = $props();

  let channels = $state<ChannelSpec[]>([]);
  let chosen = $state<string | null>(null);
  let error = $state("");
  let i = $state(0);

  const spec = $derived(channels.find((c) => c.id === chosen) ?? null);
  const step = $derived(spec?.guide[i] ?? null);
  const links = $derived(step ? step.links.map((id) => spec!.links.find((l) => l.id === id)!).filter(Boolean) : []);

  onMount(() => {
    chosen = channelId;
    listChannels().then((c) => (channels = c)).catch((e) => (error = String(e)));
  });

  // While a channel's guide is showing, it takes the keys (the channel menu is unmounted).
  $effect(() => {
    if (!spec) return;
    return pushKeys((e) => {
      if (e.key === "Escape") return back(), true;
      if (e.key === "ArrowRight" || e.key === "Enter" || e.key === "PageDown") {
        if (i === spec.guide.length - 1) return onaccounts(), true;
        return (i += 1), true;
      }
      if (e.key === "ArrowLeft" || e.key === "PageUp") return (i = Math.max(0, i - 1)), true;
      const n = Number(e.key);
      if (n >= 1 && n <= links.length) return void openHelp(links[n - 1].id), true;
      return false;
    });
  });

  function back() {
    // Opened for one channel: go straight back. Opened from the guide list: back to the list.
    if (channelId) return onback();
    chosen = null;
    i = 0;
  }
</script>

{#if error}
  <p class="error" role="alert">{error}</p>
{:else if !spec || !step}
  <h2>Setup guides</h2>
  <p class="muted">Each guide shows how to set up your own access on that channel. Your keys stay on this computer.</p>
  <Menu
    items={channels.map((c) => ({ id: c.id, title: c.name, note: c.api === "api" ? `${c.guide.length} steps` : "import files, no keys" }))}
    label="Setup guides"
    onchoose={(m) => ((chosen = m.id), (i = 0))}
    onescape={onback}
  />
  <p class="hint"><kbd>Enter</kbd> Open guide · <kbd>/</kbd> Filter · <kbd>Esc</kbd> Back</p>
{:else}
  <h2>{spec.api === "api" ? `Connect ${spec.name}` : `${spec.name}: import files`}</h2>
  <p class="muted">Step {i + 1} of {spec.guide.length}</p>
  <progress max={spec.guide.length} value={i + 1} aria-hidden="true"></progress>

  <section>
    <h3>{step.title}</h3>
    {#each step.body as p}<p>{p}</p>{/each}
    {#if links.length}
      <ul class="links">
        {#each links as l, n (l.id)}
          <li><button class="link" onclick={() => openHelp(l.id)}><kbd>{n + 1}</kbd> {l.label} ↗</button></li>
        {/each}
      </ul>
    {/if}
    {#if i === spec.guide.length - 1 && spec.files.length}
      <p class="muted">Reports you can also import for {spec.name}: {spec.files.join(" · ")}.</p>
    {/if}
  </section>

  <div class="row">
    <button disabled={i === 0} onclick={() => (i = Math.max(0, i - 1))}><kbd>←</kbd> Back</button>
    {#if i < spec.guide.length - 1}
      <button class="active" onclick={() => (i += 1)}><kbd>→</kbd> Next</button>
    {:else}
      <button class="active" onclick={onaccounts}><kbd>Enter</kbd> Go to channel accounts</button>
    {/if}
  </div>
  <p class="hint"><kbd>→</kbd>/<kbd>Enter</kbd> Next · <kbd>←</kbd> Back · <kbd>1</kbd>–<kbd>9</kbd> Open link in browser · <kbd>Esc</kbd> Close guide</p>
{/if}

<style>
  section { max-width: 44rem; }
  h3 { margin: 1rem 0 0.5rem; }
  progress { width: 100%; max-width: 44rem; height: 6px; accent-color: var(--accent); }
  .links { list-style: none; padding: 0; display: grid; gap: 0.3rem; }
  button.link { width: auto; color: var(--accent); }
  .row { display: flex; gap: 0.6rem; margin-top: 1.2rem; }
  .row button { width: auto; border-color: var(--line); }
  button:disabled { opacity: 0.5; }
</style>
