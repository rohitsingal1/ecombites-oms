<script lang="ts">
  import { onMount } from "svelte";
  import { deleteProfile, listProfiles, testConnection, type Profile, type TestOutcome } from "../lib/ipc";
  import { pushKeys } from "../lib/keys";
  import { when } from "../lib/format";
  import Menu, { type MenuItem } from "../lib/Menu.svelte";

  let { onback, onedit }: { onback: () => void; onedit: (id: string | null) => void } = $props();

  let profiles = $state<Profile[]>([]);
  let error = $state("");
  let testing = $state<string | null>(null);
  let result = $state<{ name: string; outcome: TestOutcome } | null>(null);
  let confirmDelete = $state<Profile | null>(null);

  async function refresh() {
    try {
      profiles = await listProfiles();
    } catch (e) {
      error = String(e);
    }
  }

  onMount(refresh);

  // While the delete question is showing it takes every key.
  $effect(() => {
    if (!confirmDelete) return;
    return pushKeys((e) => {
      const k = e.key.toLowerCase();
      if (k === "y") void doDelete();
      else if (k === "n" || k === "escape") confirmDelete = null;
      return true;
    });
  });

  function status(p: Profile): string {
    if (p.status === "paused") return "paused";
    if (p.credentials.length === 0) return "import files";
    if (p.status === "broken") return "keys stopped working";
    if (!p.credentials.every((c) => c.optional || c.hint)) return "keys not entered";
    if (p.last_test_ok === true) return "connected";
    if (p.last_test_ok === false) return "last test failed";
    return "not tested";
  }

  const items = $derived<MenuItem[]>([
    ...profiles.map((p) => ({ id: p.id, title: p.name, note: `${p.marketplace.name}${p.fulfilment === "channel" ? " (fulfilled by channel)" : ""} · ${status(p)}` })),
    { id: "__new", title: "Add a channel account", key: "n" },
  ]);

  async function runTest(id: string) {
    const p = profiles.find((x) => x.id === id);
    if (!p || testing) return;
    testing = p.name;
    result = null;
    try {
      result = { name: p.name, outcome: await testConnection(id) };
    } catch (e) {
      result = { name: p.name, outcome: { ok: false, headline: String(e), details: [] } };
    } finally {
      testing = null;
      await refresh();
    }
  }

  async function doDelete() {
    const p = confirmDelete;
    confirmDelete = null;
    if (!p) return;
    try {
      await deleteProfile(p.id);
      result = null;
      await refresh();
    } catch (e) {
      error = String(e);
    }
  }

  function extraKeys(e: KeyboardEvent, cur: MenuItem | undefined): boolean {
    if (e.ctrlKey || e.metaKey || e.altKey || !cur || cur.id === "__new") return false;
    if (e.key.toLowerCase() === "t") return void runTest(cur.id), true;
    if (e.key === "Delete") {
      confirmDelete = profiles.find((p) => p.id === cur.id) ?? null;
      return true;
    }
    return false;
  }
</script>

<h2>Channel accounts</h2>
<p class="muted">One entry per account on each channel: Amazon, Flipkart, Meesho, your own website… Each uses your own keys.</p>

<Menu {items} label="Channel accounts" onchoose={(i) => onedit(i.id === "__new" ? null : i.id)} onkey={extraKeys} onescape={onback} />

{#if testing}
  <p class="muted" aria-live="polite">Testing the connection for {testing}…</p>
{/if}
{#if result}
  <section class="result" class:ok={result.outcome.ok} aria-live="polite">
    <strong>{result.name}: {result.outcome.headline}</strong>
    {#if result.outcome.details.length}
      <ul>
        {#each result.outcome.details as d}<li>{d}</li>{/each}
      </ul>
    {/if}
  </section>
{:else}
  {#each profiles.filter((p) => p.last_test_at) as p (p.id)}
    <p class="hint">{p.name}: last tested {when(p.last_test_at!)}: {p.last_test_message}</p>
  {/each}
{/if}

{#if confirmDelete}
  <div class="result" role="alertdialog" aria-label="Delete account?">
    <strong>Delete "{confirmDelete.name}" and its saved keys?</strong>
    <p class="muted">Imported data for this account will be removed too. This can't be undone.</p>
    <p><kbd>Y</kbd> Delete · <kbd>N</kbd> Keep</p>
  </div>
{/if}

{#if error}<p class="error" role="alert">{error}</p>{/if}
<p class="hint">
  <kbd>Enter</kbd> Edit · <kbd>N</kbd> Add · <kbd>T</kbd> Test connection · <kbd>Delete</kbd> Delete · <kbd>Esc</kbd> Back
</p>

<style>
  .result { border: 1px solid var(--line); border-left: 4px solid var(--focus); border-radius: 6px; padding: 0.8rem 1rem; margin: 1rem 0; max-width: 46rem; background: var(--panel); }
  .result.ok { border-left-color: #15803d; }
  .result ul { margin: 0.5rem 0 0; padding-left: 1.2rem; }
  .result li { margin: 0.25rem 0; }
</style>
